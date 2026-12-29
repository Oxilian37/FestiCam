//! Photomaton : un téléphone USB dont un dossier est recopié vers l'ordinateur.

use std::collections::BTreeSet;
use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::dossier::{self, Genre};
use crate::preferences;

#[cfg(windows)]
const PROGRAMME_ADB: &str = "adb.exe";
#[cfg(not(windows))]
const PROGRAMME_ADB: &str = "adb";

pub const DOSSIER_TELEPHONE_DEFAUT: &str = "DCIM/Camera";
pub const DOSSIERS_TELEPHONE: &[&str] =
    &["DCIM/Camera", "DCIM", "Pictures", "Pictures/FestiCam", "Download"];

/// Un Photomaton rangé dans les réglages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fiche {
    pub id: String,
    pub telephone: String,
    pub nom: String,
    pub dossier_telephone: String,
    pub destination: PathBuf,
}

/// État d'une surveillance en cours.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Etat {
    pub actif: bool,
    pub recus: usize,
    pub message: Option<String>,
}

pub enum Evenement {
    Fichier { id: String },
    Arrete { id: String, raison: String },
}

pub struct Surveillance {
    arret: Arc<AtomicBool>,
}

impl Surveillance {
    pub fn lancer(
        fiche: Fiche,
        presents: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
        evenements: Sender<Evenement>,
    ) -> Self {
        let arret = Arc::new(AtomicBool::new(false));
        let drapeau = arret.clone();
        thread::Builder::new()
            .name(format!("photomaton-{}", fiche.nom))
            .spawn(move || veiller(fiche, presents, evenements, drapeau))
            .expect("fil Photomaton");
        Self { arret }
    }

    pub fn arreter(&self) {
        self.arret.store(true, Ordering::SeqCst);
    }
}

impl Drop for Surveillance {
    fn drop(&mut self) {
        self.arreter();
    }
}

fn veiller(
    fiche: Fiche,
    presents: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    evenements: Sender<Evenement>,
    arret: Arc<AtomicBool>,
) {
    let mut connus = fichiers_locaux(&fiche.destination);
    while !arret.load(Ordering::SeqCst) {
        if !presents().iter().any(|id| id == &fiche.telephone) {
            let _ = evenements.send(Evenement::Arrete {
                id: fiche.id.clone(),
                raison: "Le téléphone a été débranché : la surveillance s’est arrêtée.".into(),
            });
            return;
        }
        match copier_nouveaux(&fiche, &mut connus) {
            Ok(ajoutes) => {
                for _ in 0..ajoutes {
                    let _ = evenements.send(Evenement::Fichier { id: fiche.id.clone() });
                }
            }
            Err(erreur) => {
                log::warn!("Photomaton {} : {erreur}", fiche.nom);
            }
        }
        for _ in 0..10 {
            if arret.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
}

fn copier_nouveaux(fiche: &Fiche, connus: &mut BTreeSet<String>) -> Result<usize, String> {
    std::fs::create_dir_all(&fiche.destination).map_err(|e| e.to_string())?;
    let distant = chemin_telephone(&fiche.dossier_telephone);
    let entrees = lister_dossier(&fiche.telephone, &distant)?;
    let mut ajoutes = 0;
    for nom in entrees {
        if nom.ends_with('/') {
            continue;
        }
        if !nom_media(&nom) || connus.contains(&nom) {
            continue;
        }
        let local = fiche.destination.join(&nom);
        let source = format!("{distant}/{nom}");
        tirer_fichier(&fiche.telephone, &source, &local)?;
        connus.insert(nom);
        ajoutes += 1;
    }
    Ok(ajoutes)
}

pub fn serie(id: &str) -> &str {
    id.strip_prefix("android:").unwrap_or(id).split(':').next().unwrap_or(id)
}

fn chercher_adb() -> Option<PathBuf> {
    let impose = env::var_os("FESTICAM_ADB").map(PathBuf::from);
    let voisins = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .into_iter()
        .flat_map(|d| [d.join(PROGRAMME_ADB), d.join("adb").join(PROGRAMME_ADB)]);
    let dans_path: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join(PROGRAMME_ADB))
        .collect();
    impose.into_iter().chain(voisins).chain(dans_path).find(|p| p.is_file())
}

fn commande_adb() -> Result<Command, String> {
    let chemin = chercher_adb().ok_or_else(|| "adb est introuvable".to_string())?;
    let mut commande = Command::new(chemin);
    commande.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        commande.creation_flags(0x0800_0000);
    }
    Ok(commande)
}

