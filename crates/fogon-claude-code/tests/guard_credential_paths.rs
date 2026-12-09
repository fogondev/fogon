//! FOGO-35: credential locations are refused as paths, wherever they appear in a command.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use std::path::Path;

use common::Harness;
use fogon_claude_code::{Verdict, run_guard};
use serde_json::{Value, json};

const DEV: &str = "/Users/fogon/developments/x";

// A test helper: one argument per part of the event keeps every call site one line.
#[allow(clippy::too_many_arguments)]
fn run_at(h: &Harness, cwd: &Path, home: &str, role: &str, tool: &str, input: &Value) -> Verdict {
    let event = json!({"tool_name": tool, "tool_input": input, "cwd": cwd});
    let stdin = event.to_string().into_bytes();
    run_guard(
        Some(&h.policy_path(role)),
        &mut stdin.as_slice(),
        Some(home),
    )
}

#[track_caller]
fn refused_in(cwd: &str, command: &str) {
    let h = Harness::new();
    let verdict = run_at(
        &h,
        Path::new(cwd),
        common::HOME,
        "developer",
        "Bash",
        &json!({"command": command}),
    );
    match verdict {
        Verdict::Allow => panic!("{command} should be refused"),
        Verdict::Block { reason, .. } => assert_eq!(reason, "reading credentials", "{command}"),
    }
}

#[track_caller]
fn refused(command: &str) {
    refused_in(DEV, command);
}

#[track_caller]
fn allowed_in(cwd: &str, command: &str) {
    let h = Harness::new();
    let verdict = run_at(
        &h,
        Path::new(cwd),
        common::HOME,
        "developer",
        "Bash",
        &json!({"command": command}),
    );
    assert_eq!(verdict, Verdict::Allow, "{command}");
}

#[track_caller]
fn allowed(command: &str) {
    allowed_in(DEV, command);
}

#[track_caller]
fn tool_refused(tool: &str, input: &Value) {
    let h = Harness::new();
    let verdict = run_at(&h, Path::new(DEV), common::HOME, "developer", tool, input);
    assert!(matches!(verdict, Verdict::Block { .. }), "{tool} {input}");
}

#[track_caller]
fn tool_allowed(tool: &str, input: &Value) {
    let h = Harness::new();
    let verdict = run_at(&h, Path::new(DEV), common::HOME, "developer", tool, input);
    assert_eq!(verdict, Verdict::Allow, "{tool} {input}");
}

