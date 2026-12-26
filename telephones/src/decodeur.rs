//! H.264 ou JPEG vers des pixels RVBA.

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
        montrer: bool,
    ) -> Result<Option<Pixels>, ErreurDecodage> {
        let pixels = match &mut self.0 {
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
        Ok(Some(pixels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn des_donnees_abimees_ne_font_pas_planter() {
        let mut jpeg = Decodeur::nouveau(Codec::Jpeg, &[]).unwrap();
        assert!(jpeg.decoder(&[0xff, 0xd8, 1, 2, 3], true).is_err());
        let mut h264 = Decodeur::nouveau(Codec::H264, &[]).unwrap();
        let _ = h264.decoder(&[0, 0, 0, 1, 0x65, 1, 2, 3], true);
    }
}
