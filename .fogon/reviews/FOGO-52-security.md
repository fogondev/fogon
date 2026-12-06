# FOGO-52 security review (CISO)

Gate: `security_review`. Pull request #46 (`fogon/FOGO-52` -> `develop`), head `2146718`. Reviewed against the
threat model in `.fogon/reviews/FOGO-47-design.md` (T6, T7, N5) and the "Security (for the CISO)" section of
`.fogon/specs/FOGO-47.md` (trust boundary 4).

**Result: rejected.** One blocking finding, three non-blocking.

## Scanners (CI, `security` workflow)

Run `47674411211`, head `21467184`, conclusion `success`:

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146160752907 | pass |
| semgrep (`p/default`) | 146160752615 | pass |
| trivy | 146160753239 | pass |

No high or critical result to explain. The `ci` run `47674411113` (lint, test, coverage, deny, architecture) is
green too.

## Review against the threat model

| # | Threat | What the diff does | Verdict |
| --- | --- | --- | --- |
| T6 | Untrusted local repo (`--project`) | `git -C <path> rev-parse --show-cdup` and `git -C <path> remote get-url origin`, through `Command` (no shell), stdin and stderr null, no secret in args or env. Neither subcommand runs hooks or `core.fsmonitor`. `-C` takes the path as its value, so a path starting with `-` is not an option. | ok |
| T6 | Untrusted `origin` text | `derive_project` checks it with `check_repo_url` (https only, no userinfo, no control characters or whitespace, no query/fragment); the name is validated as a `Name`; the URL reaches `factory.yaml` only through `render_factory` and is re-validated by `load_factory` | ok, except **B1** (error text) |
| T7 | Probing agent CLIs | `CliProbe` uses `is_file()` (a stat) on `.credentials.json` / `auth.json` and only the non-emptiness of `CLAUDE_CODE_OAUTH_TOKEN`; no content is read and no CLI is run (stub-marker tests in the adapter and the binary) | ok (see S2) |
| T5 | YAML injection | Project name, URL and `memory.repo` all go through `render_factory` + `load_factory`; the interactive project name is parsed as a `Name` | ok |
| — | Order of operations | `--project` clones are checked before the token is stored, before any request and before any write (criterion 23 test asserts empty store, zero requests, no file) | ok |
| — | `fogon init project` offer | Reuses `init_project::run` with its own plan and confirmation (`yes: false`), so its symlink protections (N2) apply unchanged | ok |
| — | New dependencies | None: `Cargo.lock` and every `Cargo.toml` unchanged | ok |

## Findings

### B1 (blocking): the rejected `origin` URL is printed with its credentials

- **Where:** `crates/fogon-core/src/factory/application/init_projects.rs`, `derive_project` (`ProjectError::BadUrl { url:
  quote(url), .. }`), printed by `crates/fogon-cli/src/init.rs` `add_project` (`{shown}: {error}`).
- **Impact:** a clone whose `origin` embeds a credential is a common setup: `https://<PAT>@github.com/acme/web`,
  `https://x-access-token:<token>@github.com/...`, and GitLab CI's own clones, `https://gitlab-ci-token:<job
  token>@gitlab.com/...`. `check_repo_url` correctly refuses them ("must not have user info"), but the error message
  quotes the whole URL, so the token goes to stderr, the terminal scrollback and, in the non-interactive path
  (`--project` in CI), the job log. `quote` truncates at 64 characters, which still shows a full GitHub PAT
  (`https://ghp_<36>@github.com` is 59 characters). The credential printed is exactly the one that made the check
  fail.
- **Expected fix:** never print the userinfo of an untrusted URL. In `derive_project` (or in a small helper next to
  `check_repo_url`, reusable by `adopt`), replace everything between `://` and the last `@` of the host part with
  `***` before quoting (`https://***@github.com/acme/web`). Add a test in criterion 23's binary test: a clone whose
  `origin` is `https://<distinctive token>@github.com/acme/web` exits 2 with `must not have user info`, and the token
  appears in neither stdout nor stderr. A unit test in `fogon-core` for the redaction.

### S1 (non-blocking, N5 not done): the agent CLI token leak test

The design review asked AC 24 to set `CLAUDE_CODE_OAUTH_TOKEN` to a distinctive value and assert it appears in no
output and no file under `HOME`. The binary test sets it to `"x"` and checks no leak. The code reads only its
non-emptiness, so there is no leak today; the test keeps it that way. Expected: use a distinctive value and assert
its absence from stdout, stderr and `factory.yaml`, as the Multica token test does. Worth doing in the same fix.

### S2 (hygiene): `git` and the CLIs are found through `PATH`

`git_origin` runs `git` through `PATH`, like `hostname` (S4 of FOGO-51). Only a same-user attacker can plant it, and
it receives no secret, so the impact is low. No change asked; recorded for consistency.

### S3 (hygiene): an invalid interactive `memory.repo` answer is caught late

The interactive answer to "Repository of the factory memory" is only validated by `load_factory` after every other
question, where it ends `init` with an error. Not a security issue (the value never reaches the file unchecked);
checking it with `check_repo_url` at the prompt and asking again would be kinder.

## Not verified

The interactive path in a real pseudo-terminal (`script`), as the Developer reported. My role cannot run it either;
the human should run `fogon init` under `script` once before merging, as requested on the issue.
