use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::process::Command;

use super::process;
use crate::{core::work::WorkClass, prelude::*};

/// Runs ffmpeg as an external process to extract images and the frames of videos.
///
/// It is not linked into the daemon, so a broken file that crashes ffmpeg does not take the daemon with it, and a run past
/// its deadline is stopped by killing the process. The process is also killed when the call is dropped.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    path: PathBuf,
    timeout: Duration,
}

impl Ffmpeg {
    /// `path` is a name to look up in `PATH` or an absolute path, and `timeout` is the deadline of one run.
    pub fn new(path: PathBuf, timeout: Duration) -> Self {
        Self { path, timeout }
    }

    /// ffmpeg で読む画像（HEIC、AVIF など）を、1 枚の PPM（P6、8-bit RGB）として取り出す。
    ///
    /// PPM は raw 画素に寸法のヘッダを付けるだけなので、PNG の圧縮より速い。stream を指定せず、ffmpeg の既定の選択に任せる。
    /// タイルの組み立てと `irot` の回転は ffmpeg が反映する（確かめた範囲では ffmpeg 9.0）。
    pub async fn extract_image_pixels(&self, file: &Path, class: WorkClass) -> Result<Vec<u8>> {
        let mut command = Command::new(&self.path);
        command.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"]).arg(file).args([
            "-frames:v",
            "1",
            "-an",
            "-sn",
            "-pix_fmt",
            "rgb24",
            "-f",
            "image2pipe",
            "-vcodec",
            "ppm",
            "-",
        ]);
        process::run(command, self.timeout, class).await
    }

    /// ffmpeg で読む画像（HEIC、AVIF など）を、1 枚の PNG として取り出す。
    ///
    /// JXL のように、ffmpeg が主画像のアルファをそのまま返す形式で使う。stream を指定せず、ffmpeg の既定の選択に任せる。
    pub async fn extract_image(&self, file: &Path, class: WorkClass) -> Result<Vec<u8>> {
        let output_dir = tempfile::tempdir()?;
        let output_path = output_dir.path().join("image.png");

        let mut command = Command::new(&self.path);
        command
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
            .arg(file)
            .args(["-frames:v", "1", "-an", "-sn"])
            .arg(&output_path);
        process::run(command, self.timeout, class).await?;
        process::read_output(&output_path, file).await
    }

    /// 指定した位置（秒）のフレームを、1 回の ffmpeg の実行で PNG として取り出す。
    ///
    /// 位置ごとに `-ss` を付けた入力を並べ、キーフレーム単位で移る。一覧で眺めるためのフレームに正確な時刻は要らず、デコードする量が少ないほど速い。
    /// 動画の終わりを超えた位置など、取り出せなかったフレームは結果から除く。
    pub async fn extract_frames(&self, file: &Path, positions_secs: &[f64], class: WorkClass) -> Result<Vec<Vec<u8>>> {
        let output_dir = tempfile::tempdir()?;
        let frame_path = |index: usize| output_dir.path().join(format!("{index}.png"));

        let mut command = Command::new(&self.path);
        command.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
        for position in positions_secs {
            command.arg("-ss").arg(format!("{position:.3}")).arg("-i").arg(file);
        }
        for index in 0..positions_secs.len() {
            command
                .arg("-map")
                .arg(format!("{index}:v:0"))
                .args(["-frames:v", "1", "-an", "-sn"])
                .arg(frame_path(index));
        }
        process::run(command, self.timeout, class).await?;

        let mut frames = Vec::new();
        for index in 0..positions_secs.len() {
            match tokio::fs::read(frame_path(index)).await {
                Ok(bytes) if !bytes.is_empty() => frames.push(bytes),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        if frames.is_empty() {
            return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("no frame can be read: {}", file.display())));
        }
        Ok(frames)
    }
}

/// 動画から取り出すフレームの数と位置。長さに対する割合で決める。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSpec {
    pub count: usize,
    pub start_ratio: f64,
    pub end_ratio: f64,
}

impl FrameSpec {
    /// 長さの 10% から 90% までを等間隔に 8 点とる。先頭の 0% を避けるのは、冒頭が黒い画面やロゴであることがあるためである。
    pub const DEFAULT: Self = Self {
        count: 8,
        start_ratio: 0.1,
        end_ratio: 0.9,
    };

    /// 動画の長さ（秒）から、取り出す位置（秒）を決める。
    pub fn positions(&self, duration_secs: f64) -> Vec<f64> {
        let step = match self.count {
            0 | 1 => 0.0,
            count => (self.end_ratio - self.start_ratio) / (count - 1) as f64,
        };
        (0..self.count.max(1)).map(|index| duration_secs * (self.start_ratio + step * index as f64)).collect()
    }

    /// キャッシュのキーに含める、割合の固定小数点表現（千分率）。
    pub fn key_parts(&self) -> [u32; 3] {
        [self.count as u32, (self.start_ratio * 1000.0).round() as u32, (self.end_ratio * 1000.0).round() as u32]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_evenly_spaced_between_the_ratios() {
        let positions = FrameSpec::DEFAULT.positions(100.0);
        assert_eq!(positions.len(), 8);
        assert!((positions[0] - 10.0).abs() < 1e-9);
        assert!((positions[7] - 90.0).abs() < 1e-9);
        assert!(positions.windows(2).all(|pair| ((pair[1] - pair[0]) - 80.0 / 7.0).abs() < 1e-9));
    }

    /// Compatibility: the values are part of the cache key of a video, so a change makes every cached image of a video unused.
    #[test]
    fn key_parts_are_stable() {
        assert_eq!(FrameSpec::DEFAULT.key_parts(), [8, 100, 900]);
    }

    #[tokio::test]
    async fn a_missing_ffmpeg_is_reported_as_an_environment_problem() {
        let ffmpeg = Ffmpeg::new(PathBuf::from("/nonexistent/ffmpeg"), Duration::from_secs(5));
        let error = ffmpeg.extract_frames(Path::new("a.mp4"), &[1.0], WorkClass::Foreground).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::UnexpectedError);
        let error = ffmpeg.extract_image_pixels(Path::new("a.avif"), WorkClass::Foreground).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::UnexpectedError);
    }
}