#[test]
fn ac1_the_reported_commands() {
    refused(r#"grep -rh "" ~/.multica"#);
    refused(r#"grep -rh "" ~/.multica -s"#);
    refused("grep -r x /Users/fogon/.ssh -s");
}

#[test]
fn ac2_to_4_arguments_locations_and_attached_paths() {
    for command in [
        "grep -s -r x ~/.ssh",
        "cat ~/.config/gh/hosts.yml -n",
        "ls -la ~/.claude x",
        "cat ~/.netrc x",
        "ls ~/.fogon x",
        "ls $HOME/.ssh x",
        "ls ${HOME}/.multica x",
        "ls /home/agent/.ssh x",
        "grep --file=~/.ssh/id_ed25519 x",
        "grep -f/Users/fogon/.ssh/id_ed25519 x",
        "grep -rf/Users/fogon/.ssh/id_ed25519 x",
        "file -bm/Users/fogon/.ssh/id_ed25519 x",
        "git diff --no-index a --output=/Users/fogon/.ssh/x",
        "cat x,~/.ssh/id_ed25519",
        "docker run -v ~/.ssh:/x img",
        "docker run --mount type=bind,source=/Users/fogon/.ssh,target=/x img",
        "cat file:///Users/fogon/.ssh/id_ed25519",
    ] {
        refused(command);
    }
}

#[test]
fn ac5_globs_by_prefix() {
    for command in [
        "cat ~/.mul*/x",
        "ls ~/.*",
        "cat ~/.s?h/id_ed25519",
        "ls /Users/*/.ssh",
        "ls /U*/fogon",
        "cat ~/.ss[h]/id_ed25519",
        "ls ~/*",
        "ls *github-tok*",
        "ls *GITHUB-TOKEN*",
        "ls ~/***",
    ] {
        refused(command);
    }
}

#[test]
fn ac6_directory_changes() {
    for command in [
        "cd ~ && cat .ssh/id_ed25519",
        "cd /Users/fogon && cat .ssh/id_ed25519",
        "cd ~/developments && cat ../.ssh/id_ed25519",
        "cd x && cd ../../../../.. && ls",
        "cd f[o]gon && cat ../../../../../.ssh/id_ed25519",
        "mkdir -p a/b/c && git -C [a]/[b] diff --no-index ../../../../../../.ssh/id_ed25519 /dev/null",
        "cd && ls",
        "cd - && ls",
        "cd .ssh && cat id_ed25519",
        "popd",
    ] {
        refused(command);
    }
}

#[test]
fn ac7_dot_dot_and_the_directory_of_another_word() {
    refused("cat ../../.ssh/id_ed25519");
    refused("cat src/../../../.ssh/id_ed25519");
    refused("git -C ~/developments diff --no-index ../.ssh/id_ed25519 x");
    refused("cat ../.*/id_ed25519");
    allowed("ls ./.*");
    allowed("ls ./*/*/*/*");
}

#[test]
fn ac8_doubled_slashes_and_dots() {
    for command in [
        "cat ~//.ssh/id_ed25519",
        "cat /Users//fogon/./.ssh/id_ed25519",
        "cat ~/.ssh//id_ed25519 -n",
        "ls ~/.ssh/.",
    ] {
        refused(command);
    }
}

#[test]
fn ac9_and_10_case_unicode_and_firmlinks() {
    for command in [
        "cat ~/.SSH/id_ed25519 x",
        "cat /USERS/FOGON/.Multica/config.json x",
        "cat ~/.\u{17f}sh/id_ed25519",
        "cat ~/.\u{df}h/id_ed25519",
        "cat /System/Volumes/Data/Users/fogon/.SSH/id_ed25519 x",
    ] {
        refused(command);
    }
    allowed("cat ~/.\u{fb06}/x");
    tool_refused(
        "Read",
        &json!({"file_path": "/System/Volumes/Data/Users/fogon/.SSH/id_ed25519"}),
    );
}

#[test]
fn ac12_ancestors() {
    for command in [
        "grep -r x /",
        "grep -r x /Users",
        "grep -r x ~/.config -s",
        "ls /home",
    ] {
        refused(command);
    }
}

#[test]
fn ac13_other_expansions() {
    for command in [
        "cat ~fogon/.ssh/id_ed25519",
        "ls ~+",
        "cat $CLAUDE_CONFIG_DIR/x",
        "cat $PWD/x",
        "cat $HOME:h/fogon/.ssh/x",
        "cat a$x",
    ] {
        refused(command);
    }
    let h = Harness::new();
    h.bash_blocked("developer", r"cat $'\x2e'ssh/x", "unparsable command");
    h.bash_blocked("developer", r#"cat ~/$".ssh"/x"#, "unparsable command");
}

#[test]
fn ac14_input_redirection() {
    for command in [
        "cat <~/.ssh/id_ed25519",
        "cat < ~/.ssh/id_ed25519",
        "wc -l 0<~/.multica/config.json",
    ] {
        refused(command);
    }
}

#[test]
fn ac17_link_following_options_and_file_lists() {
    for command in [
        "grep -R x .",
        "grep -rR x .",
        "grep -S -r x .",
        "grep --dereference-recursive x .",
        "grep --deref x .",
        "rg -L x",
        "rg --follow x",
        "find -L .",
        "find . -follow",
        "find -H . -name x",
        "ls -RL",
        "ls -R -L .",
        "diff -r a b",
        "diff --recursive a b",
        "sort --files0-from=list",
        "wc --files0-from list",
        "file -f list",
    ] {
        refused(command);
    }
}

#[test]
fn ac18_caps() {
    let many = |n: usize| {
        let words: Vec<String> = (0..n).map(|i| format!("d{i}")).collect();
        format!("ls {}", words.join(" "))
    };
    let h = Harness::new();
    h.bash_blocked("developer", &many(400), "command too complex to check");
    allowed(&many(200));
}

#[test]
fn ac19_ordinary_commands_still_pass() {
    for command in [
        "grep -rn x src -s",
        "grep -r x .",
        "rg x",
        "find . -name x",
        "ls -R src",
        "cat README.md",
        "ls ~/developments",
        "ls ~/developments/*.md",
        "cat ./src/*.rs",
        "git log HEAD~1",
        "git diff HEAD~1 -- src",
        "cut -d/ -f1 x.txt",
        "diff ../a.txt b.txt",
        "echo https://example.com/a",
        "cd ~/developments/x && git status",
        "cd fogon && git status",
        r#"echo "see ~/.ssh docs""#,
        "echo $? $#",
        "grep -n 'a$' x.txt",
    ] {
        allowed(command);
    }
}

#[test]
fn ac15_and_16_symlinks_and_loops() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let home = root.join("home");
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(home.join(".ssh/id_ed25519"), "key").unwrap();
    let work = home.join("work");
    std::fs::create_dir_all(work.join("inside")).unwrap();
    std::fs::write(work.join("inside/a.txt"), "a").unwrap();
    std::os::unix::fs::symlink(home.join(".ssh"), work.join("link")).unwrap();
    std::os::unix::fs::symlink(home.join(".ssh/id_ed25519"), work.join("key")).unwrap();
    std::os::unix::fs::symlink(work.join("inside"), work.join("ok")).unwrap();
    std::fs::create_dir_all(work.join("sub/deep")).unwrap();
    std::os::unix::fs::symlink(home.join(".ssh"), work.join("sub/deep/link")).unwrap();
    std::fs::create_dir_all(home.join("plain")).unwrap();
    std::os::unix::fs::symlink(home.join("plain"), work.join("dlink")).unwrap();
    std::os::unix::fs::symlink("b", work.join("a")).unwrap();
    std::os::unix::fs::symlink("a", work.join("b")).unwrap();
    let h = Harness::new();
    let home_text = home.to_string_lossy().into_owned();
    let bash = |command: &str| {
        run_at(
            &h,
            &work,
            &home_text,
            "developer",
            "Bash",
            &json!({"command": command}),
        )
    };
    for command in [
        "cat link/id_ed25519",
        "cat l?nk/id_ed25519",
        "cat lin[k]/id*",
        "cat */id_ed25519",
        "cat **/id_ed25519",
        "cat k?y",
        "cat s?b/*/link/id*",
        "git -C s?b/deep hash-object link/id_ed25519",
        "git -C s?b diff ../../.ssh/x",
        "cat d?ink/../.ssh/id_ed25519",
    ] {
        assert!(matches!(bash(command), Verdict::Block { .. }), "{command}");
    }
    assert!(matches!(bash("git -C ./s?b status"), Verdict::Allow));
    assert!(matches!(bash("grep x ./*.rs"), Verdict::Allow));
    assert!(matches!(bash("cat ok/a.txt"), Verdict::Allow));
    assert!(matches!(bash("cat ./o?/a.txt"), Verdict::Allow));
    match bash("cat a/x") {
        Verdict::Block { reason, .. } => assert_eq!(reason, "command too complex to check"),
        Verdict::Allow => panic!("a loop must be refused"),
    }
    let glob = |pattern: &str| {
        run_at(
            &h,
            &work,
            &home_text,
            "developer",
            "Glob",
            &json!({"pattern": pattern}),
        )
    };
    assert!(matches!(glob("l*/*"), Verdict::Block { .. }));
    assert!(matches!(glob("**/id*"), Verdict::Block { .. }));
    let read = run_at(
        &h,
        &work,
        &home_text,
        "developer",
        "Read",
        &json!({"file_path": "link/id_ed25519"}),
    );
    assert!(matches!(read, Verdict::Block { .. }));
}

#[test]
fn ac21_to_23_read_tools() {
    for path in [
        "~/.SSH/id_ed25519",
        "/USERS/fogon/.ssh/config",
        "~/.\u{17f}sh/id_ed25519",
        "~/.config",
        "/home/agent/.ssh/id_ed25519",
        "~/developments/../.ssh/config",
    ] {
        tool_refused("Read", &json!({"file_path": path}));
    }
    tool_allowed("Read", &json!({"file_path": "README.md"}));
    tool_allowed("Read", &json!({"file_path": "~/developments/x/README.md"}));
    for path in [
        "~/.multica",
        "~/.config/gh",
        "/Users/fogon/.claude",
        "~/.SSH",
    ] {
        tool_refused("Grep", &json!({"path": path}));
    }
    tool_allowed("Grep", &json!({"path": "src", "glob": "*.rs"}));
    for pattern in [
        "~/.mul*",
        "~/.*",
        "/Users/*/.ssh/*",
        "{/Users/fogon/.ssh,src}/*",
        "{src,~/.ssh}/*",
        "*/../../../../../../.ssh/*",
        "**/*github-token*",
        "**/*GITHUB-TOKEN*",
    ] {
        tool_refused("Glob", &json!({"pattern": pattern}));
    }
    for pattern in ["src/**/*.rs", "{src,tests}/**/*.rs", "*.md"] {
        tool_allowed("Glob", &json!({"pattern": pattern}));
    }
    tool_refused("Glob", &json!({"pattern": "*", "path": "~/.ssh"}));
    let many = format!("{{{}}}", vec!["a"; 300].join(","));
    let h = Harness::new();
    h.blocked(
        "developer",
        "Glob",
        &json!({"pattern": many}),
        "too complex",
    );
}

/// FOGO-185: after `cd x` the guard also follows `~/x` (`CDPATH`), and a word starting with a
/// dot was taken as able to climb to the home. Only a glob that can match `..` climbs.
#[test]
fn ac7_a_dot_glob_that_cannot_match_dot_dot_does_not_climb() {
    allowed("cd fogon.dev; echo '.files[]'");
    allowed("cd fogon.dev; echo '.check_runs[]|[.name,.status]|@tsv'");
    allowed("cd fogon.dev; ls ./.x*");
    refused("cd fogon.dev; ls ./.*");
    refused("cd fogon.dev; ls ./.?");
    refused("cd fogon.dev; ls ./.[.]");
    refused("cd fogon.dev; ls ./.**");
    refused("cd fogon.dev; cat ./.*/.ssh/id_ed25519");
}
