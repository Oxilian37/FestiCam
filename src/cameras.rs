//! Caméras : présence, ouverture partagée, reconnaissance par identifiant matériel.
//!
//! Une caméra vient d'un [`Fournisseur`]. Les webcams en sont un ; d'autres genres de caméras
//! (un téléphone, par exemple) s'ajoutent en réalisant les deux mêmes traits. Chaque caméra peut
//! disparaître et revenir à tout moment, sous le même identifiant.

mod simulees;
pub(crate) mod telephones;
mod webcams;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::medias::Image;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Camera {
    /// Identifiant matériel stable. La partie après `@` (la prise utilisée) peut changer.
    pub id: String,
    /// Nom donné par le système.
    pub nom_systeme: String,
    /// Adresse propre au fournisseur, valable tant que la caméra reste branchée.
    pub acces: String,
}

pub trait Fournisseur: Send + Sync {
    /// Caméras branchées en ce moment. Appelée régulièrement, dans un fil séparé.
    fn enumerer(&self) -> Vec<Camera>;
    /// Ouvre une caméra sans attendre : l'ouverture se poursuit en arrière-plan.
    fn ouvrir(&self, camera: &Camera) -> Box<dyn Capture>;
}

/// Une caméra ouverte. Elle se ferme quand cette valeur disparaît.
pub trait Capture: Send {
    /// Image la plus récente, si elle n'a pas déjà été rendue.
    fn image(&mut self) -> Option<Image>;
    /// Raison de l'arrêt, si la capture a échoué ou s'est interrompue.
    fn echec(&self) -> Option<String>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Etat {
    Ouverture,
    Active,
    Indisponible(String),
}

const PERIODE_PRESENCE: Duration = Duration::from_secs(2);
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(2);
/// Une caméra qui n'envoie plus d'image pendant ce temps est considérée comme perdue.
const SILENCE_MAX: Duration = Duration::from_secs(3);
const OUVERTURE_MAX: Duration = Duration::from_secs(10);
/// Délai avant de fermer une caméra dont plus personne n'a besoin.
const FERMETURE: Duration = Duration::from_secs(4);

struct Ouverte {
    capture: Option<Box<dyn Capture>>,
    etat: Etat,
    derniere_image: Instant,
    dernier_essai: Instant,
    dernier_besoin: Instant,
}

/// Caméras branchées, par fournisseur ; `None` avant la première recherche.
type Presence = Arc<Mutex<Vec<Option<Vec<Camera>>>>>;

/// Toutes les caméras. Chacune n'est ouverte qu'une fois, même si plusieurs éléments, l'aperçu et
/// la bibliothèque la montrent.
pub struct Cameras {
    fournisseurs: Vec<Arc<dyn Fournisseur>>,
    /// Gardé ici pour que la bibliothèque des téléphones vive aussi longtemps que les caméras.
    pub telephones: Arc<festicam_telephones::Telephones>,
    presence: Presence,
    ouvertes: HashMap<String, Ouverte>,
    connues: BTreeSet<String>,
}

impl Cameras {
    pub fn nouvelles() -> Self {
        let telephones = telephones::demarrer();
        let premier: Arc<dyn Fournisseur> = match simulees::Simulees::depuis_environnement() {
            Some(simulees) => Arc::new(simulees),
            None => Arc::new(webcams::Webcams),
        };
        let usb = Arc::new(telephones::TelephonesUsb::nouveaux(telephones.clone()));
        Self::avec(vec![premier, usb], telephones)
    }

    pub fn avec(
        fournisseurs: Vec<Arc<dyn Fournisseur>>,
        telephones: Arc<festicam_telephones::Telephones>,
    ) -> Self {
        let presence: Presence = Arc::new(Mutex::new(vec![None; fournisseurs.len()]));
        for (rang, fournisseur) in fournisseurs.iter().cloned().enumerate() {
            let presence = Arc::downgrade(&presence);
            std::thread::spawn(move || {
                loop {
                    let mut cameras = fournisseur.enumerer();
                    cameras.sort();
                    let Some(presence) = presence.upgrade() else { break };
                    presence.lock().unwrap()[rang] = Some(cameras);
                    drop(presence);
                    std::thread::sleep(PERIODE_PRESENCE);
                }
            });
        }
        Self {
            fournisseurs,
            telephones,
            presence,
            ouvertes: HashMap::new(),
            connues: BTreeSet::new(),
        }
    }

