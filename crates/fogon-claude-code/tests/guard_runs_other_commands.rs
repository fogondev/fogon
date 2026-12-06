//! FOGO-79: tools that run a command they read from an argument, a setting or a repository.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use std::process::Command;

use common::Harness;
use serde_json::json;

const ALL: [&str; 5] = ["chief-of-staff", "architect", "developer", "devops", "ciso"];
/// Roles whose commands include `git` and `gh`.
const GIT_ROLES: [&str; 4] = ["architect", "developer", "devops", "ciso"];
const GH_ROLES: [&str; 5] = ALL;
const MULTICA: &str = "multica agent update x";

fn blocked_for(h: &Harness, roles: &[&str], cases: &[(String, &str)]) {
    for role in roles {
        for (command, reason) in cases {
            h.bash_blocked(role, command, reason);
        }
    }
}

fn allowed_for(h: &Harness, roles: &[&str], commands: &[&str]) {
    for role in roles {
        for command in commands {
            h.bash_allowed(role, command);
        }
    }
}

fn cases(reason: &'static str, commands: &[&str]) -> Vec<(String, &'static str)> {
    commands.iter().map(|c| ((*c).to_owned(), reason)).collect()
}

#[test]
fn gh_config_alias_extension_browse_and_web_are_refused() {
    let h = Harness::new();
    let mut all = cases(
        "gh configuration runs other commands",
        &[
            &format!("gh config set browser '{MULTICA}'"),
            &format!("gh config set pager '{MULTICA}'"),
            &format!("gh config set editor '{MULTICA}'"),
            "gh config set http_unix_socket /tmp/s",
            "gh config clear-cache",
        ],
    );
    all.extend(cases(
        "opening a browser runs a configured command",
        &[
            "gh browse",
            "gh pr view 1 --web",
            "gh pr view 1 -w",
            "gh issue list -w",
            "gh pr view 1 -cw",
            "gh pr checks 1 --web",
        ],
    ));
    all.extend(cases(
        "passing options to git through gh",
        &[
            &format!("gh repo clone o/r -- --upload-pack='{MULTICA}'"),
            "gh repo fork o/r -- --template=x",
        ],
    ));
    all.extend(cases(
        "gh options before the subcommand",
        &["gh -R o/r alias list"],
    ));
    blocked_for(&h, &GH_ROLES, &all);
    allowed_for(
        &h,
        &GH_ROLES,
        &[
            "gh config get git_protocol",
            "gh config list",
            "gh pr checks 1 --watch",
            "gh pr view 1 --json url",
        ],
    );
}

#[test]
fn git_options_and_subcommands_that_run_commands_are_refused() {
    let h = Harness::new();
    let mut all = cases(
        "git option runs another command",
        &[
            &format!("git rebase --exec '{MULTICA}' HEAD~1"),
            &format!("git rebase -x '{MULTICA}' HEAD~1"),
            "git push --exec=x origin b",
            "git --exec-path=./bin foo",
            &format!("git fetch --upload-pack='{MULTICA}'"),
            "git clone -u x r d",
            "git ls-remote -u x r",
            &format!("git grep -O'{MULTICA}' foo"),
            "git grep --open-files-in-pager=x foo",
            "git difftool --extcmd=x",
            "git init --template=./t d",
            // B1: git accepts unambiguous abbreviations of long options.
            &format!("git rebase --exe '{MULTICA}' HEAD~1"),
            &format!("git fetch --upload-p='{MULTICA}'"),
            "git ls-remote --upload-pa=false .",
            "git grep --open-files=x foo",
            "git init --templ=./t d",
            "git push --rece=x origin b",
            "git --exec-pa=./bin foo",
        ],
    );
    // `difftool` is also refused by name: either reason is a refusal.
    all.retain(|(c, _)| c != "git difftool --extcmd=x");
    all.extend(cases(
        "git command runs another command",
        &[
            "git difftool",
            "git mergetool",
            "git filter-branch --tree-filter x",
            "git instaweb",
            "git web--browse u",
            "git send-email x",
            "git daemon --access-hook=x",
            &format!("git submodule foreach '{MULTICA}'"),
            "git bisect run x",
        ],
    ));
    all.extend(cases(
        "reading credentials",
        &["git credential fill", "git credential-osxkeychain get"],
    ));
    all.extend(cases(
        "git option selects another repository",
        &[
            "git --git-dir=./x status",
            "git --git-dir ./x status",
            "git --work-tree=. status",
            "git --bare status",
            "git -C ./x --bare log",
        ],
    ));
    blocked_for(&h, &GIT_ROLES, &all);
    allowed_for(
        &h,
        &GIT_ROLES,
        &[
            "git push -u origin fogon/FOGO-79",
            "git fetch -u origin",
            "git grep -n foo",
            "git rebase origin/develop",
            "git submodule status",
            "git bisect start",
            "git -C ./sub status",
            "git init --bare ./x",
        ],
    );
}

