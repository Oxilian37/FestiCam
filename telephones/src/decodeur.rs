//! H.264 ou JPEG vers des pixels RVBA, redressés.

use openh264::OpenH264API;
use openh264::decoder::{Decoder, DecoderConfig};
use openh264::formats::YUVSource;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::protocole::Codec;

#[derive(Debug, thiserror::Error)]
pub enum ErreurDecodage {
    #[error("H.264 : {0}")]
    H264(#[from] openh264::Error),
    #[error("JPEG : {0}")]
    Jpeg(String),
}

/// Pixels RVBA, 4 octets par pixel, ligne par ligne, de haut en bas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub largeur: u32,
    pub hauteur: u32,
    pub rvba: Vec<u8>,
}

enum Moteur {
    H264(Box<Decoder>),
    Jpeg,
}

pub struct Decodeur(Moteur);

impl Decodeur {
    pub fn nouveau(codec: Codec, configuration: &[u8]) -> Result<Self, ErreurDecodage> {
        Ok(Self(match codec {
            Codec::Jpeg => Moteur::Jpeg,
            Codec::H264 => {
                let mut decodeur =
                    Decoder::with_api_config(OpenH264API::from_source(), DecoderConfig::new())?;
                if !configuration.is_empty() {
                    decodeur.decode(configuration)?;
                }
                Moteur::H264(Box::new(decodeur))
            }
        }))
    }

    /// Renvoie `None` tant que le décodeur n'a pas d'image complète, ou si `montrer` est faux.
    pub fn decoder(
        &mut self,
        donnees: &[u8],
        quarts_de_tour: u8,
        montrer: bool,
    ) -> Result<Option<Pixels>, ErreurDecodage> {
        let droits = match &mut self.0 {
            Moteur::H264(decodeur) => {
                let Some(image) = decodeur.decode(donnees)? else { return Ok(None) };
                if !montrer {
                    return Ok(None);
                }
                let (largeur, hauteur) = image.dimensions();
                let mut rvba = vec![0; largeur * hauteur * 4];
                image.write_rgba8(&mut rvba);
                Pixels { largeur: largeur as u32, hauteur: hauteur as u32, rvba }
            }
            Moteur::Jpeg if !montrer => return Ok(None),
            Moteur::Jpeg => {
                let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
                let mut decodeur = JpegDecoder::new_with_options(ZCursor::new(donnees), options);
                let rvba = decodeur.decode().map_err(|e| ErreurDecodage::Jpeg(e.to_string()))?;
                let (largeur, hauteur) = decodeur
                    .dimensions()
                    .ok_or_else(|| ErreurDecodage::Jpeg("image sans taille".into()))?;
                Pixels { largeur: largeur as u32, hauteur: hauteur as u32, rvba }
            }
        };
        Ok(Some(tourner(droits, quarts_de_tour)))
    }
}

/// Tourne l'image du nombre donné de quarts de tour horaires.
fn tourner(pixels: Pixels, quarts: u8) -> Pixels {
    let quarts = quarts % 4;
    if quarts == 0 {
        return pixels;
    }
    let (l, h) = (pixels.largeur as usize, pixels.hauteur as usize);
    let (source, _) = pixels.rvba.as_chunks::<4>();
    if quarts == 2 {
        let rvba = source.iter().rev().flatten().copied().collect();
        return Pixels { rvba, ..pixels };
    }
    let mut rvba = vec![0; pixels.rvba.len()];
    let (sortie, _) = rvba.as_chunks_mut::<4>();
    // Par blocs : lire une colonne entière d'un coup viderait le cache à chaque pixel.
    const BLOC: usize = 16;
    for bloc_y in (0..h).step_by(BLOC) {
        for bloc_x in (0..l).step_by(BLOC) {
            for y in bloc_y..(bloc_y + BLOC).min(h) {
                for x in bloc_x..(bloc_x + BLOC).min(l) {
                    let (nx, ny) = if quarts == 1 { (h - 1 - y, x) } else { (y, l - 1 - x) };
                    sortie[ny * h + nx] = source[y * l + x];
                }
            }
        }
    }
    Pixels { largeur: h as u32, hauteur: l as u32, rvba }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(largeur: u32, hauteur: u32, valeurs: &[u8]) -> Pixels {
        Pixels { largeur, hauteur, rvba: valeurs.iter().flat_map(|v| [*v; 4]).collect() }
    }

    #[test]
    fn tourne_dans_le_sens_horaire() {
        // 1 2 3      4 1
        // 4 5 6  ->  5 2
        //            6 3
        let depart = image(3, 2, &[1, 2, 3, 4, 5, 6]);
        assert_eq!(tourner(depart.clone(), 0), depart);
        assert_eq!(tourner(depart.clone(), 1), image(2, 3, &[4, 1, 5, 2, 6, 3]));
        assert_eq!(tourner(depart.clone(), 2), image(3, 2, &[6, 5, 4, 3, 2, 1]));
        assert_eq!(tourner(depart, 3), image(2, 3, &[3, 6, 2, 5, 1, 4]));
    }

    #[test]
    fn quatre_quarts_de_tour_reviennent_au_depart() {
        let depart = image(37, 21, &(0..777).map(|i| i as u8).collect::<Vec<_>>());
        let mut tournee = depart.clone();
        for _ in 0..4 {
            tournee = tourner(tournee, 1);
        }
        assert_eq!(tournee, depart);
    }

    #[test]
    fn des_donnees_abimees_ne_font_pas_planter() {
        let mut jpeg = Decodeur::nouveau(Codec::Jpeg, &[]).unwrap();
        assert!(jpeg.decoder(&[0xff, 0xd8, 1, 2, 3], 0, true).is_err());
        let mut h264 = Decodeur::nouveau(Codec::H264, &[]).unwrap();
        let _ = h264.decoder(&[0, 0, 0, 1, 0x65, 1, 2, 3], 0, true);
    }
}