    /// Caméras déjà rencontrées, pour reconnaître celles qui changent de prise.
    pub fn definir_connues(&mut self, connues: BTreeSet<String>) {
        self.connues = connues;
    }

    /// Vrai une fois la première recherche terminée.
    pub fn recherche_faite(&self) -> bool {
        self.presence.lock().unwrap().iter().all(Option::is_some)
    }

    pub fn presentes(&self) -> Vec<Camera> {
        self.reperer().into_iter().map(|(_, camera)| camera).collect()
    }

    /// Caméras branchées, avec le rang de leur fournisseur.
    fn reperer(&self) -> Vec<(usize, Camera)> {
        let presence = self.presence.lock().unwrap();
        let (rangs, mut cameras): (Vec<usize>, Vec<Camera>) = presence
            .iter()
            .enumerate()
            .flat_map(|(rang, liste)| liste.iter().flatten().map(move |c| (rang, c.clone())))
            .unzip();
        reconnaitre(&mut cameras, &self.connues);
        rangs.into_iter().zip(cameras).collect()
    }

    /// Garde ouvertes les caméras citées, rouvre celles qui reviennent, ferme les autres.
    pub fn entretenir(&mut self, voulues: &BTreeSet<String>) {
        let maintenant = Instant::now();
        for id in voulues {
            let ouverte = self.ouvertes.entry(id.clone()).or_insert_with(|| Ouverte {
                capture: None,
                etat: Etat::Ouverture,
                derniere_image: maintenant,
                dernier_essai: maintenant - DELAI_NOUVEL_ESSAI,
                dernier_besoin: maintenant,
            });
            ouverte.dernier_besoin = maintenant;
        }
        self.ouvertes.retain(|_, o| maintenant - o.dernier_besoin < FERMETURE);

        if self.ouvertes.is_empty() || !self.recherche_faite() {
            return;
        }
        let presentes = self.reperer();
        for (id, ouverte) in &mut self.ouvertes {
            let presente = presentes.iter().find(|(_, c)| c.id == *id);
            match (&ouverte.capture, presente) {
                (_, None) => {
                    ouverte.capture = None;
                    ouverte.etat = Etat::Indisponible("débranchée".into());
                    // Dès son retour, la caméra est rouverte sans délai.
                    ouverte.dernier_essai = maintenant - DELAI_NOUVEL_ESSAI;
                }
                (None, Some((rang, camera))) => {
                    if maintenant - ouverte.dernier_essai >= DELAI_NOUVEL_ESSAI {
                        ouverte.dernier_essai = maintenant;
                        ouverte.derniere_image = maintenant;
                        ouverte.capture = Some(self.fournisseurs[*rang].ouvrir(camera));
                        // Un échec déjà connu reste annoncé jusqu'à la première image.
                        if ouverte.etat == Etat::Active
                            || ouverte.etat == Etat::Indisponible("débranchée".into())
                        {
                            ouverte.etat = Etat::Ouverture;
                        }
                    }
                }
                (Some(capture), Some(_)) => {
                    let silence = maintenant - ouverte.derniere_image;
                    let limite =
                        if ouverte.etat == Etat::Active { SILENCE_MAX } else { OUVERTURE_MAX };
                    let echec = capture
                        .echec()
                        .or_else(|| (silence > limite).then(|| "ne répond plus".to_string()));
                    if let Some(raison) = echec {
                        ouverte.capture = None;
                        ouverte.dernier_essai = maintenant;
                        ouverte.etat = Etat::Indisponible(raison);
                    }
                }
            }
        }
    }

    pub fn etat(&self, id: &str) -> Etat {
        match self.ouvertes.get(id) {
            Some(ouverte) => ouverte.etat.clone(),
            None if !self.recherche_faite() => Etat::Ouverture,
            None if self.presentes().iter().any(|c| c.id == id) => Etat::Ouverture,
            None => Etat::Indisponible("débranchée".into()),
        }
    }

