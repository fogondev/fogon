use super::*;

#[allow(clippy::option_option)] // never vs allowable (with or without a code warning)
fn runs_code(name: &str) -> Option<Option<RunsCodeReason>> {
    match classify_program(name) {
        ProgramClass::Never => None,
        ProgramClass::Allowable { runs_code } => Some(runs_code),
    }
}

#[test]
fn versions_are_stripped_from_the_end_only() {
    for (name, stripped) in [
        ("python3.12", "python"),
        ("python3", "python"),
        ("node22", "node"),
        ("perl5.34", "perl"),
        ("ruby3.3", "ruby"),
        ("pip3", "pip"),
        ("gcc-14", "gcc"),
        ("uv0.4", "uv"),
        ("2to3", "2to"),
        ("cargo", "cargo"),
        ("foo.", "foo."),
        ("x.5", "x."),
        ("123", ""),
    ] {
        assert_eq!(strip_version(name), stripped, "{name}");
    }
}

#[test]
fn what_can_never_be_allowed_stays_never_with_or_without_a_version() {
    for name in [
        "bash",
        "bash5",
        "sh",
        "zsh",
        "python",
        "python3",
        "python3.12",
        "node",
        "node22",
        "perl5.34",
        "ruby3.3",
        "awk",
        "lua",
        "php",
        "tclsh",
        "expect",
        "deno",
        "bun",
        "npx",
        "open",
        "docker",
        "pip3",
        "uv0.4",
        "uv",
        "uvx",
        "pipx",
        "pip",
        "poetry",
        "openssl",
        "dig",
        "nslookup",
        "sudo",
        "xargs",
        "env",
        "fogon",
        "rm",
        "curl",
    ] {
        assert_eq!(classify_program(name), ProgramClass::Never, "{name}");
    }
    // Not a program name at all.
    for name in ["", "Cargo", "a b", "a/b", "-x", "x;y", &"a".repeat(33)] {
        assert_eq!(classify_program(name), ProgramClass::Never, "{name}");
    }
}

#[test]
fn project_runners_and_unknown_programs_carry_a_warning() {
    for name in ["cargo", "make", "pnpm", "gcc-14", "go1.21"] {
        assert_eq!(
            runs_code(name),
            Some(Some(RunsCodeReason::ProjectRunner)),
            "{name}"
        );
    }
    for name in ["git", "gh"] {
        assert_eq!(
            runs_code(name),
            Some(Some(RunsCodeReason::UnknownProgram)),
            "{name}"
        );
    }
    for name in ["cat", "jq", "ls", "grep"] {
        assert_eq!(runs_code(name), Some(None), "{name}");
    }
}

#[test]
fn only_the_explicit_lists_are_allowable() {
    // Write-capable (deny_write is only checked on redirections), option-driven runners and
    // interpreters that are not in the guard's list, and anything unknown.
    for name in [
        "cp",
        "mv",
        "tee",
        "touch",
        "ln",
        "install",
        "tar",
        "unzip",
        "patch",
        "ed",
        "sqlite3",
        "tmux",
        "screen",
        "nodejs",
        "pypy3",
        "sort",
        "tree",
        "rg",
        "terraform",
        "kubectl",
        "2to3",
        "cat2",
        "123",
        "multica",
        "madeupprogram",
    ] {
        assert_eq!(classify_program(name), ProgramClass::Never, "{name}");
    }
}

#[test]
fn multica_words_are_allowable_only_from_the_list() {
    for words in [
        "agent update",
        "auth login",
        "login",
        "config set",
        "daemon start",
        "workspace list",
        "member add",
        "runtime list",
        "squad create",
        "autopilot create",
        "skill import",
        "issue delete",
        "chat history",
        "issue pull-requests link",
        "",
        "Issue get",
        "issue  get",
        "a b c d",
    ] {
        assert_eq!(classify_multica(words), MulticaClass::Never, "{words}");
    }
    for words in [
        "issue status",
        "issue assign",
        "issue metadata set",
        "issue update",
    ] {
        assert_eq!(
            classify_multica(words),
            MulticaClass::Allowable {
                affects_workflow: true
            },
            "{words}"
        );
    }
    for words in ["issue comment add", "issue get", "version", "repo checkout"] {
        assert_eq!(
            classify_multica(words),
            MulticaClass::Allowable {
                affects_workflow: false
            },
            "{words}"
        );
    }
}

#[test]
fn the_guards_lists_are_the_ones_it_had() {
    assert_eq!(FORBIDDEN_COMMANDS.len(), 29);
    assert!(FORBIDDEN_COMMANDS.contains(&("sudo", "privilege escalation")));
    assert_eq!(INTERPRETERS[0], "bash");
    assert_eq!(INTERPRETERS[7], "perl");
}
