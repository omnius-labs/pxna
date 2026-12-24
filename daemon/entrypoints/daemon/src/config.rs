use std::path::{Path, PathBuf};

use serde::Deserialize;

use omnius_pxna_engine::{
    model::ImageFormatType,
    service::{ArchiveOptions, EngineConfig, LibraryConfig, ListingConfig, MediaOptions, ThumbnailOptions, TimelineConfig, VideoOptions, WorkOptions, ZipLegacyEncoding},
};

use crate::{distribution::Distribution, prelude::*, usecase::update::UpdateConfig};

const CONFIG_FILE_NAME: &str = "config.toml";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct DaemonConfigToml {
    pub core: CoreConfigToml,
    pub logging: LoggingConfigToml,
    pub libraries: Vec<LibraryConfigToml>,
    #[serde(default)]
    pub storage: StorageConfigToml,
    #[serde(default)]
    pub thumbnail: ThumbnailConfigToml,
    #[serde(default)]
    pub scheduler: WorkOptionsToml,
    #[serde(default)]
    pub media: MediaConfigToml,
    #[serde(default)]
    pub web: WebConfigToml,
    #[serde(default)]
    pub video: VideoOptions,
    #[serde(default)]
    pub listing: ListingConfig,
    #[serde(default)]
    pub timeline: TimelineConfig,
    #[serde(default)]
    pub update: UpdateConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct CoreConfigToml {
    pub state_dir: String,
    pub listen_addr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct LoggingConfigToml {
    pub level: String,
    pub json: bool,
    /// 標準出力に加えて追記するログ file。設定 directory が基準で、省略すると file には出さない。
    #[serde(default)]
    pub file: Option<String>,
    /// 処理時間の計測ログ（`pxna::performance`）を debug で出す。`level` が info でも、この計測だけを有効にする。
    #[serde(default)]
    pub performance: bool,
}

/// `dir` を省略すると、daemon は web を配信せず API だけを提供する。
/// `insecure_cookie` を有効にすると、セッション cookie から `Secure` と `__Host-` 接頭辞を外す。
/// HTTPS を介さずに `localhost` 以外から使い、経路を別の手段（Tailscale など）で守るときだけ有効にする。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct WebConfigToml {
    pub dir: Option<String>,
    #[serde(default)]
    pub insecure_cookie: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct StorageConfigToml {
    #[serde(default)]
    pub archive: ArchiveConfigToml,
}

/// 省略した key は `ArchiveOptions` の既定値を使う。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchiveConfigToml {
    pub cache_capacity_bytes: Option<u64>,
    pub index_cache_capacity_bytes: Option<u64>,
    pub max_nested_depth: Option<usize>,
    pub max_entry_count: Option<usize>,
    pub max_materialized_file_size: Option<u64>,
    pub max_block_extract_bytes: Option<u64>,
    pub extract_timeout_secs: Option<u64>,
    pub max_concurrent_extractions: Option<usize>,
    pub zip_legacy_encoding: Option<String>,
}

impl ArchiveConfigToml {
    fn into_options(self) -> Result<ArchiveOptions> {
        let defaults = ArchiveOptions::default();
        let zip_legacy_encoding = match self.zip_legacy_encoding.as_deref() {
            None => defaults.zip_legacy_encoding,
            Some("cp932") => ZipLegacyEncoding::Cp932,
            Some("none") => ZipLegacyEncoding::None,
            Some(other) => {
                return Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("storage.archive.zip_legacy_encoding must be \"cp932\" or \"none\": {other:?}")));
            }
        };

        let options = ArchiveOptions {
            cache_capacity_bytes: self.cache_capacity_bytes.unwrap_or(defaults.cache_capacity_bytes),
            index_cache_capacity_bytes: self.index_cache_capacity_bytes.unwrap_or(defaults.index_cache_capacity_bytes),
            max_nested_depth: self.max_nested_depth.unwrap_or(defaults.max_nested_depth),
            max_entry_count: self.max_entry_count.unwrap_or(defaults.max_entry_count),
            max_materialized_file_size: self.max_materialized_file_size.unwrap_or(defaults.max_materialized_file_size),
            max_block_extract_bytes: self.max_block_extract_bytes.unwrap_or(defaults.max_block_extract_bytes),
            extract_timeout: self.extract_timeout_secs.map(std::time::Duration::from_secs).unwrap_or(defaults.extract_timeout),
            max_concurrent_extractions: self.max_concurrent_extractions.unwrap_or(defaults.max_concurrent_extractions),
            zip_legacy_encoding,
        };

        options.validate().map_err(|error| {
            let message = error.message().unwrap_or_default().to_string();
            Error::from_error(error, ErrorKind::InvalidFormat).with_message(format!("invalid [storage.archive]: {message}"))
        })?;

        Ok(options)
    }
}

