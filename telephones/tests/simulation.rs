//! Faux serveur `adb` et faux téléphones, qui parlent le protocole de `PROTOCOLE.md` et envoient du
//! vrai H.264.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use festicam_telephones::{
    Evenement, Flux, Objectif, Options, Qualite, Reglage, Situation, Telephone, Telephones,
};
use openh264::encoder::Encoder;
use openh264::formats::YUVBuffer;
use serde_json::{Value, json};

const DELAI: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct FauxTelephone {
    transport: u64,
    etat: &'static str,
    ouverte: bool,
    luminosite: u8,
    quarts: u8,
}

#[derive(Default)]
struct Monde {
    telephones: BTreeMap<String, FauxTelephone>,
    /// Réglages gardés par chaque téléphone, et connexion en cours.
    reglages: BTreeMap<String, Value>,
    liaisons: BTreeMap<String, TcpStream>,
    suiveurs: Vec<TcpStream>,
    transports: u64,
}

#[derive(Clone)]
struct FauxAdb {
    port: u16,
    monde: Arc<Mutex<Monde>>,
}

impl FauxAdb {
    fn nouveau() -> Self {
        let ecoute = TcpListener::bind("127.0.0.1:0").unwrap();
        let faux = Self { port: ecoute.local_addr().unwrap().port(), monde: Arc::default() };
        let serveur = faux.clone();
        thread::spawn(move || {
            for client in ecoute.incoming() {
                let serveur = serveur.clone();
                thread::spawn(move || serveur.servir(client.unwrap()));
            }
        });
        faux
    }

    fn brancher(&self, serie: &str, luminosite: u8) {
        let mut monde = self.monde.lock().unwrap();
        monde.transports += 1;
        let telephone = FauxTelephone {
            transport: monde.transports,
            etat: "device",
            ouverte: true,
            luminosite,
            quarts: 0,
        };
        monde.telephones.insert(serie.into(), telephone);
        monde
            .reglages
            .entry(serie.into())
            .or_insert(json!({ "objectif": "arriere", "qualite": "hd" }));
        Self::diffuser_liste(&mut monde);
    }

    fn modifier(&self, serie: &str, changement: impl FnOnce(&mut FauxTelephone)) {
        let mut monde = self.monde.lock().unwrap();
        changement(monde.telephones.get_mut(serie).unwrap());
        Self::diffuser_liste(&mut monde);
    }

    fn debrancher(&self, serie: &str) {
        let mut monde = self.monde.lock().unwrap();
        monde.telephones.remove(serie);
        if let Some(liaison) = monde.liaisons.remove(serie) {
            let _ = liaison.shutdown(Shutdown::Both);
        }
        Self::diffuser_liste(&mut monde);
    }

    fn couper_liaison(&self, serie: &str) {
        let liaison = self.monde.lock().unwrap().liaisons.remove(serie).expect("liaison ouverte");
        let _ = liaison.shutdown(Shutdown::Both);
    }

    /// Change un réglage comme si l'utilisateur avait touché l'écran du téléphone.
    fn regler_sur_le_telephone(&self, serie: &str, cle: &str, valeur: &str) {
        let mut monde = self.monde.lock().unwrap();
        monde.reglages.get_mut(serie).unwrap()[cle] = json!(valeur);
        let etat = monde.reglages[serie].clone();
        message(&mut monde.liaisons[serie].try_clone().unwrap(), 2, etat.to_string().as_bytes());
    }

    fn liste(monde: &Monde) -> String {
        monde
            .telephones
            .iter()
            .map(|(serie, t)| {
                format!(
                    "{serie}\t{} usb:1-1 product:p model:Faux_{serie} device:d transport_id:{}\n",
                    t.etat, t.transport
                )
            })
            .collect()
    }

    fn diffuser_liste(monde: &mut Monde) {
        let liste = Self::liste(monde);
        monde.suiveurs.retain_mut(|suiveur| texte(suiveur, &liste).is_ok());
    }

