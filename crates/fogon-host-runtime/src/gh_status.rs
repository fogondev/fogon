//! Whether `gh` is installed and signed in, from the exit code of `gh auth status` only.
//!
//! Nothing `gh` prints is read: stdin, stdout and stderr are `/dev/null`, so the GitHub token
//! never reaches Fogón. The call has a deadline and runs in its own process group, which is
//! killed with it, so a helper `gh` started (the keyring tool on macOS) does not outlive it.

use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::CliProbe;
use crate::lookup::find;

/// How long `gh auth status` may run before it is killed.
pub const GH_DEADLINE: Duration = Duration::from_secs(10);

/// What the machine says about `gh`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GhStatus {
    /// An executable `gh` is in an absolute entry of `PATH`.
    pub installed: bool,
    /// `gh auth status --hostname github.com` exited 0 before the deadline.
    pub signed_in: bool,
}

impl CliProbe {
    /// Whether `gemini` is on the search path (its login is not visible, so not asked).
    #[must_use]
    pub fn gemini_installed(&self) -> bool {
        find("gemini", &self.search_path).is_some()
    }

    /// The absolute path of the `gh` that [`Self::gh_status`] would run, so a caller that reads
    /// GitHub through `gh` uses the very binary that was checked. `None` when there is none.
    #[must_use]
    pub fn gh_path(&self) -> Option<std::path::PathBuf> {
        find("gh", &self.search_path)
    }

    /// Whether `gh` is installed and signed in to github.com. Runs `gh` only when it is found
    /// by an absolute path, with a clean environment, and gives up at `deadline`.
    #[must_use]
    pub fn gh_status(&self, deadline: Duration) -> GhStatus {
        let Some(gh) = find("gh", &self.search_path) else {
            return GhStatus {
                installed: false,
                signed_in: false,
            };
        };
        let mut command = Command::new(gh);
        command
            .args(["auth", "status", "--hostname", "github.com"])
            .env_clear()
            .env("PATH", &self.search_path)
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        if let Some(home) = &self.home {
            command.env("HOME", home);
        }
        GhStatus {
            installed: true,
            signed_in: command
                .spawn()
                .is_ok_and(|child| exits_zero_within(child, deadline)),
        }
    }
}

/// Waits for `child`; kills its whole process group at the deadline. Always reaps it.
fn exits_zero_within(mut child: Child, deadline: Duration) -> bool {
    let end = Instant::now() + deadline;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
            _ => break,
        }
    }
    let group = format!("-{}", child.id());
    let killed = Command::new("/bin/kill")
        .args(["-KILL", &group])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !killed {
        let _ = child.kill();
    }
    let _ = child.wait();
    false
}
