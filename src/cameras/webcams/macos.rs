//! Webcams AVFoundation. L'identifiant unique vient de `system_profiler` ; FFmpeg ouvre la caméra
//! par son rang dans la liste.

use std::process::Command;

use crate::cameras::Camera;
use crate::medias::ffmpeg;

pub fn enumerer() -> Vec<Camera> {
    let liste = ffmpeg::commande("ffmpeg")
        .args(["-f", "avfoundation", "-list_devices", "true", "-i", ""])
        .output()
        .map(|sortie| String::from_utf8_lossy(&sortie.stderr).into_owned())
        .unwrap_or_default();
    let materiel = Command::new("system_profiler")
        .args(["SPCameraDataType", "-json"])
        .output()
        .ok()
        .and_then(|sortie| serde_json::from_slice(&sortie.stdout).ok())
        .unwrap_or_default();
    associer(&liste, &materiel)
}

fn associer(liste: &str, materiel: &serde_json::Value) -> Vec<Camera> {
    let mut identifiants: Vec<(String, String)> = materiel["SPCameraDataType"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            Some((c["_name"].as_str()?.to_string(), c["spcamera_unique-id"].as_str()?.to_string()))
        })
        .collect();
    let mut cameras = Vec::new();
    let mut section_video = false;
    for ligne in liste.lines() {
        let texte = ligne.split_once("] ").map_or(ligne, |(_, reste)| reste).trim();
        if texte.ends_with("devices:") {
            section_video = texte.contains("video");
            continue;
        }
        let Some((rang, nom)) = texte.strip_prefix('[').and_then(|t| t.split_once("] ")) else {
            continue;
        };
        if !section_video || rang.parse::<u32>().is_err() || nom.starts_with("Capture screen") {
            continue;
        }
        let id = match identifiants.iter().position(|(n, _)| n == nom) {
            Some(position) => format!("mac:{}", identifiants.remove(position).1),
            None => format!("mac:{nom}"),
        };
        cameras.push(Camera { id, nom_systeme: nom.to_string(), acces: rang.to_string() });
    }
    cameras
}

pub fn arguments(acces: &str) -> Vec<Vec<String>> {
    ["1920x1080", "1280x720", "640x480"]
        .iter()
        .map(|taille| {
            ["-f", "avfoundation", "-framerate", "30", "-video_size", taille, "-i", acces]
                .iter()
                .map(|argument| argument.to_string())
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rang_ffmpeg_et_identifiant_unique() {
        let liste = "[AVFoundation indev @ 0x7f8] AVFoundation video devices:\n\
                     [AVFoundation indev @ 0x7f8] [0] FaceTime HD Camera\n\
                     [AVFoundation indev @ 0x7f8] [1] USB Camera\n\
                     [AVFoundation indev @ 0x7f8] [2] Capture screen 0\n\
                     [AVFoundation indev @ 0x7f8] AVFoundation audio devices:\n\
                     [AVFoundation indev @ 0x7f8] [0] MacBook Pro Microphone\n";
        let materiel = serde_json::json!({"SPCameraDataType": [
            {"_name": "USB Camera", "spcamera_unique-id": "0x1420000046d0825"},
            {"_name": "FaceTime HD Camera", "spcamera_unique-id": "3F45E80A"}
        ]});
        let cameras = associer(liste, &materiel);
        assert_eq!(cameras.len(), 2);
        assert_eq!((cameras[0].id.as_str(), cameras[0].acces.as_str()), ("mac:3F45E80A", "0"));
        assert_eq!(cameras[1].id, "mac:0x1420000046d0825");
    }
}
