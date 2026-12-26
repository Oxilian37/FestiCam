//! Téléphones Android reliés par la bibliothèque `festicam-telephones`, vus comme des caméras.

use std::sync::Arc;

use festicam_telephones::{Flux, Options, Situation, Telephones};

use super::{Camera, Capture, Fournisseur};
use crate::medias::{Format, Image};

pub struct TelephonesUsb {
    telephones: Arc<Telephones>,
}

impl TelephonesUsb {
    /// `telephones` doit être le seul exemplaire du programme, gardé jusqu'à la fin.
    pub fn nouveaux(telephones: Arc<Telephones>) -> Self {
        Self { telephones }
    }
}

/// Ce que l'utilisateur doit faire pour que le téléphone donne son image.
pub fn conseil(situation: &Situation) -> Option<&'static str> {
    Some(match situation {
        Situation::Relie => return None,
        Situation::NonAutorise => "à autoriser sur le téléphone",
        Situation::AccesRefuse => "accès refusé par Linux",
        Situation::HorsLigne => "ne répond pas",
        Situation::ApplicationFermee => "ouvrir FestiCam Caméra",
        Situation::Occupe => "utilisé par un autre programme",
        Situation::Incompatible => "versions différentes",
    })
}

/// Phrase complète pour la fenêtre des téléphones.
pub fn explication(telephone: &festicam_telephones::Telephone) -> &'static str {
    match telephone.situation {
        Situation::NonAutorise => {
            "Regardez l'écran du téléphone et touchez « Autoriser » pour le débogage USB."
        }
        Situation::AccesRefuse => {
            "Linux bloque l'accès à ce téléphone. Débranchez-le puis rebranchez-le."
        }
        Situation::HorsLigne => "Le téléphone ne répond pas. Débranchez-le puis rebranchez-le.",
        Situation::ApplicationFermee => "Ouvrez FestiCam Caméra sur le téléphone.",
        Situation::Occupe => "Un autre programme utilise déjà ce téléphone.",
        Situation::Incompatible => {
            "Le téléphone et l'ordinateur n'ont pas la même version de FestiCam Caméra."
        }
        Situation::Relie => match telephone.etat.as_ref().and_then(|e| e.erreur.as_deref()) {
            Some("permission") => "Autorisez l'appareil photo sur le téléphone.",
            Some("occupee") => "Une autre application du téléphone utilise l'appareil photo.",
            Some("absente") => "Aucun appareil photo trouvé sur ce téléphone.",
            Some(_) => "L'appareil photo du téléphone ne répond pas.",
            None => "Relié.",
        },
    }
}

impl Fournisseur for TelephonesUsb {
    fn enumerer(&self) -> Vec<Camera> {
        self.telephones
            .liste()
            .into_iter()
            .map(|telephone| Camera {
                acces: telephone.id.clone(),
                id: telephone.id,
                nom_systeme: telephone.nom,
            })
            .collect()
    }

    fn ouvrir(&self, camera: &Camera) -> Box<dyn Capture> {
        // Le flux reste ouvert pendant une coupure : l'image revient seule avec le téléphone.
        Box::new(CaptureTelephone {
            flux: self.telephones.ouvrir(&camera.id),
            telephones: self.telephones.clone(),
            derniere: 0,
        })
    }
}

struct CaptureTelephone {
    flux: Flux,
    telephones: Arc<Telephones>,
    derniere: u64,
}

impl Capture for CaptureTelephone {
    fn image(&mut self) -> Option<Image> {
        let image = self.flux.image().filter(|image| image.numero != self.derniere)?;
        self.derniere = image.numero;
        let pixels = &image.pixels;
        Some(Image {
            largeur: pixels.largeur,
            hauteur: pixels.hauteur,
            format: Format::Rgba,
            octets: pixels.rvba.clone(),
        })
    }

    fn echec(&self) -> Option<String> {
        let telephone = self.telephones.liste().into_iter().find(|t| t.id == self.flux.id())?;
        if let Some(conseil) = conseil(&telephone.situation) {
            return Some(conseil.into());
        }
        match telephone.etat.as_ref()?.erreur.as_deref()? {
            "permission" => Some("appareil photo à autoriser sur le téléphone".into()),
            "occupee" => Some("appareil photo utilisé par une autre application".into()),
            "absente" => Some("aucun appareil photo".into()),
            _ => Some("l'appareil photo du téléphone ne répond pas".into()),
        }
    }
}

/// Démarre la bibliothèque. `FESTICAM_ADB_PORT` sert aux essais avec un faux serveur `adb`.
pub fn demarrer() -> Arc<Telephones> {
    let port = std::env::var("FESTICAM_ADB_PORT").ok().and_then(|port| port.parse().ok());
    Arc::new(Telephones::demarrer(Options { port, ..Default::default() }).0)
}
