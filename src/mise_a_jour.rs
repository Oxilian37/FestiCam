//! Mise à jour de FestiCam depuis les publications GitHub du dépôt public.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

const DEPOT: &str = "Oxilian37/FestiCam";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const AGENT: &str = "FestiCam";

#[derive(Clone, Debug, PartialEq)]
pub enum Etat {
    AJour,
    Disponible { version: String, fichier: String, url: String },
    Telechargement { pourcent: u8 },
    Prete { chemin: PathBuf },
    Indisponible,
}

impl Etat {
    pub fn libelle_bouton(&self) -> &'static str {
        match self {
            Self::AJour | Self::Indisponible => "Mise à jour",
            Self::Disponible { .. } => "Mise à jour disponible",
            Self::Telechargement { .. } => "Téléchargement…",
            Self::Prete { .. } => "Redémarrer pour installer",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::AJour => "FestiCam est à jour.".into(),
            Self::Disponible { version, .. } => format!("Version {version} prête à installer."),
            Self::Telechargement { pourcent } => format!("Téléchargement… {pourcent} %"),
            Self::Prete { .. } => "Redémarrez FestiCam pour installer la mise à jour.".into(),
            Self::Indisponible => {
                "La vérification de mise à jour est impossible pour le moment.".into()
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

pub fn telecharger(fichier: String, url: String) -> Receiver<Etat> {
    let (envoi, reception) = mpsc::channel();
    thread::spawn(move || {
        let _ = envoi.send(Etat::Telechargement { pourcent: 0 });
        match telecharger_fichier(&fichier, &url, &envoi) {
            Ok(chemin) => {
                let _ = envoi.send(Etat::Prete { chemin });
            }
            Err(_) => {
                let _ = envoi.send(Etat::Indisponible);
            }
        }
    });
    reception
}

pub fn lancer_installateur(chemin: &Path) -> Result<(), String> {
    if !chemin.is_file() {
        return Err("Le fichier de mise à jour est introuvable.".into());
    }
    lancer(chemin).map_err(|erreur| format!("L’installateur n’a pas pu démarrer : {erreur}"))
}

/// Installe sans assistant, puis relance FestiCam une fois le programme actuel arrêté.
pub fn installer_et_relancer(chemin: &Path) -> Result<(), String> {
    if !chemin.is_file() {
        return Err("Le fichier de mise à jour est introuvable.".into());
    }
    let exe = std::env::current_exe()
        .map_err(|erreur| format!("Le programme actuel est introuvable : {erreur}"))?;
    lancer_relance(chemin, &exe, std::process::id())
        .map_err(|erreur| format!("L’installateur n’a pas pu démarrer : {erreur}"))
}

/// Vrai quand FestiCam tourne depuis l’installateur ou le paquet, avec l’APK à côté.
pub fn installation_officielle() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dossier| dossier.join("FestiCam-Camera.apk").is_file()))
        .unwrap_or(false)
}

fn interroger() -> Etat {
    match lire_derniere_publication() {
        Ok(None) => Etat::AJour,
        Ok(Some(publication)) => etat_depuis_publication(&publication, VERSION),
        Err(_) => Etat::Indisponible,
    }
}

fn lire_derniere_publication() -> Result<Option<Publication>, ()> {
    let url = format!("https://api.github.com/repos/{DEPOT}/releases/latest");
    let reponse = agent_court()
        .get(&url)
        .header("User-Agent", AGENT)
        .header("Accept", "application/vnd.github+json")
        .call();
    match reponse {
        Ok(mut reponse) => {
            let texte = reponse.body_mut().read_to_string().map_err(|_| ())?;
            serde_json::from_str(&texte).map(Some).map_err(|_| ())
        }
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(_) => Err(()),
    }
}

fn etat_depuis_publication(publication: &Publication, locale: &str) -> Etat {
    let distante = publication.tag_name.trim_start_matches('v');
    if !version_plus_recente(distante, locale) {
        return Etat::AJour;
    }
    match paquet_pour_systeme(&publication.assets) {
        Some(asset) => Etat::Disponible {
            version: distante.to_string(),
            fichier: asset.name.clone(),
            url: asset.browser_download_url.clone(),
        },
        None => Etat::Indisponible,
    }
}

fn telecharger_fichier(
    fichier: &str,
    url: &str,
    envoi: &mpsc::Sender<Etat>,
) -> Result<PathBuf, ()> {
    let dossier = dossier_telechargement().ok_or(())?;
    fs::create_dir_all(&dossier).map_err(|_| ())?;
    let destination = dossier.join(fichier);
    let temporaire = destination.with_extension("partiel");
    let reponse = agent_long()
        .get(url)
        .header("User-Agent", AGENT)
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(|_| ())?;
    let total = reponse
        .headers()
        .get("Content-Length")
        .and_then(|valeur| valeur.to_str().ok())
        .and_then(|valeur| valeur.parse::<u64>().ok())
        .unwrap_or(0);
    let mut lecteur = reponse.into_body().into_reader();
    let mut sortie = File::create(&temporaire).map_err(|_| ())?;
    let mut tampon = [0_u8; 64 * 1024];
    let mut recu = 0_u64;
    let mut dernier = 0_u8;
    loop {
        let n = lecteur.read(&mut tampon).map_err(|_| ())?;
        if n == 0 {
            break;
        }
        sortie.write_all(&tampon[..n]).map_err(|_| ())?;
        recu += n as u64;
        if total > 0 {
            let pourcent = recu.saturating_mul(100).checked_div(total).unwrap_or(0).min(100) as u8;
            if pourcent != dernier {
                dernier = pourcent;
                let _ = envoi.send(Etat::Telechargement { pourcent });
            }
        }
    }
    sortie.flush().map_err(|_| ())?;
    drop(sortie);
    fs::rename(&temporaire, &destination).map_err(|_| ())?;
    Ok(destination)
}

