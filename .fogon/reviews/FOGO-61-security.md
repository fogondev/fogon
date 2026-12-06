# FOGO-61 security review (CISO): agent CLI emulator

PR: https://github.com/fogondev/fogon/pull/36 (draft, base `develop`), head `0034ce8`. Threat model:
`.fogon/reviews/FOGO-59-design.md` (Parts A–D), spec `.fogon/specs/FOGO-59.md` rev 2, "Agent CLI emulator", AC 13–18.

**Verdict: approved (0 blocking, 3 non-blocking).**

## Scanners (CI, `security` workflow run 47648845646, head `0034ce8`, conclusion `success`)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 146079995047 | pass: "no leaks found" |
| semgrep (`p/default`) | 146079995333 | pass: 334 rules on 359 files, 0 findings |
| trivy (HIGH, CRITICAL) | 146079995266 | pass: clean, no findings |

The other required checks (lint, test, coverage, deny, architecture; run 47648845654) also pass on the same commit.

## Review against the threat model

- **No network (AC 17)**: normal dependencies are only `serde`, `serde_json`, `thiserror`; the test
  `no_network_dependencies_or_code` asserts it over `cargo metadata` and greps for `std::net`. Pass. `gh` only
  prints `https://github.invalid/...` URLs.
- **Real systems**: `repo checkout` clones only a URL mapped in `state.repositories` (AC 16 tested); the checkout
  name rejects empty, `.` and `..`; `git clone --template= -- <origin> <name>` takes no hooks from a template and
  the `--` blocks option injection through the name. Pass.
- **Strict input**: the flag parser rejects every unknown flag and subcommand as `unsupported` (exit 97, logged);
  unknown `argv[0]`, relative, missing or invalid state exits 98 (AC 14 tested). State JSON uses
  `deny_unknown_fields` and a version check. Pass.
- **State integrity**: failed calls change nothing but the `calls` log (AC 15 tested); writes are atomic
  (sibling `.tmp` then rename). Agent writes are marked (`by_agent`, `created_by_agent`) for Part D's collection.
- **Secrets**: none handled; no env values are stored, only argv in `calls` (Part D's redaction covers records).
- **Release (design N5)**: `publish = false` (workspace) and there is no release or install workflow in
  `.github/workflows` (`ci.yml`, `mutants.yml`, `security.yml`), so the binary is not shipped. Handled.
- **Determinism (AC 18)**: counter clock and counter ids; byte-identical test present.

## Blocking findings

None.

## Non-blocking findings

### N1: stand-in file arguments are still not confined to the run directory (design N4, carried)

- **Where**: `crates/fogon-agent-cli-emulator/src/multica.rs` `read_file` (`cwd.join(name)`: an absolute path
  replaces `cwd`, `..` is allowed) used by `--content-file` and `--description-file`;
  `crates/fogon-agent-cli-emulator/src/gh.rs` `body` (`--body-file` read as given).
- **Issue**: the stand-ins read any file the caller names and copy it into `state.json`, then into the record
  (e.g. `--content-file /Users/<u>/.ssh/id_ed25519`). In Parts A–D the caller is a scripted agent reviewed like code,
  so this is not exploitable now. In Part E the caller is a model, and a record can be committed as a golden.
- **Fix**: before Part E (FOGO-64) ships, canonicalize these paths and refuse (exit 1, recorded) anything outside
  the run root (the directory of the `FOGON_AGENT_CLI_STATE` file or an explicit `FOGON_AGENT_CLI_ROOT`), with one
  binary test per flag. The Part E design review will require it.

### N2: coverage artifacts committed by the PR

- **Where**: six `crates/fogon-host-runtime/default_*_*.profraw` files (2440 bytes each) added in `66cd415`.
- **Issue**: LLVM coverage profiles from a local run, unrelated to this crate; `.gitignore` does not ignore
  `*.profraw`. Not a secret (gitleaks clean), but build artifacts from an agent's machine do not belong in the
  repository.
- **Fix**: remove them from the PR (Developer); add `*.profraw` to `.gitignore` (DevOps owns the gate files).

### N3: `repo checkout --ref` is passed to git without a separator

- **Where**: `crates/fogon-agent-cli-emulator/src/multica.rs` `checkout`: `git checkout --quiet <ref>`.
- **Issue**: a `--ref` starting with `-` is read by `git checkout` as an option. The options reachable there do not
  run commands, so the impact is low (a confusing failure or an odd checkout).
- **Fix**: reject a `--ref` starting with `-` (exit 1), or verify it with `git rev-parse --verify --end-of-options`.

## Reflection

The design's N4 was written as "one binary test per flag in Part C" but stayed non-blocking, so the developer did
not pick it up: when a design finding must land in a specific part, the spec or that part's acceptance criteria have
to carry it, or it gets lost. Next time: either make it blocking at design time or ask the Architect to add an AC.