pub fn lister_dossier(telephone: &str, chemin: &str) -> Result<Vec<String>, String> {
    let mut commande = commande_adb()?;
    let sortie = commande
        .args(["-s", serie(telephone), "shell", "ls", "-p", chemin])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if !sortie.status.success() {
        return Err(String::from_utf8_lossy(&sortie.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&sortie.stdout)
        .lines()
        .map(str::trim)
        .filter(|ligne| !ligne.is_empty())
        .map(ToOwned::to_owned)
        .collect())
}

pub fn tirer_fichier(telephone: &str, distant: &str, local: &Path) -> Result<(), String> {
    let mut commande = commande_adb()?;
    let sortie = commande
        .args(["-s", serie(telephone), "pull", distant, &local.to_string_lossy()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if sortie.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&sortie.stderr).trim().to_string())
    }
}

pub fn lister_dossiers_telephone(telephone: &str) -> Vec<String> {
    let mut dossiers = DOSSIERS_TELEPHONE.iter().map(|d| (*d).to_string()).collect::<Vec<_>>();
    if let Ok(entrees) = lister_dossier(telephone, "/sdcard") {
        for nom in entrees {
            if let Some(dossier) = nom.strip_suffix('/')
                && !dossier.starts_with('.')
                && !dossiers.iter().any(|d| d == dossier)
            {
                dossiers.push(dossier.to_string());
            }
        }
    }
    dossiers
}

pub fn chemin_telephone(dossier: &str) -> String {
    let dossier = dossier.trim().trim_matches('/');
    if dossier.starts_with("sdcard/") || dossier.starts_with("/sdcard/") {
        format!("/{}", dossier.trim_start_matches('/'))
    } else {
        format!("/sdcard/{dossier}")
    }
}

pub fn nom_media(nom: &str) -> bool {
    if nom.starts_with('.') {
        return false;
    }
    let chemin = Path::new(nom);
    matches!(dossier::genre(chemin), Some(Genre::Image | Genre::Video))
}

fn fichiers_locaux(dossier: &Path) -> BTreeSet<String> {
    let Ok(liste) = dossier::lister(dossier, crate::modele::Ordre::Nom) else {
        return BTreeSet::new();
    };
    liste.into_iter().map(|f| f.nom).collect()
}

pub fn destination_defaut(nom: &str) -> PathBuf {
    let racine = preferences::dossier().unwrap_or_else(|| PathBuf::from("FestiCam"));
    racine.join("Photomaton").join(nettoyer_nom(nom))
}

pub fn dossier_photos_defaut(nom: &str) -> PathBuf {
    let racine = preferences::dossier().unwrap_or_else(|| PathBuf::from("FestiCam"));
    racine.join("Photos").join(nettoyer_nom(nom))
}

fn nettoyer_nom(nom: &str) -> String {
    let propre: String = nom
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if propre.is_empty() { "telephone".into() } else { propre }
}

/// Tire les photos du mode Photo restées sur le téléphone.
pub fn tirer_photos(telephone: &festicam_telephones::Telephone) -> usize {
    let dossier_tel = lire_dossier_photos(&telephone.id)
        .unwrap_or_else(|| "Android/data/fr.festicam.camera/files/photos".into());
    let destination = dossier_photos_defaut(&telephone.nom);
    let fiche = Fiche {
        id: format!("photos-{}", telephone.id),
        telephone: telephone.id.clone(),
        nom: telephone.nom.clone(),
        dossier_telephone: dossier_tel,
        destination,
    };
    let mut connus = fichiers_locaux(&fiche.destination);
    copier_nouveaux(&fiche, &mut connus).unwrap_or(0)
}

fn lire_dossier_photos(id: &str) -> Option<String> {
    let tmp = std::env::temp_dir().join(format!("festicam-dossier-photos-{id}"));
    for distant in [
        "/sdcard/FestiCam/dossier-photos.txt",
        "/sdcard/Android/data/fr.festicam.camera/files/dossier-photos.txt",
    ] {
        if tirer_fichier(id, distant, &tmp).is_err() {
            continue;
        }
        let Ok(texte) = std::fs::read_to_string(&tmp) else {
            continue;
        };
        let _ = std::fs::remove_file(&tmp);
        let dossier = texte.trim();
        if !dossier.is_empty() {
            return Some(dossier.to_string());
        }
    }
    None
}

pub fn canal() -> (Sender<Evenement>, Receiver<Evenement>) {
    mpsc::channel()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemin_telephone_ajoute_sdcard() {
        assert_eq!(chemin_telephone("DCIM/Camera"), "/sdcard/DCIM/Camera");
        assert_eq!(chemin_telephone("/sdcard/Pictures"), "/sdcard/Pictures");
    }

    #[test]
    fn seuls_les_medias_sont_retenus() {
        assert!(nom_media("IMG_001.jpg"));
        assert!(nom_media("clip.MP4"));
        assert!(!nom_media("notes.txt"));
        assert!(!nom_media(".cache.jpg"));
    }
}
