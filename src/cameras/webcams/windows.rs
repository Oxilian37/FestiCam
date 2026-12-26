//! Webcams DirectShow, énumérées par FFmpeg.

use super::{Mode, meilleur_mode};
use crate::cameras::Camera;
use crate::medias::ffmpeg;

fn journal(arguments: &[&str]) -> String {
    match ffmpeg::commande("ffmpeg").args(arguments).output() {
        Ok(sortie) => String::from_utf8_lossy(&sortie.stderr).into_owned(),
        Err(erreur) => {
            log::warn!("FFmpeg : {erreur}");
            String::new()
        }
    }
}

pub fn enumerer() -> Vec<Camera> {
    interpreter_liste(&journal(&["-list_devices", "true", "-f", "dshow", "-i", "dummy"]))
}

fn interpreter_liste(journal: &str) -> Vec<Camera> {
    let mut cameras = Vec::new();
    let mut nom: Option<String> = None;
    for ligne in journal.lines() {
        // Chaque ligne commence par « [dshow @ adresse] ».
        let texte = ligne.split_once("] ").map_or(ligne, |(_, reste)| reste).trim();
        if let Some(acces) =
            texte.strip_prefix("Alternative name \"").and_then(|t| t.strip_suffix('"'))
        {
            if let Some(nom_systeme) = nom.take() {
                let id = identifiant(acces);
                cameras.push(Camera { id, nom_systeme, acces: acces.to_string() });
            }
        } else if texte.starts_with('"') {
            nom = texte
                .rsplit_once("\" (")
                .filter(|(_, genre)| genre.contains("video"))
                .map(|(nom, _)| nom[1..].to_string());
        }
    }
    cameras
}

/// `@device_pnp_\\?\usb#vid_046d&pid_0825&mi_00#7&2a5b&0&0000#{…}\global` devient
/// `usb#vid_046d&pid_0825&mi_00@7&2a5b&0&0000`.
fn identifiant(acces: &str) -> String {
    let Some(chemin) = acces.strip_prefix(r"@device_pnp_\\?\") else {
        return acces.replace('@', "");
    };
    let mut morceaux = chemin.splitn(4, '#');
    match (morceaux.next(), morceaux.next(), morceaux.next()) {
        (Some(bus), Some(materiel), Some(instance)) => {
            format!("{bus}#{materiel}@{instance}").to_lowercase()
        }
        _ => chemin.replace('@', ""),
    }
}

pub fn arguments(acces: &str) -> Vec<Vec<String>> {
    let entree = format!("video={acces}");
    let options = journal(&["-list_options", "true", "-f", "dshow", "-i", &entree]);
    let base = |options: &[String]| {
        let mut arguments = vec!["-f".to_string(), "dshow".into()];
        arguments.extend(["-rtbufsize".to_string(), "128M".into()]);
        arguments.extend_from_slice(options);
        arguments.extend(["-i".to_string(), entree.clone()]);
        arguments
    };
    let mut essais = Vec::new();
    if let Some(mode) = meilleur_mode(&interpreter_modes(&options)) {
        log::info!("{acces} : {mode:?}");
        essais.push(base(&[
            if mode.compresse { "-vcodec" } else { "-pixel_format" }.to_string(),
            mode.format.clone(),
            "-video_size".into(),
            format!("{}x{}", mode.largeur, mode.hauteur),
            "-framerate".into(),
            mode.cadence.to_string(),
        ]));
    }
    essais.push(base(&[]));
    essais
}

fn interpreter_modes(journal: &str) -> Vec<Mode> {
    let mut modes: Vec<Mode> = Vec::new();
    for ligne in journal.lines() {
        let texte = ligne.split_once("] ").map_or(ligne, |(_, reste)| reste).trim();
        // « vcodec=mjpeg  min s=1280x720 fps=5 max s=1280x720 fps=30 »
        let Some((format, bornes)) = texte.split_once(" min ") else { continue };
        let Some((_, maximum)) = bornes.split_once(" max ") else { continue };
        let Some((genre, nom)) = format.trim().split_once('=') else { continue };
        let champ = |cle: &str| maximum.split_whitespace().find_map(|mot| mot.strip_prefix(cle));
        let taille = champ("s=").and_then(|t| t.split_once('x'));
        let (Some((largeur, hauteur)), Some(cadence)) = (taille, champ("fps=")) else { continue };
        let (Ok(largeur), Ok(hauteur), Ok(cadence)) =
            (largeur.parse(), hauteur.parse(), cadence.parse())
        else {
            continue;
        };
        let compresse = genre == "vcodec";
        let mode = Mode { format: nom.to_string(), compresse, largeur, hauteur, cadence };
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    modes
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTE: &str = r#"
[dshow @ 000001d2] "Webcam intégrée" (video)
[dshow @ 000001d2]   Alternative name "@device_pnp_\\?\usb#vid_04F2&pid_b6d9&mi_00#6&2f3a&0&0000#{65e8773d-8f56-11d0-a3b9-00a0c9223196}\global"
[dshow @ 000001d2] "OBS Virtual Camera" (none)
[dshow @ 000001d2]   Alternative name "@device_sw_{860BB310-5D01-11D0-BD3B-00A0C911CE86}\{A3FCE0F5-3493-419F-958A-ABA1250EC20B}"
[dshow @ 000001d2] "Logiciel (HD)" (video)
[dshow @ 000001d2]   Alternative name "@device_sw_{860BB310}\{A1}"
[dshow @ 000001d2] "Microphone (HD Webcam)" (audio)
[dshow @ 000001d2]   Alternative name "@device_cm_{33D9A762-90C8-11D0-BD43-00A0C911CE86}\wave_{1}"
[in#0 @ 000001d2] Error opening input: Immediate exit requested
"#;

    #[test]
    fn liste_des_webcams() {
        let cameras = interpreter_liste(LISTE);
        assert_eq!(cameras.len(), 2, "{cameras:#?}");
        assert_eq!(cameras[0].nom_systeme, "Webcam intégrée");
        assert_eq!(cameras[0].id, "usb#vid_04f2&pid_b6d9&mi_00@6&2f3a&0&0000");
        assert!(cameras[0].acces.starts_with(r"@device_pnp_\\?\usb#vid_04F2"));
        assert_eq!(cameras[1].nom_systeme, "Logiciel (HD)");
        assert!(!cameras[1].id.contains('@'));
    }

    #[test]
    fn modes_proposes() {
        let modes = interpreter_modes(
            "[dshow @ 01] DirectShow video device options (from video devices)\n\
             [dshow @ 01]  Pin \"Capture\" (alternative pin name \"0\")\n\
             [dshow @ 01]   pixel_format=yuyv422  min s=640x480 fps=5 max s=640x480 fps=30\n\
             [dshow @ 01]   pixel_format=yuyv422  min s=640x480 fps=5 max s=640x480 fps=30 (tv, bt470bg/bt709/unknown, topleft)\n\
             [dshow @ 01]   vcodec=mjpeg  min s=1920x1080 fps=5 max s=1920x1080 fps=30.0003\n",
        );
        assert_eq!(modes.len(), 2);
        let mode = meilleur_mode(&modes).unwrap();
        assert_eq!((mode.format.as_str(), mode.largeur, mode.compresse), ("mjpeg", 1920, true));
    }
}