    fn servir(&self, mut client: TcpStream) {
        let mut serie = None;
        while let Some(service) = lire_service(&mut client) {
            if service == "host:track-devices-l" {
                client.write_all(b"OKAY").unwrap();
                let mut monde = self.monde.lock().unwrap();
                texte(&mut client, &Self::liste(&monde)).unwrap();
                monde.suiveurs.push(client);
                return;
            } else if let Some(numero) = service.strip_prefix("host:transport-id:") {
                let numero: u64 = numero.parse().unwrap();
                let monde = self.monde.lock().unwrap();
                serie = monde
                    .telephones
                    .iter()
                    .find(|(_, t)| t.transport == numero)
                    .map(|(s, _)| s.clone());
                client.write_all(b"OKAY").unwrap();
            } else if service == "localabstract:festicam-camera" {
                let serie = serie.expect("appareil choisi");
                let telephone = self.monde.lock().unwrap().telephones.get(&serie).cloned();
                match telephone.filter(|t| t.ouverte) {
                    Some(telephone) => {
                        client.write_all(b"OKAY").unwrap();
                        self.telephoner(&serie, telephone, client);
                    }
                    None => {
                        client.write_all(b"FAIL").unwrap();
                        texte(&mut client, "closed").unwrap();
                    }
                }
                return;
            } else {
                panic!("service inattendu : {service}");
            }
        }
    }

