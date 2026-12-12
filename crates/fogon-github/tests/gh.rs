//! Contract tests of `GhForge` against a `gh` stand-in: a shell script that answers per path.
//! Nothing here reaches GitHub.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use fogon_core::check::application::Forge;
use fogon_github::{GhError, GhForge};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// A `gh` whose body is `script` (`$1..$4` are `api --method GET <path>`).
fn gh(dir: &Path, script: &str) -> GhForge {
    let path = dir.join("gh");
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    GhForge::new(path).unwrap()
}

const PULL: &str = r#"{"number":7,"state":"open","merged":false,"mergeable":null,"mergeable_state":"unknown",
"head":{"ref":"fogon/FOGO-1","sha":"0123456789abcdef0123456789abcdef01234567","repo":{"full_name":"o/r"}},
"base":{"ref":"develop","sha":"b","repo":{"full_name":"o/r"}},"extra":{"ignored":true}}"#;

#[tokio::test]
async fn it_runs_exactly_the_contract_paths_with_a_clean_environment() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let script = format!(
        "echo \"$@\" >> {log}\nenv >> {log}\ncase \"$4\" in\n\
         repos/o/r/pulls/7) cat <<'EOF'\n{PULL}\nEOF\n;;\n\
         repos/o/r/rules/branches/fogon%2Fx?per_page=100) echo '[]';;\n\
         *) echo '{{\"total_count\":0,\"check_runs\":[]}}';;\nesac",
        log = log.display()
    );
    let forge = gh(dir.path(), &script);
    let pull = forge.pull("o/r", 7).await.unwrap().unwrap();
    assert_eq!(pull.head_ref, "fogon/FOGO-1");
    assert_eq!(pull.head_repo.as_deref(), Some("o/r"));
    assert_eq!(
        (pull.mergeable, pull.mergeable_state.as_deref()),
        (None, Some("unknown"))
    );
    let none = forge.required_checks("o/r", "fogon/x").await.unwrap();
    assert_eq!(none.len(), 0);
    assert_eq!(forge.check_runs("o/r", SHA).await.unwrap().len(), 0);
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("api --method GET repos/o/r/pulls/7\n"));
    assert!(text.contains("api --method GET repos/o/r/rules/branches/fogon%2Fx?per_page=100\n"));
    assert!(text.contains(&format!(
        "api --method GET repos/o/r/commits/{SHA}/check-runs?per_page=100&page=1\n"
    )));
    assert!(text.contains("GH_PROMPT_DISABLED=1") && text.contains("NO_COLOR=1"));
    // GH_TOKEN passes when set (a sandbox microVM, D82); the run sets none here.
    for leaked in ["GH_HOST", "GH_TOKEN", "GITHUB_TOKEN", "FOGON"] {
        assert!(!text.contains(&format!("\n{leaked}")), "{leaked} leaked");
    }
}

#[tokio::test]
async fn invalid_values_are_refused_before_gh_runs() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let forge = gh(
        dir.path(),
        &format!("touch {}\necho '{{}}'", marker.display()),
    );
    for repo in [
        "o",
        "o/",
        "/r",
        "o/r/x",
        "o r/r",
        "../r",
        "o/..",
        &format!("{}/r", "a".repeat(101)),
    ] {
        assert!(forge.pull(repo, 1).await.is_err(), "{repo}");
    }
    assert!(forge.pull("o/r", 0).await.is_err());
    assert!(forge.pull("o/r", 1 << 53).await.is_err());
    for sha in [
        "",
        "abc",
        &SHA.to_uppercase(),
        &format!("{SHA}0"),
        "g123456789abcdef0123456789abcdef01234567",
    ] {
        assert!(forge.check_runs("o/r", sha).await.is_err(), "{sha}");
    }
    for branch in ["", "..", "."] {
        assert!(
            forge.required_checks("o/r", branch).await.is_err(),
            "{branch:?}"
        );
    }
    assert!(!marker.exists(), "gh must not run");
}

#[tokio::test]
async fn gh_must_be_an_absolute_executable() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(GhForge::new("gh".into()).unwrap_err(), GhError::NotUsable);
    assert_eq!(
        GhForge::new(dir.path().join("none")).unwrap_err(),
        GhError::NotUsable
    );
    let plain = dir.path().join("plain");
    std::fs::write(&plain, "x").unwrap();
    assert_eq!(GhForge::new(plain).unwrap_err(), GhError::NotUsable);
}

