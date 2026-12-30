//! Réglages gardés d'une ouverture à l'autre : Paramètres, noms des caméras et bibliothèque.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use festicam_telephones::{EtatTelephone, Objectif, Qualite, Reglage, Rotation};

use crate::clavier::Raccourci;
use crate::ecrans::Ecran;
use crate::modele::{
    Cadrage, DUREE_TRANSITION_DEFAUT, Source, Transition, borner_transition, ecrire_json,
};

/// Source montrée par une touche en mode manuel, avec ses propres réglages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Touche {
    pub raccourci: Option<Raccourci>,
    #[serde(flatten)]
    pub source: Source,
    #[serde(default)]
    pub cadrage: Cadrage,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub ecran_editeur: Option<Ecran>,
    pub ecran_projecteur: Option<Ecran>,
    pub camera_preferee: Option<String>,
    pub transition: Transition,
    pub duree_transition: f64,
    /// Raccourci du bouton « Passage manuel ».
    pub raccourci_manuel: Option<Raccourci>,
    /// Touches du mode manuel, communes à tous les modèles.
    pub touches: Vec<Touche>,
    /// Nom donné à chaque caméra déjà rencontrée, par identifiant matériel.
    pub cameras: BTreeMap<String, String>,
    /// Caméras ajoutées à la bibliothèque. `None` : anciens réglages, où chaque caméra nommée
    /// était déjà dans la bibliothèque.
    pub cameras_ajoutees: Option<Vec<String>>,
    /// Objectif, qualité, rotation et miroir retenus pour chaque téléphone.
    pub telephones: BTreeMap<String, ReglagesTelephone>,
    /// Images, vidéos et dossiers importés.
    pub sources: Vec<PathBuf>,
    /// Photomatons : téléphone USB et dossier de destination. Le dossier du téléphone est celui de FestiCam.
    #[serde(default)]
    pub photomatons: Vec<crate::photomaton::Fiche>,
}

/// Réglages d'un téléphone, gardés pour les lui redonner à son retour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReglagesTelephone {
    pub objectif: Objectif,
    pub qualite: Qualite,
    pub rotation: Rotation,
    pub miroir: bool,
}

impl ReglagesTelephone {
    pub fn depuis(etat: &EtatTelephone) -> Self {
        Self {
            objectif: etat.objectif,
            qualite: etat.qualite,
            rotation: etat.rotation,
            miroir: etat.miroir,
        }
    }

    /// Ce qu'il faut redemander pour retrouver ces réglages. `None` s'ils sont déjà en place.
    pub fn ecart(&self, etat: &EtatTelephone) -> Option<Reglage> {
        let reglage = Reglage {
            objectif: (self.objectif != etat.objectif).then_some(self.objectif),
            qualite: (self.qualite != etat.qualite).then_some(self.qualite),
            rotation: (self.rotation != etat.rotation).then_some(self.rotation),
            miroir: (self.miroir != etat.miroir).then_some(self.miroir),
        };
        (reglage != Reglage::default()).then_some(reglage)
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            ecran_editeur: None,
            ecran_projecteur: None,
            camera_preferee: None,
            transition: Transition::default(),
            duree_transition: DUREE_TRANSITION_DEFAUT,
            raccourci_manuel: None,
            touches: Vec::new(),
            cameras: BTreeMap::new(),
            cameras_ajoutees: Some(Vec::new()),
            telephones: BTreeMap::new(),
            sources: Vec::new(),
            photomatons: Vec::new(),
        }
    }
}

static DOSSIER: OnceLock<PathBuf> = OnceLock::new();

/// Range les réglages dans un autre dossier, pour ne pas toucher à ceux de l'utilisateur.
pub fn utiliser_dossier(dossier: PathBuf) {
    let _ = DOSSIER.set(dossier);
}

/// Dossier de FestiCam : réglages, et modèles rangés à côté.
pub fn dossier() -> Option<PathBuf> {
    match (DOSSIER.get(), std::env::var_os("FESTICAM_REGLAGES")) {
        (Some(dossier), _) => Some(dossier.clone()),
        (_, Some(dossier)) => Some(PathBuf::from(dossier)),
        _ => Some(dirs::config_dir()?.join("FestiCam")),
    }
}

/// Modèles que FestiCam range lui-même.
pub fn dossier_modeles() -> Option<PathBuf> {
    Some(dossier()?.join("modeles"))
}

fn chemin() -> Option<PathBuf> {
    Some(dossier()?.join("reglages.json"))
}

impl Preferences {
    pub fn charger() -> Self {
        let Some(texte) = chemin().and_then(|c| std::fs::read_to_string(c).ok()) else {
            return Self::default();
        };
        Self::depuis_texte(&texte)
    }

    fn depuis_texte(texte: &str) -> Self {
        let mut preferences: Self = serde_json::from_str(texte).unwrap_or_else(|erreur| {
            log::warn!("réglages illisibles, valeurs de départ reprises : {erreur}");
            Self::default()
        });
        preferences.duree_transition = borner_transition(preferences.duree_transition);
        for touche in &mut preferences.touches {
            touche.source.borner();
        }
        // Avant la tuile « + », toute caméra nommée était déjà dans la bibliothèque.
        // Le champ absent devient une liste vide à la lecture : on regarde le texte.
        let anciens = serde_json::from_str::<serde_json::Value>(texte)
            .ok()
            .is_some_and(|valeur| valeur.get("cameras_ajoutees").is_none());
        if anciens || preferences.cameras_ajoutees.is_none() {
            preferences.cameras_ajoutees = Some(preferences.cameras.keys().cloned().collect());
        }
        preferences
    }

