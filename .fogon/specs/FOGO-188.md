# FOGO-188: a reviews-only commit after an approval does not move the approved head

Status: design. Issue: FOGO-188. ADR: `.fogon/adr/0020-reviews-only-commits-after-approved-head.md` (accepted; amends
the head rule of D76, recorded as D84). Contract: `.fogon/contracts/github.yaml` 1.2.0 (additive: `compareCommits`).
Builds on `.fogon/specs/FOGO-143.md` (the CI gate) and the Chief of Staff's The Pass.

## Problem

The CISO commits its report (`.fogon/reviews/<KEY>-security.md`) to the pull request's branch after its
`security_review` verdict. The `integration` verdict (written earlier, by the CI gate) and the Developer's handoff name
the commit before it, so every head check that follows fails: the CI gate on a re-entry (FOGO-155: 3rd rejection,
`blocked`; FOGO-187: rejection 1 for `8430c54` against `e793fc3`) and The Pass (FOGO-173, 178, 180, 181, 186: the
human had to confirm the extra commit only touched `.fogon/reviews/`).

The issue offered two options. Option 1 (the CISO commits first and names the head that includes it) cannot fix it:
the `integration` verdict is written before the CISO runs, so it would still name the old head (ADR 0020). This spec
implements option 2.

## Scope

- One rule, "the reviews-only rule" (below), written once in `fogon-core`'s domain.
- The CI gate applies it to the handoff's `head` against the pull request's head.
- The Pass (Chief of Staff, step 1) applies it to the `integration` verdict's `head` against the pull request's head,
  with one fixed `gh api` command.
- `Forge` gains a `compare` read; `fogon-github` and the `gh api` stand-in of `fogon-agent-cli-emulator` implement
  `compareCommits` (contract 1.2.0).
- Role and doc updates: Chief of Staff step 1, one sentence for the CISO, D84 in `docs/DESIGN.md` and a pointer from
  D76. FOGO-143's text about the head check is superseded by this spec (no edit to that spec needed).

The issue asks for this change in the gate and at The Pass, so the role-file edits under `roles/` are in scope (scope
rule: "only when the human asked for it in the issue").

## Non-goals

- No change to what a verdict means, to D19, or to who may write a verdict. The verdict's header format is unchanged.
- No new check at The Pass (for example comparing the CISO's verdict `head`): only the existing integration-head
  comparison changes.
- `gh pr update-branch` at The Pass (step 2) creates a merge commit that is not reviews-only. That case is unchanged.
- The desktop app's pass view (`fogon-core/src/pass`) shows verdict heads but does not compare them; unchanged.
- No change to where reports are written or to the CISO's order of work (it still posts the verdict, then commits the
  report).
- Accepting other docs-only paths (`docs/`, `.fogon/specs/`): only `.fogon/reviews/`, which no gate or build reads.

## The reviews-only rule

Inputs: an approved head `A` and a candidate head `P`, both 40 lowercase hex characters.

`P` stands for `A` when:

1. `P == A` (no GitHub read), or
2. GitHub's `compareCommits` for `A...P` returns `status: "ahead"` (`A` is an ancestor of `P`), its `files` is an
   array with fewer than 300 entries, and for every entry `filename` starts with `.fogon/reviews/` and
   `previous_filename`, when present, starts with `.fogon/reviews/`.

Anything else is a head mismatch, as today: `diverged`, `behind`, `identical` with different SHAs, a missing or
non-array `files`, 300 or more files (GitHub's cap: the list may be cut), any path outside the prefix (the prefix is
compared byte for byte, case-sensitive: `.fogon/Reviews/x.md`, `.fogon/reviewsx.md`, `x/.fogon/reviews/a.md` do not
match), a rename into the prefix from outside it, and a response that cannot be read whole or parsed (over the 8 MiB
read cap included). An `ahead` range with zero changed files (empty commits, such as a CI re-run commit) is accepted:
it changes nothing.

Only `filename`, `previous_filename` and the comparison's `status` are read. A file's `status`, `patch`, `commits`,
author and committer are never read: the rule is about the tree, not about who pushed.

