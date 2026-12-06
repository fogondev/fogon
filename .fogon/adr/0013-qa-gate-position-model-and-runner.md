# ADR 0013: QA role — where its gate sits, which model it uses, and how it runs what was built

Status: accepted (the human, 2026-12-06: decision 1 A, decision 2 C, decision 3 C)
Date: 2026-12-06
Issue: FOGO-74 (spec: `.fogon/specs/FOGO-74.md`)
Deciders: the human. The gate order changes the brigade workflow (D31, D53); running Developer-built code from an agent
is the policy question the human kept open when they rejected a `make demo` target (FOGO-45 security review); the model
is a recurring cost. The Architect recommends; the Chief of Staff presents the options.

## Context

D53 adds a sixth role, QA, that checks delivered work the way a human QA would: every acceptance criterion against real
behavior, on the machine where it will run (macOS, the agents' user, a real terminal), against the D48 emulators, with
evidence. This week the gates missed four problems a human found by hand (FOGO-35 macOS hang, FOGO-50 stdin deadlock in
a real terminal, FOGO-51 `init` ending in a doctor `FAIL`, FOGO-61 committed `.profraw` files), and every `demo.sh` had
to be run by the human because no role policy can run it.

Facts that constrain the options:

- The guard refuses any command whose first word contains `/` (`command path not allowed`), any command not in the
  role's list, `env` (so no `env -i`), command substitution and unknown variable expansions. A role can run
  `cargo run`, but it cannot run `target/debug/fogon`, `examples/demo.sh` or `script`, and it cannot clear its own
  environment.
- An agent's shell may hold `MULTICA_*` variables. FOGO-31 decision 7 made every demo fail closed for that reason:
  cleared environment, temporary `HOME`, loopback-only emulator URL.
- Developer-built code already runs on the agents' machine today: the Developer and DevOps run `cargo test` and
  `make check`, which run `build.rs` and every test of the branch as the agents' user.
- No provider model is configurable per agent today: `factory.yaml` has no `model` key and sync does not send one to
  Multica. Per-role models are planned for after the MVP (D52, step 2).
- Workspace rules: `unsafe_code = "forbid"`; new production dependencies are the human's choice (D39).

## Decision 1: where the QA gate sits

### Option A (recommended): `integration -> qa -> security_review`

QA tests what DevOps integrated; the CISO then reviews the diff that passed QA.

- Pros: the CISO reviews code that already works, so a QA rejection does not waste a security review; a fix QA asks
  for goes through the CISO before the human sees it; matches the order a human team uses (test, then sign off).
- Cons: a security problem found late (by the CISO) means QA runs again after the fix, because the loop goes back
  through `in_dev -> integration -> qa`.

### Option B: `security_review -> qa -> ready_for_human`

- Pros: QA is the last check before the human, closest to what the human will run.
- Cons: every QA rejection invalidates the CISO's review (the fix is a new diff), so the CISO runs twice for every QA
  finding; the security review happens on code that may not work.

## Decision 2: the model QA runs on

Cost estimate (assumptions, same basis as ADR 0011: default price table, API list prices of 2026-12-06). A QA pass on
this repo is larger than a typical role turn: two builds (base and head; wall time, not tokens), criteria checks,
before/after runs and a bounded exploratory budget, about 40–70 tool calls, roughly **2.5–4M tokens per pass**. A
rejection adds a second pass after the fix. With the subscription login (D32) there is no bill; the same tokens use the
plan's usage limits.

| Unit | Opus 5.5 | Sonnet 5.5 | Wall time |
| --- | --- | --- | --- |
| One QA pass | ~$3–5 | ~$1.5–2.5 | 20–40 min |
| One feature with one QA rejection (2 passes) | ~$6–10 | ~$3–5 | 40–80 min |

### Option A (recommended): the provider default, like every other role

- Pros: no code; the same model judges as the roles whose work it checks; exploratory testing and judging "is this
  what the user will live" are where the stronger model pays off.
- Cons: the most expensive option; no way to lower it until D52 adds per-role models.

### Option B: Sonnet 5.5 for QA, through a new per-agent `model` key

- Pros: about half the cost per pass.
- Cons: pulls part of D52 forward: a `model` key in `factory.yaml`, sync sending it to Multica (the Multica agent API
  must be checked for a model field and the contract updated), about 200 more lines and one more sub-issue; a weaker
  judge at the gate that exists precisely because the other gates missed things.

### Option C: decide later from data

Start with A, and after the first 10 QA passes compare `fogon stats` (tokens per gate, rejections) to decide whether
B is worth it. Recommended together with A.

## Decision 3: how QA runs binaries and demos without a policy bypass

### Option A: allow committed scripts under `examples/`

The guard lets QA run `examples/**/*.sh` by path.

- Pros: smallest change; reuses `demo.sh`.
- Cons: a script is arbitrary shell written by the Developer in the same pull request QA is testing, run outside the
  guard's per-command checks. This is the bypass the human already rejected as `make demo`. Not recommended.

### Option B: allow binaries built by `cargo` in the checkout, and `script` for a terminal

The guard accepts, for the QA role only, a first word that resolves to an executable under `<checkout>/target/debug/`
whose name is a `[[bin]]` of the workspace, and `script` when the command it wraps passes the same checks.

- Pros: no new subcommand; about 150 lines of guard code; QA composes every command itself.
- Cons: QA cannot clear its environment (`env` is forbidden by design), so a built `fogon` inherits any `MULTICA_*`
  variable and could reach the real Multica, which FOGO-31 decision 7 forbids; nothing proves the binary was built
  from the reviewed commit; evidence (command, exit code, stdout, stderr) is whatever QA pastes, not captured;
  `script` has different flags on macOS and Linux, and wrapping commands is the kind of indirection the guard
  otherwise refuses.

### Option C (recommended): a trusted runner, `fogon qa run`, with declarative scenarios

The installed `fogon` (put on the machine by the human, like the guard, so a pull request cannot change it) gets a
`qa run` subcommand. QA writes scenarios as YAML: which workspace binary to run, its arguments, stdin lines, whether it
needs a terminal, when to send Ctrl-C, the timeout, and optional expectations. The runner:

1. refuses a checkout whose `HEAD` is not the commit given, or whose tree has changes; builds it with
   `cargo build --locked --bins` and accepts as programs only the executables that build reported;
2. starts the D48 emulators from the same build on loopback, with seeds from the checkout;
3. runs every step with a cleared environment (only `PATH`, a temporary `HOME` and the variables the scenario sets,
   whose values are literals or emulator placeholders, never read from the caller), in a fresh temporary directory,
   under a pseudo-terminal when asked (through the system `script`, so no new dependency), with a timeout;
4. writes the evidence itself: command, exit code, duration, stdout, stderr or the terminal transcript, with paths and
   ports normalized; optionally runs the same scenario on a base checkout and writes the difference.

The guard gains one narrow rule: a role whose `commands` lists the entry `fogon qa` may run `fogon qa ...` and no other
`fogon` subcommand.

- Pros: the environment isolation and the loopback-only rule are enforced by trusted code, not by QA's discipline;
  the program run is provably the one built from the reviewed commit; evidence is captured, not claimed; scenarios
  are data, so a Developer-authored scenario can only run workspace binaries with arguments; the same runner can
  produce the D48 `## Demo` transcript, which ends the human running `demo.sh` by hand; no new production dependency.
- Cons: the most code (about 1,000 lines, split in two pull requests); the runner needs the human to install a new
  `fogon` before the QA gate goes live; the first version builds Cargo workspaces only (other stacks are a follow-up);
  the built binary still runs as the agents' user without a network sandbox, which is the same exposure as `cargo test`
  today (see the spec's security section).

### Not considered further: a Docker container (D55)

It isolates better, but runs Linux: it would have missed FOGO-35 (macOS) and FOGO-50 (a real macOS terminal), which
are the reason for D53.

## Recommendation

Decision 1 option A, decision 2 options A and C, decision 3 option C.

## Decision

The human chose, on FOGO-74 (2026-12-06):

1. **Option A:** the gate order is `integration -> qa -> security_review`, with `qa` rejecting back to `in_dev`.
2. **Option C:** QA starts on the provider's default model, like every other role. After the first 10 QA passes,
   the human decides on Sonnet 5.5 using `fogon stats`. Per-role model configuration is item 2 of D52 (provider and
   model per role in `factory.yaml`, with Fogón shipping a default set) and is **not** built in FOGO-74.
3. **Option C:** a trusted runner, `fogon qa run`, in the installed `fogon`. It runs declarative YAML scenarios with
   no shell, builds the exact reviewed commit, uses a temporary `HOME`, loopback-only emulators and a real
   pseudo-terminal, and captures its own evidence. The guard allows `fogon qa` and no other `fogon` subcommand.

The assumptions of the spec stand: QA writes only to `.fogon/reviews/**` and `.fogon/tmp/**`; infrastructure tasks
skip QA; `fogon sync` stops with a hint when a project's team has no `qa` agent. The first scenarios are the failures
found by hand in a pseudo-terminal on PRs #27, #40 and #46 (spec, "First scenarios").

## Consequences

- The workflow gains a `qa` status between `integration` and `security_review`. Every project's team needs exactly one
  agent with role `qa`; `fogon sync` refuses the workflow until `factory.yaml` has one, and says so.
- DevOps hands off to QA instead of the CISO; QA hands off to the CISO or rejects to the Developer; the CISO reads the QA
  report in its security review; the Chief of Staff shows the QA report at The Pass. Infrastructure tasks skip QA.
- The human installs the new `fogon`, then runs `fogon permissions install` and `fogon sync --apply` to turn the gate on.
- Cost per feature grows by about $3–5 per QA pass at Opus prices (usage limits with the subscription).
