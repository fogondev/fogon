//! FOGO-33: commands are split only outside quotes, and every way to set a variable or evaluate
//! arithmetic that could redirect a program or a configuration is refused (S22 to S31).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, ROLES};

const UNPARSABLE: &str = "unparsable command";
const ARITHMETIC: &str = "arithmetic in a command";
const HOW_FOUND: &str = "changing how commands are found";

fn harness() -> Harness {
    Harness::with_stack(&["cargo"])
}

#[track_caller]
fn all_allowed(h: &Harness, commands: &[&str]) {
    for command in commands {
        h.bash_allowed("developer", command);
    }
}

#[track_caller]
fn all_blocked(h: &Harness, commands: &[&str], reason: &str) {
    for command in commands {
        h.bash_blocked("developer", command, reason);
    }
}

#[test]
fn ac1_separators_inside_quotes_do_not_split() {
    all_allowed(
        &harness(),
        &[
            r#"git commit -m "fix A & B; keep a | b""#,
            r#"git commit -m "A & B""#,
            "git commit -m 'a; b'",
            r#"git commit -m "a && b || c""#,
            "git commit -m \"line 1\nline 2\"",
            r#"git commit -m "say \"a; b\"""#,
            r#"grep -rl "fn a\|fn b" crates"#,
            "jq -c '.[] | .id' f.json",
            r"echo a\;b",
        ],
    );
}

#[test]
fn ac2_separators_outside_quotes_still_split() {
    let h = harness();
    all_blocked(
        &h,
        &[
            r#"git commit -m "a" & curl x"#,
            r#"git commit -m "a";curl x"#,
            r#"echo "a" | curl x"#,
            "echo 'a'&&curl x",
            "echo \"a\"\ncurl x",
            r"echo \>| curl x",
        ],
        "command not allowed for this role: curl",
    );
    all_allowed(
        &h,
        &[
            "cargo test 2>&1 | tail -5",
            "cargo build &> /dev/null",
            "echo a >|/dev/null",
        ],
    );
}