#[tokio::test]
async fn a_404_is_not_found_and_any_other_failure_is_an_error_without_gh_text() {
    let dir = tempfile::tempdir().unwrap();
    let forge = gh(dir.path(), "echo 'gh: Not Found (HTTP 404)' >&2; exit 1");
    assert_eq!(forge.pull("o/r", 7).await, Ok(None));
    assert!(
        forge.check_runs("o/r", SHA).await.is_err(),
        "no check runs page is an error"
    );
    let none = forge.required_checks("o/r", "develop").await.unwrap();
    assert_eq!(none.len(), 0);
    let down = gh(
        dir.path(),
        "echo 'distinctive-secret-text HTTP 502' >&2; exit 1",
    );
    let error = down.pull("o/r", 7).await.unwrap_err();
    assert!(!format!("{error:?} {error}").contains("secret"));
    let garbage = gh(dir.path(), "echo 'not json'");
    assert!(garbage.pull("o/r", 7).await.is_err());
}

#[tokio::test]
async fn a_slow_call_is_killed_and_an_oversized_answer_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let slow = gh(dir.path(), "exec sleep 30").with_timeout(Duration::from_millis(300));
    let started = Instant::now();
    assert!(slow.pull("o/r", 7).await.is_err());
    assert!(started.elapsed() < Duration::from_secs(10));
    let big = gh(dir.path(), "head -c 9000000 /dev/zero | tr '\\0' 'a'");
    assert!(big.pull("o/r", 7).await.is_err());
}

#[tokio::test]
async fn rules_give_the_union_of_required_checks_with_their_sources() {
    let dir = tempfile::tempdir().unwrap();
    let rules = r#"[{"type":"deletion"},
 {"type":"required_status_checks","parameters":{"required_status_checks":[
   {"context":"test"},{"context":"scan","integration_id":42},{"context":"test","integration_id":null}]}},
 {"type":"required_status_checks","parameters":{"required_status_checks":[
   {"context":"test","integration_id":7},{"context":"scan","integration_id":42}]}},
 {"type":"required_status_checks"}]"#;
    let forge = gh(dir.path(), &format!("cat <<'EOF'\n{rules}\nEOF"));
    let required = forge.required_checks("o/r", "develop").await.unwrap();
    let pairs: Vec<(&str, Option<u64>)> = required
        .iter()
        .map(|r| (r.context.as_str(), r.integration_id))
        .collect();
    assert_eq!(
        pairs,
        [("test", None), ("scan", Some(42)), ("test", Some(7))],
        "a context required twice with different sources needs both"
    );
    let many = format!("[{}]", vec![r#"{"type":"deletion"}"#; 101].join(","));
    let too_many = gh(dir.path(), &format!("cat <<'EOF'\n{many}\nEOF"));
    assert!(too_many.required_checks("o/r", "develop").await.is_err());
}

fn run_json(id: u64) -> String {
    format!(
        r#"{{"id":{id},"name":"c{id}","status":"completed","conclusion":"success",
"details_url":"https://github.com/o/r/actions/runs/9/job/{id}","app":{{"id":15368,"slug":"github-actions"}}}}"#
    )
}

#[tokio::test]
async fn check_runs_are_paged_until_the_total_and_a_cut_list_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    // Two pages: 100 runs, then 20 of 120.
    let page = |first: u64, count: u64| {
        (first..first + count)
            .map(run_json)
            .collect::<Vec<_>>()
            .join(",")
    };
    let script = format!(
        "case \"$4\" in\n*page=1) echo '{{\"total_count\":120,\"check_runs\":[{}]}}';;\n\
         *page=2) echo '{{\"total_count\":120,\"check_runs\":[{}]}}';;\nesac",
        page(1, 100),
        page(101, 20)
    );
    let forge = gh(dir.path(), &script);
    let runs = forge.check_runs("o/r", SHA).await.unwrap();
    assert_eq!(runs.len(), 120);
    assert_eq!(runs[0].app_slug.as_deref(), Some("github-actions"));
    assert_eq!(runs[0].app_id, Some(15368));
    // More than ten pages worth: cut, so an error.
    let endless = format!(
        "echo '{{\"total_count\":5000,\"check_runs\":[{}]}}'",
        page(1, 100)
    );
    assert!(
        gh(dir.path(), &endless)
            .check_runs("o/r", SHA)
            .await
            .is_err()
    );
    // A run without an app never matches a pinned source.
    let no_app = gh(
        dir.path(),
        r#"echo '{"total_count":1,"check_runs":[{"id":1,"name":"x","status":"queued","conclusion":null,"app":null}]}'"#,
    );
    let runs = no_app.check_runs("o/r", SHA).await.unwrap();
    assert_eq!((runs[0].app_id, runs[0].app_slug.clone()), (None, None));
}

