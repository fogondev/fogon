//! FOGO-74 (acceptance criteria 31, 32, 33 and 38): `git_scope: workdir`, the `gh` list, writes
//! into the system temp directory and the confined `multica attachment download`.
//!
//! No role document uses `git_scope` or `gh` yet, so the tests add a `qa`-shaped policy.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use std::path::PathBuf;

use common::Harness;
use fogon_claude_code::Verdict;
use serde_json::json;

/// A harness, a checkout `<run>/repo` inside the run directory `<run>`, a sibling `<run>/qa-base`
/// and `T`, a directory in the system temp directory but outside the run directory.
struct Scene {
    h: Harness,
    repo: PathBuf,
    t: String,
}

fn scene() -> Scene {
    let h = Harness::new();
    let repo = h.workdir.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(h.workdir.join("qa-base")).unwrap();
    let t = h.workdir.parent().unwrap().join("t");
    std::fs::create_dir_all(&t).unwrap();
    h.add_policy(
        "qa",
        &json!({
            "role": "qa",
            "write": [".fogon/tmp/**", ".fogon/reviews/**"],
            "deny_write": [],
            "commands": ["multica", "git", "gh", "cargo"],
            "multica": ["version", "issue get", "issue comment add"],
            "network": false,
            "git_scope": "workdir",
            "gh": ["pr view", "pr diff", "pr checks", "pr list", "run view", "run list"],
        }),
    );
    let t = t.display().to_string();
    Scene { h, repo, t }
}

impl Scene {
    fn run(&self, role: &str, command: &str) -> Verdict {
        self.h
            .run_in(&self.repo, role, "Bash", &json!({ "command": command }))
    }

    #[track_caller]
    fn allowed(&self, role: &str, command: &str) {
        assert_eq!(self.run(role, command), Verdict::Allow, "{command}");
    }

    #[track_caller]
    fn blocked(&self, role: &str, command: &str, reason: &str) {
        match self.run(role, command) {
            Verdict::Allow => panic!("{command} should be blocked"),
            Verdict::Block { reason: got, .. } => {
                assert!(got.contains(reason), "{command}: {got}");
            }
        }
    }
}

#[test]
fn ac31_git_inside_the_working_directory_is_allowed() {
    let s = scene();
    for command in [
        "git status",
        "git -C ../qa-base status",
        "git worktree add ../qa-base abc123",
        "git fetch origin",
        "git log",
        "git diff a b",
        "git show HEAD:x",
        "git checkout --detach abc123",
        "git cat-file -p HEAD",
        "git worktree list",
        "git worktree remove ../qa-base",
    ] {
        s.allowed("qa", command);
    }
}

#[test]
fn ac31_subcommands_outside_the_allow_list_are_refused() {
    let s = scene();
    let t = &s.t;
    for command in [
        "git commit -m x".to_owned(),
        format!("git init {t}/r"),
        "git init x".to_owned(),
        "git clone . x".to_owned(),
        "git apply --unsafe-paths p".to_owned(),
        "git apply p".to_owned(),
        "git am p".to_owned(),
        "git merge-file a b c".to_owned(),
        "git checkout-index -a".to_owned(),
        "git archive HEAD".to_owned(),
        "git format-patch -1".to_owned(),
        "git bundle create b".to_owned(),
        "git stash".to_owned(),
        "git reset --hard".to_owned(),
        "git remote -v".to_owned(),
        format!("git remote add x {t}"),
        format!("git clone . {t}/c"),
        "git worktree prune".to_owned(),
    ] {
        s.blocked("qa", &command, "git");
    }
}

#[test]
fn ac31_file_output_options_are_refused_with_an_allowed_subcommand() {
    let s = scene();
    let t = &s.t;
    for command in [
        format!("git log --format=x --output={t}/crates/x/build.rs"),
        format!("git log --outp={t}/a"),
        format!("git diff --output {t}/a"),
        format!("git show -o {t}/a"),
        // Design review N9: `-o` glued to its value, and inside a bundle of short options.
        "git log -oT/a".to_owned(),
        format!("git log -po{t}/a"),
        format!("git diff -ao {t}/a"),
        format!("git diff --output-directory={t}"),
        format!("git checkout --prefix={t}/"),
        format!("git fetch --separate-git-dir={t}"),
        "git branch --edit-description".to_owned(),
    ] {
        s.blocked("qa", &command, "git option writes a file");
    }
    // After `--` the words are paths, not options.
    s.allowed("qa", "git log -- --output");
}

