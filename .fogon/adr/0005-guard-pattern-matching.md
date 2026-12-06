# ADR 0005: Pattern matching for the Rust guard

Status: accepted (2026-12-06, by the human on FOGO-26: "Elijo la opción A: `regex` 1.13.2 con los features `std`,
`perf` y `unicode-perl`, y sus 4 crates ... Aprobado como dependencia de producción.")
Date: 2026-12-06
Issue: FOGO-26
Deciders: the human (D39). The Architect recommends; the Chief of Staff presents the options.

## Context

FOGO-26 replaces `tools/roles/guard.py` with `fogon guard`, a subcommand of the `fogon` binary, implemented in the
`fogon-claude-code` adapter (see `.fogon/specs/FOGO-26.md`). The guard is the `PreToolUse` hook of every agent: it
reads one tool call as JSON and allows it (exit 0) or blocks it (exit 2). It is the sandbox of the brigade, so the
issue asks for **behavior parity first**: every case of `tools/roles/test_guard.py` must give the same decision and
the same reason in Rust.

What the Python guard does with text, and what Rust needs for each part:

| Part | Python | Rust, in every option below |
| --- | --- | --- |
| 12 "forbidden everywhere" patterns, redirection and segment splitting | `re` (backtracking regex, one negative lookahead in the `git config` rule) | **the decision of this ADR** |
| Splitting a segment into words | `shlex.split` (POSIX mode) | hand-written, ~50 lines, same rules and errors |
| Write globs (`**/Dockerfile`, `.fogon/specs/**`) | `fnmatch.fnmatch` (`*` also matches `/`) | hand-written, ~40 lines, same semantics |
| JSON of the event and the policy | `json` | `serde_json`, already approved (ADR 0002) and in `[workspace.dependencies]` |
| Paths (`realpath`, `expanduser`, `relpath`) | `os.path` | `std` only |

The input of the patterns is controlled by the agent (it is the command the agent wants to run). Whatever matches it
must not be made to take seconds or minutes by a crafted command: a guard that hangs blocks the agent (Claude Code
times the hook out), and a slow guard runs before every single tool call.

The workspace has no regular expression crate today. Adding one to `fogon-claude-code` is a new production
dependency, so the human chooses (D39).

How the trees below were obtained: each candidate was added with `cargo add -p fogon-claude-code` in a throwaway
worktree of `develop` (`8eef594`), then `cargo tree -e normal` and, for Option A, `cargo deny check licenses
advisories bans sources` with the project's `deny.toml` (advisory database from the local cache). Nothing was built
or run. Resolved on 2026-12-06. No manifest or lockfile of the project was changed.

## Options considered

### Option A (recommended): `regex` 1.13.2

Declaration: `regex = { version = "1.13.2", default-features = false, features = ["std", "perf", "unicode-perl"] }`.
`unicode-perl` is needed because Python's `\b`, `\s` and `\w` are Unicode-aware on `str`, and `regex` refuses a
Unicode `\b` without it; the other Unicode tables (`unicode-case`, `unicode-gencat`, `unicode-script`, ...) are left
out because no pattern uses them.

```text
regex v1.13.2               MIT OR Apache-2.0
├── aho-corasick v1.1.5     Unlicense OR MIT
│   └── memchr v2.8.3       Unlicense OR MIT   (already in Cargo.lock)
├── memchr v2.8.3
├── regex-automata v0.4.19  MIT OR Apache-2.0
│   ├── aho-corasick v1.1.5
│   ├── memchr v2.8.3
│   └── regex-syntax v0.8.12
└── regex-syntax v0.8.12    MIT OR Apache-2.0
```

New crates in `Cargo.lock`: 4 (`regex`, `regex-automata`, `regex-syntax`, `aho-corasick`).
Gate result: advisories ok, bans ok, licenses ok, sources ok. **No gate change.**

Pros:
- 11 of the 12 patterns port verbatim, so a reviewer can put `guard.py` and the Rust module side by side and compare
  them line by line. Parity is the point of this issue, and this is the cheapest way to show it.
- Linear-time matching guaranteed by design (no backtracking): a crafted command cannot make the guard hang. The
  Python guard does not have this property.
- Maintained by the Rust project (rust-lang/regex), the most used regex crate in the ecosystem; already a transitive
  dependency of most Rust tools the brigade runs.
- Passes `deny.toml` as it is.

Cons:
- No lookaround. The one rule that uses it (`git config` is allowed only with `--get`, `--get-all`,
  `--get-regexp`, `--list` or `-l`) becomes a pattern plus a few lines of code; the spec gives its exact semantics
  and the tests cover it.
- 4 more crates in the supply chain of the binary.

### Option B: no new dependency, hand-written matchers

Every pattern becomes a small hand-written check over the command string (word boundaries, the optional `git`
global options, the `find`/`sed`/`bash -c` rules...).

Pros:
- Zero new crates.

Cons:
- About 250 more lines of hand-written matching in the most security-sensitive code of the product, each rule its
  own small parser. Subtle differences with Python (what `\b` or `\s` means, how the `git` option prefix repeats)
  are easy to introduce and hard to see in review.
- Parity can no longer be checked by comparing patterns; only the tests show it.
- Every future rule is more code instead of one line.

### Option C: `fancy-regex` 0.21.0

Declaration: `fancy-regex = "0.21.0"`. Supports lookaround, so all 12 patterns would port verbatim.

```text
fancy-regex v0.21.0         MIT
├── bit-set v0.8.0          Apache-2.0 OR MIT
│   └── bit-vec v0.8.0      Apache-2.0 OR MIT
├── regex-automata v0.4.19  MIT OR Apache-2.0   (with aho-corasick, memchr)
└── regex-syntax v0.8.12    MIT OR Apache-2.0
```

New crates in `Cargo.lock`: 5. The license check was not run for this option (it was not recommended, and the
crates were not in the local cache); all licenses above are on the allowlist.

Pros:
- Verbatim port of every pattern, including the lookahead.

Cons:
- Backtracking engine: on patterns with lookaround or backreferences, a crafted input can take exponential time.
  The input is agent-controlled, so this reintroduces the exact risk Option A removes.
- Depends on the same `regex-automata` stack as Option A, plus its own backtracking layer: more code, less proven.
- Saves only a few lines (the one lookahead rule).

### Not considered

- `shlex` crate for splitting words: it is already in `Cargo.lock` (transitively), but it follows the shell's rules
  inside double quotes (`\$` becomes `$`), not Python's `shlex.split` (`\$` stays `\$`). A 50-line tokenizer keeps
  exact parity and is fully tested.
- `globset` / `glob` for write globs: `*` stops at `/` there, while `fnmatch` lets `*` cross `/`, which the current
  role globs rely on (`**/Dockerfile` matching `api/Dockerfile`). A 40-line `fnmatch` keeps parity.
- `pcre2`: binds a C library; `unsafe` code and a native build for no gain over Option A.

## Recommendation

**Option A, `regex`**, with the features above. It is the only option that keeps the port reviewable pattern by
pattern **and** removes the hang risk on agent-controlled input, at the cost of 4 well-maintained crates and no gate
change. The tokenizer, the glob matcher and path handling stay hand-written in every option.

If the human prefers no new crate at all, **Option B** works: the spec and its tests do not change, only the
implementation of the 12 rules inside `fogon-claude-code` (the library is not visible outside the crate), and the
pull request grows by about 250 lines.

## Decision

**Option A, `regex`**, chosen by the human (D39), with the cost presented to them (4 new crates, no gate change):

1. Production dependency approved, and only this one: `regex` 1.x (1.13.2 or the latest 1.x at implementation
   time), `default-features = false`, `features = ["std", "perf", "unicode-perl"]`, declared once in
   `[workspace.dependencies]` and used only by `fogon-claude-code`. Its transitive tree is the one listed under
   Option A (`regex-automata`, `regex-syntax`, `aho-corasick`, plus `memchr` already in the lock; patch versions may
   move).
2. No license exception and no `deny.toml` change.

Rules that follow:

- No other feature of `regex` (`unicode` tables beyond `unicode-perl`, `unstable`, ...). Turning one on is a new
  production dependency question.
- `regex-automata`, `regex-syntax` and `aho-corasick` come in transitively and are never direct dependencies.
- The tokenizer (`shlex` rules), the `fnmatch` glob matcher and path resolution stay hand-written in
  `fogon-claude-code`, as described above.
- If `cargo deny` rejects anything once the crate is in the real workspace, the Developer stops and asks through the
  Chief of Staff; nobody widens the allowlist on their own.

## Consequences

- `[workspace.dependencies]` gains `regex`, used only by the adapter crate `fogon-claude-code`. `fogon-core` gains no
  dependency (the architecture check keeps it out).
- The `git config` rule, the only one with a lookahead, is implemented as a pattern plus code, with the semantics
  written in `.fogon/specs/FOGO-26.md`.
- Matching is linear time, so the guard's cost on a crafted command is bounded (spec acceptance criterion 6).
- Switching to Option B later only touches `fogon-claude-code`.
