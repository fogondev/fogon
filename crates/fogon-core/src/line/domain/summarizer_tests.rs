use super::{Field, RunMessage, summarize};
use crate::factory::domain::Timestamp;

const WORK: Option<&str> = Some("/w/r/x");

fn field(text: &str) -> Field {
    Field {
        text: text.to_owned(),
        cut: false,
    }
}

fn call(tool: &str, path: Option<&str>, command: Option<&str>) -> RunMessage {
    RunMessage {
        seq: 7,
        at: Some(Timestamp(1_000)),
        kind: "tool_use".to_owned(),
        tool: Some(tool.to_owned()),
        path: path.map(field),
        command: command.map(field),
    }
}

fn text(message: &RunMessage, work_dir: Option<&str>) -> String {
    summarize(message, work_dir).expect("a line").text
}

#[test]
fn every_row_of_the_table_has_its_line() {
    let at = |tool: &str, path: &str| text(&call(tool, Some(path), None), WORK);
    assert_eq!(at("Read", "src/a.rs"), "Read src/a.rs");
    assert_eq!(at("Edit", "/w/r/x/src/a.rs"), "Edited src/a.rs");
    assert_eq!(at("MultiEdit", "src/a.rs"), "Edited src/a.rs");
    assert_eq!(at("NotebookEdit", "n/a.ipynb"), "Edited n/a.ipynb");
    assert_eq!(at("Write", "src/b.rs"), "Wrote src/b.rs");
    assert_eq!(at("Grep", "src"), "Searched the code");
    assert_eq!(at("Glob", "src"), "Searched the code");
    assert_eq!(at("Task", "x"), "Started a helper");
    assert_eq!(at("Agent", "x"), "Started a helper");
    assert_eq!(at("WebFetch", "x"), "Used WebFetch");
    assert_eq!(at("web_fetch", "x"), "Used a tool");
    let long = "a".repeat(33);
    assert_eq!(at(long.as_str(), "x"), "Used a tool");
    assert_eq!(
        at("mcp__fogon-memory__recall", "x"),
        "Used fogon-memory recall"
    );
    assert_eq!(at("mcp__Fogon__recall", "x"), "Used a tool");
    assert_eq!(at("mcp__fogon", "x"), "Used a tool");
    assert_eq!(at("mcp__a/b__c", "x"), "Used a tool");
    let none = RunMessage {
        tool: None,
        ..call("x", None, None)
    };
    assert_eq!(text(&none, WORK), "Used a tool");
    let line = summarize(&call("Edit", Some("src/a.rs"), None), WORK).expect("a line");
    assert_eq!((line.seq, line.at), (7, Some(Timestamp(1_000))));
}

#[test]
fn bash_shows_only_programs_on_the_list() {
    let run = |command| text(&call("Bash", None, Some(command)), WORK);
    assert_eq!(run("cargo test --all"), "Ran cargo");
    assert_eq!(run("  git   status"), "Ran git");
    assert_eq!(run("fogon doctor"), "Ran fogon");
    for other in [
        "FOO=1 cargo test",
        "/usr/bin/git status",
        "\"$X\" a",
        "curl x",
        "",
        "   ",
    ] {
        assert_eq!(run(other), "Ran a command", "{other:?}");
    }
    let none = call("Bash", None, None);
    assert_eq!(text(&none, WORK), "Ran a command");
}

#[test]
fn paths_not_shown_say_a_file_and_touch_nothing() {
    for (raw, dir) in [
        ("/w/rx/a", WORK),
        ("/w/r/x", WORK),
        ("src/a.rs", None),
        ("/w/r/x/src/a.rs", None),
        ("src/ghp_x/a.rs", WORK),
    ] {
        let line = summarize(&call("Edit", Some(raw), None), dir).expect("a line");
        assert_eq!(
            (line.text.as_str(), line.touched),
            ("Edited a file", None),
            "{raw}"
        );
    }
    let cut = RunMessage {
        path: Some(Field {
            text: "src/a.rs".to_owned(),
            cut: true,
        }),
        ..call("Read", None, None)
    };
    assert_eq!(text(&cut, WORK), "Read a file");
    assert_eq!(text(&call("Read", None, None), WORK), "Read a file");
    assert_eq!(
        text(&call("Read", Some(&"p".repeat(300)), None), WORK),
        "Read a file"
    );
}

#[test]
fn only_edit_tools_touch_files() {
    let touched = |tool| {
        summarize(&call(tool, Some("/w/r/x/src/a.rs"), None), WORK)
            .unwrap()
            .touched
    };
    for tool in ["Edit", "Write", "MultiEdit", "NotebookEdit"] {
        assert_eq!(touched(tool).as_deref(), Some("src/a.rs"), "{tool}");
    }
    for tool in ["Read", "Grep", "Bash"] {
        assert_eq!(touched(tool), None, "{tool}");
    }
}

#[test]
fn other_messages_give_no_line_and_nothing_says_failed() {
    for kind in ["text", "tool_result", "error", "thinking", ""] {
        let message = RunMessage {
            kind: kind.to_owned(),
            ..call("Read", Some("src/a.rs"), None)
        };
        assert_eq!(summarize(&message, WORK), None, "{kind}");
    }
    let line = text(&call("Bash", None, Some("cargo")), WORK);
    assert!(!line.contains("(failed)"));
}