    fn telephoner(&self, serie: &str, telephone: FauxTelephone, mut client: TcpStream) {
        let occupe = self.monde.lock().unwrap().liaisons.contains_key(serie);
        client.write_all(b"FESTICAM\0\x01").unwrap();
        if occupe {
            message(&mut client, 6, br#"{"raison":"occupe"}"#);
            return;
        }
        let etat = {
            let mut monde = self.monde.lock().unwrap();
            monde.liaisons.insert(serie.into(), client.try_clone().unwrap());
            monde.reglages[serie].clone()
        };
        let presentation = json!({ "nom": format!("Téléphone {serie}"), "identifiant": "abc" });
        message(&mut client, 1, presentation.to_string().as_bytes());
        message(&mut client, 2, etat.to_string().as_bytes());

        let mut ouverture = [0; 10];
        if client.read_exact(&mut ouverture).is_err() {
            return;
        }
        assert_eq!(&ouverture, b"FESTICAM\0\x01");
        let filme = Arc::new(Mutex::new(false));
        while let Some((genre, contenu)) = lire_message(&mut client) {
            match genre {
                17 => {
                    let demande: Value = serde_json::from_slice(&contenu).unwrap();
                    let mut monde = self.monde.lock().unwrap();
                    let reglages = monde.reglages.get_mut(serie).unwrap();
                    for (cle, valeur) in demande.as_object().unwrap() {
                        reglages[cle] = valeur.clone();
                    }
                    let etat = reglages.to_string();
                    message(&mut client, 2, etat.as_bytes());
                }
                18 => {
                    *filme.lock().unwrap() = true;
                    let (filme, telephone, sortie) =
                        (filme.clone(), telephone.clone(), client.try_clone().unwrap());
                    thread::spawn(move || filmer(&filme, &telephone, sortie));
                }
                19 => *filme.lock().unwrap() = false,
                21 => {
                    let mut pong = contenu;
                    pong.extend(5_000_000u64.to_be_bytes());
                    message(&mut client, 5, &pong);
                }
                _ => {}
            }
        }
        *filme.lock().unwrap() = false;
        let mut monde = self.monde.lock().unwrap();
        // Une nouvelle liaison a pu prendre la place après une coupure.
        let adresse = client.peer_addr().ok();
        if monde.liaisons.get(serie).is_some_and(|l| l.peer_addr().ok() == adresse) {
            monde.liaisons.remove(serie);
        }
    }
}

fn filmer(filme: &Mutex<bool>, telephone: &FauxTelephone, mut sortie: TcpStream) {
    let (largeur, hauteur) = (320, 192);
    let mut yuv = vec![telephone.luminosite; largeur * hauteur];
    yuv.resize(largeur * hauteur * 3 / 2, 128);
    let image = YUVBuffer::from_vec(yuv, largeur, hauteur);
    let mut encodeur = Encoder::new().unwrap();
    message(&mut sortie, 3, &[1, 1, 64, 0, 192]);
    let mut premiere = true;
    while *filme.lock().unwrap() {
        let donnees = encodeur.encode(&image).unwrap().to_vec();
        let mut contenu = 5_000_000u64.to_be_bytes().to_vec();
        contenu.extend([u8::from(premiere), telephone.quarts]);
        contenu.extend(donnees);
        premiere = false;
        message(&mut sortie, 4, &contenu);
        thread::sleep(Duration::from_millis(20));
    }
}

fn message(flux: &mut TcpStream, genre: u8, contenu: &[u8]) {
    let mut octets = vec![genre];
    octets.extend((contenu.len() as u32).to_be_bytes());
    octets.extend(contenu);
    let _ = flux.write_all(&octets);
}

fn lire_message(flux: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut entete = [0; 5];
    flux.read_exact(&mut entete).ok()?;
    let mut contenu = vec![0; u32::from_be_bytes(entete[1..].try_into().unwrap()) as usize];
    flux.read_exact(&mut contenu).ok()?;
    Some((entete[0], contenu))
}

fn texte(flux: &mut TcpStream, contenu: &str) -> std::io::Result<()> {
    flux.write_all(format!("{:04x}{contenu}", contenu.len()).as_bytes())
}

fn lire_service(flux: &mut TcpStream) -> Option<String> {
    let mut longueur = [0; 4];
    flux.read_exact(&mut longueur).ok()?;
    let longueur = usize::from_str_radix(std::str::from_utf8(&longueur).ok()?, 16).ok()?;
    let mut service = vec![0; longueur];
    flux.read_exact(&mut service).ok()?;
    String::from_utf8(service).ok()
}

fn demarrer(faux: &FauxAdb) -> (Telephones, Receiver<Evenement>) {
    Telephones::demarrer(Options { port: Some(faux.port), ..Default::default() })
}

fn attendre_telephone(
    telephones: &Telephones,
    id: &str,
    condition: impl Fn(&Telephone) -> bool,
) -> Telephone {
    let debut = Instant::now();
    loop {
        if let Some(trouve) = telephones.liste().into_iter().find(|t| t.id == id && condition(t)) {
            return trouve;
        }
        assert!(debut.elapsed() < DELAI, "{id} : {:?}", telephones.liste());
        thread::sleep(Duration::from_millis(10));
    }
}

fn relie(telephone: &Telephone) -> bool {
    telephone.situation == Situation::Relie && telephone.etat.is_some()
}

fn attendre_absence(flux: &Flux) {
    let debut = Instant::now();
    while flux.image().is_some() {
        assert!(debut.elapsed() < DELAI, "une image reste affichée");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Niveau de gris du centre de l'image.
fn gris(flux: &Flux) -> u8 {
    let image = flux.attendre(0, DELAI).expect("image");
    let (l, h) = (image.pixels.largeur as usize, image.pixels.hauteur as usize);
    image.pixels.rvba[(h / 2 * l + l / 2) * 4]
}

#[test]
fn deux_telephones_filment_en_meme_temps() {
    let faux = FauxAdb::nouveau();
    faux.brancher("SOMBRE", 60);
    faux.brancher("CLAIR", 200);
    faux.modifier("CLAIR", |t| t.quarts = 1);
    let (telephones, _evenements) = demarrer(&faux);
    let sombre = attendre_telephone(&telephones, "android:SOMBRE", relie);
    assert_eq!(sombre.nom, "Téléphone SOMBRE");
    attendre_telephone(&telephones, "android:CLAIR", relie);

    let (sombre, clair) = (telephones.ouvrir("android:SOMBRE"), telephones.ouvrir("android:CLAIR"));
    assert!((40..70).contains(&gris(&sombre)), "{}", gris(&sombre));
    assert!((200..230).contains(&gris(&clair)), "{}", gris(&clair));

    let droite = sombre.image().unwrap();
    assert_eq!((droite.pixels.largeur, droite.pixels.hauteur), (320, 192));
    let tournee = clair.image().unwrap();
    assert_eq!((tournee.pixels.largeur, tournee.pixels.hauteur), (192, 320));
    let suivante = clair.attendre(tournee.numero, DELAI).expect("image suivante");
    assert!(suivante.numero > tournee.numero);
}

#[test]
fn les_reglages_restent_les_memes_des_deux_cotes() {
    let faux = FauxAdb::nouveau();
    faux.brancher("A1B2", 100);
    let (telephones, _evenements) = demarrer(&faux);
    let id = "android:A1B2";
    let depart = attendre_telephone(&telephones, id, relie).etat.unwrap();
    assert_eq!((depart.objectif, depart.qualite), (Objectif::Arriere, Qualite::Hd));

    telephones.regler(id, Reglage { objectif: Some(Objectif::Avant), qualite: None }).unwrap();
    let etat = |t: &Telephone| t.etat.clone().unwrap_or_default();
    attendre_telephone(&telephones, id, |t| etat(t).objectif == Objectif::Avant);
    faux.regler_sur_le_telephone("A1B2", "qualite", "basse");
    let fin = attendre_telephone(&telephones, id, |t| etat(t).qualite == Qualite::Basse);
    assert_eq!(etat(&fin).objectif, Objectif::Avant);
}

#[test]
fn le_flux_reprend_apres_un_debranchement() {
    let faux = FauxAdb::nouveau();
    faux.brancher("A1B2", 100);
    let (telephones, evenements) = demarrer(&faux);
    let id = "android:A1B2";
    let flux = telephones.ouvrir(id);
    let avant = flux.attendre(0, DELAI).expect("première image").numero;

    faux.debrancher("A1B2");
    attendre_absence(&flux);
    assert!(evenements.iter().any(|e| matches!(e, Evenement::Debranche(t) if t.id == id)));
    assert!(telephones.liste().is_empty());
    assert!(telephones.regler(id, Reglage::default()).is_err());

    faux.brancher("A1B2", 100);
    assert!(flux.attendre(avant, DELAI).is_some(), "le flux n'a pas repris");
}

#[test]
fn le_flux_reprend_quand_l_application_se_ferme_puis_se_rouvre() {
    let faux = FauxAdb::nouveau();
    faux.brancher("A1B2", 100);
    let (telephones, _evenements) = demarrer(&faux);
    let id = "android:A1B2";
    let flux = telephones.ouvrir(id);
    let avant = flux.attendre(0, DELAI).expect("première image").numero;

    faux.modifier("A1B2", |t| t.ouverte = false);
    faux.couper_liaison("A1B2");
    attendre_telephone(&telephones, id, |t| t.situation == Situation::ApplicationFermee);
    attendre_absence(&flux);

    faux.modifier("A1B2", |t| t.ouverte = true);
    assert!(flux.attendre(avant, DELAI).is_some(), "le flux n'a pas repris");
}

#[test]
fn le_telephone_ne_filme_que_s_il_est_regarde() {
    let faux = FauxAdb::nouveau();
    faux.brancher("A1B2", 100);
    let (telephones, _evenements) = demarrer(&faux);
    attendre_telephone(&telephones, "android:A1B2", relie);
    let flux = telephones.ouvrir("android:A1B2");
    let copie = flux.clone();
    drop(flux);
    let numero = copie.attendre(0, DELAI).expect("image").numero;
    assert!(copie.attendre(numero, DELAI).is_some(), "la copie doit garder la vidéo en marche");
    drop(copie);

    thread::sleep(Duration::from_millis(300));
    let relecture = telephones.ouvrir("android:A1B2");
    let numero = relecture.image().map_or(0, |i| i.numero);
    assert!(relecture.attendre(numero, DELAI).is_some(), "la vidéo doit pouvoir reprendre");
}

#[test]
fn chaque_blocage_a_sa_situation() {
    let faux = FauxAdb::nouveau();
    faux.brancher("REFUSE", 100);
    faux.modifier("REFUSE", |t| t.etat = "unauthorized");
    faux.brancher("FERME", 100);
    faux.modifier("FERME", |t| t.ouverte = false);
    faux.brancher("PRIS", 100);
    let (premier, _a) = demarrer(&faux);
    attendre_telephone(&premier, "android:PRIS", relie);
    let (second, evenements) = demarrer(&faux);
    for (id, situation) in [
        ("android:REFUSE", Situation::NonAutorise),
        ("android:FERME", Situation::ApplicationFermee),
        ("android:PRIS", Situation::Occupe),
    ] {
        attendre_telephone(&second, id, |t| t.situation == situation);
    }

    // L'accord donné sur le téléphone n'est pas un débranchement.
    faux.modifier("REFUSE", |t| t.etat = "device");
    attendre_telephone(&second, "android:REFUSE", |t| t.situation != Situation::NonAutorise);
    assert!(!evenements.try_iter().any(|e| matches!(e, Evenement::Debranche(_))));

    drop(premier);
    attendre_telephone(&second, "android:PRIS", relie);
}

#[test]
fn sans_adb_le_probleme_est_annonce() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let options = Options {
        adb: Some("adb-qui-n-existe-pas".into()),
        port: Some(port),
        ..Default::default()
    };
    let (telephones, evenements) = Telephones::demarrer(options);
    let evenement = evenements.recv_timeout(DELAI).unwrap();
    assert!(matches!(evenement, Evenement::Adb(Some(_))), "{evenement:?}");
    assert!(telephones.probleme().is_some());
}
