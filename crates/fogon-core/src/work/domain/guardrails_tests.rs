//! The guardrails: every value is validated at the edge, and the merge of the project's and the
//! agent's layers is one rule everybody calls.

use super::guardrails::{
    CommandPattern, GuardScript, Guardrails, HostPattern, MAX_ENTRIES, PathPattern,
};

fn command(text: &str) -> CommandPattern {
    CommandPattern::new(text).expect("a valid command pattern")
}

fn host(text: &str) -> HostPattern {
    HostPattern::new(text).expect("a valid host pattern")
}

fn rejected<T: std::fmt::Debug>(result: Result<T, super::DomainError>, needle: &str) {
    let error = result.expect_err("a bad value is refused").to_string();
    assert!(
        error.contains(needle),
        "{error:?} should mention {needle:?}"
    );
}

#[test]
fn command_patterns_are_plain_words() {
    for good in [
        "git push",
        "rm -rf",
        "npm publish",
        "./scripts/run.sh --fast",
        "curl",
    ] {
        assert!(CommandPattern::new(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "   ",
        "git push; rm",
        "a | b",
        "a && b",
        "echo $HOME",
        "cat `x`",
        "rm \"x\"",
        "ls > out",
        "git *",
        "(x)",
    ] {
        rejected(CommandPattern::new(bad), "command pattern");
    }
    rejected(CommandPattern::new(&"a".repeat(201)), "200");
    rejected(CommandPattern::new(&vec!["a"; 17].join(" ")), "16 words");
}

#[test]
fn a_command_pattern_matches_the_first_words_of_a_command() {
    let push = command("git   push");
    assert_eq!(push.as_str(), "git push", "blanks are normalized");
    assert!(push.matches("git push"));
    assert!(push.matches("git push --force origin main"));
    assert!(push.matches("  git   push origin"));
    assert!(!push.matches("git pull"));
    assert!(!push.matches("git"));
    assert!(
        !push.matches("git pushy"),
        "whole words, not prefixes of text"
    );
    assert!(
        !push.matches("echo git push"),
        "only the start of the command"
    );
}

#[test]
fn host_patterns_are_names_or_wildcard_names() {
    for good in [
        "github.com",
        "api.anthropic.com",
        "*.npmjs.org",
        "localhost",
        "a-b.example.com",
    ] {
        assert!(HostPattern::new(good).is_ok(), "{good}");
    }
    assert_eq!(
        host("API.GitHub.com").as_str(),
        "api.github.com",
        "lowercased"
    );
    for bad in [
        "",
        "https://github.com",
        "github.com/path",
        "github.com:443",
        "user@github.com",
        "git hub.com",
        "*.com",
        "*",
        "a.*.com",
        "*github.com",
        "-bad.com",
        "bad-.com",
        "a..com",
        "trailing.dot.",
        "under_score.com",
    ] {
        rejected(HostPattern::new(bad), "host pattern");
    }
    rejected(HostPattern::new(&format!("{}.com", "a".repeat(64))), "63");
}

#[test]
fn a_wildcard_host_matches_subdomains_only() {
    let wild = host("*.example.com");
    assert!(wild.matches("api.example.com"));
    assert!(wild.matches("a.b.example.com"));
    assert!(!wild.matches("example.com"));
    assert!(!wild.matches("badexample.com"));
    let exact = host("example.com");
    assert!(exact.matches("EXAMPLE.com"));
    assert!(!exact.matches("api.example.com"));
}

#[test]
fn protected_paths_are_relative_globs_of_the_repository() {
    for good in [
        ".github/**",
        "Cargo.lock",
        "docs/*.md",
        "migrations/",
        "src/**/secret?.rs",
    ] {
        assert!(PathPattern::new(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "/etc/passwd",
        "../x",
        "a/../b",
        "a//b",
        "a\\b",
        "a\nb",
        "./x",
        "a/./b",
    ] {
        rejected(PathPattern::new(bad), "path pattern");
    }
}

#[test]
fn scripts_are_one_line() {
    assert_eq!(
        GuardScript::new("  make check ").expect("ok").as_str(),
        "make check"
    );
    for bad in ["", "  ", "a\nb"] {
        rejected(GuardScript::new(bad), "script");
    }
    rejected(GuardScript::new(&"a".repeat(501)), "500");
}

#[test]
fn numbers_must_be_positive_and_lists_bounded() {
    let mut g = Guardrails::default();
    assert!(g.validate().is_ok());
    g.limits.minutes = Some(0);
    rejected(g.validate(), "guardrails.limits.minutes");
    g.limits.minutes = Some(30);
    g.limits.tokens = Some(0);
    rejected(g.validate(), "guardrails.limits.tokens");
    g.limits.tokens = Some(1);
    g.pr.max_lines = Some(0);
    rejected(g.validate(), "guardrails.pr.max_lines");
    g.pr.max_lines = Some(400);
    assert!(g.validate().is_ok());
    g.network.allow = (0..=MAX_ENTRIES)
        .map(|n| host(&format!("h{n}.example.com")))
        .collect();
    rejected(g.validate(), "guardrails.network.allow");
}

#[test]
fn deny_wins_and_an_allow_list_restricts() {
    let mut g = Guardrails::default();
    assert!(
        g.command_allowed("anything at all"),
        "no rules, no restriction"
    );
    g.commands.deny = vec![command("rm -rf"), command("git push --force")];
    assert!(g.command_allowed("rm file"));
    assert!(!g.command_allowed("rm -rf /"));
    g.commands.allow = vec![command("git"), command("rm")];
    assert!(g.command_allowed("git status"));
    assert!(!g.command_allowed("curl x"), "not in the allow list");
    assert!(!g.command_allowed("rm -rf x"), "deny beats allow");
    assert!(!g.command_allowed("git push --force origin"));
}

#[test]
fn layering_unions_lists_denies_win_and_limits_take_the_stricter() {
    let mut project = Guardrails::default();
    project.commands.allow = vec![command("git"), command("make")];
    project.commands.deny = vec![command("git push --force")];
    project.network.allow = vec![host("github.com")];
    project.limits.minutes = Some(60);
    project.limits.tokens = Some(900_000);
    project.pr.max_lines = Some(500);
    project.pr.protected_paths = vec![PathPattern::new(".github/**").expect("path")];
    project.before_start = vec![GuardScript::new("make deps").expect("script")];
    project.before_done = vec![GuardScript::new("make check").expect("script")];

    let mut agent = Guardrails::default();
    agent.commands.allow = vec![command("cargo"), command("git")];
    agent.commands.deny = vec![command("npm publish")];
    agent.network.allow = vec![host("*.crates.io"), host("github.com")];
    agent.limits.minutes = Some(90);
    agent.limits.tokens = Some(100_000);
    agent.pr.max_lines = Some(300);
    agent.pr.protected_paths = vec![PathPattern::new("Cargo.lock").expect("path")];
    agent.before_start = vec![GuardScript::new("make deps").expect("script")];
    agent.before_done = vec![GuardScript::new("make lint").expect("script")];

    let merged = Guardrails::layered(&project, &agent);
    let texts = |list: Vec<&str>| list.into_iter().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(
        merged
            .commands
            .allow
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect::<Vec<_>>(),
        texts(vec!["cargo", "git", "make"])
    );
    assert_eq!(
        merged
            .commands
            .deny
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect::<Vec<_>>(),
        texts(vec!["git push --force", "npm publish"])
    );
    assert_eq!(
        merged
            .network
            .allow
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect::<Vec<_>>(),
        texts(vec!["*.crates.io", "github.com"])
    );
    assert_eq!(merged.limits.minutes, Some(60), "the stricter minutes");
    assert_eq!(merged.limits.tokens, Some(100_000), "the stricter tokens");
    assert_eq!(merged.pr.max_lines, Some(300));
    assert_eq!(
        merged
            .pr
            .protected_paths
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect::<Vec<_>>(),
        texts(vec![".github/**", "Cargo.lock"])
    );
    assert_eq!(
        merged
            .before_start
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect::<Vec<_>>(),
        texts(vec!["make deps"]),
        "the project's scripts run first and a repeat is dropped"
    );
    assert_eq!(
        merged
            .before_done
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect::<Vec<_>>(),
        texts(vec!["make check", "make lint"])
    );
    assert!(
        !merged.command_allowed("git push --force"),
        "a deny from one layer binds the merge"
    );
    assert_eq!(
        Guardrails::layered(&project, &Guardrails::default())
            .limits
            .minutes,
        Some(60)
    );
    assert_eq!(
        Guardrails::layered(&Guardrails::default(), &Guardrails::default()),
        Guardrails::default()
    );
}

#[test]
fn a_limit_set_by_one_layer_only_stands() {
    let mut agent = Guardrails::default();
    agent.limits.tokens = Some(10);
    let merged = Guardrails::layered(&Guardrails::default(), &agent);
    assert_eq!(merged.limits.tokens, Some(10));
    assert_eq!(merged.limits.minutes, None);
}

fn path(text: &str) -> PathPattern {
    PathPattern::new(text).expect("a valid path pattern")
}

#[test]
fn a_path_pattern_matches_the_paths_it_names() {
    let table = [
        (".github/**", ".github/workflows/ci.yml", true),
        (".github/**", ".github", true),
        (".github/**", "src/.github/x", false),
        ("Cargo.lock", "Cargo.lock", true),
        ("Cargo.lock", "crates/a/Cargo.lock", false),
        ("migrations/", "migrations/001_init.sql", true),
        ("migrations", "migrations/001_init.sql", true),
        ("migrations", "migrations_old/001.sql", false),
        ("**/*.lock", "a/b/Cargo.lock", true),
        ("**/*.lock", "Cargo.lock", true),
        ("**/*.lock", "a/b/lock.txt", false),
        ("docs/*.md", "docs/a.md", true),
        ("docs/*.md", "docs/sub/a.md", false),
        ("src/?.rs", "src/a.rs", true),
        ("src/?.rs", "src/ab.rs", false),
        ("*", "anything", true),
        ("Dockerfile", "dockerfile", false),
    ];
    for (pattern, file, want) in table {
        assert_eq!(path(pattern).matches(file), want, "{pattern} vs {file}");
    }
}

#[test]
fn the_pr_rules_judge_a_change() {
    use super::guardrails::{PrRules, PullChange};
    let rules = PrRules {
        max_lines: Some(100),
        protected_paths: vec![path(".github/**"), path("Cargo.lock")],
    };
    let change = |additions, deletions, files: &[&str]| PullChange {
        additions,
        deletions,
        files: files.iter().map(|f| (*f).to_owned()).collect(),
    };
    assert_eq!(
        rules.violations(&change(60, 40, &["src/a.rs"])),
        Vec::<String>::new()
    );
    let over = rules.violations(&change(80, 30, &["src/a.rs"]));
    assert_eq!(over.len(), 1);
    assert!(over[0].contains("110 lines (80 added + 30 deleted)") && over[0].contains("100"));
    let touched = rules.violations(&change(1, 1, &["src/a.rs", ".github/ci.yml", "Cargo.lock"]));
    assert_eq!(touched.len(), 1);
    assert!(touched[0].contains(".github/ci.yml") && touched[0].contains("Cargo.lock"));
    assert_eq!(rules.violations(&change(500, 0, &["Cargo.lock"])).len(), 2);
    assert_eq!(
        PrRules::default().violations(&change(9999, 9999, &["Cargo.lock"])),
        Vec::<String>::new()
    );
    assert!(PrRules::default().is_empty() && !rules.is_empty());
}
