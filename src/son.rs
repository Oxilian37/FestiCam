//! Son des vidéos : décodé par FFmpeg, mélangé et envoyé à la sortie choisie dans Paramètres.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};

use crate::medias::ffmpeg::{self, Processus};

/// Écart toléré entre le son et l'image avant de les recaler.
const ECART_MAX: f64 = 0.12;
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(3);

/// Une sortie de son proposée dans Paramètres.
#[derive(Clone, Debug, PartialEq)]
pub struct SortieSon {
    pub id: String,
    pub nom: String,
}

pub fn sorties() -> Vec<SortieSon> {
    let Ok(appareils) = cpal::default_host().output_devices() else { return Vec::new() };
    let mut sorties: Vec<SortieSon> = Vec::new();
    for appareil in appareils {
        let (Ok(id), Ok(description)) = (appareil.id(), appareil.description()) else { continue };
        let sortie = SortieSon { id: id.to_string(), nom: description.name().to_string() };
        if !sorties.iter().any(|s| s.id == sortie.id) {
            sorties.push(sortie);
        }
    }
    sorties
}

/// Son d'une vidéo, en stéréo entrelacée à la cadence de la sortie.
struct Piste {
    echantillons: VecDeque<f32>,
    /// Instants déjà joués depuis le départ de la vidéo, en trames.
    joues: u64,
    actif: bool,
    volume: f32,
    volume_voulu: f32,
}

type Pistes = Arc<Mutex<HashMap<u64, Arc<Mutex<Piste>>>>>;

struct Flux {
    _flux: cpal::Stream,
    cadence: u32,
    perdu: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Son {
    choix: Option<String>,
    flux: Option<Flux>,
    dernier_essai: Option<Instant>,
    pistes: Pistes,
    /// Dernier problème, affiché une fois dans l'éditeur.
    probleme: Option<String>,
    signale: Option<String>,
}

impl Son {
    /// `None` : sortie par défaut du système.
    pub fn choisir(&mut self, choix: Option<String>) {
        if choix != self.choix {
            self.choix = choix;
            self.fermer();
            self.dernier_essai = None;
            self.signale = None;
        }
    }

    fn fermer(&mut self) {
        self.flux = None;
        self.pistes.lock().unwrap().clear();
    }

    pub fn probleme(&mut self) -> Option<String> {
        self.probleme.take()
    }

    /// Commence à décoder le son d'une vidéo, un peu avant qu'elle soit montrée.
    pub fn preparer(&mut self, vue: u64, chemin: &Path, depart: f64) {
        if self.flux.as_ref().is_some_and(|f| f.perdu.load(Ordering::Relaxed)) {
            self.fermer();
        }
        if self.pistes.lock().unwrap().contains_key(&vue) {
            return;
        }
        if self.flux.is_none() {
            if self.dernier_essai.is_some_and(|t| t.elapsed() < DELAI_NOUVEL_ESSAI) {
                return;
            }
            self.dernier_essai = Some(Instant::now());
            match self.ouvrir() {
                Ok(flux) => self.flux = Some(flux),
                Err(erreur) => {
                    let message = format!("Son des vidéos indisponible : {erreur:#}.");
                    if self.signale.as_ref() != Some(&message) {
                        log::warn!("{message}");
                        self.signale = Some(message.clone());
                        self.probleme = Some(message);
                    }
                    return;
                }
            }
        }
        let cadence = self.flux.as_ref().expect("ouvert juste au-dessus").cadence;
        let piste = Arc::new(Mutex::new(Piste {
            echantillons: VecDeque::new(),
            joues: 0,
            actif: false,
            volume: 0.0,
            volume_voulu: 0.0,
        }));
        let faible = Arc::downgrade(&piste);
        self.pistes.lock().unwrap().insert(vue, piste);
        let chemin = chemin.to_path_buf();
        std::thread::spawn(move || {
            if let Err(erreur) = decoder(&chemin, depart, cadence, &faible) {
                log::warn!("son de {} : {erreur:#}", chemin.display());
            }
        });
    }