Domain: a pure function in `fogon-core` (`workflow` context, next to `ci_gate::decide`), for example
`reviews_only(comparison: &Comparison) -> bool`, where `Comparison { status: String, files: Option<Vec<ChangedFile>> }`
and `ChangedFile { filename: String, previous_filename: Option<String> }`; the adapter maps "files absent or not an
array" to `None` and keeps every entry, so the function decides the 300 cap. The prefix is one constant
(`.fogon/reviews/`).

## Behavior of the CI gate

Changes to FOGO-143's "Polling GitHub", step 1 (the head check) and step 4 (check runs):

1. After `getPull`, if `head.sha` equals the handoff's `head`, nothing changes.
2. Otherwise the gate calls `Forge::compare(repo, handoff head, pull head)` and applies the rule. The result is kept
   for that pair during the evaluation: the compare is called again only when the pull request's head changes between
   polls.
   - Reviews-only: there is no head finding. The judged head becomes the pull request's head: `listCheckRuns` reads
     it, the criteria mapping (part A3) reads the job logs of its required checks, the "no CI run for <head>" finding
     names it, and the verdict's `head:` is it.
   - Not reviews-only: the head finding as today, with the reason added: "head mismatch: handed off <A>, pull request
     head is <P>, and <P> changes files outside .fogon/reviews/ or is not a later commit of <A>" (fix unchanged:
     "push, then hand off the pushed commit"). Both SHAs pass through `clean_name` as today.
3. A `gh` failure of the compare (GitHub unavailable) is handled like any other failed GitHub read: retried at the next
   poll; still failing at `max_wait` is a gate error to the Chief of Staff, never a rejection. A compare that answers
   404 (a SHA GitHub does not know) or a response that cannot be parsed or was cut is "not reviews-only", which gives
   the head finding.
4. The approved verdict's text replaces "head as handed off" with one line when the rule applied:
   "head <P> accepted: only .fogon/reviews/ changed since the handed-off <A> (D84)". The header gains no field.

Everything else in the gate (sources of checks, mergeability, children, D19 count, writes) is unchanged.

## Behavior at The Pass (Chief of Staff, `roles/chief-of-staff/ROLE.md`, step 1)

Today: "an approved `integration` verdict authored by the `ci-gate` agent ... whose `head` equals the pull request's
head now". New text (the Developer writes it in the role file; wording may be tightened, the command may not change):

> ... whose `head` equals the pull request's head now, or is an earlier commit of it with only `.fogon/reviews/`
> changed since (D84). When the two differ, run exactly
> `gh api "repos/<owner>/<repo>/compare/<verdict head>...<pr head>?per_page=1" --jq '<RULE>'`
> with both full 40-character SHAs; only the output `true` accepts the head. Any other output or an error is a head
> mismatch, handled as today.

with `<RULE>` exactly:

```
.status == "ahead" and (.files | type) == "array" and (.files | length) < 300 and all(.files[]; (.filename | startswith(".fogon/reviews/")) and ((.previous_filename // ".fogon/reviews/") | startswith(".fogon/reviews/")))
```

This is the same rule as the domain function. The expression was checked with `jq` on sample responses: reviews-only
`ahead` gives `true`; a code file, a rename from outside, `diverged`, missing `files` and a look-alike prefix give
`false`; an `ahead` range with no files gives `true`.

"CI must be green on the pull request's last commit" stays: required checks still have to pass on the reviews-only
commit.

## The CISO (`roles/ciso/ROLE.md`)

One sentence in `security_review` step 4: "Commit the report alone: that commit touches nothing outside
`.fogon/reviews/`, so the approved head still stands (D84)." The verdict's `head` stays the head reviewed. The design
report needs no sentence: it is committed before any head is approved.

## Docs

- `docs/DESIGN.md`: row D84 (Spanish, like every row): "Un head posterior vale como el aprobado cuando todos los
  commits después del aprobado solo tocan `.fogon/reviews/` (comparación de GitHub `ahead`, menos de 300 archivos,
  cada `filename` y `previous_filename` bajo ese prefijo). Aplica en la compuerta de CI y en The Pass. ADR 0020", with
  reason "El commit del reporte del CISO movía el head después de aprobar: FOGO-155 terminó bloqueado, FOGO-187 sumó
  un rechazo y en FOGO-173, 178, 180, 181 y 186 el humano tuvo que revisarlo a mano; el issue delega la elección al
  Architect". D76 gains "(excepción: D84)" after "que el head sea el que entregó el Developer".
