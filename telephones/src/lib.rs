//! Téléphones Android utilisés comme caméras par FestiCam.
//!
//! [`Telephones`] cherche les téléphones branchés en USB à l'aide d'`adb` et se relie à
//! l'application FestiCam Caméra de chacun. [`Telephones::ouvrir`] donne un [`Flux`] d'images, à
//! utiliser comme une webcam. Le téléphone ne filme pour l'ordinateur que tant qu'un `Flux` existe.
//!
//! Un `Flux` survit aux débranchements : il ne donne plus d'image, puis reprend tout seul quand le
//! même téléphone revient.
//!
//! ```no_run
//! use festicam_telephones::{Options, Telephones};
//!
//! let (telephones, evenements) = Telephones::demarrer(Options::default());
//! for evenement in evenements {
//!     println!("{evenement:?}");
//!     for telephone in telephones.liste() {
//!         println!("{} : {:?}", telephone.nom, telephone.situation);
//!     }
//! }
//! ```

mod adb;
mod apk;
mod decodeur;
mod mise_a_jour;
mod protocole;
mod session;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub use adb::ErreurAdb;
pub use decodeur::Pixels;
pub use protocole::{EtatTelephone, Objectif, Presentation, Qualite, Reglage, Rotation, Video};

use adb::{Adb, Appareil};
use session::Session;

/// Appelée depuis un fil interne à chaque nouvelle image et à chaque changement. Elle doit rendre
/// la main tout de suite, par exemple en demandant à l'interface de se redessiner.
pub type Reveil = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Default)]
pub struct Options {
    /// Programme `adb` à utiliser. Sinon : variable `FESTICAM_ADB`, dossier du programme, `PATH`,
    /// SDK Android.
    pub adb: Option<PathBuf>,
    /// Port du serveur `adb`. Sinon : `ANDROID_ADB_SERVER_PORT`, ou 5037.
    pub port: Option<u16>,
    pub reveil: Option<Reveil>,
    /// APK de FestiCam Caméra. Sinon : variable `FESTICAM_CAMERA`, puis à côté du programme.
    pub application: Option<PathBuf>,
}

/// Où en est un téléphone branché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Situation {
    /// Le téléphone affiche « Autoriser le débogage USB ? » et attend une réponse.
    NonAutorise,
    /// Linux : les règles udev ne donnent pas accès au téléphone.
    AccesRefuse,
    /// Vu par `adb`, mais il ne répond pas.
    HorsLigne,
    /// FestiCam Caméra n'est pas installée, ou pas ouverte à l'écran.
    ApplicationFermee,
    /// Un autre programme utilise déjà ce téléphone.
    Occupe,
    /// L'application et ce programme ne parlent pas la même version du protocole.
    Incompatible,
    /// Relié à l'application : le téléphone peut servir de caméra.
    Relie,
}

