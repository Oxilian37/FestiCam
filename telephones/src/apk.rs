//! Lecture de la version d'un APK, sans outil Android.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use zip::ZipArchive;

const VERSION_CODE: u32 = 0x0101_021b;
const VERSION_NAME: u32 = 0x0101_021c;

/// `versionCode` et `versionName` de l'APK.
pub fn version(chemin: &Path) -> io::Result<(u32, String)> {
    let mut archive = ZipArchive::new(File::open(chemin)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut manifeste = Vec::new();
    archive
        .by_name("AndroidManifest.xml")
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
        .read_to_end(&mut manifeste)?;
    lire_manifeste(&manifeste)
}

fn invalide(texte: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, texte)
}

fn u16_at(data: &[u8], o: usize) -> io::Result<u16> {
    data.get(o..o + 2)
        .and_then(|b| b.try_into().ok())
        .map(u16::from_le_bytes)
        .ok_or_else(|| invalide("manifeste tronqué"))
}

fn u32_at(data: &[u8], o: usize) -> io::Result<u32> {
    data.get(o..o + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| invalide("manifeste tronqué"))
}

fn lire_manifeste(data: &[u8]) -> io::Result<(u32, String)> {
    if u16_at(data, 0)? != 0x0003 {
        return Err(invalide("ce n'est pas un manifeste Android"));
    }
    let mut off = u16_at(data, 2)? as usize;
    let (chaines, apres_chaines) = lire_chaines(data, off)?;
    off = apres_chaines;
    let ids = if off + 8 <= data.len() && u16_at(data, off)? == 0x0180 {
        let taille = u32_at(data, off + 4)? as usize;
        let debut = off + u16_at(data, off + 2)? as usize;
        let ids: io::Result<Vec<u32>> = (0..(taille.saturating_sub(debut - off)) / 4)
            .map(|i| u32_at(data, debut + i * 4))
            .collect();
        off += taille;
        ids?
    } else {
        Vec::new()
    };

    let mut code = None;
    let mut nom = None;
    while off + 8 <= data.len() {
        let typ = u16_at(data, off)?;
        let taille = u32_at(data, off + 4)? as usize;
        if taille < 8 || off + taille > data.len() {
            break;
        }
        if typ == 0x0102 {
            let nom_element = u32_at(data, off + 20)? as usize;
            if chaines.get(nom_element).map(String::as_str) == Some("manifest") {
                let attr_start = u16_at(data, off + 24)? as usize;
                let attr_size = u16_at(data, off + 26)? as usize;
                let attr_count = u16_at(data, off + 28)? as usize;
                let base = off + 16 + attr_start;
                for i in 0..attr_count {
                    let a = base + i * attr_size.max(20);
                    let index = u32_at(data, a + 4)? as usize;
                    let brut = u32_at(data, a + 8)?;
                    let type_val = *data.get(a + 15).ok_or_else(|| invalide("attribut tronqué"))?;
                    let valeur = u32_at(data, a + 16)?;
                    let ident = ids.get(index).copied();
                    let attribut = chaines.get(index).map(String::as_str);
                    if ident == Some(VERSION_CODE) || attribut == Some("versionCode") {
                        code = Some(if type_val == 0x10 || type_val == 0x11 {
                            valeur
                        } else if brut != 0xffff_ffff {
                            chaines
                                .get(brut as usize)
                                .and_then(|s| s.parse().ok())
                                .ok_or_else(|| invalide("versionCode illisible"))?
                        } else {
                            return Err(invalide("versionCode illisible"));
                        });
                    }
                    if ident == Some(VERSION_NAME) || attribut == Some("versionName") {
                        nom = Some(if brut != 0xffff_ffff {
                            chaines.get(brut as usize).cloned().unwrap_or_default()
                        } else if type_val == 0x03 {
                            chaines.get(valeur as usize).cloned().unwrap_or_default()
                        } else {
                            String::new()
                        });
                    }
                }
            }
        }
        off += taille;
    }
    match (code, nom) {
        (Some(code), Some(nom)) => Ok((code, nom)),
        (Some(code), None) => Ok((code, format!("0.1.{code}"))),
        _ => Err(invalide("version absente du manifeste")),
    }
}

fn lire_chaines(data: &[u8], off: usize) -> io::Result<(Vec<String>, usize)> {
    if u16_at(data, off)? != 0x0001 {
        return Err(invalide("table des chaînes absente"));
    }
    let taille = u32_at(data, off + 4)? as usize;
    let nombre = u32_at(data, off + 8)? as usize;
    let flags = u32_at(data, off + 16)?;
    let debut = u32_at(data, off + 20)? as usize;
    let utf8 = flags & (1 << 8) != 0;
    let mut chaines = Vec::with_capacity(nombre);
    for i in 0..nombre {
        let relatif = u32_at(data, off + 28 + i * 4)? as usize;
        chaines.push(lire_chaine(data, off + debut + relatif, utf8)?);
    }
    Ok((chaines, off + taille))
}

fn lire_chaine(data: &[u8], mut p: usize, utf8: bool) -> io::Result<String> {
    if utf8 {
        let sauter = |p: &mut usize| -> io::Result<()> {
            let n = *data.get(*p).ok_or_else(|| invalide("chaîne tronquée"))?;
            *p += 1;
            if n & 0x80 != 0 {
                *p += 1;
            }
            Ok(())
        };
        sauter(&mut p)?;
        let mut n = *data.get(p).ok_or_else(|| invalide("chaîne tronquée"))? as usize;
        p += 1;
        if n & 0x80 != 0 {
            n = ((n & 0x7f) << 8)
                | *data.get(p).ok_or_else(|| invalide("chaîne tronquée"))? as usize;
            p += 1;
        }
        let octets = data.get(p..p + n).ok_or_else(|| invalide("chaîne tronquée"))?;
        String::from_utf8(octets.to_vec()).map_err(|_| invalide("chaîne UTF-8"))
    } else {
        let mut n = u16_at(data, p)? as usize;
        p += 2;
        if n & 0x8000 != 0 {
            n = ((n & 0x7fff) << 16) | u16_at(data, p)? as usize;
            p += 2;
        }
        let octets = data.get(p..p + n * 2).ok_or_else(|| invalide("chaîne tronquée"))?;
        let mots: Vec<u16> =
            octets.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16(&mots).map_err(|_| invalide("chaîne UTF-16"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn lit_la_version_de_l_apk_compile() {
        let apk = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../android/app/build/outputs/apk/release/app-release.apk");
        if !apk.is_file() {
            return;
        }
        let (code, nom) = version(&apk).expect("version");
        assert!(code >= 1, "{code}");
        assert!(nom.starts_with("0.1."), "{nom}");
    }
}
