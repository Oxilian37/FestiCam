//! Lecture d'une image, redressée selon son orientation et réduite à la taille utile.

use std::path::Path;

use anyhow::{Context, Result};
use image::{DynamicImage, ImageDecoder, ImageReader, imageops::FilterType};

use super::{Format, Image, taille_utile};
use crate::modele::Cadrage;

pub fn lire(chemin: &Path, sortie: (u32, u32), cadrage: Cadrage) -> Result<Image> {
    let mut decodeur = ImageReader::open(chemin)
        .context("fichier introuvable")?
        .with_guessed_format()?
        .into_decoder()
        .context("image illisible")?;
    // Les photos de téléphone sont souvent couchées, avec leur sens noté à part.
    let orientation = decodeur.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decodeur).context("image illisible")?;
    image.apply_orientation(orientation);
    let (largeur, hauteur) = taille_utile((image.width(), image.height()), sortie, cadrage);
    if (largeur, hauteur) != (image.width(), image.height()) {
        // Réduction rapide d'abord : une photo de 50 mégapixels resterait trop longue à filtrer.
        if image.width() > largeur * 3 {
            image = image.thumbnail_exact(largeur * 2, hauteur * 2);
        }
        image = image.resize_exact(largeur, hauteur, FilterType::Triangle);
    }
    let mut pixels = image.into_rgba8();
    // Une image transparente est montrée sur le fond noir du projecteur.
    for pixel in pixels.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        if a != 255 {
            let fondre = |v: u8| (u16::from(v) * u16::from(a) / 255) as u8;
            pixel.0 = [fondre(r), fondre(g), fondre(b), 255];
        }
    }
    Ok(Image { largeur, hauteur, format: Format::Rgba, octets: pixels.into_raw() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_reduite_et_transparence_sur_fond_noir() {
        let dossier = tempfile::tempdir().unwrap();
        let chemin = dossier.path().join("a.png");
        image::RgbaImage::from_pixel(400, 200, image::Rgba([200, 100, 0, 128]))
            .save(&chemin)
            .unwrap();
        let image = lire(&chemin, (100, 100), Cadrage::Entier).unwrap();
        assert_eq!((image.largeur, image.hauteur), (100, 50));
        assert_eq!(image.octets.len(), 100 * 50 * 4);
        assert_eq!(image.octets[3], 255);
        assert!((95..=105).contains(&image.octets[0]), "{}", image.octets[0]);
    }

    #[test]
    fn fichier_abime_ou_absent() {
        let dossier = tempfile::tempdir().unwrap();
        let chemin = dossier.path().join("a.png");
        std::fs::write(&chemin, b"pas une image").unwrap();
        assert!(lire(&chemin, (100, 100), Cadrage::Entier).is_err());
        assert!(lire(&dossier.path().join("b.png"), (100, 100), Cadrage::Entier).is_err());
    }
}
