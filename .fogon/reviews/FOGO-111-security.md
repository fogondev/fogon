# FOGO-111 security review (CISO)

PR #64, head `f0a9b0f7f96ff743a0a0f72212802a771daba3e9`. Threat model: `.fogon/reviews/FOGO-111-design.md`.
Result: **approved**, no blocking findings.

## Scanners (CI, `security` workflow run 47734416548, on `f0a9b0f`)

| Scanner | Outcome |
|---|---|
| gitleaks | pass |
| semgrep (`p/default`) | pass |
| trivy | pass |

Other required checks (run 47734416550): lint, test, coverage, deny, architecture all pass.

## Real-CLI check, done from source

The PR has no `## Demo`: the Developer's guard refuses `multica chat ... --help`. To get the security facts the demo
was meant to provide, I read the Multica CLI source at the exact commit the agents run (`multica version`:
`0.11.1 (commit: e1fe10d66)`), files `server/cmd/multica/cmd_chat.go`, `cmd_chat_wakeup.go`, `cmd_issue.go`
(`resolveTextFlag`) and `main.go`.

- **Leaves (scope 2, AC8).** `chat` has two subcommands, `history` and `thread`, and neither has its own. `chat wakeup`
  has exactly `create, list, get, update, cancel, finish, checkin`. All nine paths are leaves, so no extra
  refusal is needed. The catalog doc comment is correct.
- **Shorthands (AC6).** No `StringP`/`BoolP` flags on any of the nine. `--instruction-file` has no shorthand.
  `--instruction-stdin` is not defined on `chat wakeup`.
- **Flags (my N1).** `history`/`thread`: `--limit`, `--before` (paging cursor), `--output`. `thread [id]` takes a
  thread id from the current channel (the server scopes it to the current conversation, per the command text).
  `create`/`update`: `--title`, `--instruction`, `--instruction-file`, conditions (`--until-issue`, `--state`,
  `--status`, `--until-children-done`, `--stage`, `--until-pr`, `--until-run`, `--until-reply`, `--from`), timing
  (`--at`, `--after`, `--every`, `--expires-in`, `--expires-at`), `--output`. `checkin`: `--note`. None selects
  another session, chat, agent or workspace. The `--until-*` flags name issues, PRs or runs as *conditions to wait
  for*. They read state; they do not write to it. N1 is closed.
- **Root persistent flags:** `--server-url`, `--workspace-id`, `--profile` (all refused by the guard) and `--debug`
  (harmless).
- **Abbreviations (spec, my N5).** pflag does no prefix matching, and the CLI sets no flag normalization function.
  So `--instruction_file` or `--instruction-fil=` are unknown flags, not aliases. One caveat: the partial clone
  could not fetch every blob, so this grep is strong evidence rather than a full proof. A one-line demo on the real
  CLI would still be welcome (non-blocking, F2).
- **Wakeup volume (my N4).** The server caps a conversation at 10 active wakeups, `--every` at a minimum of 10m and
  expiry at a maximum of 168h. Injected text can cost a few runs, but it cannot flood. N4 is downgraded to no
  action.

## Diff review

- `guard/multica.rs`: the `--instruction-file` refusal scans every word and runs before the `allowed` return (N2
  satisfied). It triggers only when the first two words are `chat wakeup`. Any other shape fails closed:
  - a flag before `chat` gives an empty path, which is refused;
  - `chat --debug wakeup ...` gives the path `chat`, which is refused.
- Catalog: nine leaf entries. Grant: CoS header only. `the_real_headers_match_the_spec` expects them for the CoS only.
- Tests (`guard_multica_chat.rs`) cover AC3–AC7 through the guard binary: the CoS is allowed with `multica` and with
  `"$MULTICA_CLI_PATH"`, every other role is refused, overrides are refused before and after the path,
  `--allow-external-file` is refused, `--instruction-file` (space and `=`) is refused on all seven wakeup paths and
  `--instruction` is allowed, other `chat` words are refused, and the bypass forms are refused.
- No secrets, no new dependency, and the error messages leak nothing.

## Findings

**F1 (non-blocking): the `## Demo` is still missing.** The issue's acceptance asks for it ("the guard deciding each
new path for the CoS and for one other role"). The security facts are established above from source, so this does
not block security. It remains a human acceptance item: the Chief of Staff should get it captured before merge, or
the human should accept the tests plus this report instead.

**F2 (non-blocking): a direct abbreviation proof.** Running `multica version --server-ur=http://127.0.0.1:9` (allowed
for the Developer) on the real CLI would turn the source-level evidence into a direct proof. Worth adding to the
Demo.

**F3 (non-blocking, nit): weak expectation in a test.** `bypass_forms_are_refused_for_other_roles` checks the refusal
with an empty expected message, so any refusal passes. It is acceptable because the developer role has no `chat`
grant at all, but a specific message would make the test sharper.

**Carried over:** N3 (`issue wakeup create --instruction-file`, out of scope, optional consistency follow-up).

**After merge:** the human must reinstall the CoS role for the grant to take effect.
