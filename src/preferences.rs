//! Réglages gardés d'une ouverture à l'autre : Paramètres, noms des caméras et bibliothèque.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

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
    /// Images, vidéos et dossiers importés.
    pub sources: Vec<PathBuf>,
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
            sources: Vec::new(),
        }
    }
}

static DOSSIER: OnceLock<PathBuf> = OnceLock::new();

/// Range les réglages dans un autre dossier, pour ne pas toucher à ceux de l'utilisateur.
pub fn utiliser_dossier(dossier: PathBuf) {
    let _ = DOSSIER.set(dossier);
}

fn chemin() -> Option<PathBuf> {
    let dossier = match (DOSSIER.get(), std::env::var_os("FESTICAM_REGLAGES")) {
        (Some(dossier), _) => dossier.clone(),
        (_, Some(dossier)) => PathBuf::from(dossier),
        _ => dirs::config_dir()?.join("FestiCam"),
    };
    Some(dossier.join("reglages.json"))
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
        preferences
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
        let texte = serde_json::to_string(&p).unwrap();
        assert_eq!(Preferences::depuis_texte(&texte), p);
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