- The issue asks for the pick to be recorded ("The Architect picks one and records it as a decision"), so the row is
  that record, not a silent change.

## Data model

No stored data. New types in `fogon-core` (domain): `Comparison`, `ChangedFile` as above. New port method:
`Forge::compare(&self, repo: &str, base: &str, head: &str) -> Result<Option<Comparison>, ForgeError>` (`None` for
404, which the gate treats as not reviews-only).

Adapter (`fogon-github`, `gh` backend): one call `gh api --method GET repos/<o>/<r>/compare/<A>...<P>?per_page=1`,
both SHAs checked against `^[0-9a-f]{40}$` before running `gh` (as `{sha}` today). `per_page=1` keeps `commits` to
one entry; GitHub lists the files of the whole comparison on the first page regardless. The contract's 8 MiB read cap
and 60 s limit apply; a cut or unparsable response maps to `Ok(Some(Comparison { files: None, .. }))` or another value
the rule rejects, never to an approval.

## Security (for the CISO's threat model)

- Inputs: `A` (from the handoff, written by the Developer, or from the `integration` verdict, written by the
  `ci-gate` agent and checked by author at The Pass); `P` (from GitHub's `getPull`); the compare response (GitHub, over
  the agents' `gh` session). SHAs are validated before they reach `gh`; the Pass command quotes the path.
- Trust boundary: anyone with push access to the branch (the Developer, the CISO, QA, DevOps, the human) can add a
  commit after an approval. The rule only accepts ranges whose net change is inside `.fogon/reviews/`. Nothing builds,
  tests, runs or configures CI from that directory (`ci.yml`, `desktop.yml`, `security.yml`, `mutants.yml`,
  `Makefile`, `scripts/`), so such a commit cannot change what was approved. Required checks still run and must pass
  on `P` (the gate judges `P`; The Pass requires CI green on the last commit; GitHub's rules require it to merge).
- Abuse cases:
  - Code hidden in a range that nets out (add code, then revert): the tree outside the prefix is identical to `A`'s,
    so the code under review is the same. Accepted by design.
  - Rename or move of a code file into `.fogon/reviews/`: `previous_filename` is outside the prefix, rejected.
  - Deleting a code file: its `filename` is outside the prefix, rejected.
  - History rewrite (force push so `A` is no longer an ancestor): `status` is `diverged`, rejected.
  - Forging a review report (someone edits `.fogon/reviews/<KEY>-security.md` after approval): accepted by the rule,
    as it would be at merge today. The report is a record for the human; no gate reads it; the authoritative verdict is
    the CISO's comment, checked by author. The Developer's write list (`roles/developer/ROLE.md`) does not deny
    `.fogon/reviews/**`; whether it should is outside this issue (noted for the CISO).
  - A gitlink (submodule entry) or symlink under `.fogon/reviews/`: no workflow checks out submodules for the build and
    nothing reads that directory; accepted.
  - Too many files to list (300 or more) or a cut response: rejected (fail closed).
- Secrets: none new. `gh` uses its own session; Fogón never reads the token (unchanged).
- Error text: the head finding prints both SHAs through `clean_name`; no response body is copied into errors.

## Acceptance criteria

- AC1. Domain: `reviews_only` is `true` for `status: ahead` with files all under `.fogon/reviews/` (one added report,
  one modified report, a rename inside the prefix) and for `ahead` with an empty `files` array. Test: unit tests in
  `fogon-core` (`ci_gate` domain tests).
- AC2. Domain: `reviews_only` is `false` for each of: a file outside the prefix next to a report; a rename whose
  `previous_filename` is outside the prefix; status `diverged`, `behind` and `identical`; `files` absent; 300 files all
  under the prefix; look-alike paths `.fogon/Reviews/a.md`, `.fogon/reviewsx.md`, `x/.fogon/reviews/a.md`,
  `.fogon/reviews` (no slash). Test: unit tests in `fogon-core`.
- AC3. Application: with handoff `head` A and pull request head P, a reviews-only comparison and every required check
  passing on P (none reported on A), the gate approves; it read check runs for P, not A; the verdict's `head:` is P and
  its text contains "head P accepted: only .fogon/reviews/ changed since the handed-off A (D84)"; the issue moves to
  `security_review`. Test: `ci_gate_tests.rs` with fakes.
- AC4. Application: with a non-reviews-only comparison (a code file changed), the gate rejects with the head finding
  naming both SHAs and the added reason; the D19 count goes up by one as for any rejection. Test: `ci_gate_tests.rs`.
- AC5. Application: when `P == A` the compare is never called (the fake counts calls), and behavior is FOGO-143's.
  Test: `ci_gate_tests.rs`.
- AC6. Application: a compare that fails with "github unavailable" is retried at the next poll and, still failing at
  `max_wait`, gives a gate error to the Chief of Staff (blocked, `fogon_resume_status` = `integration`), no rejection
  counted; a 404 compare gives the head finding. Test: `ci_gate_tests.rs`.
- AC7. Application: when the pull request's head moves during the wait from a reviews-only P1 to a P2 that changes
  code, the gate compares again and rejects with the head finding for P2; the same pair is compared once across polls.
  Test: `ci_gate_tests.rs`.
- AC8. Adapter: `fogon-github`'s `compare` runs `gh api --method GET repos/<o>/<r>/compare/<A>...<P>?per_page=1` as an
  argument vector, refuses a SHA that is not 40 lowercase hex characters before running `gh`, maps 404 to `None`,
  reads `status`, `files[].filename` and `files[].previous_filename`, and maps missing `files` to `None`. Test:
  `crates/fogon-github/tests/gh.rs` against the `gh api` stand-in.
- AC9. Emulator: `fogon-agent-cli-emulator`'s `gh api` serves `compareCommits` from its seeded state (status and file
  list per `A...P` pair), 404 for an unknown pair. Test: `crates/fogon-agent-cli-emulator/tests/binary.rs`.
- AC10. End to end: `fogon gate integration` against the emulators, seeded like FOGO-187 (handoff head A, pull request
  head P one reviews-only commit later, required checks passing on P), approves and moves the issue to
  `security_review`; seeded with P changing a `.rs` file, it rejects with the head finding. Test:
  `crates/fogon-cli/tests/gate.rs`.
- AC11. Role files: `roles/chief-of-staff/ROLE.md` step 1 contains the `gh api` command and the `<RULE>` expression of
  this spec byte for byte, and `roles/ciso/ROLE.md` contains the "Commit the report alone" sentence. Test: a role-text
  test next to the existing role tests (the ones that keep the Developer's and DevOps's write lists in sync) asserting
  both strings.
- AC12. Manual check for the human, before merge: on fogondev/fogon, the Pass command with
  `8430c547175cd58d8d73d2efed3dd8c65d19ca33...e793fc3a3d5241aee43297ab15e5f3b0cd00cc38` (FOGO-187: code, then the
  CISO report) prints `true`, and with
  `ecec86846cc349d499374877da7ef9957aba3a3f...e793fc3a3d5241aee43297ab15e5f3b0cd00cc38` (a range that includes code)
  prints `false`.
- AC13. Docs: `docs/DESIGN.md` has row D84 as in "Docs" and D76 points to it; the docs target of `make check` is
  green. Test: CI (docs target) plus review.

## Testing

- Unit (domain): AC1, AC2. Application with fakes of `Forge`, `GateIssues`, `Clock`: AC3 to AC7.
- Contract and adapter: AC8 (`fogon-github` against the stand-in), AC9 (the stand-in's own binary test).
- End to end, the binary as a user runs it: AC10.
- Role text: AC11. Manual: AC12. CI: AC13.
- Existing FOGO-143 tests for the head mismatch (its AC6) keep passing: their fixtures must give a comparison that is
  not reviews-only (or none), so they still reject.

## Parts and size

One pull request, one behavior (the reviews-only rule in both places). Size estimate: about 260 lines of production
code: domain function and types about 50, `Forge::compare` plus gate wiring (judged head, compare cache, verdict line,
finding text) about 90, `fogon-github` adapter about 50, emulator `compareCommits` about 50, role files and
`docs/DESIGN.md` about 20. No carried review findings. No new production dependency. No frontend part, no
infrastructure change (no CI or gate configuration file changes), so no sub-issues.