#[test]
fn lines_are_cut_and_escaped() {
    let long = format!("src/{}/{}.rs", "d".repeat(20), "f".repeat(20));
    let shown = text(&call("Read", Some(&long), None), WORK);
    assert_eq!(shown, format!("Read {long}"));
    let deep = (0..30)
        .map(|n| format!("d{n:02}"))
        .collect::<Vec<_>>()
        .join("/");
    // 160 characters at most for the path, 120 for the line.
    let line = text(&call("Edit", Some(&deep[..110]), None), WORK);
    assert!(line.chars().count() <= 120, "{line}");
    let tool = format!("{}\u{202e}", "a".repeat(5));
    assert_eq!(text(&call(&tool, None, None), WORK), "Used a tool");
}

// ---- the property tests: no secret and no `/` where none belongs ----

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap_or(0)
    }
    fn text(&mut self, alphabet: &[char], max: usize) -> String {
        (0..self.below(max + 1))
            .map(|_| alphabet[self.below(alphabet.len())])
            .collect()
    }
}

/// Fixture secrets, built from halves so that no secret-shaped literal sits in the source.
fn secrets() -> Vec<String> {
    [
        ("gh", "p_Secret1234abcd"),
        ("gh", "o_Secret1234abcd"),
        ("gh", "u_Secret1234abcd"),
        ("gh", "s_Secret1234abcd"),
        ("github", "_pat_Secret1234"),
        ("sk", "-ant-Secret1234"),
        ("xo", "xb-Secret1234"),
        ("AK", "IASecret1234"),
        ("mu", "l_Secret1234"),
        ("ma", "t_Secret1234"),
        ("ey", "JSecret1234.abc"),
        ("0123456789abcdef", "0123456789abcdef0123456789"),
        ("-----BEG", "IN PRIVATE KEY-----"),
    ]
    .map(|(head, tail)| format!("{head}{tail}"))
    .into()
}

/// Secrets with `/` inside, as a base64 and a base64url secret key are written.
fn split_secrets() -> Vec<String> {
    vec![
        [
            concat!("wJalrXUtn", "FEMI"),
            "K7MDENG",
            concat!("bPxRfi", "CY0123"),
        ]
        .join("/"),
        [
            concat!("Ab3_x-", "Y9kQ"),
            concat!("Zr-4_", "pW1"),
            concat!("Qw-9_", "Lm2Z"),
        ]
        .join("/"),
    ]
}

fn pieces(secret: &str, size: usize) -> Vec<String> {
    let chars: Vec<char> = secret.chars().collect();
    chars
        .windows(size)
        .map(|window| window.iter().collect())
        .collect()
}

#[test]
fn no_fixture_secret_reaches_a_line() {
    let alphabet: Vec<char> = "ab /._-é\u{202e}\x1b\n".chars().collect();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let all: Vec<String> = secrets().into_iter().chain(split_secrets()).collect();
    for _ in 0..10_000 {
        let secret = &all[rng.below(all.len())];
        // A separator keeps the secret a token of its own, as in real input (CH1's scrub test).
        let mix = |rng: &mut Rng| {
            format!(
                "{}/{secret}/{}",
                rng.text(&alphabet, 12),
                rng.text(&alphabet, 12)
            )
        };
        let tool = match rng.below(4) {
            0 => format!("mcp__{}__{}", mix(&mut rng), mix(&mut rng)),
            1 => mix(&mut rng),
            2 => "Bash".to_owned(),
            _ => ["Read", "Edit", "Write", "Glob"][rng.below(4)].to_owned(),
        };
        let message = RunMessage {
            seq: 1,
            at: None,
            kind: "tool_use".to_owned(),
            tool: Some(tool),
            path: Some(field(&if rng.below(2) == 0 {
                mix(&mut rng)
            } else {
                format!("/w/r/x/{}", mix(&mut rng))
            })),
            command: Some(field(&mix(&mut rng))),
        };
        let line = summarize(&message, WORK).expect("a line");
        let shown = format!("{} {}", line.text, line.touched.clone().unwrap_or_default());
        for piece in pieces(secret, 16.min(secret.chars().count())) {
            assert!(!shown.contains(&piece), "{shown:?}");
        }
        assert!(line.text.chars().count() <= 120);
        assert!(!line.text.chars().any(char::is_control), "{:?}", line.text);
    }
}

#[test]
fn only_the_path_slot_holds_a_slash() {
    let alphabet: Vec<char> = "ab /._-é".chars().collect();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for _ in 0..10_000 {
        let junk = format!("{}/{}", rng.text(&alphabet, 10), rng.text(&alphabet, 10));
        let message = RunMessage {
            seq: 1,
            at: None,
            kind: "tool_use".to_owned(),
            tool: Some(
                [
                    format!("mcp__{junk}__{junk}"),
                    junk.clone(),
                    "Bash".to_owned(),
                    "Read".to_owned(),
                ][rng.below(4)]
                .clone(),
            ),
            path: Some(field(&format!("/w/r/x/{junk}"))),
            command: Some(field(&junk)),
        };
        // The work directory is unknown: every path is `a file`, so no line holds a `/`.
        let line = summarize(&message, None).expect("a line");
        assert!(!line.text.contains('/'), "{:?}", line.text);
        assert_eq!(line.touched, None);
        // Known: every `/` lies inside the shown path.
        let line = summarize(&message, WORK).expect("a line");
        let slashes = line.text.matches('/').count();
        let inside = line
            .touched
            .as_deref()
            .map_or(0, |p| p.matches('/').count());
        let read_path = line
            .text
            .strip_prefix("Read ")
            .map_or(0, |p| p.matches('/').count());
        assert!(slashes == inside || slashes == read_path, "{:?}", line.text);
    }
}
