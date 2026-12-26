//! `festicam --verifier <compte rendu>` : essai complet et sans intervention, lancé par GitHub
//! Actions sur le programme installé. Une image et une vidéo fabriquées sur place sont diffusées
//! en plein écran, puis le résultat est écrit et le programme s'arrête.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use crate::interface::Interface;
use crate::medias::ffmpeg;
use crate::modele::{Element, Modele, Source, Transition};
use crate::preferences;

const DEBUT_DIFFUSION: Duration = Duration::from_secs(7);
const FIN: Duration = Duration::from_secs(22);

pub struct Verification {
    rapport: PathBuf,
    ffmpeg: String,
    modele: PathBuf,
    debut: Option<Instant>,
    lancee: bool,
    vus: BTreeSet<String>,
    images_projecteur: u64,
}

impl Verification {
    pub fn preparer(rapport: PathBuf) -> Result<Self> {
        let dossier = std::env::temp_dir().join(format!("festicam-{}", std::process::id()));
        std::fs::create_dir_all(&dossier)?;
        preferences::utiliser_dossier(dossier.clone());
        let version = ffmpeg::version().context("FFmpeg")?;
        let (image, video) = (dossier.join("image.png"), dossier.join("video.mp4"));
        image::RgbImage::from_pixel(640, 480, image::Rgb([40, 120, 220])).save(&image)?;
        let sortie = ffmpeg::commande("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25"])
            .args(["-t", "3", "-pix_fmt", "yuv420p"])
            .arg(&video)
            .output()?;
        ensure!(sortie.status.success(), "{}", String::from_utf8_lossy(&sortie.stderr));

        let mut elements = vec![
            Element::nouveau(Source::Image { chemin: image }, Transition::Fondu),
            Element::nouveau(Source::Video { chemin: video }, Transition::Balayage),
        ];
        elements.iter_mut().for_each(|e| e.duree = 2.5);
        let modele = dossier.join("essai.festicam");
        let mut essai = Modele::default();
        essai.elements = elements;
        essai.sauvegarder(&modele)?;
        Ok(Self {
            rapport,
            ffmpeg: version,
            modele,
            debut: None,
            lancee: false,
            vus: BTreeSet::new(),
            images_projecteur: 0,
        })
    }

    /// Fait avancer l'essai. À la fin, termine le programme avec le code du résultat.
    pub fn avancer(&mut self, interface: &mut Interface, images: u64, carte: impl Fn() -> String) {
        let ecoule = match self.debut {
            Some(debut) => debut.elapsed(),
            None => {
                interface.ouvrir(&self.modele);
                self.debut = Some(Instant::now());
                return;
            }
        };
        if !self.lancee
            && ecoule > DEBUT_DIFFUSION
            && let Some(ecran) = interface.ecrans.first().cloned()
        {
            self.lancee = true;
            interface.diffuser_sur(ecran);
        }
        let (vu, projetees) = interface.au_projecteur();
        self.vus.extend(vu);
        self.images_projecteur = self.images_projecteur.max(projetees);
        if ecoule < FIN {
            return;
        }
        let reussi = images > 10 && self.images_projecteur > 10 && self.vus.len() == 2;
        let rapport = serde_json::json!({
            "reussi": reussi,
            "images_editeur": images,
            "images_projecteur": self.images_projecteur,
            "medias_au_projecteur": self.vus,
            "ecrans": interface.ecrans,
            "ffmpeg": self.ffmpeg,
            "carte_graphique": carte(),
        });
        let ecrit = std::fs::write(&self.rapport, format!("{rapport:#}\n"));
        if let Some(dossier) = self.modele.parent() {
            let _ = std::fs::remove_dir_all(dossier);
        }
        std::process::exit(if reussi && ecrit.is_ok() { 0 } else { 1 });
    }
}
