//! FOGO-30: the guard allows only the expansions it resolves itself; every other word rewriting of
//! zsh (variables, globs, tildes, `=word`) is refused.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, ROLES};
use serde_json::json;

const GLOB: &str = "glob needs a ./ or / prefix, or quotes";
const VARIABLE: &str = "variable expansion";

fn harness() -> Harness {
    Harness::with_stack(&["cargo"])
}

/// The files an agent could create to make a glob expand to a forbidden word.
fn with_trigger_files(h: &Harness, files: &[&str]) {
    for file in files {
        let path = h.workdir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }
}

#[track_caller]
fn blocked(h: &Harness, role: &str, command: &str, reason: &str) {
    h.bash_blocked(role, command, reason);
}

#[test]
fn ac1_the_listed_evasions_are_blocked() {
    let h = harness();
    with_trigger_files(&h, &["auth"]);
    for role in ["architect", "developer"] {
        blocked(&h, role, "gh $'auth' token", "unparsable command");
        blocked(&h, role, "gh {auth,} token", "brace expansion");
        blocked(
            &h,
            role,
            "gh au?h token",
            "glob needs a ./ or / prefix, or quotes: au?h",
        );
        blocked(&h, role, "gh ${:-auth} token", "reading credentials");
        blocked(&h, role, "echo ${:-auth}", "variable expansion: ${:-auth}");
        // FOGO-35 reads `$A` as a possible path before the assignment check runs.
        blocked(&h, role, "A=auth; gh $A token", "reading credentials");
        blocked(&h, role, "gh $A token", "reading credentials");
        blocked(&h, role, "echo $A", "variable expansion: $A");
    }
    let clean = harness();
    blocked(&clean, "developer", "gh au?h token", GLOB);
}

#[test]
fn ac2_the_same_holes_with_other_forbidden_words() {
    let h = harness();
    with_trigger_files(
        &h,
        &[
            "push",
            "merge",
            "config",
            "-f",
            "refs/heads/main",
            "HEAD:refs/heads/main",
            "fogon/x:main",
        ],
    );
    for command in [
        "git pu?h origin x -f",
        "gh pr merg? 11",
        "git confi? user.name x",
        "git push origin x -?",
        "git pus[h] origin x --force",
        "git push origin refs/heads/ma?n",
        "git push origin HEAD:refs/heads/mai?",
        "git push origin fogon/x:ma?n",
    ] {
        blocked(&h, "developer", command, "");
    }
    blocked(&h, "developer", "git pu?h origin x", GLOB);
    blocked(&h, "developer", "git push origin refs/heads/ma?n", GLOB);
}

#[test]
fn ac2_variables_are_refused_even_for_echo_and_friends() {
    let h = harness();
    for (command, expansion) in [
        ("echo $ANTHROPIC_API_KEY", "$ANTHROPIC_API_KEY"),
        ("echo \"$PATH\"", "$PATH"),
        ("printf '%s' \"$X\"", "$X"),
        ("test -n $X", "$X"),
        ("echo $1", "$1"),
        ("echo $_", "$_"),
        ("echo $0", "$0"),
        ("echo ${HOME:h}", "${HOME:h}"),
        ("echo $#PATH", "$#PATH"),
    ] {
        blocked(
            &h,
            "developer",
            command,
            &format!("{VARIABLE}: {expansion}"),
        );
    }
}

#[test]
fn ac2_empty_specials_cannot_hide_a_word() {
    let h = harness();
    blocked(
        &h,
        "developer",
        "gh $@ auth token",
        "variable expansion: $@",
    );
    blocked(
        &h,
        "developer",
        "gh $* auth token",
        "variable expansion: $*",
    );
    blocked(
        &h,
        "developer",
        "git $@ push origin x --force",
        "variable expansion: $@",
    );
    blocked(&h, "developer", "echo $-", "variable expansion: $-");
}

