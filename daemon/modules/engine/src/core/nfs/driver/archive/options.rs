use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use tokio::{sync::Semaphore, time::Instant};

use crate::{
    base::util::SingleFlight,
    core::work::{WorkBudget, WorkClass, WorkKind, WorkScheduler},
    prelude::*,
};

use super::{ArchiveError, InspectedArchive, cache::ExtractionCache, extractor::ExtractedBlock, identity::ArchiveIdentity, index::ArchiveBlockId, index_cache::IndexCache};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZipLegacyEncoding {
    Cp932,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveOptions {
    pub cache_capacity_bytes: u64,
    pub index_cache_capacity_bytes: u64,
    pub max_nested_depth: usize,
    pub max_entry_count: usize,
    pub max_materialized_file_size: u64,
    pub max_block_extract_bytes: u64,
    pub extract_timeout: Duration,
    pub max_concurrent_extractions: usize,
    pub zip_legacy_encoding: ZipLegacyEncoding,
}

impl Default for ArchiveOptions {
    fn default() -> Self {
        Self {
            cache_capacity_bytes: 10 * GIB,
            index_cache_capacity_bytes: 256 * MIB,
            max_nested_depth: 4,
            max_entry_count: 100_000,
            max_materialized_file_size: 8 * GIB,
            max_block_extract_bytes: 4 * GIB,
            extract_timeout: Duration::from_secs(300),
            max_concurrent_extractions: 2,
            zip_legacy_encoding: ZipLegacyEncoding::Cp932,
        }
    }
}

impl ArchiveOptions {
    /// byte size、件数、時間、並列数は正の値だけを許可する。`0` を unlimited の意味には使わない。
    pub fn validate(&self) -> Result<()> {
        if self.cache_capacity_bytes == 0 {
            return Err(ArchiveError::limit_exceeded("cache_capacity_bytes must be greater than zero"));
        }
        if self.index_cache_capacity_bytes == 0 {
            return Err(ArchiveError::limit_exceeded("index_cache_capacity_bytes must be greater than zero"));
        }
        if self.max_nested_depth == 0 {
            return Err(ArchiveError::limit_exceeded("max_nested_depth must be greater than zero"));
        }
        if self.max_entry_count == 0 {
            return Err(ArchiveError::limit_exceeded("max_entry_count must be greater than zero"));
        }
        if self.max_materialized_file_size == 0 {
            return Err(ArchiveError::limit_exceeded("max_materialized_file_size must be greater than zero"));
        }
        if self.max_block_extract_bytes == 0 {
            return Err(ArchiveError::limit_exceeded("max_block_extract_bytes must be greater than zero"));
        }
        if self.extract_timeout.is_zero() {
            return Err(ArchiveError::limit_exceeded("extract_timeout must be greater than zero"));
        }
        if self.max_concurrent_extractions == 0 {
            return Err(ArchiveError::limit_exceeded("max_concurrent_extractions must be greater than zero"));
        }
        Ok(())
    }
}

/// archive reader が process 全体で共有する制限値、同時展開数の semaphore、cache。
pub struct ArchiveRuntime {
    budget: Arc<WorkBudget>,
    options: ArchiveOptions,
    semaphore: Arc<Semaphore>,
    index_cache: IndexCache<InspectedArchive>,
    extraction_cache: Option<ExtractionCache>,
    block_flights: SingleFlight<(ArchiveIdentity, ArchiveBlockId), ExtractedBlock>,
}

impl ArchiveRuntime {
    /// 永続 extraction cache を持たず、取り出した file を lease 専用 temp として返す。
    pub fn new(options: ArchiveOptions, budget: Arc<WorkBudget>) -> Result<Self> {
        options.validate()?;
        Ok(Self::build(options, None, budget))
    }

    /// `cache_dir` に永続 extraction cache を開く。起動時の reconciliation もここで行う。
    pub async fn open(options: ArchiveOptions, cache_dir: &Path, budget: Arc<WorkBudget>) -> Result<Self> {
        options.validate()?;
        let cache = ExtractionCache::open(cache_dir, options.cache_capacity_bytes).await?;
        Ok(Self::build(options, Some(cache), budget))
    }

    fn build(options: ArchiveOptions, extraction_cache: Option<ExtractionCache>, budget: Arc<WorkBudget>) -> Self {
        let semaphore = Arc::new(Semaphore::new(options.max_concurrent_extractions));
        let index_cache = IndexCache::new(options.index_cache_capacity_bytes);
        Self {
            budget,
            options,
            semaphore,
            index_cache,
            extraction_cache,
            block_flights: SingleFlight::new(),
        }
    }

    pub(super) fn work_budget(&self) -> &Arc<WorkBudget> {
        &self.budget
    }

    pub fn options(&self) -> &ArchiveOptions {
        &self.options
    }

    pub(super) fn index_cache(&self) -> &IndexCache<InspectedArchive> {
        &self.index_cache
    }

    pub(super) fn extraction_cache(&self) -> Option<&ExtractionCache> {
        self.extraction_cache.as_ref()
    }

    pub(super) fn block_flights(&self) -> &SingleFlight<(ArchiveIdentity, ArchiveBlockId), ExtractedBlock> {
        &self.block_flights
    }

    /// decode の出力先。cache と同じ filesystem に置き、publish を rename で済ませる。
    pub(super) fn staging_dir(&self) -> PathBuf {
        match &self.extraction_cache {
            Some(cache) => cache.staging_dir(),
            None => std::env::temp_dir(),
        }
    }

    pub(super) async fn run_blocking<T, F>(&self, class: WorkClass, task: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T> + Send + 'static,
    {
        self.run_blocking_with(class, &self.semaphore, task).await
    }

    /// `semaphore` の permit を持って decoder を動かす。期限は閲覧と同じ `extract_timeout` である。
    pub(super) async fn run_blocking_with<T, F>(&self, class: WorkClass, semaphore: &Arc<Semaphore>, task: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T> + Send + 'static,
    {
        let deadline = Instant::now() + self.options.extract_timeout;
        let background = tokio::time::timeout_at(deadline, self.budget.background(class, WorkKind::Archive))
            .await
            .map_err(|_| Error::new(ErrorKind::Timeout))??;
        let permit = tokio::time::timeout_at(deadline, semaphore.clone().acquire_owned())
            .await
            .map_err(|_| Error::new(ErrorKind::Timeout).with_internal_message("archive extraction timed out while waiting for a worker"))?
            .map_err(|_| Error::new(ErrorKind::Cancelled).with_internal_message("archive extraction runtime is shutting down"))?;

        let worker = WorkScheduler::run_blocking_with((background, permit), task);

        tokio::time::timeout_at(deadline, worker)
            .await
            .map_err(|_| Error::new(ErrorKind::Timeout).with_internal_message("archive extraction timed out"))?
            .map_err(|error| error.with_internal_message("join failed"))?
    }
}

impl std::fmt::Debug for ArchiveRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveRuntime").field("options", &self.options).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use super::*;
    use crate::core::nfs::MaterializedFile;

    /// A limit that only detects a hang.
    const HANG: Duration = Duration::from_secs(30);

    #[test]
    fn rejects_a_limit_of_zero() {
        let cases: [(&str, fn(&mut ArchiveOptions)); 8] = [
            ("cache_capacity_bytes", |options| options.cache_capacity_bytes = 0),
            ("index_cache_capacity_bytes", |options| options.index_cache_capacity_bytes = 0),
            ("max_nested_depth", |options| options.max_nested_depth = 0),
            ("max_entry_count", |options| options.max_entry_count = 0),
            ("max_materialized_file_size", |options| options.max_materialized_file_size = 0),
            ("max_block_extract_bytes", |options| options.max_block_extract_bytes = 0),
            ("extract_timeout", |options| options.extract_timeout = Duration::ZERO),
            ("max_concurrent_extractions", |options| options.max_concurrent_extractions = 0),
        ];
        for (name, clear) in cases {
            let mut options = ArchiveOptions::default();
            clear(&mut options);
            let error = ArchiveRuntime::new(options, Arc::new(WorkBudget::default())).unwrap_err();
            assert_eq!(error.kind(), &ErrorKind::LimitExceeded, "{name}");
        }
    }

    /// Concurrency: the slots must not be released while the decoder of a cancelled request still runs.
    #[tokio::test]
    async fn a_background_extraction_holds_its_slot_until_the_worker_ends() -> TestResult {
        let budget = Arc::new(WorkBudget::default());
        let runtime = ArchiveRuntime::new(ArchiveOptions::default(), budget.clone())?;
        let permits = u32::try_from(runtime.options.max_concurrent_extractions)?;
        let held = runtime.semaphore.clone().acquire_many_owned(permits).await?;

        let (started, mut ready) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let mut extraction = Box::pin(runtime.run_blocking(WorkClass::Background, move || {
            let _ = started.send(());
            let _ = wait.recv();
            Ok(())
        }));
        assert!(futures::poll!(&mut extraction).is_pending());

        let next = budget.io().ticket(WorkClass::Background).acquire();
        tokio::pin!(next);
        assert!(
            futures::poll!(&mut next).is_pending(),
            "the extraction takes the background slot before it waits for a decoder"
        );
        assert!(budget.io().try_acquire(WorkClass::Foreground).is_some(), "the slots of the foreground stay free");

        drop(held);
        tokio::select! {
            result = &mut extraction => panic!("the extraction ended before its release: {result:?}"),
            result = &mut ready => result?,
        }
        drop(extraction);
        assert!(futures::poll!(&mut next).is_pending(), "the worker of a cancelled request keeps the slot");

        release.send(())?;
        tokio::time::timeout(HANG, next).await??;
        Ok(())
    }

    /// Concurrency: a timeout must not let more decoders run than the limit.
    #[tokio::test]
    async fn an_extraction_that_timed_out_keeps_its_permit_until_the_worker_ends() -> TestResult {
        let runtime = ArchiveRuntime::new(
            ArchiveOptions {
                extract_timeout: Duration::from_millis(20),
                max_concurrent_extractions: 1,
                ..ArchiveOptions::default()
            },
            Arc::new(WorkBudget::default()),
        )?;
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let error = runtime
            .run_blocking(WorkClass::Foreground, move || {
                let _ = wait.recv();
                Ok(())
            })
            .await
            .unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::Timeout);

        let error = runtime
            .run_blocking(WorkClass::Foreground, || -> Result<()> { panic!("a second decoder started") })
            .await
            .unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::Timeout);

        release.send(())?;
        let _permit = tokio::time::timeout(HANG, runtime.semaphore.clone().acquire_owned()).await??;
        Ok(())
    }

    /// Concurrency: nobody receives the result of a worker that ends after the timeout, so its file must not stay on the disk.
    #[tokio::test]
    async fn the_file_of_an_extraction_that_timed_out_is_removed() -> TestResult {
        let runtime = ArchiveRuntime::new(
            ArchiveOptions {
                extract_timeout: Duration::from_millis(20),
                ..ArchiveOptions::default()
            },
            Arc::new(WorkBudget::default()),
        )?;
        let path = tempfile::NamedTempFile::new()?.into_temp_path().keep()?;
        let worker_path = path.clone();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let error = runtime
            .run_blocking(WorkClass::Foreground, move || {
                let _ = wait.recv();
                Ok(MaterializedFile::owned_temp(worker_path))
            })
            .await
            .unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::Timeout);
        assert!(path.exists());

        release.send(())?;
        let removed = async {
            while path.exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(HANG, removed).await?;
        Ok(())
    }
}
