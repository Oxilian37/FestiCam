//! Décodage d'une vidéo en avance sur la lecture, dans un fil séparé.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, Weak};

use anyhow::{Context, Result, bail};

use super::ffmpeg::{self, FluxImages, Processus, SORTIE_IMAGES};
use super::{Image, taille_utile};
use crate::modele::Cadrage;

/// Images décodées d'avance.
const RESERVE: usize = 12;
const CADENCE_MAX: f64 = 60.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Infos {
    /// Taille affichée, une fois l'image redressée et les pixels rendus carrés.
    pub largeur: u32,
    pub hauteur: u32,
    pub cadence: f64,
    pub duree: Option<f64>,
    pub audio: bool,
    couleurs_inconnues: bool,
}

pub fn sonder(chemin: &Path) -> Result<Infos> {
    if !chemin.is_file() {
        bail!("fichier introuvable");
    }
    let sortie = ffmpeg::commande("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_streams", "-show_format"])
        .arg(chemin)
        .output()
        .context("FFmpeg introuvable")?;
    interpreter(&serde_json::from_slice(&sortie.stdout).context("vidéo illisible")?)
}

fn interpreter(json: &serde_json::Value) -> Result<Infos> {
    let flux = json["streams"].as_array().context("vidéo illisible")?;
    let video = flux
        .iter()
        // Une pochette d'album est annoncée comme un flux vidéo d'une seule image.
        .find(|f| f["codec_type"] == "video" && f["disposition"]["attached_pic"] != 1)
        .context("aucune image dans cette vidéo")?;
    let entier = |champ: &str| video[champ].as_u64().unwrap_or(0) as u32;
    let (mut largeur, mut hauteur) = (entier("width"), entier("height"));
    if largeur == 0 || hauteur == 0 {
        bail!("vidéo illisible");
    }
    let couleurs_inconnues =
        video["color_space"].as_str().is_none_or(|c| c == "unknown") && hauteur >= 720;
    if let Some(forme) = video["sample_aspect_ratio"].as_str().and_then(|r| rapport(r, ':'))
        && forme > 0.0
    {
        largeur = ((largeur as f64 * forme).round() as u32).max(1);
    }
    let rotation = video["side_data_list"]
        .as_array()
        .and_then(|liste| liste.iter().find_map(|d| d["rotation"].as_f64()))
        .unwrap_or(0.0);
    if (rotation.abs() / 90.0).round() as i64 % 2 == 1 {
        std::mem::swap(&mut largeur, &mut hauteur);
    }
    let cadence = ["avg_frame_rate", "r_frame_rate"]
        .iter()
        .filter_map(|champ| rapport(video[champ].as_str()?, '/'))
        .find(|cadence| *cadence > 0.0)
        .unwrap_or(25.0);
    let nombre = |valeur: &serde_json::Value| valeur.as_str()?.parse::<f64>().ok();
    Ok(Infos {
        largeur,
        hauteur,
        cadence: cadence.clamp(1.0, CADENCE_MAX),
        duree: nombre(&video["duration"]).or_else(|| nombre(&json["format"]["duration"])),
        audio: flux.iter().any(|f| f["codec_type"] == "audio"),
        couleurs_inconnues,
    })
}

fn rapport(texte: &str, separateur: char) -> Option<f64> {
    let (haut, bas) = texte.split_once(separateur)?;
    let (haut, bas) = (haut.parse::<f64>().ok()?, bas.parse::<f64>().ok()?);
    (bas != 0.0).then_some(haut / bas)
}

#[derive(Default)]
struct Reserve {
    infos: Option<Infos>,
    images: VecDeque<(u64, Image)>,
    libres: Vec<Vec<u8>>,
    /// Nombre total d'images, connu une fois la fin atteinte.
    total: Option<u64>,
    erreur: Option<String>,
    prete: bool,
}

type Partage = (Mutex<Reserve>, Condvar);

pub enum Etat {
    EnPreparation,
    Prete,
    Terminee,
    Illisible(String),
}

/// Une vidéo ouverte. Le décodage s'arrête quand cette valeur disparaît.
pub struct Lecture {
    partage: Arc<Partage>,
}

impl Lecture {
    pub fn ouvrir(chemin: PathBuf, depart: f64, sortie: (u32, u32), cadrage: Cadrage) -> Self {
        let partage = Arc::new(Partage::default());
        let faible = Arc::downgrade(&partage);
        std::thread::spawn(move || {
            let resultat = decoder(&chemin, depart, sortie, cadrage, &faible);
            if let (Err(erreur), Some(partage)) = (resultat, faible.upgrade()) {
                log::warn!("{} : {erreur:#}", chemin.display());
                partage.0.lock().unwrap().erreur = Some(erreur.to_string());
            }
        });
        Self { partage }
    }

