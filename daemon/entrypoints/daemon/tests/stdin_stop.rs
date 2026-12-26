//! The daemon stops when the tray closes its standard input (design.md §9.4).

#![cfg(unix)]

use std::{
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use testresult::TestResult;

/// The fake media tools and the address of one daemon run.
struct Probe;

impl Probe {
    /// Writes an executable that answers the startup check of one media tool.
    ///
    /// The first launch of a new script on macOS takes seconds when many start at the same time. It happens here, because the startup
    /// check gives each tool five seconds.
    fn fake_tool(path: &Path, banner: &str) -> TestResult {
        std::fs::write(path, format!("#!/bin/sh\necho \"{banner}\"\n"))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
        let output = Command::new(path).output()?;
        assert!(output.status.success(), "{} exited with {}", path.display(), output.status);
        Ok(())
    }

    /// Launches the binary once and waits for it to exit.
    ///
    /// The first launch of a binary that cargo has just replaced is slow on macOS, about ten seconds for this debug build, and the
    /// time passes before any daemon code runs. Spending it here keeps it out of the start window of the test, which is meant for the
    /// daemon's own start.
    fn warm_up() -> TestResult {
        let output = Command::new(env!("CARGO_BIN_EXE_omnius-pxna-daemon")).arg("--help").output()?;
        assert!(output.status.success(), "the daemon did not print its help: {}", String::from_utf8_lossy(&output.stderr));
        Ok(())
    }

    /// A port that nothing listens on now, which the daemon takes when it starts.
    fn free_port() -> TestResult<u16> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        Ok(listener.local_addr()?.port())
    }
}

#[test]
fn the_daemon_exits_when_its_standard_input_closes() -> TestResult {
    Probe::warm_up()?;
    let dir = tempfile::tempdir()?;
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir)?;
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin)?;
    Probe::fake_tool(&bin.join("ffmpeg"), "ffmpeg version 9.0.0")?;
    Probe::fake_tool(&bin.join("ffprobe"), "ffprobe version 9.0.0")?;
    Probe::fake_tool(&bin.join("heif-dec"), "--png-compression-level")?;
    let port = Probe::free_port()?;

    std::fs::write(
        config_dir.join("config.toml"),
        format!(
            r#"libraries = []

[core]
state_dir = "{}"
listen_addr = "127.0.0.1:{port}"

[logging]
level = "error"
json = false

[media]
ffmpeg_path = "{}"
ffprobe_path = "{}"
heif_dec_path = "{}"
"#,
            dir.path().join("state").display(),
            bin.join("ffmpeg").display(),
            bin.join("ffprobe").display(),
            bin.join("heif-dec").display(),
        ),
    )?;

    let mut child = Command::new(env!("CARGO_BIN_EXE_omnius-pxna-daemon"))
        .args(["start", "--config-dir"])
        .arg(&config_dir)
        .arg("--stop-on-stdin-close")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;

    // The daemon listens only after it has read its configuration, checked the media tools, and opened its state,
    // and the shutdown deadline of five seconds does not cover that startup, so wait for the port before closing the pipe.
    let started = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        if started.elapsed() > Duration::from_secs(60) {
            _ = child.kill();
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the daemon did not start within 60 seconds").into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Shown with `-- --nocapture` and on failure, so that a slow start can be told from one that never came.
    eprintln!("the daemon listened after {:?}", started.elapsed());

    assert!(dir.path().join("state/pxna.lock").is_file());
    assert!(!config_dir.join("pxna.lock").exists());
    let other = dir.path().join("other");
    std::fs::create_dir(&other)?;
    std::fs::copy(config_dir.join("config.toml"), other.join("config.toml"))?;
    let second = Command::new(env!("CARGO_BIN_EXE_omnius-pxna-daemon")).args(["start", "--config-dir"]).arg(other).output()?;
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("failed to acquire the process lock"));

    drop(child.stdin.take());

    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = child.try_wait()? {
            assert!(status.success(), "the daemon exited with {status}");
            return Ok(());
        }
        if Instant::now() > deadline {
            _ = child.kill();
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the daemon did not stop within 60 seconds").into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