#[tokio::test]
async fn annotations_are_read_with_the_contract_path_and_only_their_four_fields() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let script = format!(
        "echo \"$4\" >> {}\ncat <<'EOF'\n[{{\"path\":\"src/a.rs\",\"start_line\":4,\"annotation_level\":\"failure\",\
\"message\":\"boom\",\"title\":\"ignored\",\"raw_details\":\"ignored\"}}]\nEOF",
        log.display()
    );
    let forge = gh(dir.path(), &script);
    let found = forge.annotations("o/r", 9).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (
            found[0].level.as_str(),
            found[0].start_line,
            found[0].message.as_str()
        ),
        ("failure", Some(4), "boom")
    );
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "repos/o/r/check-runs/9/annotations?per_page=50\n"
    );
    assert!(forge.annotations("o/r", 0).await.is_err());
}

#[tokio::test]
async fn a_job_log_is_read_cut_at_4_mib_and_a_404_means_not_available() {
    let dir = tempfile::tempdir().unwrap();
    let forge = gh(dir.path(), "echo 'FAIL [ 1s] c t'");
    let text = forge.job_log("o/r", 5).await.unwrap().unwrap();
    assert_eq!(text, "FAIL [ 1s] c t\n");

    let big = gh(dir.path(), "yes 0123456789abcdef | head -c 6000000");
    let cut = big.job_log("o/r", 5).await.unwrap().unwrap();
    assert_eq!(cut.len(), 4 * 1024 * 1024);

    let gone = gh(dir.path(), "echo 'gh: Not Found (HTTP 404)' >&2; exit 1");
    assert_eq!(gone.job_log("o/r", 5).await.unwrap(), None);
    let broken = gh(dir.path(), "echo 'secret' >&2; exit 1");
    assert!(broken.job_log("o/r", 5).await.is_err());
    assert!(broken.job_log("o/r", 0).await.is_err());
}

/// GitHub Actions logs are coloured (nextest in CI), and `gh` refuses to print escape sequences
/// unless asked (FOGO-173's gate could verify no test). The log is asked with the flag and comes
/// back as plain text.
#[tokio::test]
async fn a_coloured_job_log_is_read_as_plain_text() {
    let dir = tempfile::tempdir().unwrap();
    let script = "case \" $* \" in\n\
                  *' --allow-escape-sequences '*) printf '\\033[32;1m        PASS\\033[0m [   0.048s] ( 1/2) \\033[35;1mc::b\\033[0m \\033[34;1mt\\033[0m\\n';;\n\
                  *) echo 'the response contains terminal escape sequences; pass --allow-escape-sequences to output it anyway' >&2; exit 1;;\n\
                  esac";
    let forge = gh(dir.path(), script);
    let text = forge.job_log("o/r", 5).await.unwrap().unwrap();
    assert_eq!(text, "        PASS [   0.048s] ( 1/2) c::b t\n");
}