    /// Règle le volume et garde le son calé sur l'image. `temps` : secondes depuis le départ.
    pub fn jouer(&self, vue: u64, temps: f64, volume: f32) {
        let Some(flux) = &self.flux else { return };
        let Some(piste) = self.pistes.lock().unwrap().get(&vue).cloned() else { return };
        let mut piste = piste.lock().unwrap();
        piste.volume_voulu = volume;
        piste.actif = true;
        piste.recaler(temps, flux.cadence);
    }

    /// Tait toutes les pistes qui ne sont pas citées.
    pub fn taire_sauf(&self, vues: &[u64]) {
        for (vue, piste) in self.pistes.lock().unwrap().iter() {
            if !vues.contains(vue) {
                piste.lock().unwrap().actif = false;
            }
        }
    }

    pub fn conserver(&self, vues: &[u64]) {
        self.pistes.lock().unwrap().retain(|vue, _| vues.contains(vue));
    }

    fn ouvrir(&mut self) -> Result<Flux> {
        let hote = cpal::default_host();
        let choisie = self.choix.as_ref().and_then(|id| hote.device_by_id(&id.parse().ok()?));
        if self.choix.is_some() && choisie.is_none() {
            let message =
                "La sortie de son choisie est absente : le son passe par celle du système.";
            self.probleme = Some(message.into());
        }
        let appareil = choisie
            .or_else(|| hote.default_output_device())
            .context("aucune sortie de son sur cet ordinateur")?;
        let config = appareil.default_output_config().context("sortie de son inutilisable")?;
        let cadence = config.sample_rate();
        let perdu = Arc::new(AtomicBool::new(false));
        let (pistes, signal) = (self.pistes.clone(), perdu.clone());
        let flux = match config.sample_format() {
            SampleFormat::F32 => construire::<f32>(&appareil, config.into(), pistes, signal),
            SampleFormat::I32 => construire::<i32>(&appareil, config.into(), pistes, signal),
            SampleFormat::I16 => construire::<i16>(&appareil, config.into(), pistes, signal),
            SampleFormat::U8 => construire::<u8>(&appareil, config.into(), pistes, signal),
            format => anyhow::bail!("format de son inconnu ({format})"),
        }?;
        flux.play().context("sortie de son occupée")?;
        Ok(Flux { _flux: flux, cadence, perdu })
    }
}

fn construire<T: SizedSample + FromSample<f32>>(
    appareil: &cpal::Device,
    config: cpal::StreamConfig,
    pistes: Pistes,
    perdu: Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    let canaux = usize::from(config.channels);
    let mut melange = Vec::new();
    appareil
        .build_output_stream(
            config,
            move |sortie: &mut [T], _: &cpal::OutputCallbackInfo| {
                melange.clear();
                melange.resize(sortie.len() / canaux * 2, 0.0);
                for piste in pistes.lock().unwrap().values() {
                    piste.lock().unwrap().ajouter(&mut melange);
                }
                repartir(&melange, sortie, canaux);
            },
            move |erreur| {
                log::warn!("sortie de son : {erreur}");
                if !matches!(erreur.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                    perdu.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .context("sortie de son inutilisable")
}

fn repartir<T: SizedSample + FromSample<f32>>(stereo: &[f32], sortie: &mut [T], canaux: usize) {
    for (trame, paire) in sortie.chunks_mut(canaux).zip(stereo.chunks_exact(2)) {
        for (canal, valeur) in trame.iter_mut().enumerate() {
            let niveau = match (canaux, canal) {
                (1, _) => (paire[0] + paire[1]) / 2.0,
                (_, 0 | 1) => paire[canal],
                _ => 0.0,
            };
            *valeur = T::from_sample(niveau.clamp(-1.0, 1.0));
        }
    }
}

impl Piste {
    fn ajouter(&mut self, melange: &mut [f32]) {
        if !self.actif {
            return;
        }
        // Le volume rejoint sa cible en quelques millisecondes, pour éviter les claquements.
        for trame in melange.chunks_exact_mut(2) {
            self.volume += (self.volume_voulu - self.volume).clamp(-0.002, 0.002);
            let (Some(gauche), Some(droite)) =
                (self.echantillons.pop_front(), self.echantillons.pop_front())
            else {
                return;
            };
            trame[0] += gauche * self.volume;
            trame[1] += droite * self.volume;
            self.joues += 1;
        }
    }

    /// Saute du son s'il est en retard sur l'image, le retient s'il est en avance.
    fn recaler(&mut self, temps: f64, cadence: u32) {
        let ecart = temps - self.joues as f64 / f64::from(cadence);
        if ecart > ECART_MAX {
            let trames = ((ecart * f64::from(cadence)) as usize).min(self.echantillons.len() / 2);
            self.echantillons.drain(..trames * 2);
            self.joues += trames as u64;
        } else if ecart < -ECART_MAX {
            self.actif = false;
        }
    }
}

fn decoder(chemin: &PathBuf, depart: f64, cadence: u32, piste: &Weak<Mutex<Piste>>) -> Result<()> {
    let mut commande = ffmpeg::commande("ffmpeg");
    commande.args(["-loglevel", "error", "-nostdin", "-ss", &depart.to_string(), "-i"]);
    commande.arg(chemin).args(["-map", "0:a:0?", "-vn", "-ac", "2", "-ar", &cadence.to_string()]);
    commande.args(["-f", "f32le", "-"]);
    let (_processus, mut flux) = Processus::lancer(&mut commande)?;
    let mut octets = vec![0; 8 * 2048];
    let mut pleins = 0;
    loop {
        let lus = flux.read(&mut octets[pleins..])?;
        if lus == 0 {
            return Ok(());
        }
        pleins += lus;
        let entiers = pleins / 8 * 8;
        let valeurs: Vec<f32> = octets[..entiers]
            .chunks_exact(4)
            .map(|o| f32::from_le_bytes([o[0], o[1], o[2], o[3]]))
            .collect();
        octets.copy_within(entiers..pleins, 0);
        pleins -= entiers;
        // Une seconde d'avance suffit.
        loop {
            let Some(piste) = piste.upgrade() else { return Ok(()) };
            let mut piste = piste.lock().unwrap();
            if piste.echantillons.len() < cadence as usize * 2 {
                piste.echantillons.extend(valeurs);
                break;
            }
            drop(piste);
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piste(trames: usize) -> Piste {
        Piste {
            echantillons: vec![0.5; trames * 2].into(),
            joues: 0,
            actif: true,
            volume: 1.0,
            volume_voulu: 1.0,
        }
    }

    #[test]
    fn son_en_retard_saute_et_en_avance_attend() {
        let mut p = piste(48_000);
        p.recaler(0.05, 48_000);
        assert_eq!(p.joues, 0, "petit écart toléré");
        p.recaler(0.5, 48_000);
        assert_eq!((p.joues, p.echantillons.len()), (24_000, 48_000));
        p.recaler(0.1, 48_000);
        assert!(!p.actif, "le son attend l'image");
        let mut melange = [0.0; 8];
        p.ajouter(&mut melange);
        assert_eq!((melange, p.joues), ([0.0; 8], 24_000));
    }

    #[test]
    fn melange_et_repartition_des_canaux() {
        let mut melange = [0.0; 8];
        piste(2).ajouter(&mut melange);
        piste(4).ajouter(&mut melange);
        assert_eq!(melange, [1.0, 1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.5]);
        let mut six = [9.0f32; 12];
        repartir(&[0.1, 0.2, 0.3, 0.4], &mut six, 6);
        assert_eq!(six, [0.1, 0.2, 0.0, 0.0, 0.0, 0.0, 0.3, 0.4, 0.0, 0.0, 0.0, 0.0]);
        let mut mono = [0.0f32; 2];
        repartir(&[1.0, 0.0, 0.5, 0.5], &mut mono, 1);
        assert_eq!(mono, [0.5, 0.5]);
    }

    #[test]
    fn decodage_du_son_d_une_video() {
        let dossier = tempfile::tempdir().unwrap();
        let chemin = dossier.path().join("son.wav");
        let sortie = ffmpeg::commande("ffmpeg")
            .args(["-f", "lavfi", "-i", "sine=f=440:d=0.5"])
            .arg(&chemin)
            .output()
            .unwrap();
        assert!(sortie.status.success());
        let piste = Arc::new(Mutex::new(piste(0)));
        decoder(&chemin, 0.0, 48_000, &Arc::downgrade(&piste)).unwrap();
        let echantillons = &piste.lock().unwrap().echantillons;
        assert_eq!(echantillons.len(), 48_000);
        assert!(echantillons.iter().any(|v| v.abs() > 0.05));
    }
}