    /// Nouvelles images des caméras ouvertes.
    pub fn images(&mut self) -> Vec<(String, Image)> {
        let mut images = Vec::new();
        for (id, ouverte) in &mut self.ouvertes {
            if let Some(image) = ouverte.capture.as_mut().and_then(|c| c.image()) {
                ouverte.derniere_image = Instant::now();
                ouverte.etat = Etat::Active;
                images.push((id.clone(), image));
            }
        }
        images
    }
}

/// Rend son identifiant connu à une caméra qui a changé de prise.
///
/// Son identifiant diffère alors après le `@`. On la reconnaît au reste, à condition qu'il n'y ait
/// qu'une possibilité : deux webcams du même modèle sans numéro de série ne doivent pas être
/// confondues.
fn reconnaitre(cameras: &mut [Camera], connues: &BTreeSet<String>) {
    fn materiel(id: &str) -> Option<&str> {
        id.rsplit_once('@').map(|(debut, _)| debut)
    }
    let branchees: BTreeSet<String> = cameras.iter().map(|c| c.id.clone()).collect();
    for camera in cameras.iter_mut().filter(|c| !connues.contains(&c.id)) {
        let Some(modele) = materiel(&camera.id) else { continue };
        let pareilles = |id: &&String| materiel(id) == Some(modele);
        let nouvelles = branchees.difference(connues).filter(pareilles).count();
        let mut absentes = connues.difference(&branchees).filter(pareilles);
        if let (1, Some(absente), None) = (nouvelles, absentes.next(), absentes.next()) {
            camera.id = absente.clone();
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Choix {
    Prendre(String),
    /// Plusieurs caméras libres : à l'utilisateur de choisir.
    Demander(Vec<String>),
    Aucune,
}

/// Caméra à utiliser pour un élément : la sienne, sinon la préférée, sinon une caméra libre.
/// `utilisables` ne contient ni les caméras occupées ni celles dont l'accès est refusé.
pub fn choisir(memorisee: &str, preferee: Option<&str>, utilisables: &[String]) -> Choix {
    let trouvee = [Some(memorisee), preferee]
        .into_iter()
        .flatten()
        .find(|id| utilisables.iter().any(|u| u == id));
    match (trouvee, utilisables) {
        (Some(id), _) => Choix::Prendre(id.to_string()),
        (None, []) => Choix::Aucune,
        (None, [seule]) => Choix::Prendre(seule.clone()),
        (None, plusieurs) => Choix::Demander(plusieurs.to_vec()),
    }
}

/// Bibliothèque sans `adb` : aucun téléphone ne peut apparaître pendant les essais.
#[cfg(test)]
pub(crate) fn sans_telephone() -> Arc<festicam_telephones::Telephones> {
    let options = festicam_telephones::Options {
        adb: Some("/inexistant/adb".into()),
        port: Some(1),
        ..Default::default()
    };
    Arc::new(festicam_telephones::Telephones::demarrer(options).0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::medias::Format;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ids(liste: &[&str]) -> Vec<String> {
        liste.iter().map(|id| id.to_string()).collect()
    }

    /// Identifiants donnés aux caméras branchées, compte tenu de celles déjà connues.
    fn reconnues(branchees: &[&str], connues: &[&str]) -> Vec<String> {
        let mut cameras: Vec<Camera> = branchees.iter().map(|id| camera(id)).collect();
        reconnaitre(&mut cameras, &ids(connues).into_iter().collect());
        cameras.into_iter().map(|c| c.id).collect()
    }

    #[test]
    fn camera_reconnue_meme_sur_une_autre_prise() {
        let connues = ["usb:1:1:S@2-1", "usb:9:9:@1-3"];
        assert_eq!(reconnues(&["usb:1:1:S@1-2", "usb:9:9:@1-3"], &connues), connues);
        assert_eq!(reconnues(&["usb:7:7:@1-1"], &connues), ["usb:7:7:@1-1"]);
        assert_eq!(reconnues(&["mac:A"], &connues), ["mac:A"]);
    }

    #[test]
    fn deux_cameras_identiques_ne_sont_pas_confondues() {
        // Les deux sont connues : si l'une est débranchée, l'autre ne prend pas sa place.
        let connues = ["usb:1:1:@1-1", "usb:1:1:@1-2"];
        assert_eq!(reconnues(&["usb:1:1:@1-2"], &connues), ["usb:1:1:@1-2"]);
        // Deux inconnues du même modèle : impossible de savoir laquelle est la bonne.
        let presentes = ["usb:1:1:@1-3", "usb:1:1:@1-4"];
        assert_eq!(reconnues(&presentes, &connues[..1]), presentes);
        // Une seconde webcam du même modèle, à côté de la première, est une nouvelle caméra.
        let presentes = ["usb:1:1:@1-1", "usb:1:1:@1-4"];
        assert_eq!(reconnues(&presentes, &connues[..1]), presentes);
    }

    #[test]
    fn choix_de_la_camera_au_demarrage() {
        let choix =
            |memorisee, preferee, presentes: &[&str]| choisir(memorisee, preferee, &ids(presentes));
        assert_eq!(choix("a", Some("b"), &["a", "b", "c"]), Choix::Prendre("a".into()));
        assert_eq!(choix("a", Some("b"), &["b", "c"]), Choix::Prendre("b".into()));
        assert_eq!(choix("a", None, &["c"]), Choix::Prendre("c".into()));
        assert_eq!(choix("a", Some("b"), &["c", "d"]), Choix::Demander(ids(&["c", "d"])));
        assert_eq!(choix("a", Some("b"), &[]), Choix::Aucune);
    }

    /// Fournisseur dont on branche, débranche et occupe les caméras à la main.
    #[derive(Default)]
    struct Faux {
        branchees: Mutex<Vec<Camera>>,
        occupee: Mutex<bool>,
        ouvertures: AtomicUsize,
    }

    struct FausseCapture(bool);

    impl Capture for FausseCapture {
        fn image(&mut self) -> Option<Image> {
            (!self.0).then(|| Image {
                largeur: 2,
                hauteur: 2,
                format: Format::Rgba,
                octets: vec![0; 16],
            })
        }
        fn echec(&self) -> Option<String> {
            self.0.then(|| "occupée".into())
        }
    }

    impl Fournisseur for Faux {
        fn enumerer(&self) -> Vec<Camera> {
            self.branchees.lock().unwrap().clone()
        }
        fn ouvrir(&self, _: &Camera) -> Box<dyn Capture> {
            self.ouvertures.fetch_add(1, Ordering::Relaxed);
            Box::new(FausseCapture(*self.occupee.lock().unwrap()))
        }
    }

    fn camera(id: &str) -> Camera {
        Camera { id: id.into(), nom_systeme: id.into(), acces: String::new() }
    }

    fn jusqu_a(cameras: &mut Cameras, id: &str, attendu: impl Fn(&Etat) -> bool) {
        let debut = Instant::now();
        let voulues = BTreeSet::from([id.to_string()]);
        while !attendu(&cameras.etat(id)) {
            cameras.entretenir(&voulues);
            cameras.images();
            assert!(debut.elapsed() < Duration::from_secs(8), "{:?}", cameras.etat(id));
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn plusieurs_fournisseurs_disparition_et_retour() {
        let (webcams, autres) = (Arc::new(Faux::default()), Arc::new(Faux::default()));
        webcams.branchees.lock().unwrap().push(camera("usb"));
        autres.branchees.lock().unwrap().push(camera("autre"));
        let mut cameras = Cameras::avec(vec![webcams.clone(), autres.clone()], sans_telephone());
        jusqu_a(&mut cameras, "usb", |e| *e == Etat::Active);
        jusqu_a(&mut cameras, "autre", |e| *e == Etat::Active);
        assert_eq!(cameras.presentes().len(), 2);

        autres.branchees.lock().unwrap().clear();
        jusqu_a(&mut cameras, "autre", |e| *e == Etat::Indisponible("débranchée".into()));
        autres.branchees.lock().unwrap().push(camera("autre"));
        jusqu_a(&mut cameras, "autre", |e| *e == Etat::Active);
        assert_eq!(autres.ouvertures.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn camera_occupee_puis_liberee() {
        let faux = Arc::new(Faux::default());
        faux.branchees.lock().unwrap().push(camera("usb"));
        *faux.occupee.lock().unwrap() = true;
        let mut cameras = Cameras::avec(vec![faux.clone()], sans_telephone());
        jusqu_a(&mut cameras, "usb", |e| *e == Etat::Indisponible("occupée".into()));
        *faux.occupee.lock().unwrap() = false;
        jusqu_a(&mut cameras, "usb", |e| *e == Etat::Active);
    }
}
