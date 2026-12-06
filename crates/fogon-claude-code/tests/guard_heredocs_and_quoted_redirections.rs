//! FOGO-34: redirection characters inside quotes are text, and here-documents with a quoted
//! delimiter have a literal body. Real redirections are still checked.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;

const EVERY_ROLE: [&str; 5] = ["chief-of-staff", "architect", "developer", "devops", "ciso"];
const WITH_GIT: [&str; 4] = ["architect", "developer", "devops", "ciso"];
const QUOTING: &str = "redirection target needs quoting or expansion";
const HEREDOC: &str = "here-document";
const INLINE: &str = "inline interpreter";

fn harness() -> Harness {
    Harness::with_stack(&["node", "npm", "npx"])
}

#[track_caller]
fn allowed(h: &Harness, role: &str, commands: &[&str]) {
    for command in commands {
        h.bash_allowed(role, command);
    }
}

#[track_caller]
fn blocked(h: &Harness, role: &str, commands: &[&str], reason: &str) {
    for command in commands {
        h.bash_blocked(role, command, reason);
    }
}

#[test]
fn ac1_the_commit_trailer_is_allowed() {
    let h = harness();
    let commit = "git commit -m \"feat: x\n\nCo-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>\nCo-Authored-By: Claude <noreply@anthropic.com>\"";
    for role in WITH_GIT {
        h.bash_allowed(role, commit);
    }
}

#[test]
fn ac2_quoted_operators_are_text() {
    let h = harness();
    for role in EVERY_ROLE {
        allowed(
            &h,
            role,
            &[
                r#"grep -e "2>&1" f"#,
                "grep -e '2>&1' f",
                r#"grep "a > b" f"#,
                r#"echo "x >> Makefile""#,
                "echo 'a >| b'",
                r#"cat <<< "a > b""#,
                r"echo a\>b",
                r#"echo "a">/dev/null"#,
            ],
        );
    }
}

#[test]
fn ac3_real_redirections_are_still_checked() {
    blocked(
        &harness(),
        "developer",
        &[
            r#"echo "a" > Makefile"#,
            r#"echo "a">Makefile"#,
            r#"echo "a > b" > Makefile"#,
            "echo 'x' 2>&1 >Makefile",
            "cat <<'EOF'>Makefile\nx\nEOF",
            r#"echo x "2">Makefile"#,
            "cat > Makefile <<'EOF'\nx\nEOF",
        ],
        "write denied",
    );
}

#[test]
fn ac4_quoted_or_escaped_targets_are_refused() {
    blocked(
        &harness(),
        "developer",
        &[
            r#"echo x >"Makefile""#,
            "echo x >'Makefile'",
            r#"echo x >M"akefile""#,
            r#"echo "a" > "out.txt""#,
            r"echo x > \Makefile",
        ],
        QUOTING,
    );
    // The unterminated quote hides the `>`, and the segment is refused instead.
    blocked(
        &harness(),
        "developer",
        &["echo 'a > Makefile"],
        "unparsable command",
    );
}

const BODY: &str = "Run `fogon guard` and $(not run); a > b | c && d; it's fine # not a comment\nGH_TOKEN, sudo rm -rf x, git push --force origin develop, ${x=1}, $[1]\n";
const SEND: &str = "multica issue comment add FOGO-1 --content-file .fogon/tmp/h.md";

#[test]
fn ac6_a_quoted_here_document_body_is_literal() {
    let h = harness();
    for open in [
        "cat > .fogon/tmp/h.md <<'EOF'",
        "cat > .fogon/tmp/h.md <<\"EOF\"",
        "cat > .fogon/tmp/h.md <<\\EOF",
    ] {
        h.bash_allowed("architect", &format!("{open}\n{BODY}EOF\n{SEND}"));
    }
    let tabbed = format!("\t{}", BODY.replace('\n', "\n\t"));
    h.bash_allowed(
        "architect",
        &format!("cat > .fogon/tmp/h.md <<-'EOF'\n{tabbed}\tEOF\n{SEND}"),
    );
}

#[test]
fn ac7_only_the_exact_delimiter_line_ends_the_body() {
    let h = harness();
    blocked(
        &h,
        "architect",
        &["cat <<'EOF'\nEOFX\n EOF\nEOF\nsudo ls"],
        "privilege escalation",
    );
    // `<<` does not remove tabs.
    blocked(
        &h,
        "architect",
        &["cat <<'EOF'\n\tEOF\nEOF\nsudo ls"],
        "privilege escalation",
    );
}

#[test]
fn ac8_the_receiving_command_and_the_line_are_checked() {
    let h = harness();
    blocked(
        &h,
        "architect",
        &[
            "sudo tee x <<'EOF'\nx\nEOF",
            "cat <<'EOF' && sudo ls\nx\nEOF",
        ],
        "privilege escalation",
    );
    blocked(
        &h,
        "architect",
        &["curl -d @- x <<'EOF'\nx\nEOF"],
        "command not allowed for this role: curl",
    );
}

#[test]
fn ac9_an_unquoted_body_still_expands() {
    let h = harness();
    allowed(
        &h,
        "architect",
        &["cat > .fogon/tmp/x <<EOF\nplain text, it's > fine; a | b\nEOF"],
    );
    for (body, reason) in [
        ("$(id)", "command substitution"),
        ("a`id`", "command substitution"),
        ("a\\$(id)", "command substitution"),
        ("$GH_TOKEN", "reading credentials"),
        ("${x=1}", "changing how commands are found"),
        ("$x[a]", "arithmetic in a command"),
        ("a \\", "unparsable command"),
    ] {
        h.bash_blocked("architect", &format!("cat <<EOF\n{body}\nEOF"), reason);
    }
}

#[test]
fn ac10_what_is_not_modelled_is_refused() {
    blocked(
        &harness(),
        "architect",
        &[
            "cat <<'EOF'",
            "cat <<'EOF'\nx",
            "cat <<'EOF'\nx\nEOF ",
            "cat <<''\nx",
            "cat <<'E F'\nx\nE F",
            "cat <<E\"OF\"\nx\nEOF",
            "cat <<$x\nx",
            "cat <<'EOF'x\nx\nEOF",
            "cat <<A <<B\nx\nA\ny\nB",
            "cat <<'EOF' \"a\nb\"\nx\nEOF",
        ],
        HEREDOC,
    );
}

#[test]
fn ac11_interpreters_do_not_get_a_here_document() {
    let h = harness();
    blocked(
        &h,
        "developer",
        &[
            "node <<'EOF'\nconsole.log(1)\nEOF",
            "node <<EOF\nx\nEOF",
            "node <<< \"x\"",
            "cat <<'EOF' | node\nx\nEOF",
        ],
        INLINE,
    );
    for role in EVERY_ROLE {
        h.bash_blocked(role, "bash <<'EOF'\nls\nEOF", INLINE);
    }
}

#[test]
fn ac12_other_uses_of_the_operator_are_unchanged() {
    let h = harness();
    allowed(&h, "developer", &["grep -c '<<' f", "cat <<< \"x\""]);
}