    pub fn camera_ajoutee(&self, id: &str) -> bool {
        self.cameras_ajoutees.as_ref().is_some_and(|ids| ids.iter().any(|ajoutee| ajoutee == id))
    }

    pub fn ajouter_camera(&mut self, id: String) {
        let ajoutees = self.cameras_ajoutees.get_or_insert_with(Vec::new);
        if !ajoutees.iter().any(|ajoutee| ajoutee == &id) {
            ajoutees.push(id.clone());
        }
        self.nommer([id]);
    }

    pub fn enregistrer(&self) {
        let Some(chemin) = chemin() else { return };
        let dossier = chemin.parent().expect("chemin construit avec un dossier");
        if let Err(erreur) = std::fs::create_dir_all(dossier)
            .map_err(Into::into)
            .and_then(|()| ecrire_json(&chemin, self))
        {
            log::warn!("réglages non enregistrés : {erreur:#}");
        }
    }

    pub fn nom_camera(&self, id: &str) -> Option<&str> {
        self.cameras.get(id).map(String::as_str)
    }

    /// Donne un nom aux caméras vues pour la première fois : « Cam 1 », « Cam 2 »…
    pub fn nommer(&mut self, ids: impl IntoIterator<Item = String>) {
        for id in ids {
            if self.cameras.contains_key(&id) {
                continue;
            }
            let nom = (1..)
                .map(|n| format!("Cam {n}"))
                .find(|nom| !self.cameras.values().any(|pris| pris == nom))
                .expect("suite infinie");
            self.cameras.insert(id, nom);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valeurs_de_depart_et_reglages_abimes() {
        let depart = Preferences::default();
        assert_eq!(depart.duree_transition, 1.0);
        assert_eq!(Preferences::depuis_texte("{abîmé"), depart);
        assert_eq!(Preferences::depuis_texte("{}"), depart);
        assert_eq!(Preferences::depuis_texte(r#"{"duree_transition":-5}"#).duree_transition, 0.1);
    }

    #[test]
    fn sources_et_reglages_retrouves() {
        let mut p = Preferences { duree_transition: 2.5, ..Default::default() };
        p.sources = vec!["/photos".into(), "/photos/été".into(), "/clip.mp4".into()];
        p.nommer(["usb:a".into()]);
        p.raccourci_manuel = Some(Raccourci::nouveau(egui::Key::F2, egui::Modifiers::NONE));
        p.touches = vec![Touche {
            raccourci: Some(Raccourci::nouveau(egui::Key::A, egui::Modifiers::NONE)),
            source: crate::bibliotheque::source("/photos".as_ref()),
            cadrage: Cadrage::Rempli,
        }];
        p.ajouter_camera("usb:a".into());
        p.photomatons.push(crate::photomaton::Fiche {
            id: "photomaton-1".into(),
            telephone: "android:ABC".into(),
            nom: "Pixel 7".into(),
            dossier_telephone: "DCIM/Camera".into(),
            destination: "/photos/Pixel_7".into(),
        });
        p.telephones.insert(
            "android:ABC".into(),
            ReglagesTelephone {
                objectif: Objectif::Avant,
                qualite: Qualite::P1080,
                rotation: Rotation::R90,
                miroir: true,
            },
        );
        let texte = serde_json::to_string(&p).unwrap();
        assert_eq!(Preferences::depuis_texte(&texte), p);
    }

    #[test]
    fn anciennes_cameras_restent_dans_la_bibliotheque() {
        let p = Preferences::depuis_texte(r#"{"cameras":{"usb:a":"Cam 1"}}"#);
        assert!(p.camera_ajoutee("usb:a"));
        assert!(!Preferences::default().camera_ajoutee("usb:a"));
    }

    #[test]
    fn reglages_du_telephone_a_redemander() {
        let gardes = ReglagesTelephone {
            objectif: Objectif::Avant,
            qualite: Qualite::P576,
            rotation: Rotation::R180,
            miroir: true,
        };
        let etat = EtatTelephone::default();
        let ecart = gardes.ecart(&etat).unwrap();
        assert_eq!(ecart.objectif, Some(Objectif::Avant));
        assert_eq!(ecart.qualite, Some(Qualite::P576));
        assert_eq!(ecart.rotation, Some(Rotation::R180));
        assert_eq!(ecart.miroir, Some(true));
        let mut pareil = etat;
        pareil.objectif = Objectif::Avant;
        pareil.qualite = Qualite::P576;
        pareil.rotation = Rotation::R180;
        pareil.miroir = true;
        assert_eq!(gardes.ecart(&pareil), None);
    }

    #[test]
    fn noms_des_cameras_sans_doublon() {
        let mut p = Preferences::default();
        p.nommer(["a".into(), "b".into()]);
        p.cameras.insert("a".into(), "Scène".into());
        p.nommer(["a".into(), "c".into()]);
        assert_eq!(p.nom_camera("a"), Some("Scène"));
        assert_eq!(p.nom_camera("b"), Some("Cam 2"));
        assert_eq!(p.nom_camera("c"), Some("Cam 1"));
    }
}
