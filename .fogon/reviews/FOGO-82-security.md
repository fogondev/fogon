# FOGO-82 security review (CISO): E3b-1, hardening of the real-run core and container preflight

- Gate: `security_review`
- PR: #54 (`fogon/FOGO-82` → `develop`), head `1a4dbc7`. The code is in `7cd0cbb`.
- Threat model: `.fogon/reviews/FOGO-82-design.md` (approved, D1–D6).
- Result: **approved**. Zero blocking findings, three non-blocking.

## Scanners (CI, `security` workflow run 47698798264, head `1a4dbc7`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146237828396 | pass |
| semgrep (`p/default`) | 146237827968 | pass |
| trivy | 146237828288 | pass |

Other required checks (run 47698798280): architecture, coverage, deny, lint and test all pass. No scanner reported
anything high or critical, so there are no false positives to explain.

## Dependencies

`Cargo.toml` and `Cargo.lock` do not change. The `/bin/kill` path keeps D1's rule: no `unsafe` and no new crate.

## Review against the threat model

| Item | Where | Verdict |
| --- | --- | --- |
| S1 kill escalation, D1 | `real.rs` `Watchdog::watch`; `fogon-docker` `stream` and `stop_client` | OK. `docker kill` is retried every `retry` until `run` returns. After `grace` the client gets SIGTERM through `/bin/kill` (absolute path, empty environment); after `kill_after`, SIGKILL through `Child::kill`, then one last `docker kill`. The `Child` sits behind a lock that `stop_client` and the `try_wait` poll share, and `stop_client` signals only while `try_wait` says the child is unreaped, so the pid cannot be reused. The stream callback only sends on a channel, so the stream never blocks on a kill. Dropping the sender ends the watchdog. The intervals are injectable (`StopTiming`). |
| S2 bounded id set | `stream.rs` `TurnMeter::feed` | OK. An id over 128 bytes counts as unparsed and is never inserted. A new id past 100,000 sets `too_many_ids` and goes in as `oversize`, so the outcome is `crashed`. The new running sum adds only `after - before`, and each field keeps its maximum, so the total never goes down (N20 still holds). An overflow saturates to `u64::MAX`, which fails closed against the cap. |
| S3 saturating plan | `real.rs` `run_real` | OK. The estimate is a fold with `saturating_add`. The sum runs over the planned list, so repeats are included. |
| S5 `check` limits | `check.rs` | OK. `EVAL_TOKEN_CAP` and `EVAL_MAX_TIMEOUT_SECONDS` are `const`, with no override. |
| S4 `Inputs.image`, D2 | `record.rs`, `real.rs` `plan`, `compare.rs` | Mostly OK. The field is dedicated and documented as the content id, and `compare` refuses records from different images. See **S-1**: the core does not itself refuse a record whose `image` is missing. |
| S5 disk poll | `Watchdog::watch` | OK. While no stop has been decided, the watchdog polls `run_root_bytes` every `poll` and kills a silent container that is over 2 GiB, with outcome `crashed`. |
| R1 mount types, D3 | `preflight.rs` `wrong_mount`, `parse_mountinfo` | OK for `/tmp` and `/dev`'s own mounts (type and root `/`). The socket scan now covers `/dev` and `/tmp`. See **S-2** for `/proc` and the other mounts under `/dev`. |
| R2 run-root characters | `container.rs` `ContainerSpec::new` | OK. `,`, `"`, `=` and control characters are refused before any argv is built. |
| R3 OS user | `container.rs` `refuse_agent_context` | OK. `None` gives `cannot tell the OS user`. |
| AC 68 `CapBnd`, `docker-init`, `docker0`, interface count, D4 | `preflight.rs`, `eval_setup.rs` | OK. A `/proc/self/status` that cannot be read is treated as `cap_bnd = MAX`, an unreadable `/sys/class/net` counts as three interfaces, and a missing `/proc/1/comm` is a finding. All three fail closed. Tunnel devices are allowed by name only, a deviation the PR states (**S-3**). |
| AC 69 variables, D5 | `preflight.rs` | OK. Any `ANTHROPIC_*` is a finding, plus the `CLAUDE_CODE_USE_{BEDROCK,VERTEX,FOUNDRY}` switches, the proxy variables in both cases, `NODE_EXTRA_CA_CERTS` and `NODE_OPTIONS`. Findings name the variable, never its value. The switch list matches the `claude --help` read recorded in the PR (2.1.332). |
| No entry point | `fogon-cli` | OK. `run_real` and `StopTiming` are not reachable from `fogon-cli`. |
| Secrets, error messages | the whole diff | OK. No value is logged or formatted. The token still reaches only the `docker` client's environment. |

