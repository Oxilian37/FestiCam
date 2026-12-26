//! Lecture des fichiers image et vidéo. Les vidéos et les webcams passent par le programme
//! FFmpeg, lancé à côté : un fichier abîmé ne peut pas faire tomber la diffusion.

pub mod ffmpeg;
pub mod image;
pub mod video;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Rgba,
    /// Plans Y, U et V à la suite, dimensions paires, couleurs BT.709 en plage réduite.
    Yuv420,
}

#[derive(Clone, PartialEq)]
pub struct Image {
    pub largeur: u32,
    pub hauteur: u32,
    pub format: Format,
    pub octets: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image {}×{} {:?}", self.largeur, self.hauteur, self.format)
    }
}

/// Taille utile d'un média : assez grande pour la sortie, jamais agrandie.
pub fn taille_utile(
    media: (u32, u32),
    sortie: (u32, u32),
    cadrage: crate::modele::Cadrage,
) -> (u32, u32) {
    let echelle_x = sortie.0 as f64 / media.0.max(1) as f64;
    let echelle_y = sortie.1 as f64 / media.1.max(1) as f64;
    let echelle = match cadrage {
        crate::modele::Cadrage::Entier => echelle_x.min(echelle_y),
        crate::modele::Cadrage::Rempli => echelle_x.max(echelle_y),
    }
    .min(1.0);
    let reduire = |cote: u32| ((cote as f64 * echelle).round() as u32).max(1);
    (reduire(media.0), reduire(media.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modele::Cadrage;

    #[test]
    fn taille_reduite_a_la_sortie_sans_agrandir() {
        let hd = (1920, 1080);
        assert_eq!(taille_utile((3840, 2160), hd, Cadrage::Entier), hd);
        assert_eq!(taille_utile((4000, 3000), hd, Cadrage::Entier), (1440, 1080));
        assert_eq!(taille_utile((4000, 3000), hd, Cadrage::Rempli), (1920, 1440));
        assert_eq!(taille_utile((640, 480), hd, Cadrage::Rempli), (640, 480));
    }
}