#[test]
fn ac2_non_ascii_names_are_expansions() {
    let h = harness();
    blocked(&h, "developer", "echo $é end", "variable expansion: $é");
    blocked(&h, "developer", "test -$é't' 1", "variable expansion: $é");
    blocked(&h, "developer", "echo \"$é\"", "variable expansion: $é");
    blocked(
        &h,
        "architect",
        "cat <<EOF > .fogon/tmp/a.md\nstart $é end\nEOF",
        "variable expansion: $é",
    );
    blocked(&h, "developer", "gh au$é'th' token", "reading credentials");
}

#[test]
fn ac2_a_variable_in_an_unquoted_here_document() {
    let h = harness();
    blocked(
        &h,
        "architect",
        "cat <<EOF > .fogon/tmp/a.md\n$x\nEOF",
        "variable expansion: $x",
    );
}

#[test]
fn ac2_tildes_and_equals() {
    let h = harness();
    for command in ["cat ~+/x", "ls ~root", "cat ~1/x"] {
        blocked(&h, "developer", command, "reading credentials");
    }
    blocked(&h, "developer", "TZ=~root ls", "tilde expansion: TZ=~root");
    blocked(
        &h,
        "developer",
        "TZ=a:~root ls",
        "tilde expansion: TZ=a:~root",
    );
    blocked(&h, "developer", "TZ=a:=b ls", "equals expansion: TZ=a:=b");
    blocked(&h, "developer", "cat =gh", "equals expansion: =gh");
    blocked(&h, "developer", "ls ==", "equals expansion: ==");
}

#[test]
fn ac2_a_directory_change_through_a_glob() {
    let h = harness();
    // FOGO-35 refuses a directory change it cannot resolve before step 3.8 is reached.
    blocked(&h, "developer", "cd ./cr* && cargo test", "");
    blocked(&h, "developer", "ls a<1-3>", "");
}

#[test]
fn ac3_ordinary_commands_still_pass() {
    let h = harness();
    for command in [
        "gh pr view 11",
        "git config --get x",
        "grep \"a b\" src",
        "ls ./*.rs",
        "ls ./crates/*/Cargo.toml",
        "cat ./.fogon/specs/*.md",
        "ls \"./\"*.rs",
        "ls ./*/*/*/*",
        "find . -name '*.rs'",
        "rg -g '*.rs' x",
        "grep \"a*b\" src",
        "grep a\\* src",
        "jq '.[] | .id' f",
        "echo $?",
        "echo \"exit $?\"",
        "echo $$ $! $#",
        "grep \"a$\" src",
        "grep 'x$' src",
        "grep -E \"x$|y\" src",
        "git log HEAD~1",
        "git show HEAD^",
        "git log @{u}..HEAD",
        "echo '$x'",
        "test a = b",
        "[ -f x ]",
        "[ -n \"a\" ]",
    ] {
        h.bash_allowed("developer", command);
    }
}

#[test]
fn ac3_the_brief_commands_and_quoted_here_documents_pass() {
    let h = harness();
    h.bash_allowed(
        "architect",
        "\"$MULTICA_CLI_PATH\" issue get FOGO-30 --output json",
    );
    h.bash_allowed(
        "architect",
        "multica issue comment add FOGO-30 --content-file .fogon/tmp/c.md",
    );
    h.bash_allowed(
        "architect",
        "cat <<'EOF' > .fogon/tmp/a.md\n$x * ~root =gh\nEOF",
    );
}

#[test]
fn every_role_keeps_the_issue_examples_allowed() {
    let h = harness();
    for role in ROLES {
        let id = role.id();
        for command in ["git config --get x", "grep \"a b\" src"] {
            let verdict = h.run(id, "Bash", &json!({ "command": command }));
            let text = format!("{verdict:?}");
            assert!(
                !text.contains("expansion") && !text.contains(GLOB),
                "{id}: {text}"
            );
        }
    }
}
