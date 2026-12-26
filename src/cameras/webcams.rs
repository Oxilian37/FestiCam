//! Webcams, ouvertes par FFmpeg avec l'interface vidéo de chaque système.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod macos;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod windows;

use std::sync::{Arc, Mutex, Weak};

use super::{Camera, Capture, Fournisseur};
use crate::medias::Image;
use crate::medias::ffmpeg::{self, FluxImages, Processus, SORTIE_IMAGES};

#[cfg(target_os = "linux")]
use linux as systeme;
#[cfg(target_os = "macos")]
use macos as systeme;
#[cfg(windows)]
use windows as systeme;

pub struct Webcams;

impl Fournisseur for Webcams {
    fn enumerer(&self) -> Vec<Camera> {
        systeme::enumerer()
    }

    fn ouvrir(&self, camera: &Camera) -> Box<dyn Capture> {
        let acces = camera.acces.clone();
        Box::new(CaptureFfmpeg::ouvrir(move || systeme::arguments(&acces)))
    }
}

/// Un mode d'image proposé par une webcam.
#[derive(Clone, Debug, PartialEq)]
struct Mode {
    /// Nom du format pour FFmpeg.
    format: String,
    compresse: bool,
    largeur: u32,
    hauteur: u32,
    cadence: f64,
}

/// Image fluide d'abord, la plus grande ensuite, sans dépasser la Full HD.
fn meilleur_mode(modes: &[Mode]) -> Option<&Mode> {
    let note = |mode: &Mode| {
        let fluide = mode.cadence.min(24.0).round() as u32;
        let surface = mode.largeur * mode.hauteur;
        // Au-delà de 30 images par seconde, rien à gagner ici : on préfère le plus proche de 30.
        let ecart = (mode.cadence - 30.0).abs().round() as u32;
        (fluide, surface, std::cmp::Reverse(ecart), !mode.compresse)
    };
    let raisonnable = |mode: &&Mode| mode.largeur <= 1920 && mode.hauteur <= 1080;
    modes
        .iter()
        .filter(raisonnable)
        .max_by_key(|m| note(m))
        .or_else(|| modes.iter().min_by_key(|m| m.largeur * m.hauteur))
}

#[derive(Default)]
struct Reception {
    image: Option<Image>,
    libre: Vec<u8>,
    echec: Option<String>,
}

/// Capture dont seule la dernière image compte : une image en retard est remplacée.
pub struct CaptureFfmpeg {
    reception: Arc<Mutex<Reception>>,
    controle: Arc<Mutex<Controle>>,
}

/// Permet de fermer la caméra sans attendre son image suivante, même en cours d'ouverture.
#[derive(Default)]
struct Controle {
    fermee: bool,
    processus: Option<Arc<Processus>>,
}

impl CaptureFfmpeg {
    /// `essais` donne les arguments d'entrée à essayer, du meilleur au plus simple.
    pub fn ouvrir(essais: impl FnOnce() -> Vec<Vec<String>> + Send + 'static) -> Self {
        let reception = Arc::new(Mutex::new(Reception::default()));
        let controle = Arc::new(Mutex::new(Controle::default()));
        let (faible, partage) = (Arc::downgrade(&reception), controle.clone());
        std::thread::spawn(move || {
            let mut raison = "ne répond pas".to_string();
            for arguments in essais() {
                match capturer(&arguments, &faible, &partage) {
                    Fin::Fermee => return,
                    Fin::Interrompue => {
                        raison = "signal interrompu".into();
                        break;
                    }
                    Fin::Refusee(message) => raison = expliquer(&message),
                }
            }
            if let Some(reception) = faible.upgrade() {
                reception.lock().unwrap().echec = Some(raison);
            }
        });
        Self { reception, controle }
    }
}

enum Fin {
    Fermee,
    Interrompue,
    Refusee(String),
}

