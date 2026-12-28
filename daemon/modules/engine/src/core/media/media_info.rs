use serde::Serialize;

use crate::prelude::*;

/// 画像か動画のメディア情報。どちらかは拡張子から決める。
#[derive(Debug, Clone, PartialEq)]
pub enum MediaInfo {
    Video(VideoInfo),
    Image(ImageInfo),
}

impl MediaInfo {
    /// 動画の情報を取り出す。画像のときは `UnsupportedType` にする。
    pub fn video(&self) -> Result<&VideoInfo> {
        match self {
            Self::Video(info) => Ok(info),
            Self::Image(_) => Err(Error::new(ErrorKind::UnsupportedType).with_internal_message("not a video")),
        }
    }
}

/// ffprobe の情報を、再生能力の判定に必要な値へ絞ったもの。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub container: String,
    pub video_codec: String,
    pub audio_codec: Option<String>,
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
    pub content_type: String,
}

/// 画像の形式、寸法、撮影情報。位置情報は読まない。
#[derive(Debug, Clone, PartialEq)]
pub struct ImageInfo {
    /// 拡張子から決めた MIME type。
    pub content_type: String,
    /// `image` crate で読む形式は、EXIF の向きを反映した後の幅と高さ。ffmpeg で読む形式は、符号化されたままの幅と高さ。
    pub width: u32,
    pub height: u32,
    /// 保存された画像を、表示のために反時計回りに回す角度（0、90、180、270 度）。`width` と `height` には反映していない。
    /// ffmpeg で読む形式だけが、0 以外になりうる。
    pub rotation: u16,
    /// Whether the image has an auxiliary alpha image: true when ffprobe returns an Alpha stream group that has the primary image,
    /// or a tile of the primary Tile Grid, as a member, or a gray video stream that stands on its own and has the size of the primary image or of one of its tiles.
    pub has_alpha: bool,
    pub exif: ImageExif,
}

/// Exif から読む撮影情報。Exif を持たない、または読めない項目は `None` にする。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageExif {
    /// 撮影日時。タイムゾーンを持たない `YYYY-MM-DDTHH:MM:SS` で表す。
    pub taken_at: Option<String>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub focal_length_mm: Option<f64>,
    pub f_number: Option<f64>,
    pub exposure_time_secs: Option<f64>,
    pub iso: Option<u32>,
}
