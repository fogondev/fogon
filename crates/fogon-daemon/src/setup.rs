//! Part C8 of the local API: the onboarding reads (`GET /v1/setup/check`, `GET
//! /v1/setup/orchestrator`, `POST /v1/setup/projects/inspect`) and `GET /v1/doctor`
//! (FOGO-95, ADR 0015). Every one of them only reads.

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
use fogon_core::factory::application::{FolderProbe, FolderProject, ProjectFolders};
use fogon_core::factory::domain::{OrchestratorMode, Provider};

use crate::view::ProjectsView;
use fogon_core::shared::domain::{is_cf, origin_url, same_repository, strip_remote_url};
use fogon_host_runtime::{CliProbe, GH_DEADLINE};
use fogon_orchestrator_client::normalize_base_url;
use fogon_yaml::{DiskFolders, DiskProbe};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::app::{App, failure, setup_required};
use crate::store;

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
        tokio::task::spawn_blocking(|| check_body(&CliProbe::of_daemon(), GH_DEADLINE)).await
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
    // Only the providers Fogón can run (D147).
    let providers: Vec<Value> = probe
        .probe()
        .iter()
        .filter(|cli| cli.provider.has_driver())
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
    let gh = probe.gh_status(deadline);
    json!({
        "providers": providers,
        "gh": {"installed": gh.installed, "signed_in": gh.signed_in},
    })
}

/// `GET /v1/setup/orchestrator`: where the orchestrator is (`local`, or `remote` at a URL) and,
/// for a remote one, whether the keychain holds the user token.
pub(crate) async fn setup_orchestrator(State(app): State<Arc<App>>) -> Response {
    let Some(factory) = app.factory() else {
        return Json(json!({"mode": "local", "url": null, "token_stored": false})).into_response();
    };
    let settings = factory.orchestrator();
    let mode = settings.mode().id();
    let url = settings.url().map(str::to_owned);
    let Some(remote) = url
        .clone()
        .filter(|_| settings.mode() == OrchestratorMode::Remote)
    else {
        return Json(json!({"mode": mode, "url": url, "token_stored": false})).into_response();
    };
    let stored = tokio::task::spawn_blocking(move || {
        let base_url = normalize_base_url(&remote).ok()?;
        let key = CredentialKey::orchestrator(&base_url);
        // The value is dropped at once: only its presence is reported.
        store::open().get(&key).ok().map(|value| value.is_some())
    })
    .await
    .ok()
    .flatten();
    match stored {
        Some(token_stored) => {
            Json(json!({"mode": mode, "url": url, "token_stored": token_stored})).into_response()
        }
        None => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the keychain could not be read",
        ),
    }
}

