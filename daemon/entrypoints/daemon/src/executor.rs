use std::{
    ffi::OsString,
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use clap::Parser as _;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use omnius_core_base::file_lock::FileLock;

use crate::{config::DaemonConfig, interface::ApiServer, logging::Logging, prelude::*, state::DaemonState};

const LOCK_FILE_NAME: &str = "pxna.lock";
const CONFIG_TEMPLATE_ENV: &str = "PXNA_DAEMON_CONFIG_TEMPLATE";
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(clap::Parser)]
#[command(name = "pxna-daemon", about = "xxx", version = env!("GIT_TAG"))]
struct Args {
    #[command(subcommand)]
    command: SubCommand,
}

#[derive(Debug, clap::Subcommand)]
enum SubCommand {
    Start {
        #[arg(long, default_value_os_t = Executor::default_config_dir())]
        config_dir: PathBuf,
        /// Treat the end of the standard input as a stop request, which the tray of the Windows package closes to stop the daemon.
        #[arg(long)]
        stop_on_stdin_close: bool,
    },
}

pub struct Executor;

impl Executor {
    fn default_config_dir() -> PathBuf {
        std::env::var_os("PXNA_DAEMON_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| Self::home_dir().map(|path| path.join(".config/pxna")))
            .unwrap_or_else(|| PathBuf::from(".config/pxna"))
    }

    fn config_template() -> Option<PathBuf> {
        Self::config_template_from(std::env::var_os(CONFIG_TEMPLATE_ENV))
    }

    // The image names its configuration template in the variable; an empty value counts as unset.
    fn config_template_from(value: Option<OsString>) -> Option<PathBuf> {
        value.filter(|value| !value.is_empty()).map(PathBuf::from)
    }

    fn home_dir() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        return std::env::var_os("USERPROFILE").map(PathBuf::from);

        #[cfg(any(target_os = "linux", target_os = "macos"))]
        return std::env::var_os("HOME").map(PathBuf::from);
    }

    pub async fn run() -> Result<()> {
        let args = Args::parse();
        Self::execute(args).await
    }

    async fn execute(args: Args) -> Result<()> {
        match args.command {
            SubCommand::Start { config_dir, stop_on_stdin_close } => Self::handle_start(config_dir, Self::config_template(), stop_on_stdin_close).await?,
        }

        Ok(())
    }

    // Reject a second daemon that points at the same configuration directory.
    // `FileLock` holds an OS advisory lock. The OS releases it however the process exits,
    // so a file left behind can be acquired again.
    async fn acquire_process_lock(config_dir: &Path) -> tokio::io::Result<FileLock> {
        FileLock::acquire(config_dir.join(LOCK_FILE_NAME)).await
    }

    async fn handle_start(config_dir: impl AsRef<Path>, config_template: Option<PathBuf>, stop_on_stdin_close: bool) -> Result<()> {
        let config_dir = config_dir.as_ref();

        // tracing はまだ初期化していないため、多重起動の拒否は stderr へ直接出す。
        let _lock = Self::acquire_process_lock(config_dir).await.inspect_err(|error| {
            eprintln!("failed to acquire the process lock in {}: {error}", config_dir.display());
        })?;

        let token = CancellationToken::new();
        _ = Self::spawn_signal_handler(&token)?;
        if stop_on_stdin_close {
            _ = Self::spawn_stdin_stop(token.clone());
        }

        let operation = async {
            let (conf, created) = Self::load_config(config_dir, config_template.as_deref()).await?;

            Logging::init(&conf.logging)?;

            if let (Some(path), Some(template)) = (&created, &config_template) {
                info!(path = %path.display(), template = %template.display(), "created daemon config from the template");
            }

            crate::media_check::MediaEnvironment::verify(&conf.media).await?;

            let state = Arc::new(DaemonState::new(conf).await?);
            state.timeline.start();
            _ = state.update.start(token.clone());
            ApiServer::serve(state, token.clone()).await
        };

        Self::run_until_shutdown(operation, &token, SHUTDOWN_TIMEOUT).await
    }

