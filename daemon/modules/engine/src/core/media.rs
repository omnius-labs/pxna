mod external_image;
mod ffmpeg;
mod ffprobe;
mod heif_dec;
mod image_inspector;
mod media_command;
mod media_info;
mod media_kind;
mod output_image;

pub use external_image::*;
pub use ffmpeg::*;
pub use ffprobe::*;
pub use heif_dec::*;
pub use image_inspector::*;
pub use media_info::*;
pub use media_kind::*;

use std::path::PathBuf;

/// ffmpeg、ffprobe、libheif の heif-dec の実行ファイルの場所。`PATH` から探す名前か、絶対 path を指定する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaOptions {
    pub ffmpeg_path: PathBuf,
    pub ffprobe_path: PathBuf,
    pub heif_dec_path: PathBuf,
}

impl Default for MediaOptions {
    fn default() -> Self {
        Self {
            ffmpeg_path: PathBuf::from("ffmpeg"),
            ffprobe_path: PathBuf::from("ffprobe"),
            heif_dec_path: PathBuf::from("heif-dec"),
        }
    }
}