/// `GET /v1/doctor`.
pub(crate) async fn doctor(State(app): State<Arc<App>>) -> Response {
    let (Some(engine), Some(factory)) = (&app.engine, app.factory()) else {
        return setup_required();
    };
    let report = serialized(
        &app.doctor_lock,
        engine.doctor(&factory, app.home.as_deref()),
    )
    .await;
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
    let folders = app.folders.clone();
    let read = tokio::task::spawn_blocking(move || read_folder(&path, home.as_deref(), &folders));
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
    // The projects the orchestrator holds, not only the ones a file lists.
    let view = match &app.engine {
        Some(engine) => Some(engine.refresh_projects().await),
        None => None,
    };
    let (project, linked_repos) = match_project(view.as_deref(), folder.home_repo.as_deref());
    Json(json!({
        "path": folder.path,
        "git_root": folder.git_root,
        "fogon": folder.fogon,
        "home_repo": folder.home_repo,
        "linked_repos": linked_repos,
        "project": project,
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

/// The first project, in the view's order, whose home repo is `origin`: its name and its other
/// repos. Nothing without a view or an origin.
fn match_project(
    view: Option<&ProjectsView>,
    origin: Option<&str>,
) -> (Option<String>, Vec<String>) {
    let found = view.zip(origin).and_then(|(view, origin)| {
        view.projects.iter().find(|project| {
            project
                .repos
                .iter()
                .any(|(url, home)| *home && same_repository(origin, url))
        })
    });
    match found {
        Some(project) => (
            Some(project.name.as_str().to_owned()),
            project
                .repos
                .iter()
                .filter(|(_, home)| !home)
                .map(|(url, _)| url.clone())
                .collect(),
        ),
        None => (None, Vec::new()),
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

/// Checks `raw` against the path rules and reads the folder with the core's probe (the same one
/// "open a folder" uses) and its project file with the same reader (D94). Runs on a blocking
/// thread. The error is a few words that never repeat the path.
fn read_folder(raw: &str, home: Option<&Path>, folders: &Path) -> Result<Folder, &'static str> {
    let path = checked_path(raw, home)?;
    let is_dir =
        |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir());
    let is_file =
        |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file());
    let git_root = DiskProbe.is_git_root(&path);
    let home_repo = if git_root {
        DiskProbe
            .git_config(&path)
            .as_deref()
            .and_then(origin_url)
            .as_deref()
            .and_then(strip_remote_url)
    } else {
        None
    };
    let fogon = path.join(".fogon");
    let present = is_dir(&fogon);
    // Only a valid project file names the project; why an invalid one is refused is said when
    // the folder is opened.
    let project_name = match DiskFolders::new(folders, 0).read_project(&path) {
        FolderProject::Found(project) if present => Some(project.name),
        _ => None,
    };
    Ok(Folder {
        path: raw.to_owned(),
        git_root,
        fogon: json!({
            "present": present,
            "adr": present && is_dir(&fogon.join("adr")),
            "contracts": present && is_dir(&fogon.join("contracts")),
            "specs": present && is_dir(&fogon.join("specs")),
            "scope": present && is_file(&fogon.join("scope.md")),
            "project_name": project_name,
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
    let canonical = DiskProbe
        .canonical_dir(raw)
        .ok_or("must be an existing folder, absolute and canonical")?;
    if !home.is_some_and(|home| canonical != home && canonical.starts_with(home)) {
        return Err("must be inside your home folder");
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use std::sync::atomic::{AtomicUsize, Ordering};

    use fogon_core::factory::application::Check;

    use super::*;

    /// The list of opened folders: the inspect never reads it.
    const NO_LIST: &str = "/nonexistent/folders.yaml";

    #[test]
    fn the_machine_check_lists_only_the_providers_fogon_can_run() {
        use std::os::unix::fs::PermissionsExt;
        let bin = tempfile::tempdir().unwrap();
        for name in ["claude", "codex", "gemini"] {
            let path = bin.path().join(name);
            std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let probe = CliProbe {
            search_path: bin.path().as_os_str().to_owned(),
            ..CliProbe::default()
        };
        let body = check_body(&probe, Duration::from_millis(10));
        let names: Vec<&str> = body["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["claude"]);
        assert_eq!(body["providers"][0]["installed"], true);
    }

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
        assert!(read_folder(raw, Some(&path), Path::new(NO_LIST)).is_ok());
        assert_eq!(
            read_folder(raw, None, Path::new(NO_LIST)).unwrap_err(),
            "must be inside your home folder"
        );
        assert!(read_folder(path.to_str().unwrap(), Some(&path), Path::new(NO_LIST)).is_err());
        // Component-wise: `/x/ab` is not below `/x/a`.
        let sibling = path.join("a");
        std::fs::create_dir(&sibling).unwrap();
        std::fs::create_dir(path.join("ab")).unwrap();
        assert!(
            read_folder(
                path.join("ab").to_str().unwrap(),
                Some(&sibling),
                Path::new(NO_LIST),
            )
            .is_err()
        );
    }

    #[test]
    fn the_config_is_read_only_when_it_is_a_small_regular_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        std::fs::create_dir(folder.join(".git")).unwrap();
        let config = folder.join(".git/config");
        let origin = |extra: usize| {
            format!(
                "[remote \"origin\"]\n\turl = https://h/o/r\n#{}\n",
                "x".repeat(extra)
            )
        };
        let read = || {
            read_folder(
                folder.to_str().unwrap(),
                Some(folder.parent().unwrap()),
                Path::new(NO_LIST),
            )
            .unwrap()
            .home_repo
        };
        std::fs::write(&config, origin(0)).unwrap();
        assert_eq!(read().as_deref(), Some("https://h/o/r"));
        // Over 64 KiB it is not read.
        std::fs::write(&config, origin(70_000)).unwrap();
        assert_eq!(read(), None);
        // A link is not a regular file.
        let target = folder.join("elsewhere");
        std::fs::write(&target, origin(0)).unwrap();
        std::fs::remove_file(&config).unwrap();
        std::os::unix::fs::symlink(&target, &config).unwrap();
        assert_eq!(read(), None);
    }

    #[test]
    fn a_folder_matches_a_project_the_orchestrator_holds_by_its_home_repo() {
        use fogon_core::shared::domain::Name;

        let project =
            |name: &str, repos: &[(&str, bool)]| fogon_core::factory::application::ViewProject {
                name: name.parse::<Name>().unwrap(),
                repos: repos
                    .iter()
                    .map(|(url, home)| ((*url).to_owned(), *home))
                    .collect(),
                provider: "claude-code".to_owned(),
                model: None,
                effort: None,
                limits: None,
                agent: name.to_owned(),
                profile: None,
                base_branch: "develop".to_owned(),
                done_criteria: Vec::new(),
            };
        let view = ProjectsView {
            projects: vec![
                project("other", &[("https://github.com/example/other", true)]),
                project(
                    "shop",
                    &[
                        ("https://github.com/example/shop", true),
                        ("https://github.com/example/shop-docs", false),
                    ],
                ),
            ],
        };
        assert_eq!(
            match_project(Some(&view), Some("git@github.com:example/shop.git")),
            (
                Some("shop".to_owned()),
                vec!["https://github.com/example/shop-docs".to_owned()]
            )
        );
        assert_eq!(
            match_project(Some(&view), Some("https://github.com/example/none")),
            (None, vec![])
        );
        assert_eq!(
            match_project(None, Some("https://github.com/example/shop")),
            (None, vec![])
        );
    }
}
