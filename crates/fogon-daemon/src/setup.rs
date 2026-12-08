//! Part C8 of the local API: the onboarding reads (`GET /v1/setup/check`, `GET
//! /v1/setup/orchestrator`, `POST /v1/setup/projects/inspect`) and `GET /v1/doctor`
//! (FOGO-95, ADR 0015). Every one of them only reads.

use std::fs::{File, Metadata};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use fogon_core::factory::application::{
    CheckStatus, CliLogin, CredentialKey, DoctorReport, ProviderProbe,
};
use fogon_core::factory::domain::{Factory, Provider};
use fogon_core::shared::domain::{is_cf, origin_url, same_repository, strip_remote_url};
use fogon_host_runtime::{CliProbe, GH_DEADLINE};
use fogon_multica::normalize_base_url;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::app::{App, failure, setup_required};
use crate::store;

/// The longest `.git/config` that is read.
const MAX_CONFIG: u64 = 64 * 1024;
/// How long an inspect may take before it is answered as a failure.
const INSPECT_DEADLINE: Duration = Duration::from_secs(5);
/// Longest `name` of a doctor check, and longest `detail` or note, in characters.
const MAX_NAME: usize = 200;
const MAX_DETAIL: usize = 500;

/// Runs `work` once no other run of `lock` is in progress. Nothing is shared or cached.
pub(crate) async fn serialized<T>(lock: &Mutex<()>, work: impl Future<Output = T>) -> T {
    let _turn = lock.lock().await;
    work.await
}

/// `GET /v1/setup/check`.
pub(crate) async fn setup_check(State(app): State<Arc<App>>) -> Response {
    let body = serialized(&app.check_lock, async {
        tokio::task::spawn_blocking(|| check_body(&CliProbe::from_process(), GH_DEADLINE)).await
    })
    .await;
    match body {
        Ok(body) => Json(body).into_response(),
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the machine could not be checked",
        ),
    }
}

/// The provider CLIs and `gh` of `probe`'s machine. No output of any CLI, no token.
fn check_body(probe: &CliProbe, deadline: Duration) -> Value {
    let mut providers: Vec<Value> = probe
        .probe()
        .iter()
        .map(|cli| {
            let name = match cli.provider {
                Provider::ClaudeCode => "claude",
                Provider::Codex => "codex",
                Provider::Gemini => "gemini",
            };
            let signed_in = match cli.login {
                CliLogin::LoggedIn => Some(true),
                CliLogin::NotLoggedIn => Some(false),
                CliLogin::Unknown => None,
            };
            json!({"name": name, "installed": cli.installed, "signed_in": signed_in})
        })
        .collect();
    providers.push(json!({
        "name": "gemini",
        "installed": probe.gemini_installed(),
        "signed_in": Value::Null,
    }));
    let gh = probe.gh_status(deadline);
    json!({
        "providers": providers,
        "gh": {"installed": gh.installed, "signed_in": gh.signed_in},
    })
}

/// `GET /v1/setup/orchestrator`.
pub(crate) async fn setup_orchestrator(State(app): State<Arc<App>>) -> Response {
    let Some(factory) = &app.factory else {
        return Json(json!({"url": null, "workspace": null, "token_stored": false}))
            .into_response();
    };
    let settings = factory.orchestrator();
    let (url, workspace) = (settings.url().to_owned(), settings.workspace().to_owned());
    let stored = tokio::task::spawn_blocking(move || {
        let base_url = normalize_base_url(&url).ok()?;
        let key = CredentialKey::orchestrator(&base_url);
        // The value is dropped at once: only its presence is reported.
        store::open().get(&key).ok().map(|value| value.is_some())
    })
    .await
    .ok()
    .flatten();
    match stored {
        Some(token_stored) => Json(json!({
            "url": settings.url(),
            "workspace": workspace,
            "token_stored": token_stored,
        }))
        .into_response(),
        None => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the keychain could not be read",
        ),
    }
}

/// `GET /v1/doctor`.
pub(crate) async fn doctor(State(app): State<Arc<App>>) -> Response {
    let (Some(engine), Some(factory)) = (&app.engine, &app.factory) else {
        return setup_required();
    };
    let report = serialized(&app.doctor_lock, engine.doctor(factory)).await;
    Json(report_body(&report)).into_response()
}

/// The report as the contract's `DoctorReport`. Names, details and notes carry upstream text:
/// hidden characters are escaped as `<U+XXXX>`, then each is cut.
fn report_body(report: &DoctorReport) -> Value {
    json!({
        "healthy": report.is_healthy(),
        "checks": report.checks.iter().map(|check| {
            let (status, detail) = match &check.status {
                CheckStatus::Passed(detail) => ("passed", detail),
                CheckStatus::Failed(detail) => ("failed", detail),
                CheckStatus::Skipped(detail) => ("skipped", detail),
            };
            json!({
                "name": escaped(&check.name, MAX_NAME),
                "status": status,
                "detail": escaped(detail, MAX_DETAIL),
            })
        }).collect::<Vec<_>>(),
        "notes": report.notes.iter().map(|note| escaped(note, MAX_DETAIL)).collect::<Vec<_>>(),
    })
}

