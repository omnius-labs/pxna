mod creation_time;
mod image;
mod video;

pub use image::ProbedImage;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::process::Command;

use self::{creation_time::CreationTime, image::ImageProbe, video::VideoProbe};
use super::{VideoInfo, process};
use crate::{core::work::WorkClass, prelude::*};

/// Runs ffprobe as an external process to read the information of images and videos.
///
/// It is not linked into the daemon, so a broken file that crashes ffprobe does not take the daemon with it, and a run past
/// its deadline is stopped by killing the process. The process is also killed when the call is dropped.
#[derive(Debug, Clone)]
pub struct Ffprobe {
    path: PathBuf,
    timeout: Duration,
}

impl Ffprobe {
    /// `path` is a name to look up in `PATH` or an absolute path, and `timeout` is the deadline of one run.
    pub fn new(path: PathBuf, timeout: Duration) -> Self {
        Self { path, timeout }
    }

    /// 再生能力の判定とフレーム生成に必要な、動画の情報を一度に得る。
    pub async fn probe_video_info(&self, file: &Path, class: WorkClass) -> Result<VideoInfo> {
        let mut command = Command::new(&self.path);
        command.args(["-v", "error", "-show_format", "-show_streams", "-of", "json", "-i"]).arg(file);

        let output = process::run(command, self.timeout, class).await?;
        VideoProbe::parse(&output)
    }

    /// ffmpeg で読む画像（HEIC、AVIF など）の幅と高さ、回転（反時計回りの 0、90、180、270 度）、アルファの有無を得る。幅と高さは符号化されたままで、回転を反映しない。
    ///
    /// タイルに分けて符号化された画像は、タイルの stream ではなく、それらを束ねる stream group の寸法を使う。
    /// stream group を出力できない ffprobe（確かめた範囲では 5.1 と 6.1）は、そのオプションを知らずに失敗するので、オプションを外してやり直す。
    pub async fn probe_image_size(&self, file: &Path, class: WorkClass) -> Result<ProbedImage> {
        let probe = |with_stream_groups: bool| {
            let mut command = Command::new(&self.path);
            command.args(["-v", "error", "-show_streams"]);
            if with_stream_groups {
                command.arg("-show_stream_groups");
            }
            command.args(["-of", "json", "-i"]).arg(file);
            process::run(command, self.timeout, class)
        };

        let output = match probe(true).await {
            Ok(output) => output,
            Err(error) if error.message().is_some_and(|message| message.contains("show_stream_groups")) => probe(false).await?,
            Err(error) => return Err(error),
        };
        ImageProbe::parse(&output)
    }

    /// ffprobe で、コンテナか stream の `creation_time` を得る。書かれていなければ `None` にする。
    pub async fn probe_creation_time(&self, file: &Path, class: WorkClass) -> Result<Option<jiff::Timestamp>> {
        let mut command = Command::new(&self.path);
        command
            .args(["-v", "error", "-show_entries", "format_tags=creation_time:stream_tags=creation_time", "-of", "json", "-i"])
            .arg(file);

        let output = process::run(command, self.timeout, class).await?;
        Ok(CreationTime::parse(&output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_missing_ffprobe_is_reported_as_an_environment_problem() {
        let ffprobe = Ffprobe::new(PathBuf::from("/nonexistent/ffprobe"), Duration::from_secs(5));
        let error = ffprobe.probe_video_info(Path::new("a.mp4"), WorkClass::Foreground).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::UnexpectedError);
    }
}