fn capturer(
    arguments: &[String],
    reception: &Weak<Mutex<Reception>>,
    partage: &Mutex<Controle>,
) -> Fin {
    let mut commande = ffmpeg::commande("ffmpeg");
    commande.args(["-loglevel", "error", "-nostdin", "-fflags", "nobuffer"]);
    commande.args(["-flags", "low_delay", "-threads", "1"]).args(arguments);
    commande.args(["-an", "-vf"]);
    commande.arg(
        "scale=trunc(iw/2)*2:trunc(ih/2)*2:out_color_matrix=bt709:out_range=tv,\
         setsar=1,format=yuv420p",
    );
    commande.args(["-flush_packets", "1"]).args(SORTIE_IMAGES);
    let (processus, flux) = match Processus::lancer(&mut commande) {
        Ok(lance) => lance,
        Err(erreur) => return Fin::Refusee(erreur.to_string()),
    };
    {
        let mut controle = partage.lock().unwrap();
        if controle.fermee {
            return Fin::Fermee;
        }
        controle.processus = Some(processus.clone());
    }
    let mut recues = 0u64;
    if let Ok(mut flux) = FluxImages::ouvrir(flux) {
        let mut memoire = Vec::new();
        while let Ok(Some(image)) = flux.suivante(std::mem::take(&mut memoire)) {
            let Some(reception) = reception.upgrade() else { return Fin::Fermee };
            let mut reception = reception.lock().unwrap();
            let ancienne = reception.image.replace(image).map(|i| i.octets);
            memoire = ancienne.unwrap_or_else(|| std::mem::take(&mut reception.libre));
            recues += 1;
        }
    }
    if partage.lock().unwrap().fermee {
        return Fin::Fermee;
    }
    processus.arreter();
    let message = processus.terminer();
    log::info!("caméra arrêtée après {recues} images : {message}");
    if recues > 0 { Fin::Interrompue } else { Fin::Refusee(message) }
}

fn expliquer(message: &str) -> String {
    let message = message.to_lowercase();
    if message.contains("busy") || message.contains("already in use") {
        "occupée par un autre logiciel".into()
    } else if message.contains("permission denied") || message.contains("not authorized") {
        "accès refusé par le système".into()
    } else if message.contains("introuvable") {
        "FFmpeg introuvable".into()
    } else {
        "occupée ou accès refusé".into()
    }
}

impl Capture for CaptureFfmpeg {
    fn image(&mut self) -> Option<Image> {
        self.reception.lock().unwrap().image.take()
    }

    fn echec(&self) -> Option<String> {
        self.reception.lock().unwrap().echec.clone()
    }
}

impl Drop for CaptureFfmpeg {
    fn drop(&mut self) {
        let mut controle = self.controle.lock().unwrap();
        controle.fermee = true;
        if let Some(processus) = controle.processus.take() {
            processus.arreter();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(format: &str, largeur: u32, hauteur: u32, cadence: f64) -> Mode {
        Mode { format: format.into(), compresse: format == "mjpeg", largeur, hauteur, cadence }
    }

    #[test]
    fn mode_fluide_avant_grande_image_lente() {
        let modes = [
            mode("yuyv422", 640, 480, 30.0),
            mode("yuyv422", 1920, 1080, 5.0),
            mode("mjpeg", 1280, 720, 60.0),
            mode("mjpeg", 1920, 1080, 30.0),
            mode("mjpeg", 3840, 2160, 30.0),
        ];
        assert_eq!(meilleur_mode(&modes), Some(&modes[3]));
        assert_eq!(meilleur_mode(&modes[..2]), Some(&modes[0]));
        assert_eq!(meilleur_mode(&modes[4..]), Some(&modes[4]));
        assert_eq!(meilleur_mode(&[]), None);
    }

    #[test]
    fn raisons_lisibles() {
        assert_eq!(
            expliquer("/dev/video0: Device or resource busy"),
            "occupée par un autre logiciel"
        );
        assert_eq!(expliquer("/dev/video0: Permission denied"), "accès refusé par le système");
        assert_eq!(expliquer("Could not run graph"), "occupée ou accès refusé");
    }

    #[test]
    fn capture_simulee_puis_fin() {
        let mut capture = CaptureFfmpeg::ouvrir(|| {
            let arguments = "-re -f lavfi -i testsrc=s=320x240:r=30:d=1";
            vec![arguments.split(' ').map(String::from).collect()]
        });
        let debut = std::time::Instant::now();
        let mut recues = 0;
        while capture.echec().is_none() {
            recues += u32::from(capture.image().is_some());
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(debut.elapsed().as_secs() < 20);
        }
        assert!(recues > 5, "{recues} images");
        assert_eq!(capture.echec().unwrap(), "signal interrompu");
    }
}