fn dossier_telechargement() -> Option<PathBuf> {
    Some(crate::preferences::dossier()?.join("mises-a-jour"))
}

fn agent_court() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into()
}

fn agent_long() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(600))).build().into()
}

fn version_plus_recente(distante: &str, locale: &str) -> bool {
    nombres(distante) > nombres(locale)
}

fn nombres(version: &str) -> [u64; 3] {
    let mut nombres = [0; 3];
    for (rang, partie) in version.split('.').take(3).enumerate() {
        nombres[rang] = partie.parse().unwrap_or(0);
    }
    nombres
}

fn paquet_pour_systeme(assets: &[Asset]) -> Option<&Asset> {
    #[cfg(windows)]
    {
        assets.iter().find(|asset| asset.name == "FestiCam-Installateur.exe")
    }
    #[cfg(target_os = "linux")]
    {
        assets
            .iter()
            .find(|asset| asset.name.starts_with("festicam_") && asset.name.ends_with("_amd64.deb"))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = assets;
        None
    }
}

fn lancer(chemin: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        Command::new(chemin).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let chemin = chemin.as_os_str();
        if Command::new("pkexec")
            .arg("apt-get")
            .arg("install")
            .arg("-y")
            .arg(chemin)
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
        Command::new("xdg-open").arg(chemin).spawn()?;
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = chemin;
        Err(std::io::Error::other("aucun installateur pour ce système"))
    }
}

fn lancer_relance(paquet: &Path, exe: &Path, pid: u32) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let script = format!(
            "while (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 200 }}; \
             Start-Process -FilePath '{}' -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -Wait; \
             Start-Process -FilePath '{}'",
            powershell(paquet),
            powershell(exe)
        );
        Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .spawn()?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let script = format!(
            "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; \
             pkexec apt-get install -y '{}' || true; \
             '{}' >/dev/null 2>&1 &",
            shell(paquet),
            shell(exe)
        );
        Command::new("sh").args(["-c", &script]).spawn()?;
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (paquet, exe, pid);
        Err(std::io::Error::other("aucun installateur pour ce système"))
    }
}

#[cfg(windows)]
fn powershell(chemin: &Path) -> String {
    chemin.display().to_string().replace('\'', "''")
}

#[cfg(target_os = "linux")]
fn shell(chemin: &Path) -> String {
    chemin.display().to_string().replace('\'', "'\\''")
}

#[derive(Debug, Deserialize)]
struct Publication {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libelles_des_etats() {
        assert_eq!(Etat::AJour.libelle_bouton(), "Mise à jour");
        assert_eq!(
            Etat::Disponible {
                version: "1.4".into(),
                fichier: "FestiCam-Installateur.exe".into(),
                url: "https://example.invalid/setup.exe".into(),
            }
            .libelle_bouton(),
            "Mise à jour disponible"
        );
        assert_eq!(
            Etat::Prete { chemin: PathBuf::from("setup.exe") }.libelle_bouton(),
            "Redémarrer pour installer"
        );
        assert_eq!(Etat::Telechargement { pourcent: 62 }.libelle_bouton(), "Téléchargement…");
        assert!(Etat::Indisponible.detail().contains("impossible"));
    }

    #[test]
    fn compare_les_versions() {
        assert!(version_plus_recente("0.1.2", "0.1.1"));
        assert!(version_plus_recente("0.2.0", "0.1.9"));
        assert!(!version_plus_recente("0.1.1", "0.1.1"));
        assert!(!version_plus_recente("0.1.0", "0.1.1"));
    }

    #[test]
    fn publication_sans_nouveaute_reste_a_jour() {
        let publication = Publication {
            tag_name: "v0.1.1".into(),
            assets: vec![Asset {
                name: "festicam_0.1.1_amd64.deb".into(),
                browser_download_url: "https://example.invalid/festicam.deb".into(),
            }],
        };
        assert_eq!(etat_depuis_publication(&publication, "0.1.1"), Etat::AJour);
    }

    #[test]
    fn publication_plus_recente_propose_le_paquet() {
        let publication = Publication {
            tag_name: "v0.1.2".into(),
            assets: vec![
                Asset {
                    name: "FestiCam-Installateur.exe".into(),
                    browser_download_url: "https://example.invalid/setup.exe".into(),
                },
                Asset {
                    name: "festicam_0.1.2_amd64.deb".into(),
                    browser_download_url: "https://example.invalid/festicam.deb".into(),
                },
            ],
        };
        match etat_depuis_publication(&publication, "0.1.1") {
            Etat::Disponible { version, fichier, .. } => {
                assert_eq!(version, "0.1.2");
                #[cfg(windows)]
                assert_eq!(fichier, "FestiCam-Installateur.exe");
                #[cfg(target_os = "linux")]
                assert_eq!(fichier, "festicam_0.1.2_amd64.deb");
            }
            autre => panic!("état inattendu : {autre:?}"),
        }
    }

    #[test]
    fn cargo_n_est_pas_une_installation_officielle() {
        // `cargo test` lance le binaire depuis target/, sans APK à côté.
        assert!(!installation_officielle());
    }
}