/// Un téléphone branché, vu comme une caméra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Telephone {
    /// Identité matérielle stable, à enregistrer dans les modèles.
    pub id: String,
    /// Nom donné au téléphone dans Android, ou son modèle.
    pub nom: String,
    pub situation: Situation,
    /// Connue une fois relié.
    pub presentation: Option<Presentation>,
    /// Réglages et état annoncés par le téléphone, connus une fois relié.
    pub etat: Option<EtatTelephone>,
    /// Version installée de FestiCam Caméra, par exemple `0.1.12`. Connue dès que le débogage
    /// est autorisé, même si l'application est fermée.
    pub version_application: Option<String>,
    /// L'ordinateur a une version plus récente : FestiCam peut proposer la mise à jour.
    pub mise_a_jour: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ErreurMiseAJour {
    #[error("ce téléphone n'est pas prêt")]
    Absent,
    #[error("aucune mise à jour n'est disponible")]
    Inutile,
    #[error("l'APK de FestiCam Caméra est introuvable")]
    ApkAbsent,
    #[error("{0}")]
    Adb(#[from] ErreurAdb),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evenement {
    Branche(Telephone),
    Change(Telephone),
    Debranche(Telephone),
    /// `adb` ne fonctionne pas (texte du problème), ou refonctionne (`None`).
    Adb(Option<String>),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("ce téléphone n'est pas relié")]
pub struct NonRelie;

/// Une image reçue, toujours plus large que haute.
#[derive(Debug, Clone)]
pub struct Image {
    /// Augmente à chaque image d'un même téléphone.
    pub numero: u64,
    pub pixels: Pixels,
    /// Temps écoulé entre la capture sur le téléphone et la fin du décodage. Inconnu tant que les
    /// deux horloges n'ont pas été comparées.
    pub retard: Option<Duration>,
    pub decodee: Instant,
}

/// Images d'un téléphone. Partagé par tous les `Flux` de ce téléphone, et conservé entre deux
/// branchements.
#[derive(Default)]
pub(crate) struct Canal {
    image: Mutex<(u64, Option<Arc<Image>>)>,
    nouvelle: Condvar,
    spectateurs: AtomicUsize,
}

impl Canal {
    fn publier(&self, pixels: Pixels, retard: Option<Duration>) {
        let mut place = self.image.lock().unwrap();
        place.0 += 1;
        let image = Image { numero: place.0, pixels, retard, decodee: Instant::now() };
        place.1 = Some(Arc::new(image));
        self.nouvelle.notify_all();
    }

    fn vider(&self) {
        self.image.lock().unwrap().1 = None;
    }

    pub(crate) fn regarde(&self) -> bool {
        self.spectateurs.load(Ordering::SeqCst) > 0
    }
}

/// Source d'images d'un téléphone. Le téléphone cesse de filmer quand le dernier `Flux` disparaît.
pub struct Flux {
    id: String,
    canal: Arc<Canal>,
    partage: Arc<Partage>,
}

impl Flux {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Dernière image, ou `None` si le téléphone est absent ou n'a encore rien envoyé.
    pub fn image(&self) -> Option<Arc<Image>> {
        self.canal.image.lock().unwrap().1.clone()
    }

    /// Attend une image plus récente que `apres`, au plus pendant `delai`.
    pub fn attendre(&self, apres: u64, delai: Duration) -> Option<Arc<Image>> {
        let place = self.canal.image.lock().unwrap();
        let ancienne = |place: &mut (u64, Option<Arc<Image>>)| {
            place.1.as_ref().is_none_or(|image| image.numero <= apres)
        };
        let (place, attente) =
            self.canal.nouvelle.wait_timeout_while(place, delai, ancienne).unwrap();
        if attente.timed_out() { None } else { place.1.clone() }
    }
}

impl Clone for Flux {
    fn clone(&self) -> Self {
        self.canal.spectateurs.fetch_add(1, Ordering::SeqCst);
        Self { id: self.id.clone(), canal: self.canal.clone(), partage: self.partage.clone() }
    }
}

impl Drop for Flux {
    fn drop(&mut self) {
        if self.canal.spectateurs.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.partage.accorder(&self.id);
        }
    }
}

/// État commun aux fils internes.
pub(crate) struct Partage {
    adb: Adb,
    arret: AtomicBool,
    telephones: Mutex<Vec<(Telephone, Arc<Session>)>>,
    canaux: Mutex<HashMap<String, Arc<Canal>>>,
    evenements: Sender<Evenement>,
    probleme: Mutex<Option<String>>,
    reveil: Option<Reveil>,
    /// APK livré : chemin, versionCode, versionName.
    application: Option<(PathBuf, u32, String)>,
    /// versionCode installé, par identité de session (transport).
    versions: Mutex<HashMap<u64, (u32, String)>>,
}

impl Partage {
    fn canal(&self, id: &str) -> Arc<Canal> {
        self.canaux.lock().unwrap().entry(id.to_owned()).or_default().clone()
    }

    fn annoncer(&self, evenement: Evenement) {
        let _ = self.evenements.send(evenement);
        self.reveiller();
    }

    fn reveiller(&self) {
        if let Some(reveil) = &self.reveil {
            reveil();
        }
    }

    fn arrete(&self) -> bool {
        self.arret.load(Ordering::SeqCst)
    }

