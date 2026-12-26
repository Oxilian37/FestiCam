//! Contenu d'un dossier de médias : fichiers reconnus et ordre de passage.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::modele::{Ordre, nom_fichier};

pub const EXTENSIONS_IMAGE: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp", "tif", "tiff"];
pub const EXTENSIONS_VIDEO: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "mpg", "mpeg", "ts", "mts", "m2ts", "wmv", "flv",
    "ogv", "3gp",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Genre {
    Image,
    Video,
}

pub fn genre(chemin: &Path) -> Option<Genre> {
    let extension = chemin.extension()?.to_str()?.to_ascii_lowercase();
    if EXTENSIONS_IMAGE.contains(&extension.as_str()) {
        Some(Genre::Image)
    } else if EXTENSIONS_VIDEO.contains(&extension.as_str()) {
        Some(Genre::Video)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fichier {
    pub chemin: PathBuf,
    pub nom: String,
    pub genre: Genre,
    pub date: SystemTime,
}

/// Images et vidéos placées directement dans le dossier, dans l'ordre demandé.
/// Les fichiers cachés et les autres types de fichiers sont ignorés.
pub fn lister(chemin: &Path, ordre: Ordre) -> std::io::Result<Vec<Fichier>> {
    let mut fichiers = Vec::new();
    for entree in std::fs::read_dir(chemin)?.flatten() {
        let chemin = entree.path();
        let nom = nom_fichier(&chemin);
        let Some(genre) = genre(&chemin) else { continue };
        let Ok(infos) = std::fs::metadata(&chemin) else { continue };
        if nom.starts_with('.') || !infos.is_file() {
            continue;
        }
        let date = infos.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        fichiers.push(Fichier { chemin, nom, genre, date });
    }
    ordonner(&mut fichiers, ordre, &mut fastrand::Rng::new());
    Ok(fichiers)
}

fn ordonner(fichiers: &mut [Fichier], ordre: Ordre, hasard: &mut fastrand::Rng) {
    fichiers.sort_by(|a, b| comparer_noms(&a.nom, &b.nom));
    match ordre {
        Ordre::Nom => {}
        // Du plus ancien au plus récent ; à date égale, l'ordre des noms est conservé.
        Ordre::Date => fichiers.sort_by_key(|f| f.date),
        Ordre::Aleatoire => hasard.shuffle(fichiers),
    }
}

/// Ordre des noms comme dans un explorateur de fichiers : « photo 2 » avant « photo 10 ».
fn comparer_noms(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.to_lowercase(), b.to_lowercase());
    loop {
        let (morceau_x, reste_x) = couper(&x);
        let (morceau_y, reste_y) = couper(&y);
        if morceau_x.is_empty() || morceau_y.is_empty() {
            return x.len().cmp(&y.len()).then_with(|| a.cmp(b));
        }
        let ordre = match (nombre(morceau_x), nombre(morceau_y)) {
            (Some(n), Some(m)) => n.cmp(&m),
            _ => morceau_x.cmp(morceau_y),
        };
        if ordre != Ordering::Equal {
            return ordre;
        }
        (x, y) = (reste_x.to_string(), reste_y.to_string());
    }
}

/// Sépare le premier groupe de chiffres, ou de non-chiffres, du reste.
fn couper(texte: &str) -> (&str, &str) {
    let chiffre = texte.starts_with(|c: char| c.is_ascii_digit());
    let fin = texte.find(|c: char| c.is_ascii_digit() != chiffre).unwrap_or(texte.len());
    texte.split_at(fin)
}

fn nombre(morceau: &str) -> Option<u128> {
    morceau.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn noms(fichiers: &[Fichier]) -> Vec<&str> {
        fichiers.iter().map(|f| f.nom.as_str()).collect()
    }

    fn remplir(dossier: &Path, noms_et_ages: &[(&str, u64)]) {
        for (nom, secondes) in noms_et_ages {
            let fichier = std::fs::File::create(dossier.join(nom)).unwrap();
            fichier.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(*secondes)).unwrap();
        }
    }

    #[test]
    fn ordre_par_nom_avec_nombres() {
        let dossier = tempfile::tempdir().unwrap();
        remplir(dossier.path(), &[("photo10.jpg", 1), ("Photo2.JPG", 2), ("affiche.png", 3)]);
        let liste = lister(dossier.path(), Ordre::Nom).unwrap();
        assert_eq!(noms(&liste), ["affiche.png", "Photo2.JPG", "photo10.jpg"]);
    }

    #[test]
    fn ordre_par_date_du_plus_ancien_au_plus_recent() {
        let dossier = tempfile::tempdir().unwrap();
        remplir(dossier.path(), &[("a.png", 300), ("b.mp4", 100), ("c.png", 200), ("d.png", 100)]);
        let liste = lister(dossier.path(), Ordre::Date).unwrap();
        assert_eq!(noms(&liste), ["b.mp4", "d.png", "c.png", "a.png"]);
        assert_eq!(liste[0].genre, Genre::Video);
    }

    #[test]
    fn ordre_aleatoire_montre_chaque_fichier_une_fois() {
        let modele: Vec<Fichier> = (0..20)
            .map(|i| Fichier {
                chemin: format!("{i}.png").into(),
                nom: format!("{i}.png"),
                genre: Genre::Image,
                date: SystemTime::UNIX_EPOCH,
            })
            .collect();
        let mut melange = modele.clone();
        ordonner(&mut melange, Ordre::Aleatoire, &mut fastrand::Rng::with_seed(7));
        assert_ne!(noms(&melange), noms(&modele));
        ordonner(&mut melange, Ordre::Nom, &mut fastrand::Rng::with_seed(7));
        assert_eq!(noms(&melange), noms(&modele));
    }

    #[test]
    fn autres_fichiers_et_sous_dossiers_ignores() {
        let dossier = tempfile::tempdir().unwrap();
        remplir(dossier.path(), &[("a.png", 1), ("notes.txt", 1), (".cache.png", 1), ("sans", 1)]);
        std::fs::create_dir(dossier.path().join("sous-dossier.png")).unwrap();
        assert_eq!(noms(&lister(dossier.path(), Ordre::Nom).unwrap()), ["a.png"]);
    }

    #[test]
    fn dossier_vide_ou_absent() {
        let dossier = tempfile::tempdir().unwrap();
        assert!(lister(dossier.path(), Ordre::Nom).unwrap().is_empty());
        assert!(lister(&dossier.path().join("absent"), Ordre::Nom).is_err());
    }
}
