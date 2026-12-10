//! Where this build's bundled components are, and which step applies an update (design.md §9.3, §9.5).

use std::path::{Path, PathBuf};

use omnius_pxna_engine::service::MediaOptions;

/// The distribution is fixed when the daemon is built, and decides where its bundled files are when the configuration omits them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Distribution {
    Docker,
    Windows,
    #[default]
    Source,
}

impl Distribution {
    /// The value that `build.rs` recorded from `PXNA_BUILD_DISTRIBUTION`, which it validates.
    const BUILD: &'static str = env!("PXNA_BUILD_DISTRIBUTION");

    /// The distribution of this build.
    pub fn built() -> Self {
        Self::from_name(Self::BUILD).expect("build.rs accepts only docker, windows, or source")
    }

    /// Reads the value of `PXNA_BUILD_DISTRIBUTION`, or `None` for anything else.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "docker" => Some(Self::Docker),
            "windows" => Some(Self::Windows),
            "source" => Some(Self::Source),
            _ => None,
        }
    }

    /// The value of `PXNA_BUILD_DISTRIBUTION` that builds this distribution.
    pub fn name(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Windows => "windows",
            Self::Source => "source",
        }
    }

    /// The directory that holds the daemon's executable. The Windows package locates its bundled files from it.
    pub fn exe_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// The web build output this distribution bundles, or `None` when it bundles none and the daemon provides only the API.
    pub fn web_dir(self, exe_dir: &Path) -> Option<PathBuf> {
        match self {
            Self::Docker => Some(PathBuf::from("/opt/pxna/web")),
            Self::Windows => Some(exe_dir.join("web")),
            Self::Source => None,
        }
    }

    /// The media executables this distribution bundles, falling back to the names searched from `PATH`.
    /// The Windows package does not bundle heif-dec, which only an image with alpha needs.
    pub fn media_defaults(self, exe_dir: &Path) -> MediaOptions {
        match self {
            Self::Docker | Self::Source => MediaOptions::default(),
            Self::Windows => MediaOptions {
                ffmpeg_path: exe_dir.join("ffmpeg").join("ffmpeg.exe"),
                ffprobe_path: exe_dir.join("ffmpeg").join("ffprobe.exe"),
                ..MediaOptions::default()
            },
        }
    }
}

impl From<Distribution> for omnius_pxna_interface::models::Distribution {
    fn from(value: Distribution) -> Self {
        match value {
            Distribution::Docker => Self::Docker,
            Distribution::Windows => Self::Windows,
            Distribution::Source => Self::Source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_names_of_the_three_distributions_test() {
        assert_eq!(Distribution::from_name("docker"), Some(Distribution::Docker));
        assert_eq!(Distribution::from_name("windows"), Some(Distribution::Windows));
        assert_eq!(Distribution::from_name("source"), Some(Distribution::Source));
        assert_eq!(Distribution::from_name(""), None);
        assert_eq!(Distribution::from_name("Docker"), None);
        for name in ["docker", "windows", "source"] {
            assert_eq!(Distribution::from_name(name).map(Distribution::name), Some(name));
        }
    }

    #[test]
    fn locates_the_bundled_web_output_test() {
        let exe_dir = Path::new("/opt/pxna");
        assert_eq!(Distribution::Docker.web_dir(exe_dir), Some(PathBuf::from("/opt/pxna/web")));
        assert_eq!(Distribution::Windows.web_dir(exe_dir), Some(PathBuf::from("/opt/pxna/web")));
        assert_eq!(Distribution::Source.web_dir(exe_dir), None);
    }

    #[test]
    fn locates_the_bundled_media_tools_test() {
        let exe_dir = Path::new("/opt/pxna");
        assert_eq!(
            Distribution::Windows.media_defaults(exe_dir),
            MediaOptions {
                ffmpeg_path: PathBuf::from("/opt/pxna/ffmpeg/ffmpeg.exe"),
                ffprobe_path: PathBuf::from("/opt/pxna/ffmpeg/ffprobe.exe"),
                ..MediaOptions::default()
            }
        );
        assert_eq!(Distribution::Docker.media_defaults(exe_dir), MediaOptions::default());
        assert_eq!(Distribution::Source.media_defaults(exe_dir), MediaOptions::default());
    }
}