/// A `gh` that serves `pages` pages of `per_page` reviews (ids count up), 100 on all but the last.
fn reviews_gh(dir: &Path, full_pages: u64, last: u64) -> GhForge {
    let mut page = 0;
    let mut id = 1;
    while page < full_pages + u64::from(last > 0) {
        page += 1;
        let count = if page <= full_pages { 100 } else { last };
        let rows: Vec<String> = (0..count)
            .map(|_| {
                id += 1;
                format!(r#"{{"id":{id},"user":{{"id":{id}}},"state":"APPROVED","body":"x"}}"#)
            })
            .collect();
        std::fs::write(
            dir.join(format!("page{page}")),
            format!("[{}]", rows.join(",")),
        )
        .unwrap();
    }
    let script = format!(
        "echo \"$4\" >> {log}\nf={dir}/page${{4##*page=}}\nif [ -f \"$f\" ]; then cat \"$f\"; else echo '[]'; fi",
        log = dir.join("log").display(),
        dir = dir.display()
    );
    gh(dir, &script)
}

#[tokio::test]
async fn reviews_are_read_page_by_page_until_a_short_page() {
    let dir = tempfile::tempdir().unwrap();
    let forge = reviews_gh(dir.path(), 2, 5);
    let reviews = forge.reviews("o/r", 7).await.unwrap();
    assert_eq!(reviews.len(), 205);
    assert_eq!(reviews[0].user_id, Some(2));
    assert_eq!(reviews[0].state, "APPROVED");
    let log = std::fs::read_to_string(dir.path().join("log")).unwrap();
    let paths: Vec<_> = log.lines().collect();
    assert_eq!(
        paths,
        [
            "repos/o/r/pulls/7/reviews?per_page=100&page=1",
            "repos/o/r/pulls/7/reviews?per_page=100&page=2",
            "repos/o/r/pulls/7/reviews?per_page=100&page=3",
        ]
    );
}

#[tokio::test]
async fn a_page_of_exactly_100_is_followed_by_an_empty_one() {
    let dir = tempfile::tempdir().unwrap();
    let forge = reviews_gh(dir.path(), 1, 0);
    assert_eq!(forge.reviews("o/r", 7).await.unwrap().len(), 100);
}

#[tokio::test]
async fn eleven_full_pages_of_reviews_are_an_error_and_never_a_cut_list() {
    let dir = tempfile::tempdir().unwrap();
    let forge = reviews_gh(dir.path(), 11, 0);
    assert!(forge.reviews("o/r", 7).await.is_err());
    let log = std::fs::read_to_string(dir.path().join("log")).unwrap();
    assert_eq!(log.lines().count(), 10, "no page 11 is asked");
}

#[tokio::test]
async fn reviews_refuse_invalid_values_and_a_missing_pull_request() {
    let dir = tempfile::tempdir().unwrap();
    let forge = gh(dir.path(), "echo 'gh: Not Found (HTTP 404)' >&2; exit 1");
    assert!(forge.reviews("o/r", 7).await.is_err());
    assert!(forge.reviews("o/r", 0).await.is_err());
    assert!(forge.reviews("../r", 7).await.is_err());
}

#[tokio::test]
async fn a_review_of_a_deleted_user_has_no_user_id() {
    let dir = tempfile::tempdir().unwrap();
    let forge = gh(
        dir.path(),
        r#"echo '[{"id":1,"user":null,"state":"APPROVED"}]'"#,
    );
    let reviews = forge.reviews("o/r", 7).await.unwrap();
    assert_eq!(reviews[0].user_id, None);
}

#[tokio::test]
async fn the_title_of_a_pull_request_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let titled = PULL.replace(r#""number":7,"#, r#""number":7,"title":"feat: the pass","#);
    let forge = gh(dir.path(), &format!("cat <<'EOF'\n{titled}\nEOF"));
    let pull = forge.pull("o/r", 7).await.unwrap().unwrap();
    assert_eq!(pull.title.as_deref(), Some("feat: the pass"));
    let plain = gh(dir.path(), &format!("cat <<'EOF'\n{PULL}\nEOF"));
    assert_eq!(plain.pull("o/r", 7).await.unwrap().unwrap().title, None);
}

#[tokio::test]
async fn the_description_of_a_pull_request_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let described = PULL.replace(
        r#""number":7,"#,
        r#""number":7,"body":"Done.\n```criteria\n- ac: AC1\n```","#,
    );
    let forge = gh(dir.path(), &format!("cat <<'EOF'\n{described}\nEOF"));
    let pull = forge.pull("o/r", 7).await.unwrap().unwrap();
    assert_eq!(
        pull.body.as_deref(),
        Some("Done.\n```criteria\n- ac: AC1\n```")
    );
    let plain = gh(dir.path(), &format!("cat <<'EOF'\n{PULL}\nEOF"));
    assert_eq!(plain.pull("o/r", 7).await.unwrap().unwrap().body, None);
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[tokio::test]
async fn a_call_past_its_deadline_is_killed_with_its_whole_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!(
        "sleep 30 &\necho $! > {d}/background\necho $$ > {d}/foreground\nwait",
        d = dir.path().display()
    );
    let forge = gh(dir.path(), &script).with_timeout(Duration::from_secs(2));
    let started = Instant::now();
    assert!(forge.pull("o/r", 7).await.is_err());
    assert!(started.elapsed() < Duration::from_secs(15));
    for file in ["background", "foreground"] {
        let pid = std::fs::read_to_string(dir.path().join(file)).unwrap();
        let pid = pid.trim();
        let mut gone = false;
        for _ in 0..100 {
            if !alive(pid) {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(gone, "{file} ({pid}) is still alive");
    }
}

#[tokio::test]
async fn compare_reads_status_and_file_names_and_refuses_bad_shas() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let later = "b".repeat(40);
    let script = format!(
        "echo \"$@\" >> {log}\ncase \"$4\" in\n\
         *...{later}?per_page=1) echo '{{\"status\":\"ahead\",\"files\":[{{\"filename\":\".fogon/reviews/a.md\",\"previous_filename\":\"x.md\",\"patch\":\"p\"}}],\"commits\":[]}}';;\n\
         *...{nofiles}?per_page=1) echo '{{\"status\":\"ahead\"}}';;\n\
         *...{junk}?per_page=1) echo 'not json';;\n\
         *) echo 'gh: Not Found (HTTP 404)' >&2; exit 1;;\nesac",
        log = log.display(),
        nofiles = "c".repeat(40),
        junk = "d".repeat(40),
    );
    let forge = gh(dir.path(), &script);
    let found = forge.compare("o/r", SHA, &later).await.unwrap().unwrap();
    assert_eq!(found.status, "ahead");
    let files = found.files.unwrap();
    assert_eq!(files[0].filename, ".fogon/reviews/a.md");
    assert_eq!(files[0].previous_filename.as_deref(), Some("x.md"));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains(&format!(
        "api --method GET repos/o/r/compare/{SHA}...{later}?per_page=1\n"
    )));
    let nofiles = forge.compare("o/r", SHA, &"c".repeat(40)).await;
    assert_eq!(nofiles.unwrap().unwrap().files, None);
    let junk = forge.compare("o/r", SHA, &"d".repeat(40)).await;
    assert_eq!(junk.unwrap().unwrap().files, None);
    assert!(
        forge
            .compare("o/r", SHA, &"e".repeat(40))
            .await
            .unwrap()
            .is_none()
    );
    let before = std::fs::read_to_string(&log).unwrap();
    for bad in ["B".repeat(40), "b".repeat(39), format!("{later}/x")] {
        assert!(forge.compare("o/r", SHA, &bad).await.is_err());
        assert!(forge.compare("o/r", &bad, SHA).await.is_err());
    }
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        before,
        "gh never ran"
    );
}

