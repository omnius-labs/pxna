use std::path::Path;

use crate::{core::work::WorkClass, prelude::*};

use super::{Ffmpeg, HeifDec, MediaKind};

/// The formats of the images that external processes decode, by how they are decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalImageFormat {
    /// HEIC, HEIF, and AVIF. ffmpeg drops their alpha, and heif-dec keeps it.
    Heif,
    /// The other formats, such as JXL and JP2. Only ffmpeg reads them, and it keeps their alpha.
    Other,
}

impl ExternalImageFormat {
    /// `name` is the file name. AVIF shares its kind with the formats that heif-dec does not read, so the extension tells it apart.
    pub fn new(kind: MediaKind, name: &str) -> Self {
        let is_avif = name.rsplit_once('.').is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("avif"));
        if kind == MediaKind::HeifImage || is_avif { Self::Heif } else { Self::Other }
    }

    /// Whether the choice of the decoder depends on the alpha of the image, so that the caller has to find it out.
    pub fn needs_alpha(self) -> bool {
        self == Self::Heif
    }
}

/// Decodes the images that the `image` crate does not read, with ffmpeg or heif-dec.
#[derive(Debug, Clone)]
pub struct ExternalImageDecoder {
    ffmpeg: Ffmpeg,
    heif_dec: HeifDec,
}

impl ExternalImageDecoder {
    pub fn new(ffmpeg: Ffmpeg, heif_dec: HeifDec) -> Self {
        Self { ffmpeg, heif_dec }
    }

    /// Returns the image in a format that the `image` crate reads. ffmpeg gives a PPM for HEIC, HEIF, and AVIF, and a PNG for the others.
    /// HEIC, HEIF, and AVIF with alpha go to heif-dec instead, which also reads the ones that ffmpeg fails on.
    /// `has_alpha` is not used for a format that does not need it.
    pub async fn decode(&self, file: &Path, format: ExternalImageFormat, has_alpha: bool, class: WorkClass) -> Result<Vec<u8>> {
        if format == ExternalImageFormat::Other {
            return self.ffmpeg.extract_image(file, class).await;
        }
        if has_alpha {
            return self.heif_dec.decode_heif(file, class).await;
        }
        match self.ffmpeg.extract_image_pixels(file, class).await {
            Ok(image) => Ok(image),
            Err(error) => {
                warn!(error = ?error, "ffmpeg failed to decode a HEIF or AVIF image, so heif-dec reads it instead");
                self.heif_dec.decode_heif(file, class).await
            }
        }
    }
}