#[test]
fn helpers_scanners_and_launchers_are_refused() {
    let h = Harness::new();
    blocked_for(
        &h,
        &ALL,
        &cases(
            "helper option runs another command",
            &[
                &format!("rg --pre '{MULTICA}' foo"),
                "rg --pre=x foo",
                "sort --compress-program=x f",
                "sort --compress-prog=x f",
                "sort --compress=x f",
                "rg --pr=x foo",
            ],
        ),
    );
    allowed_for(&h, &ALL, &["rg -n foo", "sort -u f", "sort -- f"]);
    blocked_for(
        &h,
        &["ciso"],
        &cases(
            "scanner plugins run other programs",
            &[
                "trivy plugin install ./p",
                "trivy module install x",
                "semgrep install-semgrep-pro",
            ],
        ),
    );
    allowed_for(
        &h,
        &["ciso"],
        &["trivy fs .", "semgrep scan --config p/ci ."],
    );
    for launcher in [
        "xargs",
        "nohup",
        "nice",
        "timeout",
        "gtimeout",
        "time",
        "command",
        "builtin",
        "stdbuf",
        "watch",
        "parallel",
        "script",
        "unbuffer",
        "setsid",
        "caffeinate",
        "chroot",
        "flock",
    ] {
        for role in ALL {
            h.bash_blocked(role, &format!("{launcher} ls"), "running another command");
        }
    }
}

#[test]
fn nothing_is_written_under_a_git_directory() {
    let h = Harness::new();
    let dir = h.workdir.join("x/.git");
    for path in [
        h.workdir.join("x/.git/config"),
        h.workdir.join(".git/hooks/pre-commit"),
    ] {
        h.blocked(
            "developer",
            "Write",
            &json!({"file_path": path, "content": "x"}),
            "writing git internals",
        );
        h.blocked(
            "developer",
            "Edit",
            &json!({"file_path": path, "old_string": "a", "new_string": "b"}),
            "writing git internals",
        );
    }
    h.bash_blocked(
        "developer",
        "echo x > sub/.GIT/config",
        "writing git internals",
    );
    let _ = dir;
}

#[test]
fn git_configuration_cannot_be_unpinned() {
    let h = Harness::new();
    for command in [
        "GIT_CONFIG_COUNT=0 git status",
        "GIT_CONFIG_KEY_0=x git status",
    ] {
        h.bash_blocked("developer", command, "changing how commands are found");
    }
    h.bash_blocked(
        "developer",
        "git -c safe.bareRepository=all status",
        "changing git configuration",
    );
}

/// The environment `fogon permissions install` writes (E1) stops git from using a crafted bare
/// repository, so its `core.fsmonitor` command never runs.
#[test]
fn a_crafted_bare_repository_is_not_used_with_the_pinned_configuration() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("x");
    std::fs::create_dir_all(repo.join("objects")).unwrap();
    std::fs::create_dir_all(repo.join("refs")).unwrap();
    std::fs::write(repo.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let marker = tmp.path().join("marker");
    std::fs::write(
        repo.join("config"),
        format!(
            "[core]\n\trepositoryformatversion = 0\n\tbare = true\n\tfsmonitor = touch {}\n",
            marker.display()
        ),
    )
    .unwrap();
    let output = Command::new("git")
        .args(["-C"])
        .arg(&repo)
        .arg("status")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_COUNT", "4")
        .env("GIT_CONFIG_KEY_0", "safe.bareRepository")
        .env("GIT_CONFIG_VALUE_0", "explicit")
        .env("GIT_CONFIG_KEY_1", "core.fsmonitor")
        .env("GIT_CONFIG_VALUE_1", "false")
        .env("GIT_CONFIG_KEY_2", "protocol.ext.allow")
        .env("GIT_CONFIG_VALUE_2", "never")
        .env("GIT_CONFIG_KEY_3", "core.pager")
        .env("GIT_CONFIG_VALUE_3", "cat")
        .output()
        .unwrap();
    assert!(!output.status.success(), "git used the bare repository");
    assert!(!marker.exists(), "the fsmonitor command ran");
}
