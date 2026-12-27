use serde::Serialize;

use super::ImageInfo;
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