    // Creates pxna.toml from the template when it is missing, then loads it, and returns the created path for the log.
    // Logging starts only after the configuration is loaded, so the errors go to stderr.
    async fn load_config(config_dir: &Path, config_template: Option<&Path>) -> Result<(DaemonConfig, Option<PathBuf>)> {
        let created = match config_template {
            Some(template) => DaemonConfig::create_from_template(config_dir, template).await.inspect_err(|error| {
                eprintln!("failed to create daemon config in {} from {}: {error:?}", config_dir.display(), template.display());
            })?,
            None => None,
        };

        let conf = DaemonConfig::load(config_dir).await.inspect_err(|error| {
            eprintln!("failed to load daemon config from {}: {error:?}", config_dir.display());
        })?;

        Ok((conf, created))
    }

    // 稼働時間は制限せず、終了要求を受けた時点から起動処理と HTTP の終了待ちに期限を設ける。
    async fn run_until_shutdown(operation: impl Future<Output = Result<()>>, token: &CancellationToken, timeout: Duration) -> Result<()> {
        tokio::pin!(operation);
        tokio::select! {
            result = &mut operation => return result,
            _ = token.cancelled() => {}
        }

        info!(?timeout, "shutting down daemon");
        tokio::time::timeout(timeout, operation)
            .await
            .map_err(|error| Error::from_error(error, ErrorKind::Timeout).with_message("daemon shutdown timed out"))?
    }