#[test]
fn changes_since_reads_the_compare_path_from_an_abbreviated_base() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let later = "b".repeat(40);
    let script = format!(
        "echo \"$@\" >> {log}\ncase \"$4\" in\n\
         *aaaaaaa...{later}?per_page=1) echo '{{\"status\":\"diverged\",\"files\":[{{\"filename\":\"x.rs\"}}]}}';;\n\
         *) echo 'gh: Not Found (HTTP 404)' >&2; exit 1;;\nesac",
        log = log.display(),
    );
    let forge = gh(dir.path(), &script);
    let found = forge
        .changes_since("o/r", "aaaaaaa", &later)
        .unwrap()
        .unwrap();
    assert_eq!(found.status, "diverged");
    assert_eq!(found.files.unwrap()[0].filename, "x.rs");
    assert!(std::fs::read_to_string(&log).unwrap().contains(&format!(
        "api --method GET repos/o/r/compare/aaaaaaa...{later}?per_page=1\n"
    )));
    assert!(
        forge
            .changes_since("o/r", &"c".repeat(40), &later)
            .unwrap()
            .is_none()
    );
    let before = std::fs::read_to_string(&log).unwrap();
    for (base, head) in [
        ("aaaaaa", later.as_str()),
        ("AAAAAAA", later.as_str()),
        ("aaaaaaa", "bbbbbbb"),
        ("aaaaaaa/x", later.as_str()),
    ] {
        assert!(forge.changes_since("o/r", base, head).is_err());
    }
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        before,
        "gh never ran"
    );
}

#[tokio::test]
async fn a_merge_is_one_merge_commit_at_the_head_and_never_an_admin_one() {
    use fogon_core::pass::application::PullMerger;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let forge = gh(
        dir.path(),
        &format!("echo \"$@\" >> {}\nenv >> {}", log.display(), log.display()),
    );
    forge.merge("o/r", 7, SHA).await.unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(
        text.starts_with(&format!(
            "pr merge https://github.com/o/r/pull/7 --merge --match-head-commit {SHA}\n"
        )),
        "{text}"
    );
    for banned in [
        "--admin",
        "--auto",
        "--delete-branch",
        "GH_HOST",
        "GITHUB_TOKEN",
    ] {
        assert!(!text.contains(banned), "{banned}");
    }
    assert!(text.contains("GH_PROMPT_DISABLED=1"));
}

