//! Messages échangés avec l'application du téléphone. Voir `PROTOCOLE.md`.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

pub const SOCKET: &str = "localabstract:festicam-camera";
pub const VERSION: u16 = 1;
const MARQUE: &[u8; 8] = b"FESTICAM";
const TAILLE_MAX: usize = 8 * 1024 * 1024;

const PRESENTATION: u8 = 1;
const ETAT: u8 = 2;
const FORMAT: u8 = 3;
const IMAGE: u8 = 4;
const PONG: u8 = 5;
const REFUS: u8 = 6;

const PRESENTATION_ORDINATEUR: u8 = 16;
const REGLER: u8 = 17;
const DEMARRER: u8 = 18;
const ARRETER: u8 = 19;
const IMAGE_CLE: u8 = 20;
const PING: u8 = 21;

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Presentation {
    pub nom: String,
    pub fabricant: String,
    pub modele: String,
    pub android: u32,
    pub application: String,
    pub identifiant: String,
}

/// Caméra du téléphone utilisée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Objectif {
    #[default]
    Arriere,
    Avant,
}

/// Qualité demandée. Le téléphone peut envoyer moins s'il ne suit pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Qualite {
    #[default]
    Hd,
    Moyenne,
    Basse,
}

/// Réglages à changer ; un champ à `None` reste tel quel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
pub struct Reglage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objectif: Option<Objectif>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qualite: Option<Qualite>,
}

/// Ce que le téléphone envoie en ce moment.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Video {
    pub largeur: u32,
    pub hauteur: u32,
    pub codec: String,
    /// Le téléphone n'a pas tenu la qualité demandée.
    pub reduite: bool,
}

