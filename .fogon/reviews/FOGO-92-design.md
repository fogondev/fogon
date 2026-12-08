# FOGO-92 design review (pass 1): rejected

Gate: design_review. Reviewer: CISO. Date: 2026-12-08.

## What was reviewed

The handoff names `.fogon/specs/FOGO-92.md` on `fogon/FOGO-92` at commit `cc9aaab`, plus updated `fogond.yaml`,
`multica.yaml` 1.6.0 and `multica-emulator.yaml` 1.5.0.

What the remote actually has (`git ls-remote origin fogon/FOGO-92`): `5776c55`, the merge of PR #107 on `develop`.
Commit `cc9aaab` is not on the remote, and no branch carries `.fogon/specs/FOGO-92.md`. The contracts on the branch do
not have `listTaskMessages`, `TaskRun.work_dir` or `task_messages`. So none of the artifacts the handoff lists were
there to review.

Context I read instead: FOGO-85's spec, "4. The line", AC29 to AC32 (branch `fogon/FOGO-85`, `b54e275`), and the
decisions in the Architect's handoff comment.

## Blocking findings

### F1. The spec and contract changes are not on the branch

- Where: `fogon/FOGO-92` on origin (`5776c55`). It should be at `cc9aaab` or a later commit.
- Impact: there is nothing to threat-model. FOGO-85's section 4 is stale, since the handoff says the new spec replaces it
  (the scrub-per-piece rule, the `work_dir` source, the `failed` re-emit and the new bounds). Approving would send the
  Developer to an issue whose spec does not exist.
- Fix: push the spec and the three contract changes to `fogon/FOGO-92` (`git push origin fogon/FOGO-92`), check
  them with `git ls-remote`, and hand the issue back.

## Early notes on the handoff's decisions (for pass 2; not verdicts yet)

These come from the handoff text only. I will check each one against the pushed spec.

- N1. **Secrets split by `/` get past both checks.** A path is shown when every segment is left unchanged by `scrub`,
  and the final line is scrubbed per `/`-separated piece. A 40-character secret that contains `/` (for example an
  AWS-style secret key, or base64) splits into pieces shorter than 24 characters. Each piece passes, so
  `Read wJalrXUtnFEMI/K7MDENG/bPxRfiCY...` would be shown. The old whole-line scrub caught this. Expected: the spec
  closes this, for example with an extra check on the joined path with `/` removed, or a per-segment length or entropy
  bound. AC30's property test should also embed the fixture secret with `/` inside it, in a path slot.
- N2. **The "only `/` comes from a path" claim needs a test.** Per-piece scrub is safe only if no other template slot
  can hold a `/`. That holds today: program allow-list, `[a-z0-9_-]` for MCP names, `[A-Za-z]` for tool names. Expected:
  the spec states this as an invariant, and a test checks that only the path slot can produce `/`.
- N3. **"Resolves outside" must be lexical.** Containment has to be decided by normalizing the string, with no
  filesystem access (no `canonicalize` and no following symlinks). An agent-supplied path must never make fogond
  touch the disk. That would leak whether files exist, and it is a race (TOCTOU).
- N4. **Degenerate work directories count as unknown.** If `work_dir` is empty, relative, not normalized, or equal to `/`
  or a home directory, it must be treated as unknown. Otherwise, with `/` as the work directory, every absolute path
  is "inside". Expected: an AC case for each of these.
- N5. **The bounds need an eviction rule and the cap needs to stream.** For the 50 open calls per run, the spec must say
  what is evicted and what happens when a result arrives for an evicted call (expected: no line, no error). The 32 MiB
  cap must stop the read while streaming, not after the whole body is buffered. I will check both at
  security_review, against the code.
- N6. **Unverified upstream operation.** AC29a (confirm `listTaskMessages` against Multica's source, then stop and
  return if it differs) is the right control. Keep it as the Developer's first step. The emulator's fake secrets must
  be built with `concat!` (the human's note).

## Carried findings

- CISO N4 from FOGO-85 (path containment): the handoff says it is counted in C5. I will check it in the pushed spec
  (AC29 containment cases) at pass 2.

## Scanners

Not applicable at design_review.
