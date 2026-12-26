//! Caméras simulées, pour les essais sans matériel.
//!
//! `FESTICAM_CAMERAS_SIMULEES` désigne un fichier d'une ligne par caméra :
//! `identifiant|nom|source lavfi de FFmpeg`. Retirer une ligne débranche la caméra.

use std::path::PathBuf;

use super::webcams::CaptureFfmpeg;
use super::{Camera, Capture, Fournisseur};

pub struct Simulees {
    fichier: PathBuf,
}

impl Simulees {
    pub fn depuis_environnement() -> Option<Self> {
        Some(Self { fichier: std::env::var_os("FESTICAM_CAMERAS_SIMULEES")?.into() })
    }
}

impl Fournisseur for Simulees {
    fn enumerer(&self) -> Vec<Camera> {
        let texte = std::fs::read_to_string(&self.fichier).unwrap_or_default();
        texte
            .lines()
            .filter_map(|ligne| {
                let mut champs = ligne.splitn(3, '|');
                Some(Camera {
                    id: champs.next()?.to_string(),
                    nom_systeme: champs.next()?.to_string(),
                    acces: champs.next()?.to_string(),
                })
            })
            .collect()
    }

    fn ouvrir(&self, camera: &Camera) -> Box<dyn Capture> {
        let source = camera.acces.clone();
        Box::new(CaptureFfmpeg::ouvrir(move || {
            if source == "occupee" {
                return vec![vec!["-f".into(), "lavfi".into(), "-i".into(), "inconnu".into()]];
            }
            let arguments = ["-re", "-f", "lavfi", "-i", &source];
            vec![arguments.iter().map(|a| a.to_string()).collect()]
        }))
    }
}