/// 同時実行の枠の数。省略した key は `WorkOptions` の既定値を使う。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkOptionsToml {
    pub image_slots: Option<usize>,
    pub image_interactive_slots: Option<usize>,
    pub process_slots: Option<usize>,
    pub process_interactive_slots: Option<usize>,
    pub video_slots: Option<usize>,
    pub video_interactive_slots: Option<usize>,
}

impl WorkOptionsToml {
    fn into_options(self) -> Result<WorkOptions> {
        let defaults = WorkOptions::default();
        let options = WorkOptions {
            image_slots: self.image_slots.unwrap_or(defaults.image_slots),
            image_interactive_slots: self.image_interactive_slots.unwrap_or(defaults.image_interactive_slots),
            process_slots: self.process_slots.unwrap_or(defaults.process_slots),
            process_interactive_slots: self.process_interactive_slots.unwrap_or(defaults.process_interactive_slots),
            video_slots: self.video_slots.unwrap_or(defaults.video_slots),
            video_interactive_slots: self.video_interactive_slots.unwrap_or(defaults.video_interactive_slots),
        };
        options.validate().map_err(|error| {
            let message = error.message().unwrap_or_default().to_string();
            Error::from_error(error, ErrorKind::InvalidFormat).with_message(format!("invalid [scheduler]: {message}"))
        })?;
        Ok(options)
    }
}

/// 省略した key は `ThumbnailOptions` の既定値を使う。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThumbnailConfigToml {
    pub sizes: Option<Vec<u32>>,
    pub display_sizes: Option<Vec<u32>>,
    pub format: Option<String>,
    pub quality: Option<u8>,
    pub display_quality: Option<u8>,
    pub cache_capacity_bytes: Option<u64>,
    pub display_cache_capacity_bytes: Option<u64>,
    /// `[scheduler]` へ移した key。残っていたら、移す先を示して起動を止める。
    pub max_concurrent_images: Option<usize>,
    pub max_concurrent_videos: Option<usize>,
    pub video_timeout_secs: Option<u64>,
}

/// ffmpeg、ffprobe、heif-dec の場所。サムネイルと動画の再生が共有する。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaConfigToml {
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
    pub heif_dec_path: Option<String>,
}

impl MediaConfigToml {
    fn into_options(self, defaults: MediaOptions) -> MediaOptions {
        MediaOptions {
            ffmpeg_path: self.ffmpeg_path.map(PathBuf::from).unwrap_or(defaults.ffmpeg_path),
            ffprobe_path: self.ffprobe_path.map(PathBuf::from).unwrap_or(defaults.ffprobe_path),
            heif_dec_path: self.heif_dec_path.map(PathBuf::from).unwrap_or(defaults.heif_dec_path),
        }
    }
}

