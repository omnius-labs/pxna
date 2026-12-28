use serde::Deserialize;

use crate::{core::media::VideoInfo, prelude::*};

/// The output of ffprobe that the information of a video is read from.
#[derive(Deserialize)]
pub(super) struct ParsedVideoProbe {
    streams: Vec<ParsedStream>,
    format: ParsedFormat,
}

#[derive(Deserialize)]
struct ParsedFormat {
    format_name: String,
    duration: Option<String>,
}

#[derive(Deserialize)]
struct ParsedStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    profile: Option<String>,
    level: Option<i32>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    duration: Option<String>,
}

impl ParsedStream {
    /// A level is non-negative, so a negative probe value means absent.
    fn level(&self) -> Option<u32> {
        self.level.and_then(|level| u32::try_from(level).ok())
    }
}

impl ParsedVideoProbe {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice(bytes).map_err(|error| Error::from_error(error, ErrorKind::UnexpectedError).with_internal_message("invalid media information"))
    }

    pub(super) fn to_info(&self) -> Result<VideoInfo> {
        let video = self
            .streams
            .iter()
            .find(|stream| stream.codec_type.as_deref() == Some("video"))
            .ok_or_else(|| Error::new(ErrorKind::UnsupportedType).with_internal_message("no video stream"))?;
        let duration_secs = self
            .format
            .duration
            .as_ref()
            .or(video.duration.as_ref())
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|duration| duration.is_finite() && *duration >= 0.0)
            .ok_or_else(|| Error::new(ErrorKind::UnsupportedType).with_internal_message("media duration is unavailable"))?;
        let video_codec = video.codec_name.clone().ok_or_else(|| Error::new(ErrorKind::UnsupportedType))?;
        let audio = self.streams.iter().find(|stream| stream.codec_type.as_deref() == Some("audio"));
        let audio_codec = audio.and_then(|stream| stream.codec_name.clone());
        let codec = match video_codec.as_str() {
            "h264" => {
                let profile = match video.profile.as_deref() {
                    Some("High") => "6400",
                    Some("Main") => "4D40",
                    Some("Constrained Baseline") => "42E0",
                    Some("Baseline") => "4200",
                    _ => "",
                };
                if profile.is_empty() {
                    "unknown".to_string()
                } else {
                    format!("avc1.{profile}{:02X}", video.level().unwrap_or(31))
                }
            }
            "vp8" => "vp8".to_string(),
            "vp9" => "vp9".to_string(),
            _ => "unknown".to_string(),
        };
        let mime = if self.format.format_name.split(',').any(|name| name == "mp4" || name == "mov") {
            "video/mp4"
        } else if self.format.format_name.split(',').any(|name| name == "webm") {
            "video/webm"
        } else {
            "application/octet-stream"
        };
        let audio_type = audio.map(|stream| match (stream.codec_name.as_deref(), stream.profile.as_deref()) {
            (Some("aac"), Some("LC")) => "mp4a.40.2",
            (Some("opus"), _) => "opus",
            (Some("vorbis"), _) => "vorbis",
            _ => "unknown",
        });
        let codecs = match audio_type {
            Some(audio) => format!("{codec},{audio}"),
            None => codec,
        };
        let frame_rate = video
            .avg_frame_rate
            .as_deref()
            .and_then(|value| value.split_once('/'))
            .and_then(|(a, b)| {
                let rate = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
                (rate.is_finite() && rate > 0.0).then_some(rate)
            })
            .unwrap_or(0.0);
        Ok(VideoInfo {
            container: self.format.format_name.clone(),
            video_codec,
            audio_codec,
            duration_secs,
            width: video.width.unwrap_or(0),
            height: video.height.unwrap_or(0),
            frame_rate,
            content_type: format!("{mime}; codecs=\"{codecs}\""),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_information_selects_video_and_preserves_optional_audio() -> testresult::TestResult {
        let bytes = br#"{"format":{"format_name":"mov,mp4,m4a","duration":"7.5"},"streams":[{"codec_type":"video","codec_name":"h264","profile":"High","level":40,"width":640,"height":360,"avg_frame_rate":"30000/1001"},{"codec_type":"audio","codec_name":"aac","profile":"LC"}]}"#;
        let info = ParsedVideoProbe::parse(bytes)?.to_info()?;
        assert_eq!(info.content_type, "video/mp4; codecs=\"avc1.640028,mp4a.40.2\"");
        assert_eq!(info.duration_secs, 7.5);
        assert!((info.frame_rate - 29.97).abs() < 0.01);
        assert_eq!(info.audio_codec.as_deref(), Some("aac"));
        assert!(
            ParsedVideoProbe::parse(br#"{"format":{"format_name":"matroska","duration":"NaN"},"streams":[]}"#)?
                .to_info()
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn a_negative_video_level_is_treated_as_absent() -> testresult::TestResult {
        let vp9 = br#"{"format":{"format_name":"matroska,webm","duration":"2.0"},"streams":[{"codec_type":"video","codec_name":"vp9","level":-99,"width":320,"height":240,"avg_frame_rate":"30/1"}]}"#;
        let info = ParsedVideoProbe::parse(vp9)?.to_info()?;
        assert_eq!((info.video_codec.as_str(), info.duration_secs), ("vp9", 2.0));
        assert_eq!(info.content_type, "video/webm; codecs=\"vp9\"");
        let h264 = br#"{"format":{"format_name":"mov,mp4,m4a","duration":"2.0"},"streams":[{"codec_type":"video","codec_name":"h264","profile":"High","level":-99,"width":320,"height":240,"avg_frame_rate":"30/1"}]}"#;
        let info = ParsedVideoProbe::parse(h264)?.to_info()?;
        assert_eq!(info.content_type, "video/mp4; codecs=\"avc1.64001F\"");
        Ok(())
    }

    #[test]
    fn an_unreadable_video_probe_output_is_a_server_error() {
        let error = ParsedVideoProbe::parse(b"not json").map(|_| ()).unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::UnexpectedError);
    }
}