/// État annoncé par le téléphone, qui fait foi pour les réglages.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct EtatTelephone {
    pub objectif: Objectif,
    pub objectifs: Vec<Objectif>,
    pub qualite: Qualite,
    pub camera: String,
    /// `permission`, `occupee`, `absente` ou `panne`.
    pub erreur: Option<String>,
    pub video: Option<Video>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    Jpeg,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Recu {
    Presentation(Presentation),
    Etat(EtatTelephone),
    Format { codec: Codec, configuration: Vec<u8> },
    Image { horodatage_us: u64, cle: bool, quarts_de_tour: u8, donnees: Vec<u8> },
    Pong { envoye_us: u64, telephone_us: u64 },
    Refus { raison: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Envoi {
    Presentation { programme: String, version: String },
    Regler(Reglage),
    Demarrer,
    Arreter,
    ImageCle,
    Ping(u64),
}

fn invalide(texte: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, texte.into())
}

pub fn envoyer_ouverture(flux: &mut impl Write) -> io::Result<()> {
    let mut octets = MARQUE.to_vec();
    octets.extend(VERSION.to_be_bytes());
    flux.write_all(&octets)
}

/// Lit l'ouverture et renvoie la version du protocole parlée en face.
pub fn lire_ouverture(flux: &mut impl Read) -> io::Result<u16> {
    let mut octets = [0; 10];
    flux.read_exact(&mut octets)?;
    if &octets[..8] != MARQUE {
        return Err(invalide("ce n'est pas FestiCam Caméra"));
    }
    Ok(u16::from_be_bytes([octets[8], octets[9]]))
}

impl Envoi {
    pub fn ecrire(&self, flux: &mut impl Write) -> io::Result<()> {
        let (genre, contenu) = match self {
            Envoi::Presentation { programme, version } => (
                PRESENTATION_ORDINATEUR,
                serde_json::json!({ "programme": programme, "version": version })
                    .to_string()
                    .into_bytes(),
            ),
            Envoi::Regler(reglage) => (REGLER, serde_json::to_vec(reglage)?),
            Envoi::Demarrer => (DEMARRER, Vec::new()),
            Envoi::Arreter => (ARRETER, Vec::new()),
            Envoi::ImageCle => (IMAGE_CLE, Vec::new()),
            Envoi::Ping(instant) => (PING, instant.to_be_bytes().to_vec()),
        };
        let mut octets = Vec::with_capacity(5 + contenu.len());
        octets.push(genre);
        octets.extend((contenu.len() as u32).to_be_bytes());
        octets.extend(contenu);
        flux.write_all(&octets)
    }
}

/// Lit le prochain message connu. Les genres inconnus sont ignorés : une version plus récente de
/// l'application peut ainsi en ajouter.
pub fn lire(flux: &mut impl Read) -> io::Result<Recu> {
    loop {
        let mut entete = [0; 5];
        flux.read_exact(&mut entete)?;
        let taille = u32::from_be_bytes([entete[1], entete[2], entete[3], entete[4]]) as usize;
        if taille > TAILLE_MAX {
            return Err(invalide(format!("message de {taille} octets")));
        }
        let mut contenu = vec![0; taille];
        flux.read_exact(&mut contenu)?;
        if let Some(recu) = analyser(entete[0], contenu)? {
            return Ok(recu);
        }
    }
}

fn analyser(genre: u8, mut contenu: Vec<u8>) -> io::Result<Option<Recu>> {
    #[derive(Deserialize)]
    struct Raison {
        raison: String,
    }
    let long = |octets: &[u8]| u64::from_be_bytes(octets.try_into().unwrap());
    let recu = match genre {
        PRESENTATION => Recu::Presentation(serde_json::from_slice(&contenu)?),
        ETAT => Recu::Etat(serde_json::from_slice(&contenu)?),
        FORMAT if contenu.len() >= 5 => {
            let codec = match contenu[0] {
                1 => Codec::H264,
                2 => Codec::Jpeg,
                autre => return Err(invalide(format!("codec {autre} inconnu"))),
            };
            contenu.drain(..5);
            Recu::Format { codec, configuration: contenu }
        }
        IMAGE if contenu.len() >= 10 => {
            let horodatage_us = long(&contenu[..8]);
            let (cle, quarts_de_tour) = (contenu[8] & 1 != 0, contenu[9] % 4);
            contenu.drain(..10);
            Recu::Image { horodatage_us, cle, quarts_de_tour, donnees: contenu }
        }
        PONG if contenu.len() == 16 => {
            Recu::Pong { envoye_us: long(&contenu[..8]), telephone_us: long(&contenu[8..]) }
        }
        REFUS => Recu::Refus { raison: serde_json::from_slice::<Raison>(&contenu)?.raison },
        FORMAT | IMAGE | PONG => return Err(invalide("message trop court")),
        _ => return Ok(None),
    };
    Ok(Some(recu))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(genre: u8, contenu: &[u8]) -> Vec<u8> {
        let mut octets = vec![genre];
        octets.extend((contenu.len() as u32).to_be_bytes());
        octets.extend(contenu);
        octets
    }

    #[test]
    fn lit_une_image_apres_un_message_inconnu() {
        let mut octets = message(200, b"futur");
        octets.extend(message(IMAGE, &[0, 0, 0, 0, 0, 0, 1, 2, 1, 3, 9, 8]));
        let attendu =
            Recu::Image { horodatage_us: 258, cle: true, quarts_de_tour: 3, donnees: vec![9, 8] };
        assert_eq!(lire(&mut octets.as_slice()).unwrap(), attendu);
    }

    #[test]
    fn refuse_un_message_demesure_ou_tronque() {
        let demesure = [IMAGE, 0xff, 0, 0, 0];
        assert!(lire(&mut demesure.as_slice()).is_err());
        assert!(lire(&mut message(IMAGE, &[0; 4]).as_slice()).is_err());
        assert!(lire(&mut message(ETAT, b"{").as_slice()).is_err());
    }

    #[test]
    fn lit_l_etat_ecrit_par_le_telephone() {
        let json = r#"{"objectif":"avant","objectifs":["arriere","avant"],"qualite":"hd",
            "qualites":[{"id":"hd","hauteur":720}],"camera":"ouverte","erreur":null,
            "video":{"largeur":1280,"hauteur":720,"codec":"h264","reduite":false}}"#;
        let Recu::Etat(etat) = lire(&mut message(ETAT, json.as_bytes()).as_slice()).unwrap() else {
            panic!("état attendu");
        };
        assert_eq!(etat.objectif, Objectif::Avant);
        assert_eq!(etat.erreur, None);
        assert_eq!(etat.video.unwrap().largeur, 1280);
    }

    #[test]
    fn un_reglage_partiel_n_envoie_que_ce_qui_change() {
        let mut octets = Vec::new();
        let reglage = Reglage { objectif: Some(Objectif::Avant), qualite: None };
        Envoi::Regler(reglage).ecrire(&mut octets).unwrap();
        assert_eq!(&octets[5..], br#"{"objectif":"avant"}"#);
    }
}