#[test]
fn ac31_locations_outside_the_working_directory_are_refused() {
    let s = scene();
    let t = &s.t;
    let outside = "outside the working directory";
    for command in [
        format!("git -C {t} checkout x"),
        format!("cd {t} && git fetch ../x"),
        format!("git fetch {t} x"),
        format!("git fetch file://{t} x"),
        // git ignores the host of a file URL (security review F3).
        format!("git fetch file://localhost{t} x"),
        format!("git fetch file://zz{t} x"),
        "git fetch file://zz x".to_owned(),
        // git percent-decodes the path; any `%` and any other `file:` form is refused (review F5).
        format!(
            "git fetch file://{}/x%2F..%2F..%2F..%2Fy ref",
            s.h.workdir.display()
        ),
        format!("git fetch file://{}/x%2e%2e/y ref", s.h.workdir.display()),
        format!("git fetch file:{t} x"),
        format!("git fetch file:/{t} x"),
        "git fetch origin%2F..%2F..%2Fx".to_owned(),
        format!("git worktree add {t}/w"),
        "git worktree add ../../w".to_owned(),
        // The scene's own `T` through a relative path: no dependence on where the temp root is.
        "git -C ../../t status".to_owned(),
        "git --namespace=../../x log".to_owned(),
    ] {
        s.blocked("qa", &command, outside);
    }
    // The shell and git read these in ways the guard cannot follow.
    s.blocked(
        "qa",
        &format!("git --git-dir={t}/.git log"),
        "another repository",
    );
    s.blocked(
        "qa",
        &format!("git --work-tree={t} status"),
        "another repository",
    );
    s.blocked("qa", &format!("pushd {t}; git status"), "");
    // Words after `--` are positionals too, and a leaf that does not exist yet is judged by its
    // directory (security review F1).
    for command in [
        format!("git worktree add -- {t}/w abc"),
        format!("git fetch -- {t} x"),
        format!("git worktree add -b br -- {t}/w abc"),
    ] {
        s.blocked("qa", &command, outside);
    }
    s.allowed("qa", "git worktree add -- ../qa-two abc");
    s.allowed("qa", "git fetch -- origin main");
    std::os::unix::fs::symlink(&s.t, s.h.workdir.join("l")).unwrap();
    s.blocked("qa", "git worktree add -b br ../l/w x", outside);
    s.blocked("qa", "git worktree add ../l/w x", outside);
    // A symlink inside the run directory that points out is followed.
    std::os::unix::fs::symlink(&s.t, s.h.workdir.join("out")).unwrap();
    s.blocked("qa", "git -C ../out status", outside);
    s.blocked("qa", "git fetch ../out x", outside);
}

#[test]
fn ac31_writes_to_a_remote_are_refused() {
    let s = scene();
    for command in [
        "git push",
        "git push origin HEAD:qa/x",
        "git send-pack origin x",
        "git subtree push --prefix=a origin b",
        "git remote-https origin u",
    ] {
        s.blocked("qa", command, "");
    }
    s.blocked("qa", "git push origin HEAD:qa/x", "git");
    s.blocked("qa", "git send-pack origin x", "writes to a remote");
}

#[test]
fn ac31_without_the_key_git_is_as_before() {
    let s = scene();
    let t = &s.t;
    for command in [
        "git commit -m x".to_owned(),
        format!("git fetch {t} x"),
        format!("git log --output={t}/a"),
        "git stash".to_owned(),
    ] {
        s.allowed("developer", &command);
    }
}

#[test]
fn ac32_gh_follows_its_list() {
    let s = scene();
    for command in [
        "gh pr view 58",
        "gh pr checks 58",
        "gh run view 1",
        "gh pr diff 58",
        "gh --help",
    ] {
        s.allowed("qa", command);
    }
    for command in [
        "gh pr create",
        "gh pr checkout 58",
        "gh codespace create",
        "gh repo create x",
        "gh repo sync",
        "gh workflow run ci",
        "gh release create v1",
        "gh pr",
        "gh",
    ] {
        s.blocked("qa", command, "gh subcommand not allowed for this role");
    }
    // Without the key `gh` is as before; the old rules still apply with it.
    s.allowed("developer", "gh pr create --draft");
    s.blocked("qa", "gh pr merge 58", "merging");
}

#[test]
fn ac33_writes_into_the_system_temp_directory_are_refused() {
    let s = scene();
    let t = &s.t;
    for command in [
        format!("echo x > {t}/a"),
        format!("cp a {t}/a"),
        format!("mv a {t}/a"),
        format!("tee {t}/a"),
        format!("touch {t}/a"),
        format!("ln -s a {t}/a"),
        format!("cd {t} && touch a"),
        format!("cd {t} && echo x > a"),
        format!("mkdir {t}/d && echo x > {t}/d/a"),
    ] {
        match s.run("qa", &command) {
            Verdict::Allow => panic!("{command} should be blocked"),
            Verdict::Block { .. } => {}
        }
    }
    let write = s.h.run_in(
        &s.repo,
        "qa",
        "Write",
        &json!({ "file_path": format!("{t}/a"), "content": "x" }),
    );
    assert_ne!(write, Verdict::Allow);
}

