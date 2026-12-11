//! S20 and S21 (added by the security review of FOGO-27): the guard must not trust a variable the
//! agent can set, and quoting a word must not hide a forbidden pattern.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;

#[test]
fn s21_quoting_a_word_does_not_hide_a_forbidden_pattern() {
    let h = Harness::new();
    for (command, reason) in [
        ("gh \"auth\" token", "GitHub admin or raw API"),
        (
            "git \"config\" core.fsmonitor x",
            "changing git configuration",
        ),
        ("git \"-c\" core.pager=x log", "changing git configuration"),
        ("git \"push\" --force origin x", "destructive git push"),
        ("gh \"pr\" merge 1", "merging is the human's decision"),
        ("find . '-exec' ls", "find with side effects"),
        ("find . -okdir ls", "find with side effects"),
        ("sed '-i' s/a/b/ x", "in-place edit"),
        ("cat ~/.\"ssh\"/id", "reading credentials"),
    ] {
        h.bash_blocked("fogon", command, reason);
    }
    h.bash_allowed("fogon", "git config --get x");
    h.bash_allowed("fogon", "gh pr view 11");
    h.bash_allowed("fogon", "grep \"a b\" src");
}