    pub fn infos(&self) -> Option<Infos> {
        self.partage.0.lock().unwrap().infos.clone()
    }

    /// `temps` : secondes écoulées depuis le point de départ.
    pub fn etat(&self, temps: f64) -> Etat {
        let reserve = self.partage.0.lock().unwrap();
        if let Some(erreur) = &reserve.erreur {
            return Etat::Illisible(erreur.clone());
        }
        match (reserve.total, &reserve.infos) {
            (Some(total), Some(infos)) if temps >= total as f64 / infos.cadence => Etat::Terminee,
            _ if reserve.prete => Etat::Prete,
            _ => Etat::EnPreparation,
        }
    }

    /// Image à montrer à cet instant, si elle diffère de la précédente demandée.
    pub fn image(&self, temps: f64) -> Option<Image> {
        let (verrou, signal) = &*self.partage;
        let mut reserve = verrou.lock().unwrap();
        let cadence = reserve.infos.as_ref()?.cadence;
        let voulue = (temps * cadence + 1e-6).floor() as u64;
        let mut choisie = None;
        while reserve.images.front().is_some_and(|(numero, _)| *numero <= voulue) {
            if let Some(Image { octets, .. }) = choisie.take() {
                reserve.libres.push(octets);
            }
            choisie = reserve.images.pop_front().map(|(_, image)| image);
        }
        if choisie.is_some() {
            signal.notify_all();
        }
        choisie
    }

    /// Rend la mémoire d'une image déjà montrée.
    pub fn recycler(&self, image: Image) {
        let mut reserve = self.partage.0.lock().unwrap();
        if reserve.libres.len() < 4 {
            reserve.libres.push(image.octets);
        }
    }
}

impl Drop for Lecture {
    fn drop(&mut self) {
        self.partage.1.notify_all();
    }
}

fn decoder(
    chemin: &Path,
    depart: f64,
    sortie: (u32, u32),
    cadrage: Cadrage,
    partage: &Weak<Partage>,
) -> Result<()> {
    let infos = sonder(chemin)?;
    let (largeur, hauteur) = taille_utile((infos.largeur, infos.hauteur), sortie, cadrage);
    let pair = |cote: u32| (cote / 2 * 2).max(2);
    let entree = if infos.couleurs_inconnues { ":in_color_matrix=bt709" } else { "" };
    let filtre = format!(
        "fps={},scale={}:{}:flags=bicubic{entree}:out_color_matrix=bt709:out_range=tv,\
         setsar=1,format=yuv420p",
        infos.cadence,
        pair(largeur),
        pair(hauteur),
    );
    let mut commande = ffmpeg::commande("ffmpeg");
    commande.args(["-loglevel", "error", "-nostdin", "-ss", &depart.to_string(), "-i"]);
    commande.arg(chemin).args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf", &filtre]);
    commande.args(SORTIE_IMAGES);
    match partage.upgrade() {
        Some(partage) => partage.0.lock().unwrap().infos = Some(infos),
        None => return Ok(()),
    }

    let (processus, flux) = Processus::lancer(&mut commande)?;
    let mut numero = 0;
    if let Ok(mut flux) = FluxImages::ouvrir(flux) {
        let mut memoire = Vec::new();
        while let Some(image) = flux.suivante(std::mem::take(&mut memoire))? {
            // La lecture a été fermée : inutile de décoder la suite.
            let Some(partage) = partage.upgrade() else { return Ok(()) };
            let (verrou, signal) = &*partage;
            let mut reserve = verrou.lock().unwrap();
            reserve.images.push_back((numero, image));
            reserve.prete = true;
            numero += 1;
            while reserve.images.len() >= RESERVE {
                // Dernier propriétaire : la `Lecture` a disparu pendant l'attente.
                if Arc::strong_count(&partage) == 1 {
                    return Ok(());
                }
                reserve =
                    signal.wait_timeout(reserve, std::time::Duration::from_millis(200)).unwrap().0;
            }
            memoire = reserve.libres.pop().unwrap_or_default();
        }
    }
    let message = processus.terminer();
    if numero == 0 && depart == 0.0 {
        log::warn!("{} : {message}", chemin.display());
        bail!("vidéo illisible");
    }
    if let Some(partage) = partage.upgrade() {
        partage.0.lock().unwrap().total = Some(numero);
    }
    Ok(())
}

