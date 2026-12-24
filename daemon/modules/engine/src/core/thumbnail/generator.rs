use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    time::Duration,
};

use image::DynamicImage;
use tokio_util::bytes::Bytes;
use tracing::{Instrument as _, Span, field::Empty};

use crate::{
    core::{
        image::{ImageConvertOptions, ImageConverter, SizeSteps},
        media::{FrameSpec, MediaKind, MediaOptions, MediaTools},
        thumbnail::{
            cache::{CacheBucket, CachedImage, ThumbnailCache, ThumbnailCacheOptions},
            key::{ThumbnailKey, ThumbnailKeyHasher},
            request::{Thumbnail, ThumbnailRequest, ThumbnailVariant},
            source_job::{Created, Outcome, SourceJobs},
        },
        work::{WorkClass, WorkPermit, WorkPools},
    },
    perf_span,
    prelude::*,
    service::{EntryCacheKey, MediaInfo, MediaInfoService, NestedFsEntry, ResolvedStoragePath, StorageService},
};

const GIB: u64 = 1024 * 1024 * 1024;

/// How many of the smallest size steps one generation also produces, in both shapes, for the viewer's filmstrip.
const COMPANION_STEPS: usize = 3;

/// How many times a request places itself in source jobs before it gives up. It places again only when the job it waited for did not leave its image.
const MAX_PLACEMENTS: usize = 3;

/// 動画から取り出すフレームの数と位置。設定ファイルからは指定できず、ここから渡す。
const FRAME_SPEC: FrameSpec = FrameSpec::DEFAULT;

/// 生成の中のストレージ読み取りと外部プロセスの段。要求が Interactive でも Foreground に置く。
///
/// 要求の段は生成の枠だけを決める。読み取りまで Interactive にすると、Interactive は同じ資源で
/// Foreground を保留するので、画面の再検証が一覧の列挙を止めてしまう。
const READ_CLASS: WorkClass = WorkClass::Foreground;

/// サムネイルの生成とキャッシュの設定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailOptions {
    /// サムネイルとスプライトシートの幅と高さを切り上げる先のサイズ段階。
    pub sizes: Vec<u32>,
    /// 表示用画像の長辺を収める先のサイズ段階。
    pub display_sizes: Vec<u32>,
    /// 要求で形式を指定しないときの出力形式。
    pub format: ImageFormatType,
    /// サムネイルとスプライトシートの非可逆の圧縮の品質（1 から 100）。
    pub quality: u8,
    /// 表示用画像の非可逆の圧縮の品質（1 から 100）。
    pub display_quality: u8,
    pub cache_capacity_bytes: u64,
    pub display_cache_capacity_bytes: u64,
    /// 1 回の ffmpeg の実行の期限。
    pub video_timeout: Duration,
}

impl Default for ThumbnailOptions {
    fn default() -> Self {
        Self {
            sizes: vec![128, 256, 512, 1024],
            display_sizes: vec![2048, 4096],
            format: ImageFormatType::Webp,
            quality: 80,
            display_quality: 90,
            cache_capacity_bytes: 2 * GIB,
            display_cache_capacity_bytes: 2 * GIB,
            video_timeout: Duration::from_secs(60),
        }
    }
}

impl ThumbnailOptions {
    /// 設定として正しいかを確かめる。
    pub fn validate(&self) -> Result<()> {
        self.steps().map(|_| ())
    }

    fn steps(&self) -> Result<(SizeSteps, SizeSteps)> {
        let positive = self.cache_capacity_bytes > 0 && self.display_cache_capacity_bytes > 0 && !self.video_timeout.is_zero();
        if !positive {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("thumbnail capacities, concurrency, and the timeout must be greater than zero"));
        }
        if self.format == ImageFormatType::Unknown {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("thumbnail format must be webp, jpeg, or png"));
        }
        if !(1..=100).contains(&self.quality) || !(1..=100).contains(&self.display_quality) {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("thumbnail quality and display_quality must be between 1 and 100"));
        }
        Ok((SizeSteps::new(self.sizes.clone())?, SizeSteps::new(self.display_sizes.clone())?))
    }
}

/// 画像、動画、フォルダ、archive から、サムネイルと表示用画像を生成してキャッシュする。
///
/// 生成は要求を受けたときにだけ行う。同じ画像への要求は、どの接続からのものでも 1 つの source job にまとめ、
/// 1 つの画像を同時に 2 回デコードしない（docs/design/thumbnail.md §7）。
#[derive(Clone)]
pub struct ThumbnailGenerator {
    inner: Arc<Inner>,
}

struct Inner {
    fs: Arc<StorageService>,
    cache: ThumbnailCache,
    selection: super::selection::RepresentativeSelection,
    tools: MediaTools,
    media_info: Arc<MediaInfoService>,
    sizes: SizeSteps,
    display_sizes: SizeSteps,
    /// The configured default format. Companions use it whatever format the request names.
    format: ImageFormatType,
    quality: u8,
    display_quality: u8,
    pools: WorkPools,
    jobs: Jobs,
}

/// 要求を、サイズ段階へ切り上げた、キャッシュのキーに含める条件にそろえたもの。
#[derive(Debug, Clone)]
struct Plan {
    variant: ThumbnailVariant,
    bucket: CacheBucket,
    convert: ImageConvertOptions,
}

/// How an output of a source job is made from the decoded source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputShape {
    /// One resized image: the decoded image, or a video's first frame.
    Single,
    /// A video's frames resized and laid out in one row.
    Sprite,
}

/// One image that a source job makes.
#[derive(Debug, Clone)]
struct OutputSpec {
    /// `None` when the source has no cache key: the image is made for its request and not stored.
    key: Option<ThumbnailKey>,
    convert: ImageConvertOptions,
    shape: OutputShape,
    bucket: CacheBucket,
    /// A requested image fails its request when it cannot be made. A companion is dropped with a log.
    requested: bool,
}

/// What a source job made, by key.
#[derive(Debug, Default)]
struct JobOutput {
    images: HashMap<ThumbnailKey, CachedImage>,
    /// The requested images that could not be made.
    errors: HashMap<ThumbnailKey, Error>,
}

impl JobOutput {
    /// `results` is aligned with `specs`.
    fn collect(specs: &[OutputSpec], results: Vec<Result<CachedImage>>) -> Self {
        let mut output = Self::default();
        for (spec, result) in specs.iter().zip(results) {
            let Some(key) = &spec.key else {
                continue;
            };
            match result {
                Ok(image) => {
                    output.images.insert(key.clone(), image);
                }
                Err(error) if spec.requested => {
                    output.errors.insert(key.clone(), error);
                }
                Err(error) => warn!(error = ?error, "failed to make a companion thumbnail, so it is dropped"),
            }
        }
        output
    }

    /// `Error` cannot be cloned, so each item gets a copy with the same kind and message.
    fn error_for(&self, key: &ThumbnailKey) -> Option<Error> {
        self.errors.get(key).map(|error| {
            let message = error.message().map(str::to_string).unwrap_or_else(|| error.kind().to_string());
            Error::new(error.kind().clone()).with_internal_message(message)
        })
    }
}

/// Where a request points: the file whose image it asks for, and the plan and key of that image.
struct Located {
    target: ResolvedStoragePath,
    kind: MediaKind,
    plan: Plan,
    /// `None` for a file that cannot be cached.
    source: Option<SourceId>,
    requested_key: Option<ThumbnailKey>,
}

/// What the items of one source job share: the file, its kind, and which source it is.
struct SourceContext {
    target: ResolvedStoragePath,
    kind: MediaKind,
    source: SourceId,
}

/// Source jobs by the source's key. An item carries its plan, and a job's output is read by key.
type Jobs = SourceJobs<ThumbnailKey, ThumbnailKey, Plan, JobOutput>;

/// Ends the job in the table when its task ends, also when the task panics, so that nothing waits for it forever.
struct JobGuard {
    jobs: Jobs,
    source: ThumbnailKey,
    id: u64,
    finished: bool,
}

impl JobGuard {
    fn finish(&mut self, outcome: Outcome<JobOutput>) {
        self.jobs.finish(&self.source, self.id, outcome);
        self.finished = true;
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.finish(Err(Arc::new(Error::new(ErrorKind::TaskError).with_internal_message("the source job ended unexpectedly"))));
        }
    }
}

/// キャッシュの key に含める、元の file を指す値。
#[derive(Clone)]
enum SourceId {
    Local { path: String, len: u64, modified_secs: i64, modified_nanos: u32 },
    Archive(EntryCacheKey),
}

impl SourceId {
    /// The key of the source itself, apart from any conversion. Source jobs are placed by it.
    fn key(&self) -> ThumbnailKey {
        let mut hasher = ThumbnailKeyHasher::new();
        hasher.field(b"source");
        match self {
            Self::Local {
                path,
                len,
                modified_secs,
                modified_nanos,
            } => {
                hasher.field(b"local").field(path.as_bytes()).field(&len.to_be_bytes());
                hasher.field(&modified_secs.to_be_bytes()).field(&modified_nanos.to_be_bytes());
            }
            Self::Archive(key) => {
                hasher.field(b"archive").field(key.to_hex().as_bytes());
            }
        }
        hasher.finish()
    }
}

impl ThumbnailGenerator {
    pub async fn open(
        fs: Arc<StorageService>,
        cache_dir: &Path,
        options: ThumbnailOptions,
        media: MediaOptions,
        media_info: Arc<MediaInfoService>,
        pools: WorkPools,
    ) -> Result<Self> {
        let (sizes, display_sizes) = options.steps()?;
        let cache = ThumbnailCache::open(
            cache_dir,
            ThumbnailCacheOptions {
                thumbnail_capacity_bytes: options.cache_capacity_bytes,
                display_capacity_bytes: options.display_cache_capacity_bytes,
            },
        )
        .await?;

        Ok(Self {
            inner: Arc::new(Inner {
                selection: super::selection::RepresentativeSelection::new(),
                fs,
                cache,
                tools: MediaTools::new(media, options.video_timeout),
                media_info,
                sizes,
                display_sizes,
                format: options.format,
                quality: options.quality,
                display_quality: options.display_quality,
                pools,
                jobs: SourceJobs::new(),
            }),
        })
    }

    /// file にはその file のサムネイルを返す。フォルダと archive には、直下の代表の file のサムネイルを返す。
    pub async fn generate(&self, path: &NestedPath, request: &ThumbnailRequest) -> Result<Thumbnail> {
        self.generate_resolved(self.inner.fs.resolve_entry(path, READ_CLASS).await?, request).await
    }

    /// daemon の境界探索で得た driver を、そのまま生成に使う。
    pub async fn generate_resolved(&self, resolved: ResolvedStoragePath, request: &ThumbnailRequest) -> Result<Thumbnail> {
        let span = perf_span!("thumbnail_generate", variant = ?request.variant, name = Empty, kind = Empty, cache_hit = Empty);
        self.generate_traced(resolved, request).instrument(span).await
    }

    /// The key `generate_resolved` would give the image of this request, without reading the cache or generating anything.
    /// `None` for a file that cannot be cached. The key changes when the file is replaced or the representative of a folder changes,
    /// so a client that holds an image with this key knows whether it is still the current one.
    pub async fn current_key(&self, resolved: ResolvedStoragePath, request: &ThumbnailRequest) -> Result<Option<String>> {
        let located = self.inner.locate(resolved, request).await?;
        Ok(located.requested_key.map(|key| key.hex().to_string()))
    }

    /// Forgets the representatives that a change at the physical `path` can have changed, so that no folder keeps a selection that the change made wrong.
    pub fn forget_selections(&self, path: &Path) {
        self.inner.selection.changed(path);
    }