## Blocking findings

None.

## Non-blocking findings

### S-1: the core does not refuse a reused record whose `image` is missing

- **Where:** `crates/fogon-core/src/evals/application/real.rs:350` (`r.case == case.id && r.inputs == expected`).
- **Issue:** E3 says "a record without it is never reused". Reuse matches by `Inputs` equality. If a workspace's
  `expected_inputs` returns `image: None`, an old record with `image: None` is equal and gets reused. AC 73's test
  only uses a fake workspace that returns `Some`. Today nothing reaches `run_real`, and the trait doc requires the
  content id, so this cannot happen yet. It becomes possible in E3b-2, which adds the real workspace.
- **Fix (FOGO-83, required there):**
  - Add `&& r.inputs.image.is_some()` to the reuse filter, or have `plan` refuse an `expected_inputs` without
    `image`.
  - Add one core test where the workspace returns `image: None` and a record with `image: None` is not reused.

### S-2: `/proc` mounts, and `/dev` mounts other than the engine's own, are not checked by root

- **Where:** `preflight.rs` `wrong_mount`. `/proc*` accepts any `tmpfs`; `/dev/*` other than `/dev`, `/dev/shm`,
  `/dev/pts` and `/dev/mqueue` accepts any `tmpfs` whatever its root.
- **Issue:** `-v /run/user/<uid>:/proc/x` (a host tmpfs) passes the mount check. The socket scan covers `/dev` but
  not `/proc`. This is defense in depth only: AC 60 and AC 67 keep any extra mount out of the argv.
- **Fix (FOGO-83 or FOGO-84):** for `tmpfs` under `/proc` and `/dev`, require root `/`, or the masking roots that the
  real `mountinfo` shows (such as `/null`). Add one unit test with a fake `mountinfo`.

### S-3: tunnel devices are allowed by name only

- **Where:** `preflight.rs` `TUNNEL_DEVICES`.
- **Issue:** D4 asked to allow these devices only when they are down and have no address. The PR allows them by
  name, because the state check needs netlink. An attacker who controls the engine flags cannot choose the name of a
  host interface, so the residual risk is low. Accepted.
- **Fix:** none required. If a later part already reads interface state, add the check there.

## For the human (`ready_for_human`), not run by any agent

- The guard blocks `FOGON_TEST_DOCKER=1` on agent command lines, so run the opt-in AC 68 and 69 tests on Colima
  (`FOGON_TEST_DOCKER=1 FOGON_TEST_IMAGE=fogon-eval:<tag> cargo test -p fogon-cli --test eval_setup`) and paste the
  output into the PR. The Developer's manual runs, in the PR body, show `preflight: ok` under E12's flags and exit 3
  under each widening flag.

## Reflection

What D1 bought: the escalation was built without `unsafe` or a new dependency, and with a pid-reuse guard. The
weak spot was the same in the design and in this code: a control stated as "never" (no reuse without an image)
that is carried by a trait's doc instead of a check in the core. Next time, for every "never" in the spec, look for
the line of core code that enforces it, not only a test that exercises it with a well-behaved fake.