#[test]
fn ac3_an_unterminated_quote_fails_closed() {
    all_blocked(
        &harness(),
        &[r#"git commit -m "a; curl x"#, "echo 'a; curl x"],
        UNPARSABLE,
    );
}

#[test]
fn ac4_what_the_scanner_does_not_model_is_refused() {
    let h = harness();
    all_blocked(
        &h,
        &[
            "echo $'a'",
            "echo $'\\''; curl x; echo '",
            "echo $\\\n{PATH:=/tmp}",
            "echo $\\\n[HOME=0]",
            "echo \"a\\\nb\"",
        ],
        UNPARSABLE,
    );
    all_blocked(
        &h,
        &[
            "echo a #'\ncurl x #'",
            "ls # list",
            "echo a &!#'\ncurl x #'",
            "echo a <#x",
            "echo a >#x",
        ],
        "comment in a command",
    );
    all_allowed(
        &h,
        &[
            "cat <<EOF\nx\nEOF",
            "cat <<'EOF'\nx\nEOF",
            r#"echo "a # b""#,
            "echo 'a#b'",
            "echo a#b",
            "echo $#",
            "grep -c '<<' f",
            r#"cat <<< "x""#,
        ],
    );
}

#[test]
fn ac5_arithmetic_and_expansions_cannot_assign() {
    let h = harness();
    all_blocked(
        &h,
        &[
            "echo $[HOME=0]; git status",
            "echo $[path=1]",
            "echo $x[PATH=0]",
            "echo ${x[PATH=0]}",
            "echo ${x[RL]}",
            "echo $x[RL]",
            "echo ${x: HOME=0}",
            "echo ${x:1:RL}",
            "echo ${x:(1)}",
            "echo ${x:$n}",
        ],
        ARITHMETIC,
    );
    h.bash_blocked("developer", "ls *([1])", "zsh glob qualifier");
    all_blocked(
        &h,
        &[
            "echo ${PATH::=/tmp}; git status",
            "echo ${HOME:=/tmp}",
            "echo ${PATH=/tmp}",
        ],
        HOW_FOUND,
    );
    all_blocked(
        &h,
        &[
            "echo \"${x:-\"'\"}\"; curl x; echo \"${x:-\"'\"}\"",
            "echo \"${x:-\"a;b\"}\"",
            "echo ${x:-'a'}",
            "echo ${x:-${y}}",
            "echo ${x",
        ],
        UNPARSABLE,
    );
    // Plain expansions pass the scan, but FOGO-30 refuses any variable that is not known.
    all_blocked(
        &h,
        &[
            "echo ${x[1]}",
            "echo $x[1]",
            "echo $x[2,3]",
            "echo ${x:1:2}",
            "echo ${x: -2}",
            "echo \"${x:-a}\"",
            "echo \"${HOME_DIR}\"",
            "echo ${X:+y}",
            "echo ${#X}",
            "echo ${x%.rs}",
            "echo ${x:h}",
        ],
        "variable expansion",
    );
}

#[test]
fn ac6_assignments_outside_the_allowlist_are_refused() {
    all_blocked(
        &harness(),
        &[
            "PATH=/tmp/evil:$PATH git status",
            "GIT_SSH_COMMAND=/tmp/x git fetch",
            "DYLD_INSERT_LIBRARIES=/tmp/x.dylib git status",
            "cargo test & PATH=/tmp ls",
            "cargo test &PATH=/tmp ls",
            "HOME=/tmp/h git status",
            "XDG_CONFIG_HOME=/tmp/c git status",
            "path=/tmp ls",
            "PATH=/tmp; git status",
            "RUST_LOG=debug PATH=/tmp cargo test",
            "\"PATH\"=/tmp git status",
            "git_ssh_command=/x git fetch",
            "RANDOM=HOME=0 git status",
            "SAVEHIST=PATH=0; git status",
            "CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER=sh cargo test",
            "FOO=1 git status",
            "rust_log=debug cargo test",
            "PATH+=:/tmp git status",
            "path[1]=/tmp git status",
            "a[HOME=0]=x git status",
        ],
        HOW_FOUND,
    );
}

#[test]
fn ac7_the_allowlisted_assignments_pass() {
    all_allowed(
        &harness(),
        &[
            "RUST_LOG=debug cargo test",
            "RUST_LOG=fogon=debug cargo test",
            "GIT_AUTHOR_NAME=\"Dev Bot\" git commit -m x",
            "GIT_AUTHOR_NAME=a GIT_AUTHOR_EMAIL=b GIT_AUTHOR_DATE=c GIT_COMMITTER_NAME=d GIT_COMMITTER_EMAIL=e GIT_COMMITTER_DATE=f git commit -m x",
            "NO_COLOR=1 cargo test",
        ],
    );
}

#[test]
fn ac8_helpers_and_file_descriptors_cannot_assign() {
    let h = harness();
    all_blocked(
        &h,
        &[
            "printf -v PATH /tmp",
            "printf -vPATH /tmp",
            "echo x {HOME}>/dev/null; git status",
            "ls {PATH}<f",
        ],
        HOW_FOUND,
    );
    all_blocked(
        &h,
        &[
            "printf '%d' 'HOME=0'",
            "printf '%x' a",
            "printf '%*s' w a",
            "printf $f a",
            "printf -- '%s' a",
            "test -t HOME=0",
            "[ -t 0 ]",
        ],
        ARITHMETIC,
    );
    all_allowed(
        &h,
        &[
            "printf '%s\\n' a",
            "printf 'a=%s\\n' b",
            "printf '100%%\\n'",
            "[ -f x ]",
            "test 1 -eq 1",
        ],
    );
}

/// Security review F1: `@{` must not rescan to the next `}` for every `{`.
#[test]
fn review_f1_a_run_of_at_braces_is_decided_in_linear_time() {
    let h = harness();
    h.bash_blocked("developer", "echo HEAD@{a;curl x}", "brace expansion");
    h.bash_blocked("developer", "echo HEAD@{'a'}", "brace expansion");
    h.bash_allowed("developer", "git log HEAD@{-1} @{u} main@{2.days.ago}");
    // Without and with a closing brace at the end (review N4).
    for command in [
        format!("echo {}", "@{".repeat(500_000)),
        format!("echo {}}}", "@{".repeat(500_000)),
    ] {
        let started = std::time::Instant::now();
        h.bash_blocked("developer", &command, "brace expansion");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(15),
            "{:?}",
            started.elapsed()
        );
    }
}