#[tokio::test]
async fn a_merge_that_gh_refuses_or_that_names_bad_parts_is_one_error_without_running_gh() {
    use fogon_core::pass::application::PullMerger;
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let refusing = gh(
        dir.path(),
        &format!("touch {}\necho 'SECRET-TEXT' >&2\nexit 1", marker.display()),
    );
    let error = refusing.merge("o/r", 7, SHA).await.unwrap_err();
    assert!(!format!("{error:?} {error}").contains("SECRET-TEXT"));
    assert!(marker.exists());
    std::fs::remove_file(&marker).unwrap();
    for (repo, number, sha) in [
        ("o", 7, SHA),
        ("o/../r", 7, SHA),
        ("o/r", 0, SHA),
        ("o/r", 7, "HEAD"),
        ("o/r", 7, "0123456"),
    ] {
        assert!(refusing.merge(repo, number, sha).await.is_err());
    }
    assert!(!marker.exists(), "gh ran for an invalid merge");
}

#[tokio::test]
async fn pull_stats_read_the_totals_and_every_path_including_renames() {
    use fogon_core::work::application::PullStats;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let script = format!(
        "echo \"$4\" >> {log}\ncase \"$4\" in\n\
         repos/o/r/pulls/7) echo '{{\"additions\":30,\"deletions\":12,\"changed_files\":2,\"title\":\"x\"}}';;\n\
         'repos/o/r/pulls/7/files?per_page=100&page=1') echo '[{{\"filename\":\"src/new.rs\",\"previous_filename\":\"src/old.rs\"}},{{\"filename\":\".github/ci.yml\"}}]';;\n\
         *) exit 1;;\nesac",
        log = log.display()
    );
    let forge = gh(dir.path(), &script);
    let change = forge
        .change_of("https://github.com/o/r/pull/7")
        .await
        .unwrap();
    assert_eq!((change.additions, change.deletions), (30, 12));
    assert_eq!(change.files, ["src/old.rs", "src/new.rs", ".github/ci.yml"]);
    let seen = std::fs::read_to_string(&log).unwrap();
    assert!(
        seen.contains("repos/o/r/pulls/7\n")
            && seen.contains("pulls/7/files?per_page=100&page=1\n")
    );
}

#[tokio::test]
async fn pull_stats_refuse_what_they_cannot_prove_and_never_run_gh_for_a_bad_url() {
    use fogon_core::work::application::PullStats;
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let forge = gh(dir.path(), &format!("touch {}\nexit 1", marker.display()));
    for url in [
        "https://evil.example/o/r/pull/7",
        "http://github.com/o/r/pull/7",
        "https://github.com/o/r/issues/7",
        "https://github.com/o/r/pull/7/files",
        "https://github.com/o/r/pull/0",
        "https://github.com/o/r/pull/x",
        "https://github.com/o/../pull/7",
    ] {
        assert!(forge.change_of(url).await.is_err(), "{url}");
    }
    assert!(!marker.exists(), "gh ran for a bad URL");
    // A failing `gh` is an error without its words; fewer files than the count is an error too.
    let error = forge
        .change_of("https://github.com/o/r/pull/7")
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "GitHub could not be read");
    let cut = gh(
        dir.path(),
        "case \"$4\" in\nrepos/o/r/pulls/7) echo '{\"additions\":1,\"deletions\":1,\"changed_files\":3000}';;\n*) echo '[{\"filename\":\"a\"}]';;\nesac",
    );
    assert!(
        cut.change_of("https://github.com/o/r/pull/7")
            .await
            .unwrap_err()
            .to_string()
            .contains("too many files")
    );
    // A rename lists two paths in one row: one row of two changed files is still a cut list.
    let renamed = gh(
        dir.path(),
        "case \"$4\" in\nrepos/o/r/pulls/7) echo '{\"additions\":1,\"deletions\":1,\"changed_files\":2}';;\n*) echo '[{\"filename\":\"b\",\"previous_filename\":\"a\"}]';;\nesac",
    );
    assert!(
        renamed
            .change_of("https://github.com/o/r/pull/7")
            .await
            .unwrap_err()
            .to_string()
            .contains("too many files")
    );
}
