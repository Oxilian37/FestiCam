//! Écrans branchés, et suivi de celui du projecteur pendant la diffusion.

use serde::{Deserialize, Serialize};
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ecran {
    /// Nom donné par le système : `\\.\DISPLAY2`, `HDMI-1`…
    pub nom: String,
    pub largeur: u32,
    pub hauteur: u32,
    #[serde(skip)]
    pub position: (i32, i32),
    #[serde(skip)]
    pub principal: bool,
}

/// Sous X11, winit s'abonne aux changements d'écran mais Xlib jette ces événements tant que
/// libXrandr ne les lui a pas décrits : la liste des écrans resterait celle du démarrage.
#[cfg(target_os = "linux")]
pub fn suivre_branchements(boucle: &ActiveEventLoop) {
    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

    let Ok(RawDisplayHandle::Xlib(affichage)) = boucle.display_handle().map(|h| h.as_raw()) else {
        return;
    };
    let Some(affichage) = affichage.display else { return };
    match x11_dl::xrandr::Xrandr::open() {
        Ok(xrandr) => {
            let (mut evenement, mut erreur) = (0, 0);
            // SAFETY : l'affichage appartient à la boucle de winit, encore ouverte, et l'appel a
            // lieu dans son fil.
            unsafe {
                (xrandr.XRRQueryExtension)(affichage.as_ptr().cast(), &mut evenement, &mut erreur);
            }
            // Xlib garde des pointeurs vers la bibliothèque : elle doit rester chargée.
            std::mem::forget(xrandr);
        }
        Err(erreur) => log::warn!("libXrandr absente, branchements non suivis : {erreur}"),
    }
}

pub fn lister(boucle: &ActiveEventLoop) -> Vec<(Ecran, MonitorHandle)> {
    let principal = boucle.primary_monitor();
    boucle
        .available_monitors()
        .map(|moniteur| {
            let taille = moniteur.size();
            let position = moniteur.position();
            let ecran = Ecran {
                nom: moniteur.name().unwrap_or_else(|| "écran".into()),
                largeur: taille.width,
                hauteur: taille.height,
                position: (position.x, position.y),
                principal: principal.as_ref() == Some(&moniteur),
            };
            (ecran, moniteur)
        })
        .filter(|(ecran, _)| ecran.largeur > 0 && ecran.hauteur > 0)
        .collect()
}

/// Nom montré à l'utilisateur.
pub fn libelle(ecrans: &[Ecran], rang: usize) -> String {
    let ecran = &ecrans[rang];
    let genre = if ecran.principal { " · principal" } else { "" };
    let nom = ecran.nom.trim_start_matches(r"\\.\");
    format!("Écran {}{genre} · {} × {} ({nom})", rang + 1, ecran.largeur, ecran.hauteur)
}

/// Rang de l'écran mémorisé, s'il est branché.
pub fn trouver(ecrans: &[Ecran], voulu: &Ecran) -> Option<usize> {
    ecrans.iter().position(|e| e.nom == voulu.nom)
}

/// Écran proposé pour la diffusion : celui des Paramètres, sinon un autre que celui de l'éditeur.
pub fn proposer(ecrans: &[Ecran], memorise: Option<&Ecran>, editeur: Option<&Ecran>) -> usize {
    memorise
        .and_then(|e| trouver(ecrans, e))
        .or_else(|| ecrans.iter().position(|e| editeur.is_none_or(|ed| ed.nom != e.nom)))
        .unwrap_or(0)
}

/// Écran sur lequel reprendre après une coupure : le même, ou celui qui vient d'apparaître quand
/// le câble a changé de prise.
pub fn revenu(ecrans: &[Ecran], perdu: &Ecran, restants: &[Ecran]) -> Option<usize> {
    trouver(ecrans, perdu).or_else(|| ecrans.iter().position(|e| trouver(restants, e).is_none()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ecran(nom: &str) -> Ecran {
        Ecran {
            nom: nom.into(),
            largeur: 1920,
            hauteur: 1080,
            position: (0, 0),
            principal: nom == "eDP-1",
        }
    }

    #[test]
    fn ecran_propose() {
        let ecrans = [ecran("eDP-1"), ecran("HDMI-1"), ecran("DP-1")];
        assert_eq!(proposer(&ecrans, Some(&ecran("DP-1")), Some(&ecrans[0])), 2);
        assert_eq!(proposer(&ecrans, Some(&ecran("VGA-1")), Some(&ecrans[0])), 1);
        assert_eq!(proposer(&ecrans, None, Some(&ecrans[1])), 0);
        assert_eq!(proposer(&ecrans[..1], None, Some(&ecrans[0])), 0);
        assert_eq!(libelle(&ecrans, 0), "Écran 1 · principal · 1920 × 1080 (eDP-1)");
    }

    #[test]
    fn projecteur_debranche_puis_rebranche() {
        let (portable, projecteur) = (ecran("eDP-1"), ecran("HDMI-1"));
        let restants = [portable.clone()];
        assert_eq!(revenu(&restants, &projecteur, &restants), None);
        assert_eq!(
            revenu(&[portable.clone(), projecteur.clone()], &projecteur, &restants),
            Some(1)
        );
        // Rebranché sur une autre prise, il porte un autre nom.
        assert_eq!(revenu(&[portable, ecran("DP-2")], &projecteur, &restants), Some(1));
    }
}