    /// Demande ou coupe la vidéo selon qu'elle est regardée ou non.
    fn accorder(&self, id: &str) {
        let sessions: Vec<_> = self
            .telephones
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _)| t.id == id)
            .map(|(_, session)| session.clone())
            .collect();
        for session in sessions {
            session.accorder(self.canal(id).regarde());
        }
    }

    /// Modifie la fiche d'un téléphone et annonce le changement s'il y en a un.
    fn modifier(&self, session: &Arc<Session>, changement: impl FnOnce(&mut Telephone)) {
        let modifie = {
            let mut telephones = self.telephones.lock().unwrap();
            let Some((telephone, _)) = telephones.iter_mut().find(|(_, s)| Arc::ptr_eq(s, session))
            else {
                return;
            };
            let avant = telephone.clone();
            changement(telephone);
            (*telephone != avant).then(|| telephone.clone())
        };
        if let Some(telephone) = modifie {
            self.annoncer(Evenement::Change(telephone));
        }
    }

    fn signaler(&self, probleme: Option<String>) {
        let change = {
            let mut actuel = self.probleme.lock().unwrap();
            let change = *actuel != probleme;
            actuel.clone_from(&probleme);
            change
        };
        if change {
            self.annoncer(Evenement::Adb(probleme));
        }
    }

    fn mettre_a_jour(self: &Arc<Self>, appareils: &[Appareil]) {
        let partis: Vec<_> = {
            let mut telephones = self.telephones.lock().unwrap();
            telephones.extract_if(.., |(_, s)| !appareils.contains(&s.appareil)).collect()
        };
        for (telephone, session) in partis {
            session.arreter();
            self.canal(&telephone.id).vider();
            // Un simple changement d'état, comme l'accord donné sur le téléphone, n'est pas un
            // débranchement.
            if !appareils.iter().any(|a| a.transport == session.appareil.transport) {
                self.annoncer(Evenement::Debranche(telephone));
            }
        }
        for appareil in appareils {
            let connu =
                self.telephones.lock().unwrap().iter().any(|(_, s)| s.appareil == *appareil);
            if !connu {
                self.ajouter(appareil.clone());
            }
        }
    }

    fn ajouter(self: &Arc<Self>, appareil: Appareil) {
        let situation = match appareil.etat.as_str() {
            "device" => Situation::ApplicationFermee,
            "unauthorized" | "authorizing" => Situation::NonAutorise,
            "no permissions" => Situation::AccesRefuse,
            _ => Situation::HorsLigne,
        };
        let telephone = Telephone {
            id: identite(&appareil.serie, None),
            nom: appareil.modele.clone().unwrap_or_else(|| "Téléphone Android".into()),
            situation,
            presentation: None,
            etat: None,
            version_application: None,
            mise_a_jour: false,
        };
        let utilisable = appareil.etat == "device";
        let session = Arc::new(Session::nouvelle(appareil));
        self.telephones.lock().unwrap().push((telephone.clone(), session.clone()));
        self.annoncer(Evenement::Branche(telephone));
        if utilisable {
            let partage = self.clone();
            let suivi = session.clone();
            lancer("telephone", move || suivi.suivre(&partage));
            let partage = self.clone();
            lancer("version", move || partage.verifier_version(&session));
        }
    }

    pub(crate) fn verifier_version(&self, session: &Arc<Session>) {
        let Some((_, proposee, _)) = &self.application else { return };
        let Ok(installee) = mise_a_jour::version_installee(&self.adb, &session.appareil) else {
            return;
        };
        if let Some(transport) = session.appareil.transport {
            let mut versions = self.versions.lock().unwrap();
            match &installee {
                Some(version) => {
                    versions.insert(transport, version.clone());
                }
                None => {
                    versions.remove(&transport);
                }
            }
        }
        self.modifier(session, |telephone| {
            telephone.version_application = installee.as_ref().map(|(_, nom)| nom.clone());
            telephone.mise_a_jour = installee.as_ref().is_some_and(|(code, _)| *proposee > *code);
        });
    }
}

/// Le numéro de série suit le téléphone partout, mais des modèles bon marché ont tous le même.
/// L'identifiant Android, connu une fois relié, les distingue alors.
fn identite(serie: &str, identifiant: Option<&str>) -> String {
    let premier = serie.chars().next();
    let banal = serie.is_empty()
        || serie.eq_ignore_ascii_case("unknown")
        || serie.chars().all(|c| Some(c) == premier)
        || ["0123456789abcdef", "1234567890abcdef"]
            .iter()
            .any(|suite| suite.starts_with(&serie.to_ascii_lowercase()));
    match identifiant {
        Some(identifiant) if banal && !identifiant.is_empty() => {
            format!("android:{serie}:{identifiant}")
        }
        _ => format!("android:{serie}"),
    }
}

fn lancer(nom: &str, travail: impl FnOnce() + Send + 'static) {
    thread::Builder::new().name(nom.into()).spawn(travail).expect("création d'un fil");
}

#[cfg(test)]
fn _partageable<T: Send + Sync>() {}

#[cfg(test)]
#[test]
fn telephones_et_flux_se_partagent_entre_fils() {
    _partageable::<Telephones>();
    _partageable::<Flux>();
    _partageable::<Reveil>();
}

/// Tous les téléphones branchés. À créer une fois et à garder pendant la vie du programme.
pub struct Telephones {
    partage: Arc<Partage>,
    suivi: Arc<Mutex<Option<std::net::TcpStream>>>,
}

impl Telephones {
    pub fn demarrer(options: Options) -> (Self, Receiver<Evenement>) {
        let (envoi, reception) = mpsc::channel();
        let adb = match options.port {
            Some(port) => Adb::sur_port(options.adb, port),
            None => Adb::nouveau(options.adb),
        };
        let partage = Arc::new(Partage {
            adb,
            arret: AtomicBool::new(false),
            telephones: Mutex::default(),
            canaux: Mutex::default(),
            evenements: envoi,
            probleme: Mutex::default(),
            reveil: options.reveil,
            application: mise_a_jour::chercher(options.application),
            versions: Mutex::default(),
        });
        let suivi = Arc::new(Mutex::new(None));
        {
            let (partage, suivi) = (partage.clone(), suivi.clone());
            lancer("adb", move || suivre_branchements(&partage, &suivi));
        }
        {
            let partage = partage.clone();
            lancer("presence", move || entretenir(&partage));
        }
        (Self { partage, suivi }, reception)
    }

