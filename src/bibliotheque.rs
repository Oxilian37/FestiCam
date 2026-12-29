//! Sources importées : dossiers et sous-dossiers, vignettes et durées, préparés en arrière-plan.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use crate::dossier::{self, Genre};
use crate::medias;
use crate::modele::{Cadrage, Ordre, Source, nom_fichier};

const COTE: u32 = 240;
/// Garde-fou contre l'import d'un disque entier.
pub const SOUS_DOSSIERS_MAX: usize = 500;

pub enum Vignette {
    EnCours,
    Prete {
        image: Option<egui::ColorImage>,
        texture: Option<egui::TextureHandle>,
        /// Durée d'une vidéo.
        duree: Option<f64>,
        /// Nombre d'images et de vidéos d'un dossier.
        fichiers: Option<usize>,
    },
    Illisible,
}

type Resultat = (PathBuf, Vignette);

pub struct Vignettes {
    demandes: Sender<PathBuf>,
    resultats: Receiver<Resultat>,
    connues: HashMap<PathBuf, Vignette>,
}

impl Default for Vignettes {
    fn default() -> Self {
        let (demandes, a_faire) = channel::<PathBuf>();
        let (envoi, resultats) = channel();
        let a_faire = Arc::new(Mutex::new(a_faire));
        for _ in 0..2 {
            let (a_faire, envoi) = (a_faire.clone(), envoi.clone());
            std::thread::spawn(move || {
                loop {
                    let Ok(chemin) = a_faire.lock().unwrap().recv() else { return };
                    let vignette = fabriquer(&chemin);
                    if envoi.send((chemin, vignette)).is_err() {
                        return;
                    }
                }
            });
        }
        Self { demandes, resultats, connues: HashMap::new() }
    }
}