    /// `generate_resolved` の本体。結果の分かった field を、外側の `thumbnail_generate` の span に記録する。
    async fn generate_traced(&self, resolved: ResolvedStoragePath, request: &ThumbnailRequest) -> Result<Thumbnail> {
        let inner = &self.inner;
        let Located {
            target,
            kind,
            plan,
            source,
            requested_key,
        } = inner.locate(resolved, request).await?;

        if let Some(key) = &requested_key
            && let Some(hit) = inner.cache.get(key).await?
        {
            Span::current().record("cache_hit", true);
            return Ok(plan.thumbnail(hit, Some(key)));
        }
        Span::current().record("cache_hit", false);

        // 生成枠と同じ画像の生成を待つ時間も含む。生成そのものは `thumbnail_production` が測る。
        let class = request.class;
        let image = async {
            match (source, requested_key.clone()) {
                (Some(source), Some(wanted)) => inner.generate_in_job(Arc::new(SourceContext { target, kind, source }), &plan, wanted, class).await,
                _ => inner.generate_alone(&target, kind, &plan, class).await,
            }
        }
        .instrument(perf_span!("thumbnail_generation"))
        .await?;
        Ok(plan.thumbnail(image, requested_key.as_ref()))
    }
}

impl Inner {
    /// Finds the file a request points to, which is the representative for a folder or an archive, and the plan and key of its image.
    /// Records the file name and its kind in the current span.
    async fn locate(&self, resolved: ResolvedStoragePath, request: &ThumbnailRequest) -> Result<Located> {
        let inner = self;
        let path = resolved.path().to_nested_path_buf();
        let entry = resolved.get_entry(READ_CLASS).await?;
        let (target, entry) = match entry.detail.clone() {
            FsEntryDetail::File { archive: false } => (resolved, entry),
            FsEntryDetail::Dir { .. } | FsEntryDetail::File { archive: true } => {
                let mut folder = path.to_nested_path_buf();
                if matches!(entry.detail, FsEntryDetail::File { .. }) {
                    folder.push_archive_root()?;
                }
                let folder = if folder == path { resolved } else { inner.fs.resolve_entry(&folder, READ_CLASS).await? };
                let mut target = inner.selection.select(&folder, READ_CLASS).await?;
                let entry = async {
                    match target.get_listing_entry(READ_CLASS).await {
                        Ok(entry) if matches!(entry.detail, FsEntryDetail::File { .. }) => Ok(entry),
                        Ok(_) => {
                            inner.selection.forget_target(&folder.path().to_nested_path_buf());
                            target = inner.selection.select(&folder, READ_CLASS).await?;
                            target.get_listing_entry(READ_CLASS).await
                        }
                        Err(error) if error.kind() == &ErrorKind::NotFound => {
                            inner.selection.forget_target(&folder.path().to_nested_path_buf());
                            target = inner.selection.select(&folder, READ_CLASS).await?;
                            target.get_listing_entry(READ_CLASS).await
                        }
                        Err(error) => Err(error),
                    }
                }
                .instrument(perf_span!("representative_metadata"))
                .await?;
                if !matches!(entry.detail, FsEntryDetail::File { .. }) {
                    return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message("representative is no longer a file"));
                }
                (target, entry)
            }
            FsEntryDetail::Link { .. } => return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("not a file: {path}"))),
        };

        let name = Inner::file_name(&entry.path);
        let kind = MediaKind::of_name(name).ok_or_else(|| Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("not a supported image or video: {name}")))?;
        Span::current().record("name", name).record("kind", tracing::field::debug(kind));
        if request.variant == ThumbnailVariant::Sprite && kind != MediaKind::Video {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("the sprite variant requires a video"));
        }

        let plan = inner.plan(request)?;
        let source = inner.source_id(&target, &entry);
        let requested_key = source.as_ref().map(|source| plan.key(source, request.variant, kind));
        Ok(Located {
            target,
            kind,
            plan,
            source,
            requested_key,
        })
    }

    /// path の最後の segment の、親を除いた名前。local は host の path、archive 内は `/` 区切りの path である。
    fn file_name(path: &NestedPathBuf) -> &str {
        path.iter().last().and_then(|segment| segment.rsplit(['/', '\\']).next()).unwrap_or_default()
    }

    fn plan(&self, request: &ThumbnailRequest) -> Result<Plan> {
        let (bucket, resize, width, height, quality) = match request.variant {
            ThumbnailVariant::Thumbnail | ThumbnailVariant::Sprite => (
                CacheBucket::Thumbnail,
                request.resize,
                request.width.map(|width| self.sizes.round_up(width)),
                request.height.map(|height| self.sizes.round_up(height)),
                self.quality,
            ),
            // 表示用画像は縦横比を保って長辺を収める。幅と高さのどちらを指定しても、長辺の上限として扱う。
            ThumbnailVariant::Display => {
                let requested = request.width.into_iter().chain(request.height).max();
                let side = requested.map_or(self.display_sizes.max(), |side| self.display_sizes.round_up(side));
                (CacheBucket::Display, ImageResizeType::Fit, Some(side), Some(side), self.display_quality)
            }
        };

        let convert = ImageConvertOptions {
            format_type: request.format,
            quality,
            resize_type: resize,
            resampler_type: ImageResamplerType::Lanczos3,
            anchor_position_type: request.anchor,
            width,
            height,
        };
        ImageConverter::validate(&convert)?;

        Ok(Plan {
            variant: request.variant,
            bucket,
            convert,
        })
    }

    /// Plans the thumbnails that one decode also produces: the smallest size steps in both shapes, which the viewer's filmstrip asks for,
    /// and, for a thumbnail or a sprite, the other shape at the requested size. The keys exclude the primary, so that it is not made twice.
    /// The caller passes a source that has a cache key; a source without one has no companions.
    fn companion_plans(&self, plan: &Plan, kind: MediaKind, source: &SourceId) -> Vec<(ThumbnailKey, ImageConvertOptions)> {
        let option = |resize_type, width, height| ImageConvertOptions {
            format_type: self.format,
            quality: self.quality,
            resize_type,
            resampler_type: ImageResamplerType::Lanczos3,
            anchor_position_type: ImageAnchorPositionType::Center,
            width,
            height,
        };

        let mut options = Vec::new();
        for step in self.sizes.smallest(COMPANION_STEPS) {
            options.push(option(ImageResizeType::Crop, Some(*step), Some(*step)));
            options.push(option(ImageResizeType::Fit, Some(*step), Some(*step)));
        }
        if matches!(plan.variant, ThumbnailVariant::Thumbnail | ThumbnailVariant::Sprite) {
            let other = match plan.convert.resize_type {
                ImageResizeType::Crop => Some(ImageResizeType::Fit),
                ImageResizeType::Fit => Some(ImageResizeType::Crop),
                _ => None,
            };
            if let Some(other) = other {
                options.push(option(other, plan.convert.width, plan.convert.height));
            }
        }

        // A sprite request makes its thumbnail in the same run, so the primary of a sprite is the thumbnail. The sprite's own key has another tag.
        let primary_variant = if plan.variant == ThumbnailVariant::Sprite {
            ThumbnailVariant::Thumbnail
        } else {
            plan.variant
        };
        let mut seen = HashSet::from([plan.key(source, primary_variant, kind)]);
        let companion_plan = |convert: ImageConvertOptions| Plan {
            variant: ThumbnailVariant::Thumbnail,
            bucket: CacheBucket::Thumbnail,
            convert,
        };
        options
            .into_iter()
            .filter_map(|convert| {
                let key = companion_plan(convert.clone()).key(source, ThumbnailVariant::Thumbnail, kind);
                seen.insert(key.clone()).then_some((key, convert))
            })
            .collect()
    }

    /// Drops the outputs that the cache already has, without reading them: the items that want them read the cache after the job.
    /// A failed lookup keeps the output.
    async fn missing_outputs(&self, specs: Vec<OutputSpec>) -> Vec<OutputSpec> {
        let mut missing = Vec::with_capacity(specs.len());
        for spec in specs {
            if let Some(key) = &spec.key {
                match self.cache.contains(key).await {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => warn!(error = ?error, "failed to look up a thumbnail in the cache"),
                }
            }
            missing.push(spec);
        }
        missing
    }

    /// `mtime` を取れない local file は、更新を検知できないため、キャッシュしない。
    fn source_id(&self, path: &ResolvedStoragePath, entry: &NestedFsEntry) -> Option<SourceId> {
        if let Some(key) = path.entry_cache_key() {
            return Some(SourceId::Archive(key));
        }
        entry.meta.modified.map(|modified| SourceId::Local {
            path: entry.path.as_str().to_string(),
            len: entry.meta.len,
            modified_secs: modified.as_second(),
            modified_nanos: modified.subsec_nanosecond() as u32,
        })
    }

    /// 画像の変換と、外部プロセスの ffmpeg と heif-dec は、別の資源として数える。
    /// The ffmpeg runs for videos are a third resource, apart from the image decodes of ffmpeg and heif-dec.
    /// 枠を待つ間に要求が drop されたら、何も始まらない。
    fn pool_for(&self, kind: MediaKind) -> &crate::core::work::WorkPriorityPool {
        match kind {
            MediaKind::Image => &self.pools.cpu,
            MediaKind::FfmpegImage | MediaKind::HeifImage => &self.pools.process_image,
            MediaKind::Video => &self.pools.process_video,
        }
    }

    /// The images a request asks for. A video's thumbnail and sprite sheet are made in one ffmpeg run, so each asks for both.
    /// `source` is `None` for a file that cannot be cached, whose images have no keys.
    fn requested_specs(&self, plan: &Plan, kind: MediaKind, source: Option<&SourceId>) -> Vec<OutputSpec> {
        let key_of = |variant| source.map(|source| plan.key(source, variant, kind));
        let spec = |key, shape, bucket| OutputSpec {
            key,
            convert: plan.convert.clone(),
            shape,
            bucket,
            requested: true,
        };
        if kind == MediaKind::Video && plan.variant != ThumbnailVariant::Display {
            vec![
                spec(key_of(ThumbnailVariant::Thumbnail), OutputShape::Single, plan.bucket),
                spec(key_of(ThumbnailVariant::Sprite), OutputShape::Sprite, CacheBucket::Thumbnail),
            ]
        } else {
            vec![spec(key_of(plan.variant), OutputShape::Single, plan.bucket)]
        }
    }

    /// Fixes what a job makes from its items: every image they ask for, and the companions of each, without duplicates.
    /// Returns the keys of all of them, which later items use to find that this job makes their image.
    fn plan_job(&self, context: &SourceContext, items: &[Plan]) -> (HashSet<ThumbnailKey>, Vec<OutputSpec>) {
        let mut keys = HashSet::new();
        let mut specs = Vec::new();
        for plan in items {
            for spec in self.requested_specs(plan, context.kind, Some(&context.source)) {
                if spec.key.as_ref().is_none_or(|key| keys.insert(key.clone())) {
                    specs.push(spec);
                }
            }
        }
        for plan in items {
            for (key, convert) in self.companion_plans(plan, context.kind, &context.source) {
                if keys.insert(key.clone()) {
                    specs.push(OutputSpec {
                        key: Some(key),
                        convert,
                        shape: OutputShape::Single,
                        bucket: CacheBucket::Thumbnail,
                        requested: false,
                    });
                }
            }
        }
        (keys, specs)
    }

    /// Gets the image of `wanted` through the source job of its source, and makes a job if none can make it.
    /// Dropping the returned future takes the item out of its job; a job that has not started and has no item left never starts.
    async fn generate_in_job(self: &Arc<Self>, context: Arc<SourceContext>, plan: &Plan, wanted: ThumbnailKey, class: WorkClass) -> Result<CachedImage> {
        let source_key = context.source.key();
        for _ in 0..MAX_PLACEMENTS {
            let placed = self.jobs.place(&source_key, &wanted, plan.clone(), class);
            let created = placed.created.is_some();
            if let Some(created) = placed.created {
                tokio::spawn(self.clone().run_job(context.clone(), source_key.clone(), created).in_current_span());
            }
            // The time to wait for a job of the source, which the item may have started itself or joined.
            let output = placed.handle.wait().instrument(perf_span!("thumbnail_job_wait", created)).await?;
            if let Some(image) = output.images.get(&wanted) {
                return Ok(image.clone());
            }
            if let Some(error) = output.error_for(&wanted) {
                return Err(error);
            }
            // The job found the image in the cache, or dropped it as a companion, or its store failed.
            if let Some(image) = self.cache.get(&wanted).await? {
                return Ok(image);
            }
        }
        Err(Error::new(ErrorKind::UnexpectedError).with_internal_message("the image was not produced"))
    }

    /// Runs a source job in a task of its own, so that it runs to the end once it has started, whatever happens to its items.
    async fn run_job(self: Arc<Self>, context: Arc<SourceContext>, source_key: ThumbnailKey, created: Created<JobOutput>) {
        let mut guard = JobGuard {
            jobs: self.jobs.clone(),
            source: source_key.clone(),
            id: created.id,
            finished: false,
        };
        let outcome = self.wait_and_produce(&context, &source_key, &created).await;
        guard.finish(outcome);
    }

    async fn wait_and_produce(self: &Arc<Self>, context: &SourceContext, source_key: &ThumbnailKey, created: &Created<JobOutput>) -> Outcome<JobOutput> {
        let discarded = || Arc::new(Error::new(ErrorKind::UnexpectedError).with_internal_message("the source job was discarded"));

        // The next job of a source starts waiting for its slot when the job decoding the source ends.
        if let Some(previous) = &created.previous {
            let _ = previous.wait().await;
        }

        // Wait for the slot with the class of the job. An Interactive item that joins the job raises its ticket meanwhile.
        let pool = self.pool_for(context.kind);
        let Some(class) = self.jobs.class_of(source_key, created.id) else {
            return Err(discarded());
        };
        let ticket = pool.ticket(class);
        let handle = ticket.handle();
        // An item may have raised the job before the ticket existed, so the ticket takes the job's class when it is attached.
        let Some(class) = self.jobs.attach(source_key, created.id, handle.clone()) else {
            return Err(discarded());
        };
        handle.raise(class);
        let permit = ticket
            .acquire()
            .instrument(perf_span!("thumbnail_permit_wait", class = ?class))
            .await
            .map_err(|_| discarded())?;

        let Some(specs) = self.jobs.start(source_key, created.id, |items| self.plan_job(context, items)) else {
            return Err(discarded());
        };
        self.produce(context, specs, permit)
            .instrument(perf_span!("thumbnail_production"))
            .await
            .map(Arc::new)
            .map_err(Arc::new)
    }

    /// Makes the images of a job and puts them in the cache.
    async fn produce(self: &Arc<Self>, context: &SourceContext, specs: Vec<OutputSpec>, permit: WorkPermit) -> Result<JobOutput> {
        // The images that another job stored meanwhile are not made again. Their items read them from the cache.
        let specs = self.missing_outputs(specs).await;
        if specs.is_empty() {
            return Ok(JobOutput::default());
        }
        let results = self.convert_outputs(&context.target, context.kind, &specs, permit).await?;
        let output = JobOutput::collect(&specs, results);
        self.store(&specs, &output).instrument(perf_span!("thumbnail_store")).await;
        Ok(output)
    }

    /// Gets the image of a file that cannot be cached, for its request alone. If the request is dropped, the generation stops.
    async fn generate_alone(self: &Arc<Self>, target: &ResolvedStoragePath, kind: MediaKind, plan: &Plan, class: WorkClass) -> Result<CachedImage> {
        let permit = self.pool_for(kind).ticket(class).acquire().await?;
        let specs = self.requested_specs(plan, kind, None);
        let results = self.convert_outputs(target, kind, &specs, permit).instrument(perf_span!("thumbnail_production")).await?;
        let wanted = if plan.variant == ThumbnailVariant::Sprite {
            OutputShape::Sprite
        } else {
            OutputShape::Single
        };
        specs
            .iter()
            .zip(results)
            .find_map(|(spec, result)| (spec.shape == wanted).then_some(result))
            .unwrap_or_else(|| Err(Error::new(ErrorKind::UnexpectedError).with_internal_message("the image was not produced")))
    }

    /// Decodes the file once and makes every image of `specs` from it. The results are aligned with `specs`.
    /// An error is a failure of the file, not of one image: the file could not be read or decoded.
    async fn convert_outputs(&self, target: &ResolvedStoragePath, kind: MediaKind, specs: &[OutputSpec], permit: WorkPermit) -> Result<Vec<Result<CachedImage>>> {
        // 変換が終わるまで、archive 内の file の lease を保つ。
        let file = target.materialize_file(READ_CLASS).instrument(perf_span!("thumbnail_materialize")).await?;
        let results = async {
            Ok::<_, Error>(match kind {
                MediaKind::Image => {
                    let read = perf_span!("thumbnail_source_read", bytes = Empty);
                    let input = tokio::fs::read(file.path()).instrument(read.clone()).await?;
                    read.record("bytes", input.len());
                    self.convert_many(permit, input, specs.to_vec()).await?
                }
                MediaKind::FfmpegImage | MediaKind::HeifImage => {
                    let decode = perf_span!("thumbnail_external_decode", bytes = Empty);
                    let input = self.decode_ffmpeg_image(target, file.path(), kind, READ_CLASS).instrument(decode.clone()).await?;
                    decode.record("bytes", input.len());
                    self.convert_many(permit, input, specs.to_vec()).await?
                }
                MediaKind::Video => self.produce_video(permit, file.path(), target, specs.to_vec()).await?,
            })
        }
        .instrument(perf_span!("thumbnail_convert"))
        .await?;

        // The conversion is done and its slot went back with the blocking job, so the next generation can start while this one stores.
        Ok(results)
    }

    /// キャッシュへ入れられなくても、生成した画像は返す。
    ///
    /// All entries go in one batch: the companions first, then the requested images, so that a small bucket
    /// evicts the oldest companions and not the images that were just requested.
    /// An entry that exceeds the bucket is skipped, and a failed store is logged. Neither fails the response.
    async fn store(&self, specs: &[OutputSpec], output: &JobOutput) {
        let mut entries: Vec<(&ThumbnailKey, CacheBucket, &CachedImage)> = Vec::new();
        for requested in [false, true] {
            for spec in specs.iter().filter(|spec| spec.requested == requested) {
                if let Some(key) = &spec.key
                    && let Some(image) = output.images.get(key)
                {
                    entries.push((key, spec.bucket, image));
                }
            }
        }

        match self.cache.put_many(&entries).await {
            Ok(stored) => {
                if stored.contains(&false) {
                    debug!("a thumbnail is larger than the cache bucket, so it is not stored");
                }
            }
            Err(error) => warn!(error = ?error, "failed to store thumbnails in the cache"),
        }
    }

    /// Decodes the input once, then resizes and encodes every image of `specs` from that one decoded image.
    /// The results are aligned with `specs`. A decode failure fails the whole call.
    async fn convert_many(&self, permit: WorkPermit, input: Vec<u8>, specs: Vec<OutputSpec>) -> Result<Vec<Result<CachedImage>>> {
        permit
            .run_blocking(move || -> Result<Vec<Result<CachedImage>>> {
                let image = ImageConverter::decode(&input).map_err(Self::decode_error)?;
                Ok(specs
                    .iter()
                    .map(|spec| match spec.shape {
                        OutputShape::Single => Self::convert_decoded(&image, &spec.convert).map_err(Self::decode_error),
                        OutputShape::Sprite => Err(Error::new(ErrorKind::InvalidInput).with_internal_message("a sprite sheet requires a video")),
                    })
                    .collect())
            })
            .await?
    }

    fn convert_decoded(image: &DynamicImage, options: &ImageConvertOptions) -> Result<CachedImage> {
        let resized = ImageConverter::resize_ref(image, options)?;
        Ok(CachedImage {
            bytes: Bytes::from(ImageConverter::encode(&resized, options.format_type, options.quality)?),
            frame_count: None,
        })
    }

    /// 動画のフレームを取り出し、`specs` の画像を作る。結果は `specs` と同じ並びで返す。
    /// サムネイルと表示用画像は最初のフレームから、スプライトシートはすべてのフレームを縮小して横に並べて作る。
    /// スプライトシートがなければ、最初のフレームだけを取り出す。
    ///
    /// Only the first frame is kept at full size, for the single images and the heads of the sprite sheets. The other frames are decoded, resized, and dropped one at a time.
    async fn produce_video(&self, permit: WorkPermit, file: &Path, source: &ResolvedStoragePath, specs: Vec<OutputSpec>) -> Result<Vec<Result<CachedImage>>> {
        let duration = self.media_info.probe_video(source, READ_CLASS).await?.duration_secs;
        let mut positions = FRAME_SPEC.positions(duration);
        if !specs.iter().any(|spec| spec.shape == OutputShape::Sprite) {
            positions.truncate(1);
        }
        let frames = self.tools.extract_frames(file, &positions, READ_CLASS).await?;

        permit
            .run_blocking(move || -> Result<Vec<Result<CachedImage>>> {
                let first = frames
                    .first()
                    .ok_or_else(|| Error::new(ErrorKind::UnexpectedError).with_internal_message("no frame was extracted from the video"))
                    .and_then(|frame| ImageConverter::decode(frame))
                    .map_err(Self::decode_error)?;

                // The head of a sprite sheet is its first frame, resized once and also used for the single image of the same conditions.
                let heads: Vec<Option<Result<DynamicImage>>> = specs
                    .iter()
                    .map(|spec| (spec.shape == OutputShape::Sprite).then(|| ImageConverter::resize_ref(&first, &spec.convert).map(std::borrow::Cow::into_owned)))
                    .collect();
                let mut results: Vec<Option<Result<CachedImage>>> = specs
                    .iter()
                    .map(|spec| {
                        (spec.shape == OutputShape::Single).then(|| {
                            let shared_head = specs.iter().zip(&heads).find_map(|(other, head)| match head {
                                Some(Ok(head)) if other.shape == OutputShape::Sprite && other.convert == spec.convert => Some(head),
                                _ => None,
                            });
                            match shared_head {
                                Some(head) => ImageConverter::encode(head, spec.convert.format_type, spec.convert.quality).map(|bytes| CachedImage {
                                    bytes: Bytes::from(bytes),
                                    frame_count: None,
                                }),
                                None => Self::convert_decoded(&first, &spec.convert),
                            }
                            .map_err(Self::decode_error)
                        })
                    })
                    .collect();
                drop(first);

                for (index, (spec, head)) in specs.iter().zip(heads).enumerate() {
                    let Some(head) = head else {
                        continue;
                    };
                    results[index] = Some(head.map_err(Self::decode_error).and_then(|head| {
                        let mut resized = vec![head];
                        for frame in &frames[1..] {
                            resized.push(
                                ImageConverter::decode(frame)
                                    .and_then(|image| ImageConverter::resize(image, &spec.convert))
                                    .map_err(Self::decode_error)?,
                            );
                        }
                        Ok(CachedImage {
                            bytes: Bytes::from(ImageConverter::encode(
                                &ImageConverter::tile_horizontally(&resized),
                                spec.convert.format_type,
                                spec.convert.quality,
                            )?),
                            frame_count: Some(resized.len() as u32),
                        })
                    }));
                }
                Ok(results
                    .into_iter()
                    .map(|result| result.expect("every output is made from the first frame or the frames"))
                    .collect())
            })
            .await?
    }

    /// ffmpeg で読む画像をデコードする。HEIC/HEIF/AVIF は PPM、それ以外（JXL、JP2）は PNG を使う。
    /// アルファ付きの HEIC/HEIF/AVIF は heif-dec に回し、ffmpeg が失敗したときも heif-dec で読み直す。
    async fn decode_ffmpeg_image(&self, source: &ResolvedStoragePath, file: &Path, kind: MediaKind, class: WorkClass) -> Result<Vec<u8>> {
        let heif_decodable = kind == MediaKind::HeifImage || Self::is_avif(source);
        if !heif_decodable {
            return self.tools.extract_image(file, class).await;
        }
        if self.has_alpha(source, class).await? {
            return self.tools.decode_heif(file, class).await;
        }
        match self.tools.extract_image_pixels(file, class).await {
            Ok(image) => Ok(image),
            Err(error) => {
                warn!(error = ?error, "ffmpeg failed to decode a HEIF or AVIF image, so heif-dec reads it instead");
                self.tools.decode_heif(file, class).await
            }
        }
    }

    /// 拡張子が avif の file か。アルファを保持できる heif-dec に回せるかの判定に使う。
    fn is_avif(source: &ResolvedStoragePath) -> bool {
        Self::file_name(&source.path().to_nested_path_buf())
            .rsplit_once('.')
            .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("avif"))
    }

    /// 画像がアルファの補助画像を持つか。probe に失敗したときは、アルファを見落とさないよう heif-dec に回す。
    async fn has_alpha(&self, source: &ResolvedStoragePath, class: WorkClass) -> Result<bool> {
        match self.media_info.probe(source, class).await {
            Ok(MediaInfo::Image(info)) => Ok(info.has_alpha),
            Ok(_) => Ok(false),
            Err(error) => {
                warn!(error = ?error, "failed to probe an image for alpha, so heif-dec reads it");
                Ok(true)
            }
        }
    }

    /// 拡張子が合っていても中身が読めない file は、`UnsupportedType` にする。
    fn decode_error(error: Error) -> Error {
        match error.kind() {
            ErrorKind::ImageError => Error::from_error(error, ErrorKind::UnsupportedType).with_internal_message("the file cannot be decoded as an image"),
            _ => error,
        }
    }
}