/// `text` with control and format characters written as `<U+XXXX>`, cut to `max` characters
/// with a final `…` when something was cut.
fn escaped(text: &str, max: usize) -> String {
    let escaped: String = text
        .chars()
        .map(|c| {
            if c.is_control() || is_cf(c) {
                format!("<U+{:04X}>", u32::from(c))
            } else {
                c.to_string()
            }
        })
        .collect();
    if escaped.chars().count() <= max {
        return escaped;
    }
    let mut cut: String = escaped.chars().take(max - 1).collect();
    cut.push('…');
    cut
}

/// `POST /v1/setup/projects/inspect`.
pub(crate) async fn inspect(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let path = match serde_json::from_slice::<Value>(&body) {
        Ok(Value::Object(members)) if members.len() == 1 => match members.get("path") {
            Some(Value::String(path)) => path.clone(),
            _ => return invalid_body(),
        },
        _ => return invalid_body(),
    };
    let home = app.home.clone();
    let read = tokio::task::spawn_blocking(move || read_folder(&path, home.as_deref()));
    let folder = match tokio::time::timeout(INSPECT_DEADLINE, read).await {
        Ok(Ok(Ok(folder))) => folder,
        Ok(Ok(Err(why))) => return failure(StatusCode::BAD_REQUEST, "invalid_path", why),
        _ => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "the folder could not be read in time",
            );
        }
    };
    let (project, linked_repos, station_count) =
        match_project(app.factory.as_deref(), folder.home_repo.as_deref());
    Json(json!({
        "path": folder.path,
        "git_root": folder.git_root,
        "fogon": folder.fogon,
        "home_repo": folder.home_repo,
        "linked_repos": linked_repos,
        "project": project,
        "station_count": station_count,
    }))
    .into_response()
}

fn invalid_body() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_body",
        "the body must be an object with only a string 'path'",
    )
}

/// The first project, in file order, whose home repo is `origin`: its name, its other repos and
/// its team size. Nothing without a factory or an origin.
fn match_project(
    factory: Option<&Factory>,
    origin: Option<&str>,
) -> (Option<String>, Vec<String>, usize) {
    let found = factory.zip(origin).and_then(|(factory, origin)| {
        factory.projects().iter().find(|project| {
            project
                .repos
                .iter()
                .any(|repo| repo.home && same_repository(origin, &repo.url))
        })
    });
    match found {
        Some(project) => (
            Some(project.name.as_str().to_owned()),
            project
                .repos
                .iter()
                .filter(|repo| !repo.home)
                .map(|repo| repo.url.clone())
                .collect(),
            project.team.len(),
        ),
        None => (None, Vec::new(), 0),
    }
}

/// What a folder holds, as far as the inspect looks.
#[derive(Debug)]
struct Folder {
    path: String,
    git_root: bool,
    fogon: Value,
    home_repo: Option<String>,
}

/// Checks `raw` against the path rules and reads the folder. Runs on a blocking thread.
/// The error is a few words that never repeat the path.
fn read_folder(raw: &str, home: Option<&Path>) -> Result<Folder, &'static str> {
    let path = checked_path(raw, home)?;
    let is_dir =
        |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir());
    let is_file =
        |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file());
    let git = path.join(".git");
    let git_root = is_dir(&git);
    let home_repo = if git_root {
        read_config(&git.join("config"))
            .as_deref()
            .and_then(origin_url)
            .as_deref()
            .and_then(strip_remote_url)
    } else {
        None
    };
    let fogon = path.join(".fogon");
    let present = is_dir(&fogon);
    Ok(Folder {
        path: raw.to_owned(),
        git_root,
        fogon: json!({
            "present": present,
            "adr": present && is_dir(&fogon.join("adr")),
            "contracts": present && is_dir(&fogon.join("contracts")),
            "specs": present && is_dir(&fogon.join("specs")),
            "scope": present && is_file(&fogon.join("scope.md")),
        }),
        home_repo,
    })
}

/// `raw` as a path, when it is canonical (equal to its `realpath`, so no relative form, `..`,
/// `//`, trailing `/` or symlink at any level), an existing folder, and strictly inside `home`.
/// Without a canonical `home` nothing is accepted.
fn checked_path(raw: &str, home: Option<&Path>) -> Result<PathBuf, &'static str> {
    if raw.is_empty() || raw.chars().count() > 1024 || raw.contains('\0') {
        return Err("must have 1 to 1024 characters");
    }
    let canonical = std::fs::canonicalize(raw)
        .ok()
        .filter(|canonical| canonical.as_os_str() == std::ffi::OsStr::new(raw))
        .ok_or("must be absolute and canonical")?;
    if !home.is_some_and(|home| canonical != home && canonical.starts_with(home)) {
        return Err("must be inside your home folder");
    }
    if !std::fs::symlink_metadata(&canonical).is_ok_and(|meta| meta.file_type().is_dir()) {
        return Err("must be an existing folder");
    }
    Ok(canonical)
}

