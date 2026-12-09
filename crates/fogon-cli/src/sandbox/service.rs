//! `fogon sandbox service`: `fogon sandbox serve` as the user's launchd agent (D82). It starts at
//! login, comes back when it stops, and runs as the user: no `sudo`, no other account.

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The agent's label, and its file's name under `~/Library/LaunchAgents`.
pub(super) const LABEL: &str = "dev.fogon.sandbox";

fn launchctl() -> Command {
    Command::new(super::program("FOGON_LAUNCHCTL", "launchctl"))
}

pub(super) fn plist_path(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"))
}

/// `gui/<uid>`: the user's login session, where launchd runs its agents.
fn domain() -> Result<String, String> {
    let out = Command::new("id")
        .arg("-u")
        .output()
        .map_err(|e| format!("id -u: {e}"))?;
    let uid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if out.status.success() && !uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit()) {
        Ok(format!("gui/{uid}"))
    } else {
        Err("id -u gave no user id".to_owned())
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The agent: `<exe> sandbox [--file F] serve`, with the PATH it was installed with (launchd's
/// own has no `sbx`, `multica` or `docker`), restarted when it stops, logging to `log`.
fn plist(exe: &Path, file: Option<&Path>, (home, path): (&Path, &str), log: &Path) -> String {
    let mut args = vec![exe.display().to_string(), "sandbox".to_owned()];
    if let Some(file) = file {
        args.push("--file".to_owned());
        args.push(file.display().to_string());
    }
    args.push("serve".to_owned());
    let args = args.iter().fold(String::new(), |mut text, arg| {
        let _ = writeln!(text, "\t\t<string>{}</string>", escape(arg));
        text
    });
    let (home, path, log) = (
        escape(&home.display().to_string()),
        escape(path),
        escape(&log.display().to_string()),
    );
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">
<!-- Written by `fogon sandbox service install`; `fogon sandbox service uninstall` removes it. -->
<plist version=\"1.0\">
<dict>
\t<key>Label</key>
\t<string>{LABEL}</string>
\t<key>ProgramArguments</key>
\t<array>
{args}\t</array>
\t<key>WorkingDirectory</key>
\t<string>{home}</string>
\t<key>EnvironmentVariables</key>
\t<dict>
\t\t<key>HOME</key>
\t\t<string>{home}</string>
\t\t<key>PATH</key>
\t\t<string>{path}</string>
\t</dict>
\t<key>RunAtLoad</key>
\t<true/>
\t<key>KeepAlive</key>
\t<true/>
\t<key>ThrottleInterval</key>
\t<integer>30</integer>
\t<key>StandardOutPath</key>
\t<string>{log}</string>
\t<key>StandardErrorPath</key>
\t<string>{log}</string>
</dict>
</plist>
"
    )
}

/// Writes the agent and loads it, replacing the one loaded before.
pub(super) fn install(out: &mut dyn Write, file: Option<&Path>, home: &Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| format!("this program's path: {e}"))?;
    let path = std::env::var("PATH").unwrap_or_default();
    let log = super::state_dir(home).join("serve.log");
    let target = plist_path(home);
    for dir in [target.parent(), log.parent()].into_iter().flatten() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = file
        .map(std::path::absolute)
        .transpose()
        .map_err(|e| e.to_string())?;
    std::fs::write(&target, plist(&exe, file.as_deref(), (home, &path), &log))
        .map_err(|e| format!("{}: {e}", target.display()))?;
    let domain = domain()?;
    // Not loaded yet is no error: bootout only clears the way for the new file.
    let _ = launchctl()
        .args(["bootout", &format!("{domain}/{LABEL}")])
        .output();
    let loaded = launchctl()
        .args(["bootstrap", &domain])
        .arg(&target)
        .status()
        .map_err(|e| format!("launchctl: {e}"))?;
    if !loaded.success() {
        return Err(format!(
            "launchctl bootstrap {domain} {} failed",
            target.display()
        ));
    }
    super::say(
        out,
        &format!(
            "{LABEL} runs `{} sandbox serve` at login and whenever it stops; log: {}",
            exe.display(),
            log.display()
        ),
    );
    if exe.starts_with(std::env::temp_dir()) || exe.components().any(|c| c.as_os_str() == "target")
    {
        super::say(
            out,
            "this program lives in a build directory: install it somewhere stable first (for example ~/.fogon/bin) and run this again from there",
        );
    }
    Ok(())
}

/// Unloads the agent and removes its file.
pub(super) fn uninstall(out: &mut dyn Write, home: &Path) -> Result<(), String> {
    let target = plist_path(home);
    if !target.exists() {
        super::say(out, &format!("{LABEL} is not installed"));
        return Ok(());
    }
    let domain = domain()?;
    let _ = launchctl()
        .args(["bootout", &format!("{domain}/{LABEL}")])
        .output();
    std::fs::remove_file(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    super::say(
        out,
        &format!("removed {LABEL}: `fogon sandbox serve` no longer starts at login"),
    );
    Ok(())
}

/// Whether the agent's file is there, for `fogon sandbox status`.
pub(super) fn installed(home: &Path) -> bool {
    plist_path(home).is_file()
}
