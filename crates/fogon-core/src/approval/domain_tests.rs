use super::*;

const HOOK: &str = "<fogon> guard --policy <agents-home>/.fogon/stations/fogon/policy.json";

fn line(reason: &str) -> String {
    format!("PreToolUse:Bash hook error: [{HOOK}]: fogon policy (fogon): {reason}")
}

fn parse(reason: &str) -> (Kind, Option<String>, bool) {
    let refusal = Refusal::parse(reason);
    (refusal.kind, refusal.subject, refusal.allowable)
}

#[test]
fn the_reason_gives_the_kind_and_the_subject() {
    assert_eq!(
        parse("command not allowed for this agent: pnpm"),
        (Kind::Command, Some("pnpm".to_owned()), true)
    );
    assert_eq!(
        parse("multica subcommand not allowed for this agent: issue comment add"),
        (Kind::Multica, Some("issue comment add".to_owned()), true)
    );
    for structural in [
        "variable expansion: $FOO",
        "redirection after a directory change",
        "multica subcommand not allowed for this agent: (none)",
        "command path not allowed: ./x",
        "inline interpreter",
        "reading credentials",
        // Not a plain program name: nothing the agent wrote is carried.
        "command not allowed for this agent: Pnpm;rm",
        "command not allowed for this agent: ",
        "multica subcommand not allowed for this agent: issue/comment",
        "multica subcommand not allowed for this agent: a b c d",
    ] {
        assert_eq!(
            parse(structural),
            (Kind::Structural, None, false),
            "{structural}"
        );
    }
}

#[test]
fn what_cannot_be_allowed_is_not_allowable_and_the_warnings_follow_the_lists() {
    for program in [
        "awk",
        "bash",
        "python3.12",
        "node22",
        "pip3",
        "uv",
        "openssl",
        "docker",
        "sudo",
    ] {
        let refusal = Refusal::parse(&format!("command not allowed for this agent: {program}"));
        assert!(!refusal.allowable, "{program}");
        assert_eq!(refusal.rule(), None, "{program}");
        assert_eq!(refusal.subject.as_deref(), Some(program), "kept as refused");
    }
    for words in [
        "agent update",
        "auth login",
        "config set",
        "issue delete",
        "repo checkout",
    ] {
        let refusal = Refusal::parse(&format!(
            "multica subcommand not allowed for this agent: {words}"
        ));
        assert!(!refusal.allowable, "{words}");
    }
    let cargo = Refusal::parse("command not allowed for this agent: cargo");
    assert_eq!(cargo.runs_code, Some(RunsCodeReason::ProjectRunner));
    let cat = Refusal::parse("command not allowed for this agent: cat");
    assert_eq!((cat.allowable, cat.runs_code), (true, None));
    let git = Refusal::parse("command not allowed for this agent: git");
    assert_eq!(git.runs_code, Some(RunsCodeReason::UnknownProgram));
    assert_eq!(git.rule(), Some(AllowRule::Command("git".to_owned())));
    for name in ["terraform", "cp", "tee"] {
        let refusal = Refusal::parse(&format!("command not allowed for this agent: {name}"));
        assert!(!refusal.allowable, "{name}");
        assert_eq!(refusal.rule(), None, "{name}");
    }
    for (words, affects) in [
        ("issue status", true),
        ("issue assign", true),
        ("issue metadata set", true),
        ("issue update", true),
        ("issue comment add", false),
        ("issue get", false),
    ] {
        let refusal = Refusal::parse(&format!(
            "multica subcommand not allowed for this agent: {words}"
        ));
        assert_eq!(
            (refusal.allowable, refusal.affects_workflow),
            (true, affects),
            "{words}"
        );
        assert_eq!(refusal.rule(), Some(AllowRule::Multica(words.to_owned())));
    }
}

#[test]
fn only_the_whole_exact_line_of_the_stations_guard_counts() {
    let good = line("command not allowed for this agent: pnpm");
    let reason = |text: &str, station: &str| guard_reason(text, HOOK, station).map(str::to_owned);
    assert_eq!(
        reason(&good, "fogon").as_deref(),
        Some("command not allowed for this agent: pnpm")
    );
    assert!(
        reason(&format!("{good}\n"), "fogon").is_some(),
        "one trailing newline"
    );
    assert_eq!(reason(&format!("{good}\n\n"), "fogon"), None);
    assert_eq!(reason(&format!("before\n{good}"), "fogon"), None);
    assert_eq!(reason(&format!("{good}\nafter"), "fogon"), None);
    assert_eq!(reason(&format!("x{good}"), "fogon"), None);
    assert_eq!(reason(&good, "web"), None, "another station");
    let other_hook = good.replace("<fogon> guard", "/bin/sh guard");
    assert_eq!(reason(&other_hook, "fogon"), None, "another guard");
    let other_policy = good.replace("stations/fogon", "stations/web");
    assert_eq!(reason(&other_policy, "fogon"), None, "another policy path");
    assert_eq!(reason(&line(""), "fogon"), None);
    assert_eq!(
        guard_reason(&good.replace("pnpm", "p\u{7}npm"), HOOK, "fogon"),
        None
    );
}

#[test]
fn the_subject_must_be_a_command_word_of_the_same_call() {
    let pnpm = Refusal::parse("command not allowed for this agent: pnpm");
    for yes in [
        "pnpm add zod",
        "cd x && pnpm add zod",
        "ls; pnpm i",
        "(pnpm i)",
        "echo hi | pnpm i",
        "a\npnpm i",
        "  pnpm  ",
    ] {
        assert!(names_subject(&pnpm, yes), "{yes}");
    }
    for no in [
        "echo pnpm",
        "ls pnpm/",
        "cat pnpm.txt",
        "./pnpm add",
        "npm i",
        "pnpmx i",
        "",
    ] {
        assert!(!names_subject(&pnpm, no), "{no}");
    }
    let words = Refusal::parse("multica subcommand not allowed for this agent: issue comment add");
    for yes in [
        "multica issue comment add FOGO-1 --body x",
        "cd . && multica issue comment add FOGO-1",
    ] {
        assert!(names_subject(&words, yes), "{yes}");
    }
    for no in [
        "multica issue comment list FOGO-1",
        "echo multica issue comment add",
        "multica issue comment",
        "multica   issue",
    ] {
        assert!(!names_subject(&words, no), "{no}");
    }
    let structural = Refusal::parse("variable expansion: $X");
    assert!(!names_subject(&structural, "echo $X"));
}

#[test]
fn only_the_first_16_kib_of_the_command_are_read() {
    let pnpm = Refusal::parse("command not allowed for this agent: pnpm");
    let far = format!("{} ; pnpm i", "x ".repeat(MAX_COMMAND_BYTES));
    assert!(!names_subject(&pnpm, &far));
    let near = format!("{}; pnpm i", " ".repeat(MAX_COMMAND_BYTES - 20));
    assert!(names_subject(&pnpm, &near));
    // A cut inside a character does not panic.
    let wide = "é".repeat(MAX_COMMAND_BYTES);
    assert!(!names_subject(&pnpm, &wide));
}