fn download(dest: &str) -> String {
    format!("multica attachment download ID --output-dir {dest}")
}

#[test]
fn ac38_the_destination_must_be_inside_the_write_globs() {
    let s = scene();
    let t = &s.t;
    for role in ["ciso", "developer"] {
        s.h.run_in(&s.h.workdir, role, "Bash", &json!({"command": "true"}));
        for command in [
            download(".fogon/tmp/qa-import"),
            "multica attachment download ID --output-dir=.fogon/tmp/qa-import".to_owned(),
        ] {
            let verdict =
                s.h.run_in(&s.h.workdir, role, "Bash", &json!({ "command": command }));
            assert_eq!(verdict, Verdict::Allow, "{role}: {command}");
        }
        for dest in [
            "/tmp/x",
            "~/x",
            "$HOME/x",
            "../x",
            ".fogon/specs/x",
            t.as_str(),
            "",
        ] {
            let verdict = s.h.run_in(
                &s.h.workdir,
                role,
                "Bash",
                &json!({ "command": download(dest) }),
            );
            assert_ne!(verdict, Verdict::Allow, "{role}: {dest}");
        }
    }
    // The Developer's globs include `crates/`, the CISO's do not.
    let verdict = s.h.run_in(
        &s.h.workdir,
        "ciso",
        "Bash",
        &json!({ "command": download("crates/x") }),
    );
    assert_ne!(verdict, Verdict::Allow);
}

#[test]
fn ac38_a_symlink_in_the_destination_and_a_missing_option_are_refused() {
    let s = scene();
    std::fs::create_dir_all(s.h.workdir.join(".fogon/tmp")).unwrap();
    std::os::unix::fs::symlink(&s.t, s.h.workdir.join(".fogon/tmp/l")).unwrap();
    for role in ["ciso", "developer"] {
        for command in [
            download(".fogon/tmp/l/x"),
            "multica attachment download ID".to_owned(),
            "multica attachment download ID --output-dir".to_owned(),
            // The shorthand `-o` is a destination too; the CLI keeps the last one (review F2).
            "multica attachment download ID --output-dir .fogon/tmp/qa-import -o /tmp/x".to_owned(),
            "multica attachment download ID -o /tmp/x".to_owned(),
            "multica attachment download ID -o=/tmp/x".to_owned(),
            "multica attachment download ID -o/tmp/x".to_owned(),
            "multica attachment download ID -o".to_owned(),
            "multica attachment download ID -Xo /tmp/x".to_owned(),
            "multica attachment list ID".to_owned(),
            "multica attachment upload F".to_owned(),
        ] {
            let verdict =
                s.h.run_in(&s.h.workdir, role, "Bash", &json!({ "command": command }));
            assert_ne!(verdict, Verdict::Allow, "{role}: {command}");
        }
    }
    for role in ["qa", "devops", "architect"] {
        let verdict = s.h.run_in(
            &s.h.workdir,
            role,
            "Bash",
            &json!({ "command": download(".fogon/tmp/qa-import") }),
        );
        assert_ne!(verdict, Verdict::Allow, "{role}");
    }
}

/// Human review of PR #59: a `cd` earlier on the line, with any separator, moves the relative
/// destination of the download and the repository of `git`.
#[test]
fn a_directory_change_earlier_on_the_line_is_not_ignored_with_any_separator() {
    let s = scene();
    let t = &s.t;
    for sep in [" && ", "; ", " || ", " | ", "\n", "\n\n"] {
        for role in ["ciso", "developer"] {
            for dest in [
                "-o .fogon/tmp/qa-import",
                "--output-dir .fogon/tmp/qa-import",
                "--output-dir=.fogon/tmp/qa-import",
                "-o .fogon/reviews",
            ] {
                let command = format!("cd {t}{sep}multica attachment download abc {dest}");
                let verdict =
                    s.h.run_in(&s.h.workdir, role, "Bash", &json!({ "command": command }));
                assert_ne!(verdict, Verdict::Allow, "{role}: {command:?}");
            }
        }
        for git in ["git status", "git -C . status", "git fetch origin"] {
            let command = format!("cd {t}{sep}{git}");
            s.blocked("qa", &command, "outside the working directory");
        }
    }
    // Without a `cd` the same download passes, and a `cd` after it does not matter.
    for command in [
        "multica attachment download abc -o .fogon/tmp/qa-import; cd /tmp",
        "multica attachment download abc -o .fogon/tmp/qa-import",
    ] {
        let verdict =
            s.h.run_in(&s.h.workdir, "ciso", "Bash", &json!({ "command": command }));
        assert_eq!(verdict, Verdict::Allow, "{command}");
    }
}