impl ThumbnailConfigToml {
    fn into_options(self) -> Result<ThumbnailOptions> {
        for (key, moved) in [
            ("max_concurrent_images", self.max_concurrent_images.is_some()),
            ("max_concurrent_videos", self.max_concurrent_videos.is_some()),
        ] {
            if moved {
                let replacement = if key == "max_concurrent_videos" { "video_slots" } else { "image_slots" };
                return Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("invalid [thumbnail]: {key} was replaced by {replacement} in [scheduler]")));
            }
        }
        let defaults = ThumbnailOptions::default();
        let format = match self.format.as_deref() {
            None => defaults.format,
            Some("webp") => ImageFormatType::Webp,
            Some("jpeg") => ImageFormatType::Jpeg,
            Some("png") => ImageFormatType::Png,
            Some(other) => {
                return Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("invalid [thumbnail]: format must be \"webp\", \"jpeg\", or \"png\": {other:?}")));
            }
        };
        let options = ThumbnailOptions {
            sizes: self.sizes.unwrap_or(defaults.sizes),
            display_sizes: self.display_sizes.unwrap_or(defaults.display_sizes),
            format,
            quality: self.quality.unwrap_or(defaults.quality),
            display_quality: self.display_quality.unwrap_or(defaults.display_quality),
            cache_capacity_bytes: self.cache_capacity_bytes.unwrap_or(defaults.cache_capacity_bytes),
            display_cache_capacity_bytes: self.display_cache_capacity_bytes.unwrap_or(defaults.display_cache_capacity_bytes),
            video_timeout: self.video_timeout_secs.map(std::time::Duration::from_secs).unwrap_or(defaults.video_timeout),
        };

        options.validate().map_err(|error| {
            let message = error.message().unwrap_or_default().to_string();
            Error::from_error(error, ErrorKind::InvalidFormat).with_message(format!("invalid [thumbnail]: {message}"))
        })?;

        Ok(options)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct LibraryConfigToml {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub readonly: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonConfig {
    /// The distribution of this build, which decides where bundled files are when the configuration omits them.
    pub distribution: Distribution,
    pub core: CoreConfig,
    pub logging: LoggingConfig,
    pub libraries: Vec<LibraryConfig>,
    pub storage: StorageConfig,
    pub thumbnail: ThumbnailOptions,
    pub scheduler: WorkOptions,
    pub media: MediaOptions,
    pub web: WebConfig,
    pub video: VideoOptions,
    pub listing: ListingConfig,
    pub timeline: TimelineConfig,
    /// The update check (design.md §9.5).
    pub update: UpdateConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreConfig {
    pub state_dir: PathBuf,
    pub listen_addr: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggingConfig {
    pub level: String,
    pub json: bool,
    pub file: Option<PathBuf>,
    pub performance: bool,
}

/// daemon が配信する web の成果物の置き場（design.md §10.1）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebConfig {
    pub dir: Option<PathBuf>,
    pub insecure_cookie: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageConfig {
    pub archive: ArchiveOptions,
}

impl DaemonConfig {
    /// What the engine needs of this configuration.
    pub fn engine(&self) -> EngineConfig {
        EngineConfig {
            state_dir: self.core.state_dir.clone(),
            libraries: self.libraries.clone(),
            archive: self.storage.archive.clone(),
            thumbnail: self.thumbnail.clone(),
            scheduler: self.scheduler,
            media: self.media.clone(),
            video: self.video.clone(),
            listing: self.listing.clone(),
            timeline: self.timeline.clone(),
        }
    }

    pub async fn load<P: AsRef<Path>>(dir: P) -> Result<Self> {
        Self::load_with(dir, Distribution::built(), &Distribution::exe_dir()).await
    }

    async fn load_with<P: AsRef<Path>>(dir: P, distribution: Distribution, exe_dir: &Path) -> Result<Self> {
        let dir = dir.as_ref();
        let toml = Self::load_toml(dir).await?;

        let libraries = toml
            .libraries
            .into_iter()
            .map(|lib| {
                LibraryConfig::validate_id(&lib.id)?;

                // state_dir と同じく設定 directory を基準にし、engine が要求する絶対 path にそろえる。
                Ok(LibraryConfig {
                    id: lib.id,
                    name: lib.name,
                    path: std::path::absolute(dir.join(lib.path))?,
                    readonly: lib.readonly,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        LibraryConfig::validate_unique_ids(&libraries)?;

        toml.listing.validate()?;
        toml.timeline.validate(&libraries)?;
        toml.video
            .validate()
            .map_err(|error| Error::from_error(error, ErrorKind::InvalidFormat).with_message("invalid [video] configuration"))?;
        Ok(DaemonConfig {
            distribution,
            core: CoreConfig {
                state_dir: dir.join(toml.core.state_dir),
                listen_addr: toml.core.listen_addr,
            },
            logging: LoggingConfig {
                level: toml.logging.level,
                json: toml.logging.json,
                file: toml.logging.file.map(|file| dir.join(file)),
                performance: toml.logging.performance,
            },
            libraries,
            storage: StorageConfig {
                archive: toml.storage.archive.into_options()?,
            },
            thumbnail: toml.thumbnail.into_options()?,
            scheduler: toml.scheduler.into_options()?,
            media: toml.media.into_options(distribution.media_defaults(exe_dir)),
            video: toml.video,
            listing: toml.listing,
            timeline: toml.timeline,
            update: toml.update,
            // state_dir と同じく設定 directory を基準にする。省略したときは、この配布物に同梱した web を配信する。
            web: WebConfig {
                dir: toml.web.dir.map(|web_dir| dir.join(web_dir)).or_else(|| distribution.web_dir(exe_dir)),
                insecure_cookie: toml.web.insecure_cookie,
            },
        })
    }

    async fn load_toml(dir: &Path) -> Result<DaemonConfigToml> {
        let toml_path = dir.join(CONFIG_FILE_NAME);
        let toml = tokio::fs::read_to_string(toml_path).await?;
        toml::from_str(&toml).map_err(|error| Error::from_error(error, ErrorKind::SerdeError).with_message("failed to parse toml file"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use testresult::TestResult;

    use super::*;

    const BASE_TOML: &str = r#"
        [core]
        state_dir = "./state"
        listen_addr = "0.0.0.0:6050"

        [logging]
        level = "info"
        json = false

        [[libraries]]
        id = "photos"
        name = "Photos"
        path = "/srv/photos"
    "#;

    async fn load(toml: &str) -> Result<DaemonConfig> {
        let dir = tempfile::tempdir()?;
        std::fs::File::create(dir.path().join(CONFIG_FILE_NAME))?.write_all(toml.as_bytes())?;
        DaemonConfig::load(dir.path()).await
    }

    async fn load_for(toml: &str, distribution: Distribution) -> Result<DaemonConfig> {
        let dir = tempfile::tempdir()?;
        std::fs::File::create(dir.path().join(CONFIG_FILE_NAME))?.write_all(toml.as_bytes())?;
        DaemonConfig::load_with(dir.path(), distribution, Path::new("/opt/pxna")).await
    }

    #[tokio::test]
    async fn the_bundled_files_follow_the_distribution_unless_the_configuration_names_them() -> TestResult {
        let docker = load_for(BASE_TOML, Distribution::Docker).await?;
        assert_eq!(docker.distribution, Distribution::Docker);
        assert_eq!(docker.web.dir, Some(PathBuf::from("/opt/pxna/web")));
        assert_eq!(docker.media, MediaOptions::default());

        let windows = load_for(BASE_TOML, Distribution::Windows).await?;
        assert_eq!(windows.web.dir, Some(PathBuf::from("/opt/pxna/web")));
        assert_eq!(
            windows.media,
            MediaOptions {
                ffmpeg_path: PathBuf::from("/opt/pxna/ffmpeg/ffmpeg.exe"),
                ffprobe_path: PathBuf::from("/opt/pxna/ffmpeg/ffprobe.exe"),
                ..MediaOptions::default()
            }
        );

        let source = load_for(BASE_TOML, Distribution::Source).await?;
        assert_eq!(source.web.dir, None);
        assert_eq!(source.media, MediaOptions::default());

        // A path in the configuration wins over the bundled location.
        let configured = load_for(
            &format!("{BASE_TOML}\n[web]\ndir = \"../ui-web/dist\"\n\n[media]\nffmpeg_path = \"/srv/ffmpeg\"\n"),
            Distribution::Windows,
        )
        .await?;
        assert!(configured.web.dir.is_some_and(|dir| dir.ends_with("ui-web/dist")));
        assert_eq!(configured.media.ffmpeg_path, PathBuf::from("/srv/ffmpeg"));
        Ok(())
    }

    #[tokio::test]
    async fn an_omitted_setting_takes_its_default() -> TestResult {
        let config = load(BASE_TOML).await?;
        assert!(config.update.check);
        assert_eq!(config.listing, ListingConfig::default());
        assert_eq!(config.storage.archive, ArchiveOptions::default());
        assert_eq!(config.thumbnail, ThumbnailOptions::default());
        assert_eq!(config.thumbnail.display_sizes, [2048, 4096]);
        assert_eq!(config.thumbnail.format, ImageFormatType::Webp);
        assert_eq!((config.thumbnail.quality, config.thumbnail.display_quality), (80, 90));
        assert_eq!(config.scheduler, WorkOptions::default());
        assert_eq!(config.media, MediaOptions::default());
        assert_eq!((config.logging.file, config.logging.performance), (None, false));
        assert_eq!((config.web.dir, config.web.insecure_cookie), (None, false));
        Ok(())
    }

    /// Each section leaves some keys out, which keep their defaults.
    #[tokio::test]
    async fn a_written_setting_replaces_its_default() -> TestResult {
        let base = BASE_TOML.replace("json = false", "json = false\nfile = \"logs/pxna.log\"\nperformance = true");
        let config = load(&format!(
            r#"{base}
            [update]
            check = false

            [listing]
            snapshot_idle_secs = 7
            snapshot_max_age_secs = 3
            snapshot_capacity_entries = 20
            recursive_max_entries = 10

            [storage.archive]
            cache_capacity_bytes = 1024
            extract_timeout_secs = 10
            zip_legacy_encoding = "none"

            [thumbnail]
            sizes = [64, 256]
            cache_capacity_bytes = 1024
            quality = 30
            display_quality = 100
            video_timeout_secs = 5

            [scheduler]
            image_slots = 2
            process_interactive_slots = 0
            video_slots = 3
            video_interactive_slots = 2

            [media]
            ffmpeg_path = "/opt/ffmpeg/bin/ffmpeg"

            [web]
            insecure_cookie = true

            [[timeline.date_rules]]
            path = "**"
            name = 'IMG-(?P<date>\d{{8}})'
            format = "%Y%m%d"
            "#
        ))
        .await?;

        assert!(!config.update.check);
        assert_eq!(
            config.listing,
            ListingConfig {
                snapshot_idle_secs: 7,
                snapshot_max_age_secs: 3,
                snapshot_capacity_entries: 20,
                recursive_max_entries: 10,
                ..Default::default()
            }
        );
        assert_eq!(config.storage.archive.cache_capacity_bytes, 1024);
        assert_eq!(config.storage.archive.extract_timeout, std::time::Duration::from_secs(10));
        assert_eq!(config.storage.archive.zip_legacy_encoding, ZipLegacyEncoding::None);
        assert_eq!(config.storage.archive.max_nested_depth, ArchiveOptions::default().max_nested_depth);
        assert_eq!(config.thumbnail.sizes, [64, 256]);
        assert_eq!(config.thumbnail.cache_capacity_bytes, 1024);
        assert_eq!(config.thumbnail.display_sizes, ThumbnailOptions::default().display_sizes);
        assert_eq!(config.thumbnail.format, ImageFormatType::Webp);
        assert_eq!((config.thumbnail.quality, config.thumbnail.display_quality), (30, 100));
        assert_eq!(config.thumbnail.video_timeout, std::time::Duration::from_secs(5));
        assert_eq!(
            config.scheduler,
            WorkOptions {
                image_slots: 2,
                process_interactive_slots: 0,
                video_slots: 3,
                video_interactive_slots: 2,
                ..Default::default()
            }
        );
        assert_eq!(config.media.ffmpeg_path, PathBuf::from("/opt/ffmpeg/bin/ffmpeg"));
        assert_eq!(config.media.ffprobe_path, PathBuf::from("ffprobe"));
        assert_eq!(config.media.heif_dec_path, PathBuf::from("heif-dec"));
        assert!(config.logging.performance);
        assert!(config.logging.file.is_some_and(|file| file.ends_with("logs/pxna.log")));
        assert!(config.web.insecure_cookie);
        assert_eq!(config.timeline.date_rules.len(), 1);
        assert_eq!(config.timeline.date_rules[0].path, "**");

        let partial = load(&format!("{BASE_TOML}\n[listing]\nsnapshot_idle_secs = 7\n")).await?;
        assert_eq!(partial.listing.snapshot_capacity_entries, 500_000, "a key left out of a written section");
        Ok(())
    }

    #[tokio::test]
    async fn each_thumbnail_format_name_is_read() -> TestResult {
        for (value, expected) in [("webp", ImageFormatType::Webp), ("jpeg", ImageFormatType::Jpeg), ("png", ImageFormatType::Png)] {
            let toml = format!("{BASE_TOML}\n[thumbnail]\nformat = \"{value}\"\n");
            assert_eq!(load(&toml).await?.thumbnail.format, expected, "{value}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn an_invalid_value_is_refused() -> TestResult {
        for (section, setting) in [
            ("listing", "summary_index_capacity_bytes = 0"),
            ("listing", "snapshot_idle_secs = 0"),
            ("listing", "snapshot_max_age_secs = 0"),
            ("listing", "recursive_max_entries = 0"),
            ("listing", "snapshot_capacity_entries = 200000"),
            ("listing", "recursive_max_entries = 500000"),
            ("thumbnail", "sizes = []"),
            ("thumbnail", "sizes = [0, 128]"),
            ("thumbnail", "cache_capacity_bytes = 0"),
            ("thumbnail", "video_timeout_secs = 0"),
            ("thumbnail", "format = \"gif\""),
            ("thumbnail", "format = \"unknown\""),
            ("thumbnail", "quality = 0"),
            ("thumbnail", "quality = 101"),
            ("thumbnail", "display_quality = 0"),
            ("thumbnail", "display_quality = 101"),
            ("storage.archive", "cache_capacity_bytes = 0"),
            ("storage.archive", "max_nested_depth = 0"),
            ("storage.archive", "zip_legacy_encoding = \"utf16\""),
            ("scheduler", "process_slots = 0"),
            ("scheduler", "video_slots = 0"),
            (
                "[timeline.date_rules]",
                "library = \"missing\"\npath = \"**\"\nname = 'IMG-(?P<date>\\d{8})'\nformat = \"%Y%m%d\"",
            ),
            ("[timeline.date_rules]", "path = \"**\"\nname = 'IMG-(\\d{8})'\nformat = \"%Y%m%d\""),
            (
                "[timeline.date_rules]",
                "path = \"**\"\nname = 'IMG-(?P<date>\\d{8})'\nformat = \"%Y%m%d\"\ntime_zone = \"Not/AZone\"",
            ),
        ] {
            let error = load(&format!("{BASE_TOML}\n[{section}]\n{setting}\n")).await.expect_err(setting);
            assert_eq!(*error.kind(), ErrorKind::InvalidFormat, "[{section}] {setting}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn an_unknown_key_is_refused() -> TestResult {
        for section in ["listing", "media", "thumbnail", "web", "storage.archive"] {
            let error = load(&format!("{BASE_TOML}\n[{section}]\nunknown_key = 1\n")).await.expect_err(section);
            assert_eq!(*error.kind(), ErrorKind::SerdeError, "{section}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_moved_thumbnail_key_names_its_replacement() -> TestResult {
        for (key, replacement) in [("max_concurrent_images", "image_slots"), ("max_concurrent_videos", "video_slots")] {
            let error = load(&format!("{BASE_TOML}\n[thumbnail]\n{key} = 2\n")).await.expect_err(key);
            assert_eq!(*error.kind(), ErrorKind::InvalidFormat, "{key}");
            assert!(
                error.message().unwrap_or_default().contains(&format!("replaced by {replacement} in [scheduler]")),
                "{key}: {error:?}"
            );
        }
        Ok(())
    }

    /// The engine tests cover which ids are valid. The load has to apply both of its checks.
    #[tokio::test]
    async fn a_library_id_that_is_invalid_or_taken_is_refused() -> TestResult {
        for id in ["other/2026", ".", "..", "photos"] {
            let library = format!("\n[[libraries]]\nid = {id:?}\nname = \"Other\"\npath = \"/srv/other\"\n");
            let error = load(&format!("{BASE_TOML}{library}")).await.expect_err(id);
            assert_eq!(*error.kind(), ErrorKind::InvalidFormat, "{id}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_relative_path_starts_at_the_configuration_directory() -> TestResult {
        let dir = tempfile::tempdir()?;
        let toml = format!("{BASE_TOML}\n[web]\ndir = \"../ui-web/dist\"\n");
        std::fs::write(dir.path().join(CONFIG_FILE_NAME), toml)?;
        assert_eq!(DaemonConfig::load(dir.path()).await?.web.dir, Some(dir.path().join("../ui-web/dist")));
        Ok(())
    }

    #[tokio::test]
    async fn a_missing_configuration_file_is_not_created() -> TestResult {
        let dir = tempfile::tempdir()?;
        let config_dir = dir.path().join("missing");
        let error = DaemonConfig::load(&config_dir).await.expect_err("missing config");
        assert_eq!(*error.kind(), ErrorKind::IoError);
        assert!(!config_dir.exists());

        std::fs::write(dir.path().join("pxna.toml"), BASE_TOML)?;
        DaemonConfig::load(dir.path()).await.expect_err("the old name is ignored");
        assert!(!dir.path().join("config.toml").exists());
        Ok(())
    }
}