/// The `.git/config` at `path`, when it is a regular file of at most 64 KiB and UTF-8.
fn read_config(path: &Path) -> Option<String> {
    let before = std::fs::symlink_metadata(path).ok()?;
    read_checked(path, &before)
}

/// Opens `path` and reads it only if the open descriptor is the file `before` described (same
/// device and inode), a regular file, and at most 64 KiB. At most 64 KiB + 1 bytes are read, so
/// a file that grows cannot overrun the read.
fn read_checked(path: &Path, before: &Metadata) -> Option<String> {
    if !before.file_type().is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let now = file.metadata().ok()?;
    if !now.file_type().is_file()
        || (now.dev(), now.ino()) != (before.dev(), before.ino())
        || now.len() > MAX_CONFIG
    {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_CONFIG {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use std::sync::atomic::{AtomicUsize, Ordering};

    use fogon_core::factory::application::Check;

    use super::*;

    #[tokio::test]
    async fn runs_are_one_at_a_time() {
        for _ in 0..2 {
            let lock = Arc::new(Mutex::new(()));
            let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let mut runs = Vec::new();
            for _ in 0..5 {
                let (lock, now, most) = (lock.clone(), now.clone(), most.clone());
                runs.push(tokio::spawn(async move {
                    serialized(&lock, async {
                        let inside = now.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(inside, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        now.fetch_sub(1, Ordering::SeqCst);
                    })
                    .await;
                }));
            }
            for run in runs {
                run.await.unwrap();
            }
            assert_eq!(most.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn names_details_and_notes_are_escaped_and_cut() {
        let long = "x".repeat(300);
        let report = DoctorReport {
            checks: vec![Check {
                name: format!("a\u{202e}b\u{200b}{long}"),
                status: CheckStatus::Failed(format!("\u{202e}{}", "y".repeat(2000))),
            }],
            notes: vec![format!("\u{202e}{}", "z".repeat(2000))],
        };
        let body = report_body(&report);
        let name = body["checks"][0]["name"].as_str().unwrap();
        let detail = body["checks"][0]["detail"].as_str().unwrap();
        let note = body["notes"][0].as_str().unwrap();
        assert!(name.starts_with("a<U+202E>b<U+200B>x"), "{name}");
        assert_eq!(name.chars().count(), 200);
        assert!(name.ends_with('…'));
        assert!(detail.starts_with("<U+202E>y") && detail.chars().count() == 500);
        assert!(note.starts_with("<U+202E>z") && note.chars().count() == 500);
        assert_eq!(body["healthy"], false);
        assert_eq!(body["checks"][0]["status"], "failed");
        assert_eq!(escaped("short", 200), "short");
    }

    #[test]
    fn without_a_canonical_home_nothing_is_inspected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        let folder = path.join("shop");
        std::fs::create_dir(&folder).unwrap();
        let raw = folder.to_str().unwrap();
        assert!(read_folder(raw, Some(&path)).is_ok());
        assert_eq!(
            read_folder(raw, None).unwrap_err(),
            "must be inside your home folder"
        );
        assert!(read_folder(path.to_str().unwrap(), Some(&path)).is_err());
        // Component-wise: `/x/ab` is not below `/x/a`.
        let sibling = path.join("a");
        std::fs::create_dir(&sibling).unwrap();
        std::fs::create_dir(path.join("ab")).unwrap();
        assert!(read_folder(path.join("ab").to_str().unwrap(), Some(&sibling)).is_err());
    }

    #[test]
    fn the_config_reader_checks_the_descriptor_and_the_size() {
        let dir = tempfile::tempdir().unwrap();
        let (one, other) = (dir.path().join("one"), dir.path().join("other"));
        std::fs::write(&one, "[remote \"origin\"]").unwrap();
        std::fs::write(&other, "[remote \"origin\"]").unwrap();
        let before = std::fs::symlink_metadata(&one).unwrap();
        assert!(read_checked(&one, &before).is_some());
        // The path now names another file (another inode).
        assert!(read_checked(&other, &before).is_none());

        for (size, readable) in [(64 * 1024, true), (64 * 1024 + 1, false)] {
            let file = dir.path().join(format!("size{size}"));
            std::fs::write(&file, "a".repeat(size)).unwrap();
            let meta = std::fs::symlink_metadata(&file).unwrap();
            assert_eq!(read_checked(&file, &meta).is_some(), readable, "{size}");
        }
        // A file that was small when looked at and grew before the read.
        let grown = dir.path().join("grown");
        std::fs::write(&grown, "a").unwrap();
        let meta = std::fs::symlink_metadata(&grown).unwrap();
        std::fs::write(&grown, "a".repeat(100_000)).unwrap();
        assert!(read_checked(&grown, &meta).is_none());
        // A link is not a regular file.
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&one, &link).unwrap();
        assert!(read_config(&link).is_none());
    }
}
