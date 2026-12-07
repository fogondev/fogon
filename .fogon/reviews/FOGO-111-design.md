# FOGO-111 design review (CISO)

Spec: `.fogon/specs/FOGO-111.md` at `e30cc9a` on `fogon/FOGO-111`. No ADR, no contract (none needed: no dependency,
no HTTP endpoint).
Result: **approved**, no blocking findings. Five non-blocking findings; N1 and N5 will be checked at
`security_review`.

## Threat model

| | |
|---|---|
| Asset | The Multica workspace token held by the CLI; the CoS's conversation with the human; the CoS's future turns (prompt). |
| Actor | The CoS agent, whose prompt carries untrusted text (human chat messages, agent-written comments). Every argument is attacker-influenced. |
| Boundary | `fogon guard` between the agent's shell and the `multica` CLI. |
| New capability | Read the current chat (`chat history`, `chat thread`); schedule and manage wakeups that start a later CoS turn in the same chat (`chat wakeup *`). |

| Threat | Handled by | Verdict |
|---|---|---|
| Token sent to another server / workspace (`--server-url`, `--profile`, `--workspace-id`) | FOGO-79 override refusal, re-tested on `chat` paths (AC5) | covered |
| Abbreviated long options bypassing exact-match flag checks | Cobra/pflag does not abbreviate; proof required on CLI 0.11.1 (Demo 2), stop if it fails | covered |
| File exfiltration via the CLI reading a file and sending it to the server (`--instruction-file`, `--allow-external-file`) | Scope 4 refusal on `chat wakeup`; FOGO-79 refusal of `--allow-external-file` (AC5, AC6) | covered |
| Grant leaking to other roles | CoS header only; every other role refused per path (AC2, AC4) | covered |
| Non-leaf path letting a write subcommand through (the `issue pull-requests link` class) | Leaf check on the real CLI, refusal + test per extra subcommand word, drop if it writes outside the chat (scope 2, AC8) | covered |
| Guard bypass forms (quoted path, chains, pipes, env/assignment prefix) | FOGO-79 tests repeated on a `chat` path (AC7) | covered |
| A flag that points a `chat` command at another conversation, agent or issue | Spec asserts server-side scoping (FOGO-108) but only checks subcommands, not flags | N1 |
| Prompt injection through `--instruction` text into a later turn | Same trust as the CoS writing to itself; the later turn runs under the same guard | accepted |
| Wakeup flooding (injected text makes the CoS schedule many wakeups, each a paid run) | Not addressed | N4 (hygiene) |

## Findings

**N1 (non-blocking): flags that select another conversation.** Scope 2 checks each path's subcommands, but not its
flags. If `--help` on 0.11.1 shows a flag that selects a session, chat, agent or task other than the current one
(for example `--session`, `--chat-id`, `--task-id`), the claim "acts on the current conversation only" no longer
rests on the CLI's shape alone. Expected: the Developer lists every flag of the nine paths from the Demo `--help`
output in the PR description; any flag that selects another conversation is refused by the guard with a test, or
the path is dropped, as scope 2 does for subcommands. I will check this at `security_review`.

**N2 (non-blocking): where the `--instruction-file` check looks.** The refusal must scan every word of `args`, not
only the words after the path, and must run before the `allowed` early return (as the override checks do). A word
after `--` may also be refused; failing closed there costs nothing.

**N3 (non-blocking, decision on the Architect's note): `issue wakeup create --instruction-file` stays out of
scope.** The CoS already has `read: ["**"]` and can post any file it reads with `issue comment add`, and the CLI
confines file options to the working directory unless `--allow-external-file`, which is refused. So the option adds
no reach the CoS does not already have. Making the rule uniform across `issue wakeup` and `chat wakeup` is worth a
small follow-up for consistency, not a reason to widen this issue.

**N4 (non-blocking): wakeup volume.** Injected text can make the CoS schedule many wakeups, each a paid run later.
Follow-up for the CoS role text (not this issue): check `chat wakeup list` before creating one, one wakeup per thing
promised to the human.

**N5 (non-blocking): one more line of proof in the Demo.** Next to `multica version --server-ur=...`, add
`multica chat wakeup create --instruction-fil=x ...` (or any call with a truncated `--instruction-file`) failing as
an unknown flag, run by whoever captures the `chat --help` output. It proves the exact-match rule for the new flag
too.

## Acceptance criteria check

Security-relevant criteria are present: AC4 (other roles refused), AC5 (overrides and external files), AC6
(`--instruction-file` and its shorthand), AC7 (bypass forms), AC8 (non-leaf words), Demo 1–3 on the real CLI. The
handoff to the human must say the CoS role has to be reinstalled for the grant to take effect (spec, Data model).