/// Première image et durée d'une vidéo, pour sa vignette.
pub fn vignette(chemin: &Path, cote: u32) -> Result<(image::RgbaImage, Option<f64>)> {
    let infos = sonder(chemin)?;
    // Un peu après le début : beaucoup de vidéos commencent par du noir.
    let instant = infos.duree.map_or(0.0, |d| (d * 0.1).min(3.0));
    let filtre = format!("scale={cote}:{cote}:force_original_aspect_ratio=decrease,setsar=1");
    let mut commande = ffmpeg::commande("ffmpeg");
    commande.args(["-loglevel", "error", "-nostdin", "-ss", &instant.to_string(), "-i"]);
    commande.arg(chemin).args(["-map", "0:V:0", "-frames:v", "1", "-vf", &filtre]);
    commande.args(["-f", "image2pipe", "-c:v", "png", "-"]);
    let sortie = commande.output().context("FFmpeg introuvable")?;
    let image = image::load_from_memory(&sortie.stdout).context("vidéo illisible")?;
    Ok((image.into_rgba8(), infos.duree))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn fabriquer(chemin: &Path, arguments: &[&str]) {
        let sortie =
            ffmpeg::commande("ffmpeg").arg("-y").args(arguments).arg(chemin).output().unwrap();
        assert!(sortie.status.success(), "{}", String::from_utf8_lossy(&sortie.stderr));
    }

    fn attendre(lecture: &Lecture, temps: f64) -> Etat {
        let debut = Instant::now();
        loop {
            match lecture.etat(temps) {
                Etat::EnPreparation if debut.elapsed() < Duration::from_secs(20) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                etat => return etat,
            }
        }
    }

    #[test]
    fn decodage_puis_fin() {
        let dossier = tempfile::tempdir().unwrap();
        let chemin = dossier.path().join("vidéo d’essai.mp4");
        fabriquer(
            &chemin,
            &["-f", "lavfi", "-i", "color=red:s=320x180:r=25:d=1", "-f", "lavfi", "-i"]
                .into_iter()
                .chain(["sine=d=1", "-c:v", "mpeg4", "-shortest"])
                .collect::<Vec<_>>(),
        );
        let infos = sonder(&chemin).unwrap();
        assert_eq!((infos.largeur, infos.hauteur, infos.cadence), (320, 180, 25.0));
        assert!(infos.audio);
        assert!((infos.duree.unwrap() - 1.0).abs() < 0.1);

        let lecture = Lecture::ouvrir(chemin.clone(), 0.0, (160, 90), Cadrage::Entier);
        assert!(matches!(attendre(&lecture, 0.0), Etat::Prete));
        let image = lecture.image(0.0).unwrap();
        assert_eq!((image.largeur, image.hauteur), (160, 90));
        // Rouge en BT.709 : Y ≈ 63, V ≈ 240.
        assert!((55..75).contains(&image.octets[0]), "Y = {}", image.octets[0]);
        assert!(*image.octets.last().unwrap() > 225);
        assert!(lecture.image(0.0).is_none(), "même instant, même image");

        let debut = Instant::now();
        let mut montrees = 1;
        while !matches!(lecture.etat(debut.elapsed().as_secs_f64()), Etat::Terminee) {
            montrees += usize::from(lecture.image(debut.elapsed().as_secs_f64()).is_some());
            std::thread::sleep(Duration::from_millis(5));
            assert!(debut.elapsed() < Duration::from_secs(10));
        }
        assert!(montrees > 15, "{montrees} images");
        let (vignette, _) = vignette(&chemin, 64).unwrap();
        assert_eq!(vignette.width(), 64);
    }

    #[test]
    fn video_abimee_ou_absente() {
        let dossier = tempfile::tempdir().unwrap();
        let chemin = dossier.path().join("a.mp4");
        std::fs::write(&chemin, b"rien").unwrap();
        for chemin in [chemin, dossier.path().join("absente.mp4")] {
            let lecture = Lecture::ouvrir(chemin, 0.0, (160, 90), Cadrage::Entier);
            assert!(matches!(attendre(&lecture, 0.0), Etat::Illisible(_)));
        }
    }

    #[test]
    fn video_de_telephone_tournee_et_pixels_non_carres() {
        let json = serde_json::json!({
            "streams": [
                {"codec_type": "audio"},
                {"codec_type": "video", "width": 1920, "height": 1080,
                 "avg_frame_rate": "30000/1001", "r_frame_rate": "120/1", "duration": "4.5",
                 "side_data_list": [{"rotation": -90}]},
            ],
            "format": {"duration": "5.0"}
        });
        let infos = interpreter(&json).unwrap();
        assert_eq!((infos.largeur, infos.hauteur), (1080, 1920));
        assert!((infos.cadence - 29.97).abs() < 0.01);
        assert_eq!(infos.duree, Some(4.5));
        assert!(infos.couleurs_inconnues);

        let json = serde_json::json!({"streams": [
            {"codec_type": "video", "width": 720, "height": 576, "sample_aspect_ratio": "64:45",
             "avg_frame_rate": "0/0", "r_frame_rate": "25/1"}]});
        let infos = interpreter(&json).unwrap();
        assert_eq!((infos.largeur, infos.hauteur, infos.cadence), (1024, 576, 25.0));
        assert_eq!(infos.duree, None);
    }
}
