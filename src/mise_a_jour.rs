//! Bouton de mise à jour de FestiCam. Le dépôt public viendra plus tard : l'écran montre déjà
//! les états, sans télécharger tant qu'aucune publication n'est joignable.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)]
pub enum Etat {
    AJour,
    Disponible { version: String },
    Telechargement { pourcent: u8 },
    Prete,
    Indisponible,
}

impl Etat {
    pub fn libelle_bouton(&self) -> &'static str {
        match self {
            Self::AJour | Self::Indisponible => "Mise à jour",
            Self::Disponible { .. } => "Mise à jour disponible",
            Self::Telechargement { .. } => "Téléchargement…",
            Self::Prete => "Redémarrer pour installer",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::AJour => "FestiCam est à jour.".into(),
            Self::Disponible { version } => format!("Version {version} prête à installer."),
            Self::Telechargement { pourcent } => format!("Téléchargement… {pourcent} %"),
            Self::Prete => "Redémarrez FestiCam pour installer la mise à jour.".into(),
            Self::Indisponible => {
                "La vérification sera possible quand le dépôt sera public.".into()
            }
        }
    }
}

pub fn verifier() -> Receiver<Etat> {
    let (envoi, reception) = mpsc::channel();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        let _ = envoi.send(interroger());
    });
    reception
}

fn interroger() -> Etat {
    // Le dépôt n'est pas encore public : on n'essaie pas de télécharger.
    Etat::Indisponible
}

#[allow(dead_code)]
fn _garder_envoi(_: Sender<Etat>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libelles_des_etats() {
        assert_eq!(Etat::AJour.libelle_bouton(), "Mise à jour");
        assert_eq!(
            Etat::Disponible { version: "1.4".into() }.libelle_bouton(),
            "Mise à jour disponible"
        );
        assert_eq!(Etat::Prete.libelle_bouton(), "Redémarrer pour installer");
        assert_eq!(Etat::Telechargement { pourcent: 62 }.libelle_bouton(), "Téléchargement…");
        assert!(Etat::Indisponible.detail().contains("dépôt"));
    }
}