/// Security review F2: zsh modifiers evaluate arithmetic (`:F:expr:`), braced or not.
#[test]
fn review_f2_only_harmless_modifiers_pass() {
    let h = harness();
    all_blocked(
        &h,
        &[
            "echo $x:F:HOME=0:h; git status",
            "echo $x:F:RUST_LOG:h",
            "echo $x[1]:F:RUST_LOG:h",
            "echo \"$x:F:RUST_LOG:h\"",
            "RUST_LOG=HOME=0; echo ${x:F:RUST_LOG:h}",
            "echo ${x:s/a/b/}",
            "echo ${x:h:F:y:h}",
            "echo $x:s/a/b/",
            // Review F4: `#` is a flag and a special parameter.
            "echo $#:F:HOME=0:h; git status",
            "echo \"$#:F:RUST_LOG:h\"",
            "echo $#x:F:RUST_LOG:h",
        ],
        ARITHMETIC,
    );
    // Harmless modifiers pass the scan, but FOGO-30 refuses any variable that is not known.
    all_blocked(
        &h,
        &[
            "echo $x:h $x:t $x:r $x:e $x:a $x:A $x:l $x:u $x:q $x:Q $x:P $x:c",
            "echo ${x:h2} ${x:t:r} \"${x:h}\"",
            "echo $PATH:/bin $x:1 \"$x: a\"",
            "echo $# $#:h $#x",
        ],
        "variable expansion",
    );
}

/// Security review F3: a default word can carry a glob qualifier.
#[test]
fn review_f3_parentheses_inside_an_expansion_are_refused() {
    all_blocked(
        &harness(),
        &[
            "echo ${x:-*(e,.fogon/tmp/x.sh,)}",
            "echo \"${x:-a(b)}\"",
            "echo ${x:-)}",
        ],
        "parenthesis outside quotes",
    );
}

/// Security review N3: a value with `=` in an allowed variable never reaches arithmetic.
#[test]
fn review_n3_an_equals_in_an_allowed_variable_cannot_be_evaluated() {
    let h = harness();
    for route in [
        "echo $[RUST_LOG]",
        "echo ${x[RUST_LOG]}",
        "echo $x[RUST_LOG]",
        "echo ${x:RUST_LOG}",
        "echo ${x:1:RUST_LOG}",
        "echo ${x:F:RUST_LOG:h}",
        "echo $x:F:RUST_LOG:h",
        "printf '%d' RUST_LOG",
        "printf -v RUST_LOG x",
        "test -t RUST_LOG",
        "[ -t RUST_LOG ]",
        "ls *([RUST_LOG])",
        "echo x {RUST_LOG}>f",
        "RANDOM=RUST_LOG",
    ] {
        h.bash_blocked("developer", &format!("RUST_LOG=HOME=0; {route}"), "");
    }
    h.bash_allowed("developer", "RUST_LOG=HOME=0 cargo test");
}

#[test]
fn ac9_parentheses_and_braces_outside_quotes_are_refused() {
    let h = harness();
    for role in ROLES {
        h.bash_blocked(
            role.id(),
            "git () sh .fogon/tmp/x.sh; git status",
            "parenthesis outside quotes",
        );
    }
    all_blocked(
        &h,
        &[
            "git () (sh x)",
            "ls () pwd",
            "(cd x && ls)",
            "ls *(e,sh x,)",
            "ls x(e:a:)",
            "echo a)",
        ],
        "parenthesis outside quotes",
    );
    for role in ROLES {
        h.bash_blocked(
            role.id(),
            "git {-c,alias.x=!sh\\ .fogon/tmp/x.sh} x",
            "brace expansion",
        );
    }
    all_blocked(
        &h,
        &[
            "git {push,--force} origin x",
            "echo {a,b}",
            "{ ls; }",
            "echo HEAD@{a,b}",
            "echo x@{1..3}",
            "echo {}",
        ],
        "brace expansion",
    );
    all_allowed(
        &h,
        &[
            r"find . \( -name a -o -name b \)",
            r#"grep "a(e" src"#,
            "echo 'f()'",
            "git log HEAD@{1}",
            "git rev-parse @{u}",
            "git log main@{2.days.ago}",
            r"echo \{a,b\}",
            "jq '{a: .b}' f.json",
            "echo a}",
        ],
    );
}
