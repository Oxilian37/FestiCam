//! Mise à jour de FestiCam Caméra quand le téléphone est branché.

use std::env;
use std::path::{Path, PathBuf};

use crate::adb::{Adb, Appareil, ErreurAdb};

pub const PAQUET: &str = "fr.festicam.camera";
pub const FICHIER: &str = "FestiCam-Camera.apk";
const SUR_LE_TELEPHONE: &str = "/data/local/tmp/FestiCam-Camera.apk";

/// APK livré avec le programme, s'il est trouvable.
pub fn chercher(impose: Option<PathBuf>) -> Option<(PathBuf, u32, String)> {
    let candidats = impose.into_iter().chain(candidats());
    for chemin in candidats {
        if chemin.is_file()
            && let Ok((code, nom)) = crate::apk::version(&chemin)
        {
            return Some((chemin, code, nom));
        }
    }
    None
}

fn candidats() -> Vec<PathBuf> {
    let mut liste = Vec::new();
    if let Some(impose) = env::var_os("FESTICAM_CAMERA") {
        liste.push(PathBuf::from(impose));
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dossier) = exe.parent()
    {
        liste.push(dossier.join(FICHIER));
        liste
            .push(dossier.join("..").join("share").join("festicam-essai-telephones").join(FICHIER));
    }
    liste
}

/// Version installée, ou `None` si l'application n'est pas là.
pub fn version_installee(
    adb: &Adb,
    appareil: &Appareil,
) -> Result<Option<(u32, String)>, ErreurAdb> {
    let texte = adb.executer(appareil, &["shell", "dumpsys", "package", PAQUET])?;
    Ok(lire_dumpsys(&texte))
}

pub fn lire_dumpsys(texte: &str) -> Option<(u32, String)> {
    if texte.contains("Unable to find package") {
        return None;
    }
    let code = texte.lines().find_map(|ligne| {
        let ligne = ligne.trim();
        ligne.strip_prefix("versionCode=")?.split_whitespace().next()?.parse().ok()
    })?;
    let nom = texte
        .lines()
        .find_map(|ligne| ligne.trim().strip_prefix("versionName=").map(|s| s.trim().to_owned()))
        .unwrap_or_else(|| format!("0.1.{code}"));
    Some((code, nom))
}

/// Envoie l'APK et ouvre l'écran d'installation. L'utilisateur confirme sur le téléphone.
pub fn proposer(adb: &Adb, appareil: &Appareil, apk: &Path) -> Result<(), ErreurAdb> {
    let local =
        apk.to_str().ok_or_else(|| ErreurAdb::Demarrage("chemin de l'APK illisible".into()))?;
    adb.executer(appareil, &["push", local, SUR_LE_TELEPHONE])?;
    let _ = adb.executer(appareil, &["shell", "chmod", "644", SUR_LE_TELEPHONE]);
    let uri = format!("file://{SUR_LE_TELEPHONE}");
    let essais: [&[&str]; 4] = [
        &[
            "shell",
            "am",
            "start",
            "-a",
            "android.intent.action.INSTALL_PACKAGE",
            "-d",
            &uri,
            "--ez",
            "android.intent.extra.NOT_UNKNOWN_SOURCE",
            "true",
            "--ez",
            "android.intent.extra.RETURN_RESULT",
            "true",
        ],
        &[
            "shell",
            "am",
            "start",
            "-a",
            "android.intent.action.VIEW",
            "-t",
            "application/vnd.android.package-archive",
            "-d",
            &uri,
        ],
        &[
            "shell",
            "am",
            "start",
            "-n",
            "com.android.packageinstaller/.PackageInstallerActivity",
            "-d",
            &uri,
        ],
        &[
            "shell",
            "am",
            "start",
            "-n",
            "com.google.android.packageinstaller/com.android.packageinstaller.PackageInstallerActivity",
            "-d",
            &uri,
        ],
    ];
    let mut dernier = String::new();
    for essai in essais {
        match adb.executer(appareil, essai) {
            Ok(texte) if !echec_activite(&texte) => return Ok(()),
            Ok(texte) => dernier = texte,
            Err(ErreurAdb::Refus(texte)) => dernier = texte,
            Err(erreur) => return Err(erreur),
        }
    }
    Err(ErreurAdb::Refus(if dernier.is_empty() {
        "l'écran d'installation ne s'ouvre pas".into()
    } else {
        dernier
    }))
}

fn echec_activite(texte: &str) -> bool {
    texte.contains("Error:") || texte.contains("Exception") || texte.contains("does not exist")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_la_version_dans_dumpsys() {
        let texte = "    versionCode=12 minSdk=21 targetSdk=37\n    versionName=0.1.12\n";
        assert_eq!(lire_dumpsys(texte), Some((12, "0.1.12".into())));
        assert_eq!(lire_dumpsys("Unable to find package: fr.festicam.camera"), None);
    }
}