impl Plan {
    /// 動画のキーは、フレームの数と位置を含める。
    fn key(&self, source: &SourceId, variant: ThumbnailVariant, kind: MediaKind) -> ThumbnailKey {
        let mut hasher = ThumbnailKeyHasher::new();
        match source {
            SourceId::Local {
                path,
                len,
                modified_secs,
                modified_nanos,
            } => {
                hasher.field(b"local").field(path.as_bytes()).field(&len.to_be_bytes());
                hasher.field(&modified_secs.to_be_bytes()).field(&modified_nanos.to_be_bytes());
            }
            SourceId::Archive(key) => {
                hasher.field(b"archive").field(key.to_hex().as_bytes());
            }
        }

        let tag = match variant {
            ThumbnailVariant::Thumbnail => "thumbnail",
            ThumbnailVariant::Display => "display",
            ThumbnailVariant::Sprite => "sprite",
        };
        let dimension = |value: Option<u32>| value.unwrap_or(0).to_be_bytes();
        hasher
            .field(tag.as_bytes())
            .field(self.convert.resize_type.as_ref().as_bytes())
            .field(self.convert.anchor_position_type.as_ref().as_bytes())
            .field(self.convert.resampler_type.as_ref().as_bytes())
            .field(self.convert.format_type.as_ref().as_bytes())
            .field(&dimension(self.convert.width))
            .field(&dimension(self.convert.height));
        // 品質は非可逆の形式の出力だけを変える。PNG は品質を使わないので、品質を変えてもキーを変えない。
        if self.convert.format_type != ImageFormatType::Png {
            hasher.field(&[self.convert.quality]);
        }
        // 動画は、表示用画像も、取り出す位置が FRAME_SPEC の始点に依存する。
        if kind == MediaKind::Video {
            for part in FRAME_SPEC.key_parts() {
                hasher.field(&part.to_be_bytes());
            }
        }
        hasher.finish()
    }

