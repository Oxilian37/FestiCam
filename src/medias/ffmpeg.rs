//! Lancement de FFmpeg et lecture du flux d'images qu'il produit.

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};

use super::{Format, Image};

/// La copie installée avec FestiCam passe avant celle du système.
fn chemin(programme: &str) -> PathBuf {
    let nom = format!("{programme}{}", std::env::consts::EXE_SUFFIX);
    if let Some(voisin) =
        std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(&nom)))
        && voisin.is_file()
    {
        return voisin;
    }
    // Une application macOS lancée depuis le Finder ne reçoit pas le PATH de Homebrew.
    for dossier in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let candidat = PathBuf::from(dossier).join(&nom);
        if cfg!(target_os = "macos") && candidat.is_file() {
            return candidat;
        }
    }
    nom.into()
}

pub fn commande(programme: &str) -> Command {
    let mut commande = Command::new(chemin(programme));
    commande.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const SANS_CONSOLE: u32 = 0x0800_0000;
        commande.creation_flags(SANS_CONSOLE);
    }
    commande.arg("-hide_banner");
    commande
}

/// Première ligne de `ffmpeg -version`, pour le contrôle de démarrage.
pub fn version() -> Result<String> {
    let sortie = commande("ffmpeg").arg("-version").output().context("FFmpeg introuvable")?;
    let texte = String::from_utf8_lossy(&sortie.stdout);
    Ok(texte.lines().next().unwrap_or_default().to_string())
}

/// Un FFmpeg en cours, arrêté dès que cette valeur disparaît.
pub struct Processus {
    enfant: Mutex<Child>,
    erreurs: Arc<Mutex<String>>,
}

impl Processus {
    pub fn lancer(commande: &mut Command) -> Result<(Arc<Self>, std::process::ChildStdout)> {
        let mut enfant = commande.spawn().context("FFmpeg introuvable")?;
        let sortie = enfant.stdout.take().context("sortie de FFmpeg")?;
        let mut journal = enfant.stderr.take().context("journal de FFmpeg")?;
        let erreurs = Arc::new(Mutex::new(String::new()));
        let copie = erreurs.clone();
        std::thread::spawn(move || {
            let mut morceau = [0; 1024];
            while let Ok(lus @ 1..) = journal.read(&mut morceau) {
                let mut texte = copie.lock().unwrap();
                if texte.len() < 8192 {
                    texte.push_str(&String::from_utf8_lossy(&morceau[..lus]));
                }
            }
        });
        Ok((Arc::new(Self { enfant: Mutex::new(enfant), erreurs }), sortie))
    }

    pub fn arreter(&self) {
        let _ = self.enfant.lock().unwrap().kill();
    }

    /// Attend la fin et renvoie ce que FFmpeg a signalé.
    pub fn terminer(&self) -> String {
        let _ = self.enfant.lock().unwrap().wait();
        self.erreurs.lock().unwrap().trim().to_string()
    }
}

impl Drop for Processus {
    fn drop(&mut self) {
        self.arreter();
        let _ = self.enfant.lock().unwrap().wait();
    }
}

/// Lecteur du format YUV4MPEG2, qui annonce lui-même la taille de l'image.
pub struct FluxImages<R> {
    lecteur: BufReader<R>,
    pub largeur: u32,
    pub hauteur: u32,
}

/// Arguments de sortie correspondants.
pub const SORTIE_IMAGES: &[&str] = &["-f", "yuv4mpegpipe", "-"];

impl<R: Read> FluxImages<R> {
    pub fn ouvrir(source: R) -> Result<Self> {
        let mut lecteur = BufReader::with_capacity(1 << 20, source);
        let entete = ligne(&mut lecteur)?;
        let mut champs = entete.split(' ');
        if champs.next() != Some("YUV4MPEG2") {
            bail!("flux vidéo illisible");
        }
        let (mut largeur, mut hauteur) = (0, 0);
        for champ in champs {
            match champ.split_at_checked(1) {
                Some(("W", valeur)) => largeur = valeur.parse()?,
                Some(("H", valeur)) => hauteur = valeur.parse()?,
                _ => {}
            }
        }
        if largeur == 0 || hauteur == 0 || largeur % 2 != 0 || hauteur % 2 != 0 {
            bail!("taille d’image inattendue : {largeur}×{hauteur}");
        }
        Ok(Self { lecteur, largeur, hauteur })
    }

    /// Image suivante, ou `None` à la fin du flux. Réutilise la mémoire fournie.
    pub fn suivante(&mut self, mut octets: Vec<u8>) -> Result<Option<Image>> {
        if self.lecteur.fill_buf()?.is_empty() {
            return Ok(None);
        }
        if !ligne(&mut self.lecteur)?.starts_with("FRAME") {
            bail!("flux vidéo interrompu");
        }
        octets.resize((self.largeur * self.hauteur) as usize * 3 / 2, 0);
        // Une image incomplète en fin de flux n'est pas montrée.
        if self.lecteur.read_exact(&mut octets).is_err() {
            return Ok(None);
        }
        Ok(Some(Image {
            largeur: self.largeur,
            hauteur: self.hauteur,
            format: Format::Yuv420,
            octets,
        }))
    }
}

fn ligne(lecteur: &mut impl BufRead) -> Result<String> {
    let mut octets = Vec::new();
    lecteur.take(1024).read_until(b'\n', &mut octets)?;
    if octets.pop() != Some(b'\n') {
        bail!("flux vidéo vide");
    }
    Ok(String::from_utf8_lossy(&octets).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flux_y4m() {
        let mut flux = b"YUV4MPEG2 W4 H2 F30:1 Ip A1:1 C420mpeg2\nFRAME\n".to_vec();
        flux.extend([1; 12]);
        flux.extend(b"FRAME\n");
        flux.extend([2; 12]);
        flux.extend(b"FRAME\nincomplet");
        let mut images = FluxImages::ouvrir(flux.as_slice()).unwrap();
        assert_eq!((images.largeur, images.hauteur), (4, 2));
        assert_eq!(images.suivante(Vec::new()).unwrap().unwrap().octets, [1; 12]);
        assert_eq!(images.suivante(vec![9; 99]).unwrap().unwrap().octets, [2; 12]);
        assert!(images.suivante(Vec::new()).unwrap().is_none());
        assert!(FluxImages::ouvrir(b"".as_slice()).is_err());
        assert!(FluxImages::ouvrir(b"YUV4MPEG2 W3 H2\n".as_slice()).is_err());
    }
}
