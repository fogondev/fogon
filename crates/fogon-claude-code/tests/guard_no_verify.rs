//! S8, T4.3: the guard blocks every way of skipping the repository's hooks (`--no-verify`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;

const ROLES: [&str; 2] = ["fogon", "web"];
const REASON: &str = "skipping the repository's hooks";

#[test]
fn every_spelling_of_no_verify_is_blocked() {
    let h = Harness::new();
    let blocked = [
        "git commit --no-verify -m x",
        "git commit -m x --no-verify",
        "git commit -n -m x",
        "git commit -nm x",
        "git commit -anm x",
        "git commit -am x -n",
        "git commit --no-ver -m x",
        "git commit --no-verify=1 -m x",
        "git commit '--no-verify' -m x",
        "git commit \"-n\" -m x",
        "git push --no-verify origin feature",
        "git push origin feature --no-verify",
        "git push -u origin feature --no-verify",
        "git -C . commit --no-verify -m x",
        "git commit -m x && git push --no-verify",
        "git merge --no-verify feature",
        "git rebase --no-verify develop",
        "HUSKY=0 git commit -m x",
        "SKIP=lint git commit -m x",
        "HUSKY_SKIP_HOOKS=1 git commit -m x",
        "CI=1 HUSKY=0 git commit -m x",
        // `-m` takes no value in rebase: the next word is an option.
        "git rebase -m --no-verify develop",
        "git pull -m --no-verify",
        // In git am, -n is --no-verify.
        "git am -n change.patch",
        "git am -3n change.patch",
    ];
    for role in ROLES {
        for command in blocked {
            h.bash_blocked(role, command, REASON);
        }
    }
}

#[test]
fn skipping_hooks_through_git_configuration_stays_blocked() {
    let h = Harness::new();
    for role in ROLES {
        for command in [
            "git -c core.hooksPath=/dev/null commit -m x",
            "git -ccore.hooksPath=/dev/null commit -m x",
            "git config core.hooksPath /dev/null",
            "git --config-env=core.hooksPath=X commit -m x",
        ] {
            h.bash_blocked(role, command, "changing git configuration");
        }
    }
}

#[test]
fn a_message_that_talks_about_no_verify_is_not_a_flag() {
    let h = Harness::new();
    for role in ROLES {
        for command in [
            "git commit -m 'fix --no-verify typo'",
            "git commit -m \"drop the -n flag\"",
            "git commit -m 'x' -m '--no-verify'",
            "git commit -mfix-n",
            "git commit -m \"a b n\"",
            "git commit -am 'fix --no-verify'",
            "git commit -F msg.txt",
            "git commit -m x",
            "git commit -am x",
            "git commit --amend --no-edit",
            "git push -u origin feature",
            "git push -n origin feature",
            "git merge --no-verify-signatures feature",
            "git log --grep=--no-verify",
        ] {
            h.bash_allowed(role, command);
        }
    }
}