    fn thumbnail(&self, image: CachedImage, key: Option<&ThumbnailKey>) -> Thumbnail {
        Thumbnail {
            bytes: image.bytes,
            format: self.convert.format_type,
            frame_count: image.frame_count,
            key: key.map(|key| key.hex().to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Cursor, path::PathBuf, time::SystemTime};

    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    use omnius_core_base::{clock::ClockUtc, tsid::TsidProviderImpl};
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use crate::{
        core::nfs::FileStorageLocal,
        core::work::{WorkBudget, WorkClass, WorkOptions, WorkScheduler},
        service::{ArchiveOptions, ArchiveRuntime, ImageExif, MediaInfo},
    };

    use super::*;

    struct Fixture {
        dir: tempfile::TempDir,
        generator: ThumbnailGenerator,
    }

    impl Fixture {
        async fn new() -> TestResult<Self> {
            Self::open(ThumbnailOptions::default(), MediaOptions::default()).await
        }

        async fn with_options(options: ThumbnailOptions) -> TestResult<Self> {
            Self::open(options, MediaOptions::default()).await
        }

        async fn with_media(media: MediaOptions) -> TestResult<Self> {
            Self::open(ThumbnailOptions::default(), media).await
        }

        async fn open(options: ThumbnailOptions, media: MediaOptions) -> TestResult<Self> {
            let dir = tempfile::tempdir()?;
            let tsid_provider: Arc<Mutex<dyn omnius_core_base::tsid::TsidProvider + Send + Sync>> =
                Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
            let scheduler = Arc::new(WorkScheduler::default());
            let budget = Arc::new(WorkBudget::new(&scheduler));
            let pools = WorkPools::new(&scheduler, &WorkOptions::default());
            let runtime = Arc::new(ArchiveRuntime::open(ArchiveOptions::default(), &dir.path().join("archive-cache"), budget.clone()).await?);
            let fs = Arc::new(StorageService::new(Arc::new(FileStorageLocal::new(tsid_provider, budget.clone())), runtime));
            let media_info = Arc::new(MediaInfoService::new(media.clone(), options.video_timeout, budget));
            let generator = ThumbnailGenerator::open(fs, &dir.path().join("thumbnail"), options, media, media_info, pools).await?;
            Ok(Self { dir, generator })
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        /// Writes a PNG of one color under `name`.
        fn png(&self, name: &str, width: u32, height: u32) -> TestResult<PathBuf> {
            let path = self.path(name);
            std::fs::write(&path, png_bytes(width, height)?)?;
            Ok(path)
        }

        async fn generate(&self, path: &Path, request: &ThumbnailRequest) -> Result<Thumbnail> {
            self.generator.generate(&nested(path), request).await
        }

        async fn resolve(&self, path: &NestedPath) -> Result<ResolvedStoragePath> {
            self.generator.inner.fs.resolve_entry(path, WorkClass::Foreground).await
        }

        async fn source_of(&self, path: &NestedPath) -> TestResult<SourceId> {
            let resolved = self.resolve(path).await?;
            let entry = resolved.get_entry(WorkClass::Foreground).await?;
            Ok(self.generator.inner.source_id(&resolved, &entry).ok_or("the file has no cache key")?)
        }

        async fn image_info(&self, path: &NestedPath) -> TestResult<crate::service::ImageInfo> {
            let source = self.resolve(path).await?;
            match self.generator.inner.media_info.probe(&source, WorkClass::Foreground).await? {
                MediaInfo::Image(info) => Ok(info),
                MediaInfo::Video(_) => Err("an image should give image information".into()),
            }
        }

        fn companion_keys(&self, source: &SourceId, kind: MediaKind, request: &ThumbnailRequest) -> TestResult<Vec<ThumbnailKey>> {
            let inner = &self.generator.inner;
            let plan = inner.plan(request)?;
            Ok(inner.companion_plans(&plan, kind, source).into_iter().map(|(key, _)| key).collect())
        }

        /// The bytes of the images in the cache.
        fn cached_bytes(&self) -> u64 {
            fn walk(dir: &Path) -> u64 {
                std::fs::read_dir(dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| match entry.metadata() {
                        Ok(meta) if meta.is_dir() => walk(&entry.path()),
                        Ok(meta) => meta.len(),
                        Err(_) => 0,
                    })
                    .sum()
            }
            walk(&self.path("thumbnail").join("files"))
        }
    }

    /// External tools that do not exist, so that a test fails when the code runs one of them.
    fn no_tools() -> MediaOptions {
        MediaOptions {
            ffmpeg_path: "/nonexistent/ffmpeg".into(),
            ffprobe_path: "/nonexistent/ffprobe".into(),
            heif_dec_path: "/nonexistent/heif-dec".into(),
        }
    }

    /// Replaces the content with bytes that no decoder reads, and keeps the length and the modification time, which the cache key is made of.
    /// From then on, a request succeeds only if the cache serves it.
    fn make_undecodable(path: &Path) -> TestResult {
        let meta = std::fs::metadata(path)?;
        std::fs::write(path, vec![0; meta.len() as usize])?;
        set_modified(path, meta.modified()?)
    }

    fn set_modified(path: &Path, modified: SystemTime) -> TestResult {
        std::fs::File::options().write(true).open(path)?.set_modified(modified)?;
        Ok(())
    }

    fn png_bytes(width: u32, height: u32) -> TestResult<Vec<u8>> {
        let mut output = Vec::new();
        RgbaImage::from_pixel(width, height, Rgba([10, 20, 30, 255])).write_to(&mut Cursor::new(&mut output), ImageFormat::Png)?;
        Ok(output)
    }

    /// A PNG whose pixels do not compress well, so that the quality and the size change the length of the output.
    fn write_noisy_png(path: &Path, width: u32, height: u32) -> TestResult {
        RgbaImage::from_fn(width, height, |x, y| {
            let v = x.wrapping_mul(2654435761).wrapping_add(y.wrapping_mul(40503)) >> 8;
            Rgba([v as u8, (v >> 3) as u8, (v >> 5) as u8, 255])
        })
        .save_with_format(path, ImageFormat::Png)?;
        Ok(())
    }

    fn write_7z(path: &Path, entries: &[(&str, &[u8])]) -> TestResult {
        let mut writer = sevenz_rust2::ArchiveWriter::create(path)?;
        for (name, content) in entries {
            writer.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(Cursor::new(content.to_vec())))?;
        }
        writer.finish()?;
        Ok(())
    }

    fn request(variant: ThumbnailVariant, side: Option<u32>, format: ImageFormatType, resize: ImageResizeType) -> ThumbnailRequest {
        ThumbnailRequest {
            variant,
            width: side,
            height: side,
            format,
            resize,
            anchor: ImageAnchorPositionType::Center,
            class: if variant == ThumbnailVariant::Display {
                WorkClass::Interactive
            } else {
                WorkClass::Foreground
            },
        }
    }

    /// A JPEG thumbnail. The companions are WebP, so none of them serves this request.
    fn jpeg(side: u32) -> ThumbnailRequest {
        request(ThumbnailVariant::Thumbnail, Some(side), ImageFormatType::Jpeg, ImageResizeType::Fit)
    }

    fn jpeg_display() -> ThumbnailRequest {
        request(ThumbnailVariant::Display, None, ImageFormatType::Jpeg, ImageResizeType::Fit)
    }

    fn jpeg_sprite(side: u32) -> ThumbnailRequest {
        request(ThumbnailVariant::Sprite, Some(side), ImageFormatType::Jpeg, ImageResizeType::Fit)
    }

    /// A thumbnail in the default format, which is the format of the companions.
    fn webp(side: u32, resize: ImageResizeType) -> ThumbnailRequest {
        request(ThumbnailVariant::Thumbnail, Some(side), ImageFormatType::Webp, resize)
    }

    fn webp_display() -> ThumbnailRequest {
        request(ThumbnailVariant::Display, None, ImageFormatType::Webp, ImageResizeType::Fit)
    }

    fn nested(path: &Path) -> NestedPathBuf {
        NestedPathBuf::try_from(path).unwrap()
    }

    fn inside(archive: &Path, name: &str) -> TestResult<NestedPathBuf> {
        let mut path = nested(archive);
        path.push_str(name)?;
        Ok(path)
    }

    fn size(thumbnail: &Thumbnail) -> TestResult<(u32, u32)> {
        let image: DynamicImage = ImageConverter::decode(&thumbnail.bytes)?;
        Ok((image.width(), image.height()))
    }

    /// The key of a default-format thumbnail, which is what a companion is.
    fn companion_key(source: &SourceId, kind: MediaKind, resize: ImageResizeType, side: u32) -> ThumbnailKey {
        Plan {
            variant: ThumbnailVariant::Thumbnail,
            bucket: CacheBucket::Thumbnail,
            convert: ImageConvertOptions {
                format_type: ImageFormatType::Webp,
                quality: 80,
                resize_type: resize,
                resampler_type: ImageResamplerType::Lanczos3,
                anchor_position_type: ImageAnchorPositionType::Center,
                width: Some(side),
                height: Some(side),
            },
        }
        .key(source, ThumbnailVariant::Thumbnail, kind)
    }

    /// An `ffmpeg` that writes a fixed PNG instead of decoding, records each run, and waits while it is held.
    #[cfg(unix)]
    struct FakeFfmpeg {
        dir: tempfile::TempDir,
    }

    #[cfg(unix)]
    impl FakeFfmpeg {
        fn new() -> TestResult<Self> {
            use std::os::unix::fs::PermissionsExt as _;

            let dir = tempfile::tempdir()?;
            std::fs::write(dir.path().join("image.png"), png_bytes(1000, 500)?)?;
            let program = dir.path().join("ffmpeg");
            // The last argument is the output path.
            let script = "#!/bin/sh\ncd \"${0%/*}\" || exit 1\necho run >> runs\nwhile [ -e held ]; do sleep 0.01; done\nfor output; do :; done\ncp image.png \"$output\"\n";
            std::fs::write(&program, script)?;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
            Ok(Self { dir })
        }

        fn media(&self) -> MediaOptions {
            MediaOptions {
                ffmpeg_path: self.dir.path().join("ffmpeg"),
                ..no_tools()
            }
        }

        fn hold(&self) -> TestResult {
            Ok(std::fs::write(self.dir.path().join("held"), b"")?)
        }

        fn release(&self) -> TestResult {
            Ok(std::fs::remove_file(self.dir.path().join("held"))?)
        }

        fn runs(&self) -> usize {
            std::fs::read_to_string(self.dir.path().join("runs")).map_or(0, |runs| runs.lines().count())
        }
    }

    /// A machine without ffmpeg skips the tests of videos. CI requires them.
    fn skip_without_ffmpeg() -> bool {
        let available = ["ffmpeg", "ffprobe"].iter().all(|program| {
            std::process::Command::new(program)
                .arg("-version")
                .output()
                .map(|output| output.status.success())
                .unwrap_or(false)
        });
        if !available {
            assert!(std::env::var_os("PXNA_REQUIRE_FFMPEG").is_none(), "ffmpeg and ffprobe are required in CI");
            eprintln!("skipped: ffmpeg or ffprobe is not available on PATH");
        }
        !available
    }

    /// Some ffmpeg builds leave a decoder out. The Homebrew build used on macOS CI has no JPEG XL decoder.
    fn skip_without_ffmpeg_decoder(decoder: &str) -> bool {
        if skip_without_ffmpeg() {
            return true;
        }
        let listed = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-decoders"])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).to_ascii_lowercase().contains(&decoder.to_ascii_lowercase()))
            .unwrap_or(false);
        if !listed {
            eprintln!("skipped: this ffmpeg build has no {decoder} decoder");
        }
        !listed
    }

    fn skip_without_ffmpeg_encoder(encoder: &str) -> bool {
        if skip_without_ffmpeg() {
            return true;
        }
        let listed = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).lines().any(|line| line.split_whitespace().nth(1) == Some(encoder)))
            .unwrap_or(false);
        if !listed {
            eprintln!("skipped: this ffmpeg build has no {encoder} encoder");
        }
        !listed
    }

