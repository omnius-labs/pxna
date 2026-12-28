use std::{ffi::OsStr, path::Path, process::Stdio, time::Duration};

use tokio::process::Command;

use crate::{core::work::WorkClass, prelude::*};

/// The niceness added to the external processes that background work starts.
#[cfg(unix)]
const BACKGROUND_NICE: i32 = 10;

/// One run of an external program that reads media files, with its deadline.
pub(super) struct MediaCommand {
    command: Command,
    timeout: Duration,
}

impl MediaCommand {
    /// `program` is a name to look up in `PATH` or an absolute path, and `timeout` is the deadline of the run.
    pub(super) fn new(program: &Path, timeout: Duration) -> Self {
        Self {
            command: Command::new(program),
            timeout,
        }
    }

    pub(super) fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Self {
        self.command.arg(arg);
        self
    }

    pub(super) fn args<S: AsRef<OsStr>>(&mut self, args: impl IntoIterator<Item = S>) -> &mut Self {
        self.command.args(args);
        self
    }

    /// Runs the command within the deadline and returns its stdout. On a failure, the message keeps the first line of its stderr.
    pub(super) async fn run(&mut self, class: WorkClass) -> Result<Vec<u8>> {
        self.command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(unix)]
        if class == WorkClass::Background {
            // SAFETY: this runs between fork and exec, so it only calls nice(2), which is async-signal-safe.
            unsafe {
                self.command.pre_exec(|| {
                    // If the niceness cannot be raised, only the priority stays the same, so the run goes on.
                    _ = rustix::process::nice(BACKGROUND_NICE);
                    Ok(())
                });
            }
        }
        #[cfg(not(unix))]
        let _ = class;
        let program = self.command.as_std().get_program().to_string_lossy().into_owned();
        let child = self.command.spawn().map_err(|error| {
            // A missing executable is a problem of the daemon's environment, not of the user's file.
            Error::from_error(error, ErrorKind::UnexpectedError).with_internal_message(format!("failed to start {program}"))
        })?;

        let output = match tokio::time::timeout(self.timeout, child.wait_with_output()).await {
            Ok(output) => output?,
            Err(_) => return Err(Error::new(ErrorKind::Timeout).with_internal_message(format!("{program} did not finish in {:?}", self.timeout))),
        };
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.lines().next().unwrap_or_default();
            return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("{program} failed: {detail}")));
        }
        Ok(output.stdout)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;

    #[cfg(unix)]
    async fn niceness(class: WorkClass) -> i32 {
        // `nice` without arguments prints its usage and fails on macOS, so the shell reads its own niceness with `ps`.
        let output = MediaCommand::new(Path::new("sh"), Duration::from_secs(10))
            .args(["-c", "ps -o nice= -p $$"])
            .run(class)
            .await
            .unwrap();
        String::from_utf8_lossy(&output).trim().parse().unwrap()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn background_runs_nicer_than_foreground() {
        let foreground = niceness(WorkClass::Foreground).await;
        assert_eq!(niceness(WorkClass::Interactive).await, foreground);
        let background = niceness(WorkClass::Background).await;
        assert_eq!(background, (foreground + BACKGROUND_NICE).min(19));
    }
}