impl Vignettes {
    pub fn recevoir(&mut self, ctx: &egui::Context) {
        while let Ok((chemin, mut vignette)) = self.resultats.try_recv() {
            if let Vignette::Prete { image, texture, .. } = &mut vignette
                && let Some(image) = image.take()
            {
                *texture = Some(ctx.load_texture(
                    chemin.to_string_lossy(),
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
            self.connues.insert(chemin, vignette);
        }
    }

    /// La vignette est préparée au premier affichage.
    pub fn demander(&mut self, chemin: &Path) -> &Vignette {
        if !self.connues.contains_key(chemin) {
            let _ = self.demandes.send(chemin.to_path_buf());
            self.connues.insert(chemin.to_path_buf(), Vignette::EnCours);
        }
        &self.connues[chemin]
    }

    pub fn oublier(&mut self, chemin: &Path) {
        self.connues.remove(chemin);
    }

    /// Durée réelle d'une vidéo, lue tout de suite si elle n'est pas encore connue.
    pub fn duree_video(&self, chemin: &Path) -> Option<f64> {
        match self.connues.get(chemin) {
            Some(Vignette::Prete { duree: Some(duree), .. }) => Some(*duree),
            _ => medias::video::sonder(chemin).ok()?.duree,
        }
    }
}

fn fabriquer(chemin: &Path) -> Vignette {
    let prete = |image: Option<(usize, usize, Vec<u8>)>, duree, fichiers| Vignette::Prete {
        image: image.map(|(largeur, hauteur, octets)| {
            egui::ColorImage::from_rgba_unmultiplied([largeur, hauteur], &octets)
        }),
        texture: None,
        duree,
        fichiers,
    };
    match dossier::genre(chemin) {
        Some(Genre::Image) => match medias::image::lire(chemin, (COTE, COTE), Cadrage::Entier) {
            Ok(i) => prete(Some((i.largeur as usize, i.hauteur as usize, i.octets)), None, None),
            Err(_) => Vignette::Illisible,
        },
        Some(Genre::Video) => match medias::video::vignette(chemin, COTE) {
            Ok((image, duree)) => {
                let (largeur, hauteur) = image.dimensions();
                prete(Some((largeur as usize, hauteur as usize, image.into_raw())), duree, None)
            }
            Err(_) => Vignette::Illisible,
        },
        None => match dossier::lister(chemin, Ordre::Nom) {
            Ok(fichiers) => prete(None, None, Some(fichiers.len())),
            Err(_) => Vignette::Illisible,
        },
    }
}

/// Fichiers et dossiers à ajouter à la bibliothèque. Chaque sous-dossier y figure à part.
#[derive(Debug, Default, PartialEq)]
pub struct Import {
    pub chemins: Vec<PathBuf>,
    pub refuses: usize,
    pub tronque: bool,
}

pub fn explorer(choisis: Vec<PathBuf>) -> Import {
    let mut import = Import::default();
    for chemin in choisis {
        if chemin.is_dir() {
            let mut a_voir = vec![chemin];
            let mut trouves = 0;
            while let Some(dossier) = a_voir.pop() {
                if trouves > SOUS_DOSSIERS_MAX {
                    import.tronque = true;
                    break;
                }
                trouves += 1;
                let mut enfants = sous_dossiers(&dossier);
                import.chemins.push(dossier);
                enfants.reverse();
                a_voir.extend(enfants);
            }
        } else if dossier::genre(&chemin).is_some() {
            import.chemins.push(chemin);
        } else {
            import.refuses += 1;
        }
    }
    import
}

/// Sous-dossiers directs, triés par nom. Les dossiers cachés et les raccourcis sont ignorés : un
/// raccourci peut ramener à un dossier déjà vu.
fn sous_dossiers(chemin: &Path) -> Vec<PathBuf> {
    let Ok(entrees) = std::fs::read_dir(chemin) else { return Vec::new() };
    let mut dossiers: Vec<PathBuf> = entrees
        .flatten()
        .filter(|entree| entree.file_type().is_ok_and(|genre| genre.is_dir()))
        .map(|entree| entree.path())
        .filter(|chemin| !nom_fichier(chemin).starts_with('.'))
        .collect();
    dossiers.sort_by_key(|chemin| nom_fichier(chemin).to_lowercase());
    dossiers
}

/// Nom affiché. Un sous-dossier rappelle le dossier importé qui le contient.
pub fn nom_affiche(chemin: &Path, sources: &[PathBuf]) -> String {
    let nom = nom_fichier(chemin);
    match chemin.parent().filter(|parent| sources.iter().any(|s| s == parent)) {
        Some(parent) if dossier::genre(chemin).is_none() => {
            format!("{nom} · {}", nom_fichier(parent))
        }
        _ => nom,
    }
}

pub fn source(chemin: &Path) -> Source {
    let chemin = chemin.to_path_buf();
    match dossier::genre(&chemin) {
        Some(Genre::Image) => Source::Image { chemin },
        Some(Genre::Video) => Source::Video { chemin },
        None => Source::Dossier(crate::modele::Dossier {
            chemin,
            intervalle: crate::modele::INTERVALLE_DEFAUT,
            ordre: Ordre::default(),
            lecture_video: Default::default(),
            fichiers: Default::default(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sous_dossiers_presentes_a_part() {
        let racine = tempfile::tempdir().unwrap();
        let photos = racine.path().join("photos");
        for sous in ["été/plage", "hiver", ".cache"] {
            std::fs::create_dir_all(photos.join(sous)).unwrap();
        }
        std::fs::write(photos.join("a.png"), b"").unwrap();
        std::fs::write(photos.join("été/b.png"), b"").unwrap();
        let seul = racine.path().join("clip.mp4");
        let texte = racine.path().join("notes.txt");
        std::fs::write(&seul, b"").unwrap();
        std::fs::write(&texte, b"").unwrap();

        let import = explorer(vec![photos.clone(), seul.clone(), texte]);
        let mut attendus = vec![
            photos.clone(),
            photos.join("hiver"),
            photos.join("été"),
            photos.join("été/plage"),
            seul,
        ];
        assert_eq!((import.refuses, import.tronque), (1, false));
        assert_eq!(import.chemins, attendus);
        // Le dossier parent ne contient que ses propres fichiers.
        assert_eq!(dossier::lister(&photos, Ordre::Nom).unwrap().len(), 1);
        assert_eq!(nom_affiche(&photos.join("été"), &attendus), "été · photos");
        attendus.remove(0);
        assert_eq!(nom_affiche(&photos.join("été"), &attendus), "été");
    }
}