    /// Skips when the ffmpeg on PATH is older than the required major version, or does not tell its version.
    /// Of the versions checked, 8.1 and 9.0 assemble the tiles of an image, and only the ffprobe of 9.0 returns the rotation of an assembled image.
    fn skip_before_ffmpeg(required: u32) -> bool {
        if skip_without_ffmpeg() {
            return true;
        }
        let output = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .map(|output| output.stdout)
            .unwrap_or_default();
        let major = String::from_utf8_lossy(&output)
            .strip_prefix("ffmpeg version ")
            .map(|rest| rest.trim_start_matches('n').chars().take_while(char::is_ascii_digit).collect::<String>())
            .and_then(|digits| digits.parse::<u32>().ok());
        let supported = major.is_some_and(|major| major >= required);
        if !supported {
            eprintln!("skipped: ffmpeg {major:?} is older than {required}");
        }
        !supported
    }

    /// The decoder of libheif on PATH. `heif-convert`, its name before 1.17, takes the same arguments.
    /// A machine without libheif skips the tests of HEIF. CI requires them.
    fn heif_decoder() -> Option<&'static str> {
        let found = ["heif-dec", "heif-convert"].into_iter().find(|program| {
            std::process::Command::new(program)
                .arg("--version")
                .output()
                .map(|output| output.status.success())
                .unwrap_or(false)
        });
        if found.is_none() {
            assert!(std::env::var_os("PXNA_REQUIRE_HEIF_DEC").is_none(), "heif-dec or heif-convert is required in CI");
            eprintln!("skipped: neither heif-dec nor heif-convert is available on PATH");
        }
        found
    }

    /// Writes a 320×240 test video.
    fn write_video(path: &Path, seconds: u32, encoder: &[&str]) -> TestResult {
        let source = format!("testsrc=duration={seconds}:size=320x240:rate=10");
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", &source, "-c:v"])
            .args(encoder)
            .arg(path)
            .status()?;
        assert!(status.success(), "ffmpeg failed to create a test video");
        Ok(())
    }

    fn write_mp4(path: &Path, seconds: u32) -> TestResult {
        write_video(path, seconds, &["mpeg4", "-pix_fmt", "yuv420p"])
    }

    /// Writes the files, and returns each path with the size of the image after its tiles are assembled and it is rotated.
    fn write_images(dir: &Path, files: &[(&str, &[u8], (u32, u32))]) -> TestResult<Vec<(PathBuf, (u32, u32))>> {
        files
            .iter()
            .map(|(name, bytes, displayed)| {
                let path = dir.join(name);
                std::fs::write(&path, bytes)?;
                Ok((path, *displayed))
            })
            .collect()
    }

    /// A HEIC that `sips` of macOS wrote, with 1280×960 encoded in six tiles of 512×512, and the same file with its `irot` changed to 90 degrees.
    /// docs/knowledge/ffmpeg-heif-tile-grid.md describes how to make them.
    fn write_tiled_heics(dir: &Path) -> TestResult<Vec<(PathBuf, (u32, u32))>> {
        write_images(
            dir,
            &[
                ("grid.heic", include_bytes!("../../../tests/fixtures/grid.heic"), (1280, 960)),
                ("grid-rot90.heic", include_bytes!("../../../tests/fixtures/grid-rot90.heic"), (960, 1280)),
            ],
        )
    }

    /// Red images whose left half is opaque and right half is transparent, with and without tiles.
    fn write_alpha_images(dir: &Path) -> TestResult<Vec<(PathBuf, (u32, u32))>> {
        write_images(
            dir,
            &[
                ("alpha.heic", include_bytes!("../../../tests/fixtures/alpha.heic"), (512, 512)),
                ("alpha-grid.heic", include_bytes!("../../../tests/fixtures/alpha-grid.heic"), (1024, 1024)),
                ("alpha.avif", include_bytes!("../../../tests/fixtures/alpha.avif"), (512, 512)),
                ("alpha-grid.avif", include_bytes!("../../../tests/fixtures/alpha-grid.avif"), (1024, 1024)),
            ],
        )
    }

    /// The alpha of the left half and of the right half.
    fn alpha_of_halves(image: &DynamicImage) -> (u8, u8) {
        let rgba = image.to_rgba8();
        let (width, middle) = (rgba.width(), rgba.height() / 2);
        (rgba.get_pixel(width / 4, middle)[3], rgba.get_pixel(width * 3 / 4, middle)[3])
    }

    #[tokio::test]
    async fn rounds_the_box_up_to_the_size_steps() -> TestResult {
        let fixture = Fixture::new().await?;
        let file = fixture.png("wide.png", 1000, 500)?;

        let fit = fixture.generate(&file, &jpeg(200)).await?;
        assert_eq!(size(&fit)?, (256, 128), "200 rounds up to 256, and the image fits in it with its aspect ratio");
        assert_eq!(image::guess_format(&fit.bytes)?, ImageFormat::Jpeg);

        let crop = request(ThumbnailVariant::Thumbnail, Some(300), ImageFormatType::Png, ImageResizeType::Crop);
        let cropped = fixture.generate(&file, &crop).await?;
        assert_eq!(size(&cropped)?, (512, 512), "300 rounds up to 512");
        assert_eq!(image::guess_format(&cropped.bytes)?, ImageFormat::Png);
        assert_eq!(cropped.format, ImageFormatType::Png);
        Ok(())
    }

    #[tokio::test]
    async fn display_fits_the_long_edge_into_the_display_step() -> TestResult {
        let fixture = Fixture::new().await?;
        let large = fixture.png("large.png", 4000, 2000)?;
        let small = fixture.png("small.png", 800, 400)?;

        for (file, side, expected, reason) in [
            (&large, Some(2048), (2048, 1024), "the long edge fits in 2048"),
            (&large, Some(3000), (4000, 2000), "3000 rounds up to 4096, which holds the image as it is"),
            (&large, None, (4000, 2000), "without a size, the largest step applies"),
            (&small, Some(2048), (800, 400), "the image is not enlarged"),
        ] {
            let display = request(ThumbnailVariant::Display, side, ImageFormatType::Jpeg, ImageResizeType::Crop);
            assert_eq!(size(&fixture.generate(file, &display).await?)?, expected, "{reason}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn serves_a_repeated_request_from_the_cache() -> TestResult {
        let fixture = Fixture::new().await?;
        let file = fixture.png("a.png", 600, 300)?;
        let first = fixture.generate(&file, &jpeg(256)).await?;
        assert!(first.key.is_some());
        make_undecodable(&file)?;

        assert_eq!(fixture.generate(&file, &jpeg(256)).await?, first);
        assert_eq!(fixture.generate(&file, &jpeg(250)).await?, first, "250 rounds up to the same step");
        let error = fixture.generate(&file, &jpeg(512)).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::UnsupportedType, "another step is another image, so the file is decoded");
        Ok(())
    }

    #[tokio::test]
    async fn display_images_have_a_capacity_of_their_own() -> TestResult {
        // No thumbnail fits in the bucket of thumbnails.
        let fixture = Fixture::with_options(ThumbnailOptions {
            cache_capacity_bytes: 1,
            ..ThumbnailOptions::default()
        })
        .await?;
        let file = fixture.png("a.png", 600, 300)?;
        let display = fixture.generate(&file, &jpeg_display()).await?;
        assert_eq!(
            size(&fixture.generate(&file, &jpeg(256)).await?)?,
            (256, 128),
            "an image that is not cached is still returned"
        );
        make_undecodable(&file)?;

        assert_eq!(fixture.generate(&file, &jpeg_display()).await?, display);
        assert!(fixture.generate(&file, &jpeg(256)).await.is_err(), "the thumbnail was not cached");
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn concurrent_requests_for_one_image_decode_the_file_once() -> TestResult {
        let ffmpeg = FakeFfmpeg::new()?;
        let fixture = Fixture::with_media(ffmpeg.media()).await?;
        let file = fixture.path("a.jxl");
        std::fs::write(&file, b"ffmpeg is fake")?;

        let request = jpeg(256);
        let results = futures::future::try_join_all((0..6).map(|_| fixture.generate(&file, &request))).await?;
        assert!(results.windows(2).all(|pair| pair[0] == pair[1]));
        assert_eq!(ffmpeg.runs(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn a_changed_file_gets_a_new_key() -> TestResult {
        let fixture = Fixture::new().await?;
        let file = fixture.png("a.png", 600, 300)?;
        let before = fixture.generate(&file, &jpeg(256)).await?;

        fixture.png("a.png", 300, 600)?;
        set_modified(&file, SystemTime::now() + Duration::from_secs(10))?;
        let after = fixture.generate(&file, &jpeg(256)).await?;

        assert_ne!(before.key, after.key);
        assert_eq!(size(&after)?, (128, 256));
        Ok(())
    }

    #[tokio::test]
    async fn the_current_key_is_the_key_of_the_image() -> TestResult {
        let fixture = Fixture::new().await?;
        let album = fixture.path("album");
        std::fs::create_dir(&album)?;
        std::fs::write(album.join("note.txt"), b"text")?;
        // Joined by component, because the key holds the path as text and a listing of the folder gives the separator of the OS.
        let file = album.join("1.png");
        std::fs::write(&file, png_bytes(600, 300)?)?;
        let request = jpeg(256);
        let current_key = async |path: &Path| fixture.generator.current_key(fixture.resolve(&nested(path)).await?, &request).await;

        let key = current_key(&file).await?.expect("a file has a key");
        assert_eq!(fixture.generate(&file, &request).await?.key, Some(key.clone()));
        assert_eq!(current_key(&album).await?, Some(key), "a folder gives the key of its representative");

        let empty = fixture.path("empty");
        std::fs::create_dir(&empty)?;
        assert_eq!(*current_key(&empty).await.unwrap_err().kind(), ErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn the_current_key_does_not_decode_the_file() -> TestResult {
        let fixture = Fixture::new().await?;
        let broken = fixture.path("broken.png");
        std::fs::write(&broken, b"this is not a png")?;
        let target = fixture.resolve(&nested(&broken)).await?;
        assert!(fixture.generator.current_key(target, &jpeg(256)).await?.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn rejects_invalid_requests() -> TestResult {
        let fixture = Fixture::new().await?;
        let png = fixture.png("a.png", 100, 100)?;
        let invalid = [
            request(ThumbnailVariant::Thumbnail, Some(100), ImageFormatType::Jpeg, ImageResizeType::Pad),
            request(ThumbnailVariant::Thumbnail, None, ImageFormatType::Jpeg, ImageResizeType::Fit),
            jpeg_sprite(100),
        ];
        for request in invalid {
            let error = fixture.generate(&png, &request).await.unwrap_err();
            assert_eq!(*error.kind(), ErrorKind::InvalidInput, "{request:?}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn rejects_files_that_cannot_be_decoded() -> TestResult {
        let fixture = Fixture::new().await?;
        for name in ["a.txt", "broken.png"] {
            let path = fixture.path(name);
            std::fs::write(&path, b"this is not an image")?;
            let error = fixture.generate(&path, &jpeg(256)).await.unwrap_err();
            assert_eq!(*error.kind(), ErrorKind::UnsupportedType, "{name}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn an_image_inside_an_archive_is_cached_by_the_key_of_its_entry() -> TestResult {
        let fixture = Fixture::new().await?;
        let archive = fixture.path("a.7z");
        write_7z(&archive, &[("dir/x.png", &png_bytes(600, 300)?)])?;
        let entry = inside(&archive, "dir/x.png")?;
        let request = webp(1024, ImageResizeType::Crop);
        assert_eq!(size(&fixture.generator.generate(&entry, &request).await?)?, (1024, 1024));

        // Another image under the key shows that the second request reads the cache and does not decode the entry.
        let key = companion_key(&fixture.source_of(&entry).await?, MediaKind::Image, ImageResizeType::Crop, 1024);
        let stored = CachedImage {
            bytes: Bytes::from_static(b"from the cache"),
            frame_count: None,
        };
        fixture.generator.inner.cache.put_many(&[(&key, CacheBucket::Thumbnail, &stored)]).await?;
        assert_eq!(fixture.generator.generate(&entry, &request).await?.bytes, stored.bytes);
        Ok(())
    }

    #[tokio::test]
    async fn quality_changes_the_key_of_lossy_formats_only() -> TestResult {
        let fixture = Fixture::new().await?;
        let source = SourceId::Local {
            path: "/photos/a.png".to_string(),
            len: 1,
            modified_secs: 1,
            modified_nanos: 0,
        };
        let key = |format, quality| -> TestResult<ThumbnailKey> {
            let mut plan = fixture
                .generator
                .inner
                .plan(&request(ThumbnailVariant::Thumbnail, Some(200), format, ImageResizeType::Fit))?;
            plan.convert.quality = quality;
            Ok(plan.key(&source, ThumbnailVariant::Thumbnail, MediaKind::Image))
        };
        for (format, differs) in [(ImageFormatType::Webp, true), (ImageFormatType::Jpeg, true), (ImageFormatType::Png, false)] {
            assert_eq!(key(format, 30)? != key(format, 90)?, differs, "{format}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn quality_and_display_quality_apply_to_their_own_variants() -> TestResult {
        /// The lengths of a thumbnail and of a display image of the same file.
        async fn lens(options: ThumbnailOptions) -> TestResult<(usize, usize)> {
            let fixture = Fixture::with_options(options).await?;
            let file = fixture.path("noisy.png");
            write_noisy_png(&file, 256, 256)?;
            let display = request(ThumbnailVariant::Display, Some(256), ImageFormatType::Webp, ImageResizeType::Fit);
            Ok((
                fixture.generate(&file, &webp(256, ImageResizeType::Fit)).await?.bytes.len(),
                fixture.generate(&file, &display).await?.bytes.len(),
            ))
        }
        let base = lens(ThumbnailOptions::default()).await?;
        let low_quality = lens(ThumbnailOptions {
            quality: 20,
            ..ThumbnailOptions::default()
        })
        .await?;
        let low_display = lens(ThumbnailOptions {
            display_quality: 20,
            ..ThumbnailOptions::default()
        })
        .await?;
        assert!(low_quality.0 < base.0 && low_quality.1 == base.1, "quality: {base:?} {low_quality:?}");
        assert!(low_display.1 < base.1 && low_display.0 == base.0, "display_quality: {base:?} {low_display:?}");
        Ok(())
    }

    #[test]
    fn rejects_invalid_options() {
        let valid = ThumbnailOptions::default();
        let invalid = [
            ThumbnailOptions { sizes: vec![], ..valid.clone() },
            ThumbnailOptions {
                cache_capacity_bytes: 0,
                ..valid.clone()
            },
            ThumbnailOptions {
                video_timeout: Duration::ZERO,
                ..valid.clone()
            },
            ThumbnailOptions {
                format: ImageFormatType::Unknown,
                ..valid.clone()
            },
            ThumbnailOptions { quality: 0, ..valid.clone() },
            ThumbnailOptions { display_quality: 101, ..valid },
        ];
        for options in invalid {
            assert_eq!(*options.validate().unwrap_err().kind(), ErrorKind::InvalidInput, "{options:?}");
        }
    }

    #[tokio::test]
    async fn a_folder_shares_the_image_of_its_first_file_in_natural_order() -> TestResult {
        let fixture = Fixture::new().await?;
        let album = fixture.path("album");
        std::fs::create_dir_all(album.join("sub"))?;
        std::fs::write(album.join("0.txt"), b"text")?;
        for (name, width) in [("10.png", 100), ("2.png", 200), ("1.png", 300), (".0.png", 50), ("sub/0.png", 50)] {
            fixture.png(&format!("album/{name}"), width, 100)?;
        }

        let representative = fixture.generate(&album, &jpeg(512)).await?;
        assert_eq!(size(&representative)?, (300, 100));
        assert_eq!(representative, fixture.generate(&album.join("1.png"), &jpeg(512)).await?, "the key is the same too");
        Ok(())
    }

    #[tokio::test]
    async fn a_held_representative_that_is_gone_is_selected_again() -> TestResult {
        let fixture = Fixture::new().await?;
        let album = fixture.path("album");
        std::fs::create_dir(&album)?;
        fixture.png("album/1.png", 100, 200)?;
        fixture.png("album/2.png", 200, 100)?;
        // The folder keeps its modification time, so the held selection still looks current.
        let keep_version = || filetime::set_file_mtime(&album, filetime::FileTime::from_unix_time(100, 0));
        keep_version()?;
        assert_eq!(size(&fixture.generate(&album, &jpeg(128)).await?)?, (64, 128));

        std::fs::remove_file(album.join("1.png"))?;
        keep_version()?;
        assert_eq!(size(&fixture.generate(&album, &jpeg(128)).await?)?, (128, 64));

        #[cfg(unix)]
        {
            fixture.png("target.png", 100, 100)?;
            std::fs::remove_file(album.join("2.png"))?;
            std::os::unix::fs::symlink("../target.png", album.join("2.png"))?;
            keep_version()?;
            let error = fixture.generate(&album, &jpeg(128)).await.unwrap_err();
            assert_eq!(*error.kind(), ErrorKind::NotFound, "a link is not a representative");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_folder_without_an_image_of_its_own_is_not_found() -> TestResult {
        let fixture = Fixture::new().await?;
        let folder = fixture.path("docs");
        std::fs::create_dir_all(folder.join("sub"))?;
        std::fs::write(folder.join("a.txt"), b"text")?;
        fixture.png("docs/sub/a.png", 100, 100)?;

        let error = fixture.generate(&folder, &jpeg(256)).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn an_archive_and_the_folders_in_it_return_a_representative() -> TestResult {
        let fixture = Fixture::new().await?;
        let archive = fixture.path("book.7z");
        write_7z(
            &archive,
            &[
                ("cover.png", &png_bytes(400, 200)?),
                ("readme.txt", b"text"),
                ("dir/10.png", &png_bytes(100, 100)?),
                ("dir/2.png", &png_bytes(200, 100)?),
            ],
        )?;
        assert_eq!(size(&fixture.generate(&archive, &jpeg(512)).await?)?, (400, 200));
        let folder = fixture.generator.generate(&inside(&archive, "dir")?, &jpeg(512)).await?;
        assert_eq!(size(&folder)?, (200, 100));

        write_7z(&archive, &[("new.png", &png_bytes(120, 90)?)])?;
        assert_eq!(size(&fixture.generate(&archive, &jpeg(512)).await?)?, (120, 90), "a replaced archive is read again");

        write_7z(&archive, &[("a.txt", b"text")])?;
        let error = fixture.generate(&archive, &jpeg(512)).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn a_sprite_run_also_makes_the_thumbnail_of_the_video() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        let video = fixture.path("clip.mp4");
        write_mp4(&video, 10)?;

        let sprite = fixture.generate(&video, &jpeg_sprite(128)).await?;
        assert_eq!(sprite.frame_count, Some(8));
        assert_eq!(size(&sprite)?, (8 * 128, 96), "eight frames in a row, each fitting in 128 with its aspect ratio");
        make_undecodable(&video)?;

        let thumbnail = fixture.generate(&video, &jpeg(128)).await?;
        assert_eq!(thumbnail.frame_count, None);
        assert_eq!(size(&thumbnail)?, (128, 96));
        assert_ne!(sprite.key, thumbnail.key);
        Ok(())
    }

    #[tokio::test]
    async fn a_vp9_webm_produces_a_thumbnail() -> TestResult {
        if skip_without_ffmpeg_encoder("libvpx-vp9") {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        let video = fixture.path("clip.webm");
        write_video(&video, 2, &["libvpx-vp9", "-b:v", "200k"])?;
        assert_eq!(size(&fixture.generate(&video, &jpeg(128)).await?)?, (128, 96));
        Ok(())
    }

    #[tokio::test]
    async fn media_information_is_held_until_the_file_changes() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        let video = fixture.path("info.mp4");
        let media = &fixture.generator.inner.media_info;
        write_mp4(&video, 3)?;
        let source = fixture.resolve(&nested(&video)).await?;
        assert_eq!(media.probe_video(&source, WorkClass::Foreground).await?.duration_secs, 3.0);

        make_undecodable(&video)?;
        assert_eq!(media.probe_video(&source, WorkClass::Foreground).await?.duration_secs, 3.0, "ffprobe does not run again");

        write_mp4(&video, 4)?;
        assert_eq!(media.probe_video(&source, WorkClass::Foreground).await?.duration_secs, 4.0);
        Ok(())
    }

    #[tokio::test]
    async fn media_information_of_an_image_needs_no_external_tool() -> TestResult {
        let fixture = Fixture::with_media(no_tools()).await?;
        let png = nested(&fixture.png("wide.PNG", 40, 20)?);
        let info = fixture.image_info(&png).await?;
        assert_eq!((info.content_type.as_str(), info.width, info.height), ("image/png", 40, 20));
        assert_eq!(info.exif, ImageExif::default());

        let archive = fixture.path("pics.7z");
        write_7z(&archive, &[("inner.png", &png_bytes(30, 10)?)])?;
        let info = fixture.image_info(&inside(&archive, "inner.png")?).await?;
        assert_eq!((info.width, info.height), (30, 10));
        Ok(())
    }

    #[tokio::test]
    async fn media_information_rejects_a_broken_image_and_an_image_read_as_a_video() -> TestResult {
        let fixture = Fixture::with_media(no_tools()).await?;
        let media = &fixture.generator.inner.media_info;
        let broken = fixture.path("broken.png");
        std::fs::write(&broken, b"not an image")?;
        let broken = fixture.resolve(&nested(&broken)).await?;
        assert_eq!(*media.probe(&broken, WorkClass::Foreground).await.unwrap_err().kind(), ErrorKind::UnsupportedType);

        let png = fixture.resolve(&nested(&fixture.png("a.png", 40, 20)?)).await?;
        assert_eq!(*media.probe_video(&png, WorkClass::Foreground).await.unwrap_err().kind(), ErrorKind::UnsupportedType);
        Ok(())
    }

    #[tokio::test]
    async fn media_information_of_an_ffmpeg_image_comes_from_ffprobe() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        // ffprobe goes by the content and not by the extension, so a PNG under these names takes the path of ffprobe.
        for (name, content_type) in [("IMG_0001.HEIC", "image/heic"), ("photo.avif", "image/avif")] {
            let info = fixture.image_info(&nested(&fixture.png(name, 64, 48)?)).await?;
            assert_eq!((info.content_type.as_str(), info.width, info.height), (content_type, 64, 48));
        }
        Ok(())
    }

    #[tokio::test]
    async fn the_rotation_of_an_ffmpeg_image_is_returned_apart_from_its_stored_size() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        // AVIF images of 64×32 with an `irot` of 90 and 180 degrees.
        let rotated: [(&str, &[u8], u16); 2] = [
            ("rot90.avif", include_bytes!("../../../tests/fixtures/rot90.avif"), 90),
            ("rot180.avif", include_bytes!("../../../tests/fixtures/rot180.avif"), 180),
        ];
        for (name, bytes, _) in rotated {
            std::fs::write(fixture.path(name), bytes)?;
        }
        // Of the versions checked, ffmpeg 8.1.1 reads `irot`, and 5.1, 6.1, and 7.1 neither return the rotation nor apply it when they decode.
        // The returned rotation only has to match what the decode of a thumbnail applies, so the shape of the 90 degree thumbnail decides what to expect.
        let (width, height) = size(&fixture.generate(&fixture.path("rot90.avif"), &jpeg(128)).await?)?;
        let applies_irot = height > width;
        for (name, _, rotation) in rotated {
            let info = fixture.image_info(&nested(&fixture.path(name))).await?;
            let expected = if applies_irot { rotation } else { 0 };
            assert_eq!((info.width, info.height, info.rotation), (64, 32, expected), "{name} (applies irot: {applies_irot})");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_video_inside_an_archive_is_the_representative_of_its_folder() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        let video = fixture.path("clip.mp4");
        write_mp4(&video, 5)?;
        let archive = fixture.path("videos.7z");
        write_7z(&archive, &[("dir/clip.mp4", &std::fs::read(&video)?)])?;

        let sprite = fixture.generator.generate(&inside(&archive, "dir/clip.mp4")?, &jpeg_sprite(128)).await?;
        assert_eq!(sprite.frame_count, Some(8));
        let representative = fixture.generator.generate(&inside(&archive, "dir")?, &jpeg_sprite(128)).await?;
        assert_eq!(representative, sprite);
        Ok(())
    }

    #[tokio::test]
    async fn display_of_a_video_is_one_frame_of_its_own_size() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        let video = fixture.path("clip.mp4");
        write_mp4(&video, 10)?;
        let image = fixture.generate(&video, &jpeg_display()).await?;
        assert_eq!(size(&image)?, (320, 240));
        assert_eq!(image.frame_count, None);
        Ok(())
    }

    #[tokio::test]
    async fn formats_that_the_daemon_decodes_need_no_external_tool() -> TestResult {
        let fixture = Fixture::with_media(no_tools()).await?;
        for (extension, format) in [("png", ImageFormat::Png), ("jpeg", ImageFormat::Jpeg), ("webp", ImageFormat::WebP)] {
            let file = fixture.path(&format!("photo.{extension}"));
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 32, Rgba([10, 20, 30, 255])))
                .to_rgb8()
                .save_with_format(&file, format)?;
            assert_eq!(size(&fixture.generate(&file, &jpeg(128)).await?)?, (64, 32), "{extension}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn images_without_alpha_are_decoded_by_ffmpeg_alone() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::with_media(MediaOptions {
            heif_dec_path: "/nonexistent/heif-dec".into(),
            ..MediaOptions::default()
        })
        .await?;
        // ffmpeg goes by the content and not by the extension, so a PNG under the name of a JPEG XL takes the path of ffmpeg.
        let jxl = fixture.png("photo.jxl", 64, 32)?;
        let avif = fixture.path("blue.avif");
        std::fs::write(&avif, include_bytes!("../../../tests/fixtures/blue.avif"))?;
        for file in [jxl, avif] {
            assert_eq!(size(&fixture.generate(&file, &jpeg(256)).await?)?, (64, 32), "{}", file.display());
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_tiled_heic_is_decoded_whole_by_ffmpeg_alone() -> TestResult {
        if skip_before_ffmpeg(9) {
            return Ok(());
        }
        let fixture = Fixture::with_media(MediaOptions {
            heif_dec_path: "/nonexistent/heif-dec".into(),
            ..MediaOptions::default()
        })
        .await?;
        for (file, displayed) in write_tiled_heics(fixture.dir.path())? {
            assert_eq!(size(&fixture.generate(&file, &jpeg_display()).await?)?, displayed, "{}", file.display());
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_heic_is_read_by_heif_dec_when_ffmpeg_fails() -> TestResult {
        let Some(decoder) = heif_decoder() else {
            return Ok(());
        };
        let fixture = Fixture::with_media(MediaOptions {
            ffmpeg_path: "/nonexistent/ffmpeg".into(),
            heif_dec_path: decoder.into(),
            ..MediaOptions::default()
        })
        .await?;
        for (file, displayed) in write_tiled_heics(fixture.dir.path())? {
            assert_eq!(size(&fixture.generate(&file, &jpeg_display()).await?)?, displayed, "{}", file.display());
        }
        Ok(())
    }

    #[tokio::test]
    async fn an_image_keeps_its_alpha_even_when_the_alpha_cannot_be_probed() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let Some(decoder) = heif_decoder() else {
            return Ok(());
        };
        // ffmpeg drops the alpha of these images, so a transparent half shows that heif-dec read them.
        for ffprobe in ["ffprobe", "/nonexistent/ffprobe"] {
            let fixture = Fixture::with_media(MediaOptions {
                ffprobe_path: ffprobe.into(),
                heif_dec_path: decoder.into(),
                ..MediaOptions::default()
            })
            .await?;
            for (file, displayed) in write_alpha_images(fixture.dir.path())? {
                let image = ImageConverter::decode(&fixture.generate(&file, &webp_display()).await?.bytes)?;
                assert_eq!((image.width(), image.height()), displayed, "{}, {ffprobe}", file.display());
                assert_eq!(alpha_of_halves(&image), (255, 0), "{}, {ffprobe}", file.display());
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_jxl_keeps_its_alpha_through_ffmpeg() -> TestResult {
        if skip_without_ffmpeg_decoder("jpegxl") {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        let file = fixture.path("alpha.jxl");
        std::fs::write(&file, include_bytes!("../../../tests/fixtures/alpha.jxl"))?;
        let image = ImageConverter::decode(&fixture.generate(&file, &webp_display()).await?.bytes)?;
        assert_eq!((image.width(), image.height()), (512, 512));
        assert_eq!(alpha_of_halves(&image), (255, 0));
        Ok(())
    }

    #[tokio::test]
    async fn media_information_of_a_tiled_heic_is_the_assembled_size() -> TestResult {
        if skip_before_ffmpeg(9) {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        for ((file, _), rotation) in write_tiled_heics(fixture.dir.path())?.into_iter().zip([0, 90]) {
            let info = fixture.image_info(&nested(&file)).await?;
            assert_eq!((info.width, info.height, info.rotation), (1280, 960, rotation), "{}", file.display());
        }
        Ok(())
    }

    #[tokio::test]
    async fn content_that_ffmpeg_cannot_read_is_unsupported() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        let fake = fixture.path("fake.mp4");
        std::fs::write(&fake, b"this is not a video")?;
        let error = fixture.generate(&fake, &jpeg(128)).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::UnsupportedType);
        Ok(())
    }

    #[tokio::test]
    async fn an_ffmpeg_run_past_the_deadline_times_out() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::with_options(ThumbnailOptions {
            video_timeout: Duration::from_nanos(1),
            ..ThumbnailOptions::default()
        })
        .await?;
        let video = fixture.path("clip.mp4");
        write_mp4(&video, 5)?;
        let error = fixture.generate(&video, &jpeg(128)).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::Timeout);
        Ok(())
    }

    #[tokio::test]
    async fn a_missing_ffmpeg_is_an_environment_error() -> TestResult {
        let fixture = Fixture::with_media(no_tools()).await?;
        let video = fixture.path("clip.mp4");
        std::fs::write(&video, b"anything")?;
        let error = fixture.generate(&video, &jpeg(128)).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::UnexpectedError, "the file of the user is not at fault");
        Ok(())
    }

    #[tokio::test]
    async fn videos_and_images_use_separate_external_process_pools() -> TestResult {
        let fixture = Fixture::new().await?;
        let inner = &fixture.generator.inner;
        let _held = inner.pools.process_video.ticket(WorkClass::Foreground).acquire().await;
        assert!(
            inner.pool_for(MediaKind::Video).try_acquire(WorkClass::Foreground).is_none(),
            "the video pool has one shared slot"
        );
        for kind in [MediaKind::FfmpegImage, MediaKind::HeifImage, MediaKind::Image] {
            assert!(inner.pool_for(kind).try_acquire(WorkClass::Foreground).is_some(), "{kind:?}");
        }
        Ok(())
    }

    // A companion is a thumbnail that the decode for another request also produces.

    #[tokio::test]
    async fn companions_cover_the_filmstrip_sizes_and_the_other_shape() -> TestResult {
        use ImageResizeType::{Crop, Fit};
        let fixture = Fixture::new().await?;
        let source = fixture.source_of(&nested(&fixture.png("a.png", 1000, 500)?)).await?;
        let image = |resize, side| companion_key(&source, MediaKind::Image, resize, side);
        let video = |resize, side| companion_key(&source, MediaKind::Video, resize, side);
        let filmstrip = [image(Crop, 128), image(Fit, 128), image(Crop, 256), image(Fit, 256), image(Crop, 512), image(Fit, 512)];

        for (kind, request, expected) in [
            (MediaKind::Image, webp(1024, Crop), [filmstrip.as_slice(), &[image(Fit, 1024)]].concat()),
            (MediaKind::Image, webp_display(), filmstrip.to_vec()),
            // The requested image is not a companion of itself, and its other shape is already one of the filmstrip.
            (MediaKind::Image, webp(128, Crop), filmstrip[1..].to_vec()),
            // The run for a sprite sheet makes the thumbnail of the same size as a requested image.
            (
                MediaKind::Video,
                request(ThumbnailVariant::Sprite, Some(128), ImageFormatType::Webp, Fit),
                vec![video(Crop, 128), video(Crop, 256), video(Fit, 256), video(Crop, 512), video(Fit, 512)],
            ),
        ] {
            assert_eq!(fixture.companion_keys(&source, kind, &request)?, expected, "{request:?}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn one_job_makes_the_images_of_all_its_requests_and_their_companions() -> TestResult {
        use ImageResizeType::{Crop, Fit};
        let fixture = Fixture::new().await?;
        let inner = &fixture.generator.inner;
        let file = nested(&fixture.png("a.png", 1000, 500)?);
        let context = SourceContext {
            target: fixture.resolve(&file).await?,
            kind: MediaKind::Image,
            source: fixture.source_of(&file).await?,
        };
        let key = |resize, side| companion_key(&context.source, MediaKind::Image, resize, side);

        // 1024 is not a companion of 128, and 128 is one of 1024.
        let (keys, specs) = inner.plan_job(&context, &[inner.plan(&webp(128, Crop))?, inner.plan(&webp(1024, Crop))?]);
        let expected = [128, 256, 512, 1024].into_iter().flat_map(|side| [key(Crop, side), key(Fit, side)]).collect::<HashSet<_>>();
        assert_eq!(keys, expected);
        assert_eq!(specs.len(), expected.len(), "no image is made twice");
        let requested = specs.iter().filter(|spec| spec.requested).map(|spec| spec.key.clone().unwrap()).collect::<Vec<_>>();
        assert_eq!(requested, [key(Crop, 128), key(Crop, 1024)]);
        Ok(())
    }

    #[tokio::test]
    async fn a_companion_is_the_same_image_as_a_direct_request() -> TestResult {
        let fixture = Fixture::new().await?;
        let file = fixture.png("a.png", 1000, 500)?;
        assert_eq!(size(&fixture.generate(&file, &webp(512, ImageResizeType::Crop)).await?)?, (512, 512));
        make_undecodable(&file)?;
        let companion = fixture.generate(&file, &webp(512, ImageResizeType::Fit)).await?;
        assert_eq!(size(&companion)?, (512, 256));

        let direct = Fixture::new().await?;
        let file = direct.png("a.png", 1000, 500)?;
        assert_eq!(companion.bytes, direct.generate(&file, &webp(512, ImageResizeType::Fit)).await?.bytes);
        Ok(())
    }

    #[tokio::test]
    async fn one_decode_serves_the_filmstrip() -> TestResult {
        let fixture = Fixture::new().await?;
        for (name, request) in [("listing.png", webp(1024, ImageResizeType::Crop)), ("display.png", webp_display())] {
            let file = fixture.png(name, 1500, 1000)?;
            fixture.generate(&file, &request).await?;
            make_undecodable(&file)?;
            for side in [128, 256, 512] {
                let thumbnail = fixture.generate(&file, &webp(side, ImageResizeType::Crop)).await?;
                assert_eq!(size(&thumbnail)?, (side, side), "{name}");
            }
        }
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn one_ffmpeg_run_serves_an_image_and_its_companions_only() -> TestResult {
        let ffmpeg = FakeFfmpeg::new()?;
        let fixture = Fixture::with_media(ffmpeg.media()).await?;
        let file = fixture.path("a.jxl");
        std::fs::write(&file, b"ffmpeg is fake")?;
        for (side, resize, expected) in [
            (512, ImageResizeType::Crop, (512, 512)),
            (512, ImageResizeType::Fit, (512, 256)),
            (128, ImageResizeType::Crop, (128, 128)),
        ] {
            assert_eq!(size(&fixture.generate(&file, &webp(side, resize)).await?)?, expected);
            assert_eq!(ffmpeg.runs(), 1, "{expected:?}");
        }
        fixture.generate(&file, &jpeg(256)).await?;
        assert_eq!(ffmpeg.runs(), 2, "another format is not a companion");
        Ok(())
    }

    #[tokio::test]
    async fn one_ffmpeg_run_serves_the_filmstrip_of_a_video() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new().await?;
        let sprite = request(ThumbnailVariant::Sprite, Some(128), ImageFormatType::Webp, ImageResizeType::Fit);
        for (name, request, frames) in [("thumbnail.mp4", webp(128, ImageResizeType::Crop), None), ("sprite.mp4", sprite, Some(8))] {
            let video = fixture.path(name);
            write_mp4(&video, 10)?;
            assert_eq!(fixture.generate(&video, &request).await?.frame_count, frames, "{name}");
            make_undecodable(&video)?;
            for (side, resize, expected) in [
                (128, ImageResizeType::Crop, (128, 128)),
                (128, ImageResizeType::Fit, (128, 96)),
                (512, ImageResizeType::Crop, (512, 512)),
            ] {
                assert_eq!(size(&fixture.generate(&video, &webp(side, resize)).await?)?, expected, "{name}");
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_cached_companion_is_not_made_again() -> TestResult {
        let fixture = Fixture::new().await?;
        let file = fixture.png("a.png", 1000, 500)?;
        let source = fixture.source_of(&nested(&file)).await?;
        let cache = &fixture.generator.inner.cache;
        let stored = CachedImage {
            bytes: Bytes::from_static(b"already cached"),
            frame_count: None,
        };
        let cached = companion_key(&source, MediaKind::Image, ImageResizeType::Crop, 256);
        cache.put_many(&[(&cached, CacheBucket::Thumbnail, &stored)]).await?;

        fixture.generate(&file, &webp(1024, ImageResizeType::Crop)).await?;
        assert_eq!(cache.get(&cached).await?, Some(stored));
        let missing = companion_key(&source, MediaKind::Image, ImageResizeType::Fit, 256);
        assert!(cache.contains(&missing).await?, "the companions that were missing are made");
        Ok(())
    }

    #[tokio::test]
    async fn a_companion_that_fails_to_convert_is_dropped_and_the_primary_survives() -> TestResult {
        let fixture = Fixture::new().await?;
        let file = fixture.png("a.png", 1000, 500)?;
        let source = fixture.source_of(&nested(&file)).await?;
        let inner = &fixture.generator.inner;
        let plan = inner.plan(&webp(256, ImageResizeType::Crop))?;
        let mut specs = inner.requested_specs(&plan, MediaKind::Image, Some(&source));
        // JPEG has no transparency, so it cannot be combined with a pad.
        specs.push(OutputSpec {
            key: Some(companion_key(&source, MediaKind::Image, ImageResizeType::Manual, 64)),
            convert: ImageConvertOptions {
                format_type: ImageFormatType::Jpeg,
                resize_type: ImageResizeType::Pad,
                ..plan.convert.clone()
            },
            shape: OutputShape::Single,
            bucket: CacheBucket::Thumbnail,
            requested: false,
        });

        let permit = inner.pools.cpu.ticket(WorkClass::Foreground).acquire().await?;
        let results = inner.convert_many(permit, std::fs::read(&file)?, specs.clone()).await?;
        assert!(results[0].is_ok() && results[1].is_err(), "the results are aligned with the specs");
        let output = JobOutput::collect(&specs, results);
        assert_eq!(output.images.keys().collect::<Vec<_>>(), [specs[0].key.as_ref().unwrap()]);
        assert!(output.errors.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_small_bucket_keeps_the_primary_and_evicts_companions() -> TestResult {
        let request = webp(1024, ImageResizeType::Crop);

        // Measure the bytes of the primary and of all the companions with a bucket that holds everything.
        let measured = Fixture::new().await?;
        let file = measured.path("a.png");
        write_noisy_png(&file, 1500, 1200)?;
        let primary = measured.generate(&file, &request).await?.bytes.len() as u64;
        let all = measured.cached_bytes();
        assert!(all > primary);

        // The primary fits, and all the companions together do not.
        let capacity = primary + (all - primary) / 2;
        let small = Fixture::with_options(ThumbnailOptions {
            cache_capacity_bytes: capacity,
            ..ThumbnailOptions::default()
        })
        .await?;
        let file = small.path("a.png");
        write_noisy_png(&file, 1500, 1200)?;
        let first = small.generate(&file, &request).await?;
        assert!(small.cached_bytes() <= capacity);
        make_undecodable(&file)?;
        assert_eq!(
            small.generate(&file, &request).await?,
            first,
            "the primary is served without making the evicted companions again"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_failing_store_does_not_fail_the_response() -> TestResult {
        let fixture = Fixture::new().await?;
        let file = fixture.png("a.png", 1000, 500)?;
        // Every store writes through the staging directory first.
        std::fs::remove_dir_all(fixture.path("thumbnail").join("staging"))?;
        assert_eq!(size(&fixture.generate(&file, &webp(512, ImageResizeType::Crop)).await?)?, (512, 512));
        Ok(())
    }

    /// Protects against losing finished work to a race: the viewer moves on and cuts its requests while the file is decoded.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_started_job_stores_its_images_after_its_requests_were_cut() -> TestResult {
        let ffmpeg = FakeFfmpeg::new()?;
        ffmpeg.hold()?;
        let fixture = Fixture::with_media(ffmpeg.media()).await?;
        let file = fixture.path("a.jxl");
        std::fs::write(&file, b"ffmpeg is fake")?;
        let key = companion_key(&fixture.source_of(&nested(&file)).await?, MediaKind::FfmpegImage, ImageResizeType::Crop, 512);

        let request = webp(512, ImageResizeType::Crop);
        let started = async {
            while ffmpeg.runs() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            result = fixture.generate(&file, &request) => return Err(format!("the held decode ended: {result:?}").into()),
            () = started => {}
        }
        ffmpeg.release()?;

        tokio::time::timeout(Duration::from_secs(30), async {
            while !fixture.generator.inner.cache.contains(&key).await.unwrap_or(false) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await?;
        assert_eq!(ffmpeg.runs(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn an_image_without_a_cache_key_is_returned_and_not_stored() -> TestResult {
        let fixture = Fixture::new().await?;
        let inner = &fixture.generator.inner;
        let target = fixture.resolve(&nested(&fixture.png("a.png", 1000, 500)?)).await?;
        let plan = inner.plan(&webp(256, ImageResizeType::Crop))?;
        let image = inner.generate_alone(&target, MediaKind::Image, &plan, WorkClass::Foreground).await?;
        assert_eq!(image::guess_format(&image.bytes)?, ImageFormat::WebP);
        assert_eq!(fixture.cached_bytes(), 0);
        Ok(())
    }
}