    pub fn liste(&self) -> Vec<Telephone> {
        self.partage.telephones.lock().unwrap().iter().map(|(t, _)| t.clone()).collect()
    }

    /// Ce qui empêche `adb` de fonctionner, s'il y a un problème.
    pub fn probleme(&self) -> Option<String> {
        self.partage.probleme.lock().unwrap().clone()
    }

    /// Ouvre un téléphone par son identité, même s'il n'est pas branché pour le moment.
    pub fn ouvrir(&self, id: &str) -> Flux {
        let canal = self.partage.canal(id);
        let premier = canal.spectateurs.fetch_add(1, Ordering::SeqCst) == 0;
        if premier {
            self.partage.accorder(id);
        }
        Flux { id: id.to_owned(), canal, partage: self.partage.clone() }
    }

    /// Change des réglages. Le téléphone répond par un nouvel état, annoncé par
    /// [`Evenement::Change`].
    pub fn regler(&self, id: &str, reglage: Reglage) -> Result<(), NonRelie> {
        let session = self
            .partage
            .telephones
            .lock()
            .unwrap()
            .iter()
            .find(|(t, _)| t.id == id && t.situation == Situation::Relie)
            .map(|(_, session)| session.clone());
        session.ok_or(NonRelie)?.regler(reglage)
    }

    /// Envoie l'APK et ouvre l'écran d'installation. L'utilisateur confirme sur le téléphone.
    /// L'appel dure le temps de l'envoi, souvent quelques secondes.
    pub fn mettre_a_jour(&self, id: &str) -> Result<(), ErreurMiseAJour> {
        let (chemin, _, _) = self.partage.application.as_ref().ok_or(ErreurMiseAJour::ApkAbsent)?;
        let (telephone, session) = self
            .partage
            .telephones
            .lock()
            .unwrap()
            .iter()
            .find(|(t, _)| t.id == id)
            .map(|(t, s)| (t.clone(), s.clone()))
            .ok_or(ErreurMiseAJour::Absent)?;
        if !telephone.mise_a_jour {
            return Err(ErreurMiseAJour::Inutile);
        }
        mise_a_jour::proposer(&self.partage.adb, &session.appareil, chemin)?;
        Ok(())
    }
}

impl Drop for Telephones {
    fn drop(&mut self) {
        self.partage.arret.store(true, Ordering::SeqCst);
        if let Some(flux) = self.suivi.lock().unwrap().take() {
            let _ = flux.shutdown(std::net::Shutdown::Both);
        }
        for (_, session) in self.partage.telephones.lock().unwrap().drain(..) {
            session.arreter();
        }
        // Ici et pas à la fin des fils : le programme peut se terminer avant eux.
        self.partage.adb.fermer();
    }
}

fn suivre_branchements(partage: &Arc<Partage>, coupure: &Mutex<Option<std::net::TcpStream>>) {
    while !partage.arrete() {
        let resultat = partage.adb.suivre().and_then(|mut suivi| {
            *coupure.lock().unwrap() = Some(suivi.cloner_flux()?);
            partage.signaler(None);
            while !partage.arrete() {
                let appareils = suivi.attendre()?;
                partage.mettre_a_jour(&appareils);
            }
            Ok(())
        });
        if partage.arrete() {
            break;
        }
        partage.mettre_a_jour(&[]);
        if let Err(erreur) = resultat {
            log::warn!("{erreur}");
            partage.signaler(Some(erreur.to_string()));
        }
        thread::sleep(Duration::from_secs(1));
    }
}

/// Vérifie régulièrement que chaque téléphone répond encore.
fn entretenir(partage: &Arc<Partage>) {
    while !partage.arrete() {
        thread::sleep(session::PRESENCE);
        let sessions: Vec<_> =
            partage.telephones.lock().unwrap().iter().map(|(_, s)| s.clone()).collect();
        for session in sessions {
            session.saluer();
            partage.verifier_version(&session);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_identite_vient_du_numero_de_serie() {
        assert_eq!(identite("R58M12ABC", None), "android:R58M12ABC");
        assert_eq!(identite("R58M12ABC", Some("9f")), "android:R58M12ABC");
    }

    #[test]
    fn un_numero_de_serie_banal_est_complete() {
        for serie in ["0123456789ABCDEF", "unknown", "00000000", "1234567890"] {
            assert_eq!(identite(serie, Some("9f")), format!("android:{serie}:9f"));
        }
    }
}