    // The tray keeps the daemon's standard input open and closes it to ask for a stop, which lets the daemon finish its shutdown.
    // A container's standard input is empty, so the option stays off unless the tray passes it.
    fn spawn_stdin_stop(token: CancellationToken) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut input = tokio::io::stdin();
            let mut buffer = [0u8; 256];
            while matches!(tokio::io::AsyncReadExt::read(&mut input, &mut buffer).await, Ok(read) if read > 0) {}
            token.cancel();
        })
    }

    fn spawn_signal_handler(token: &CancellationToken) -> Result<JoinHandle<()>> {
        let token = token.clone();

        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};

            let mut terminate = signal(SignalKind::terminate())?;
            let mut interrupt = signal(SignalKind::interrupt())?;

            Ok(tokio::spawn(async move {
                tokio::select! {
                    result = tokio::signal::ctrl_c() => {
                        if result.is_ok() {
                            token.cancel();
                        }
                    }
                    _ = terminate.recv() => {
                        token.cancel();
                    }
                    _ = interrupt.recv() => {
                        token.cancel();
                    }
                    _ = token.cancelled() => {}
                }
            }))
        }

        #[cfg(not(unix))]
        {
            Ok(tokio::spawn(async move {
                tokio::select! {
                    result = tokio::signal::ctrl_c() => {
                        if result.is_ok() {
                            token.cancel();
                        }
                    }
                    _ = token.cancelled() => {}
                }
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::Notify;

    use testresult::TestResult;

    use super::*;

    #[tokio::test]
    async fn shutdown_deadline_starts_only_after_cancellation() -> TestResult {
        let token = CancellationToken::new();
        let operation = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            Ok(())
        };

        Executor::run_until_shutdown(operation, &token, Duration::from_millis(10)).await?;
        Ok(())
    }

    #[tokio::test]
    async fn shutdown_waits_for_in_flight_http_request_with_deadline() -> TestResult {
        for complete_request in [true, false] {
            let token = CancellationToken::new();
            let started = Arc::new(Notify::new());
            let release = Arc::new(Notify::new());
            let app = axum::Router::new().route(
                "/",
                axum::routing::get({
                    let started = started.clone();
                    let release = release.clone();
                    move || {
                        let started = started.clone();
                        let release = release.clone();
                        async move {
                            started.notify_one();
                            release.notified().await;
                            "finished"
                        }
                    }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
            let addr = listener.local_addr()?;
            let shutdown = token.clone();
            let server = tokio::spawn(async move {
                let operation = async {
                    axum::serve(listener, app).with_graceful_shutdown(shutdown.clone().cancelled_owned()).await?;
                    Ok(())
                };
                Executor::run_until_shutdown(operation, &shutdown, Duration::from_millis(100)).await
            });
            let client = tokio::spawn(async move { reqwest::get(format!("http://{addr}/")).await });

            tokio::time::timeout(Duration::from_secs(5), started.notified()).await?;
            token.cancel();
            if complete_request {
                release.notify_one();
                assert_eq!(client.await??.text().await?, "finished");
                tokio::time::timeout(Duration::from_secs(5), server).await???;
            } else {
                let error = tokio::time::timeout(Duration::from_secs(5), server)
                    .await??
                    .expect_err("a stalled request must not keep shutdown waiting");
                assert_eq!(error.kind(), &ErrorKind::Timeout);
                // Axum の接続 task は main の runtime shutdown で中断される。テストでは明示的に完了させる。
                release.notify_one();
                client.await??;
            }
        }
        Ok(())
    }

    const CONFIG_TOML: &str = r#"
        [core]
        state_dir = "./state"
        listen_addr = "127.0.0.1:0"

        [logging]
        level = "info"
        json = false

        [[libraries]]
        id = "photos"
        name = "Photos"
        path = "./photos"
    "#;

    #[test]
    fn config_template_is_unset_when_the_variable_is_missing_or_empty() {
        assert_eq!(Executor::config_template_from(None), None);
        assert_eq!(Executor::config_template_from(Some(OsString::new())), None);
        assert_eq!(
            Executor::config_template_from(Some(OsString::from("/opt/pxna/pxna.toml.example"))),
            Some(PathBuf::from("/opt/pxna/pxna.toml.example"))
        );
    }

    #[tokio::test]
    async fn load_config_creates_missing_config_from_template() -> TestResult {
        let dir = tempfile::tempdir()?;
        let template = dir.path().join("template.toml");
        std::fs::write(&template, CONFIG_TOML)?;
        let config_dir = dir.path().join("config");
        std::fs::create_dir(&config_dir)?;

        let (_, created) = Executor::load_config(&config_dir, Some(&template)).await?;
        assert_eq!(created, Some(config_dir.join("pxna.toml")));
        assert_eq!(std::fs::read_to_string(config_dir.join("pxna.toml"))?, CONFIG_TOML);

        // A second start finds the file and creates nothing.
        let (_, created) = Executor::load_config(&config_dir, Some(&template)).await?;
        assert_eq!(created, None);

        Ok(())
    }

    #[tokio::test]
    async fn load_config_without_template_fails_when_config_is_missing() -> TestResult {
        let dir = tempfile::tempdir()?;

        let error = Executor::load_config(dir.path(), None)
            .await
            .expect_err("a missing pxna.toml should fail without a template");
        assert_eq!(error.kind(), &ErrorKind::IoError);
        assert!(!dir.path().join("pxna.toml").exists());

        Ok(())
    }

    #[tokio::test]
    async fn acquire_process_lock_when_same_config_dir() -> TestResult {
        let dir = tempfile::tempdir()?;

        let _lock = Executor::acquire_process_lock(dir.path()).await?;
        assert!(dir.path().join(LOCK_FILE_NAME).exists());

        let error = Executor::acquire_process_lock(dir.path()).await.expect_err("second daemon should be rejected");
        assert_eq!(error.kind(), tokio::io::ErrorKind::WouldBlock);

        Ok(())
    }

    #[tokio::test]
    async fn acquire_process_lock_when_other_config_dir() -> TestResult {
        let dir1 = tempfile::tempdir()?;
        let dir2 = tempfile::tempdir()?;

        let _lock1 = Executor::acquire_process_lock(dir1.path()).await?;
        let _lock2 = Executor::acquire_process_lock(dir2.path()).await?;

        Ok(())
    }

    #[tokio::test]
    async fn acquire_process_lock_over_a_leftover_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join(LOCK_FILE_NAME), "999999")?;

        // Windows does not let another handle read a file while it is locked.
        {
            let _lock = Executor::acquire_process_lock(dir.path()).await?;
        }
        assert_eq!(std::fs::read_to_string(dir.path().join(LOCK_FILE_NAME))?, std::process::id().to_string());

        Ok(())
    }
}
