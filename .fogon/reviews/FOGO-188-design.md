# FOGO-188 design review (CISO)

Reviewed: branch `fogon/FOGO-188` at `d8735e0` (spec `.fogon/specs/FOGO-188.md`, ADR 0020, `github.yaml` 1.2.0).
Result: **approved**, no blocking findings, five non-blocking notes (N1 to N5) to be checked at `security_review`.

## Threat model

- **Asset:** the binding between an approval (the CI gate's `integration` verdict, the CISO's verdicts) and the code
  that gets merged. Today strict SHA equality; after D84, equality or "only `.fogon/reviews/` changed since".
- **Inputs:** `A` (handoff head written by the Developer, or the `integration` verdict head written by `ci-gate` and
  checked by author at The Pass); `P` (GitHub `getPull` / `gh pr view`); the compare response (GitHub, over the
  agents' `gh` session). The agents cannot forge GitHub's compare: `status` and `files` are computed by GitHub from
  the pushed objects.
- **Trust boundary:** anyone with push access to the branch can add commits after an approval. The rule only widens
  acceptance to ranges whose net tree change is under `.fogon/reviews/`.
- **Data stored / secrets:** none new. `gh` keeps its own session.

## Abuse cases checked

| Case | Handled by | Result |
|---|---|---|
| Code change after approval | path outside prefix | rejected (AC2, AC4, AC10) |
| Rename/move of a code file into `.fogon/reviews/` | `previous_filename` check | rejected (AC2) |
| Delete a code file | `filename` outside prefix | rejected |
| Force push / history rewrite | `status` must be `ahead` | rejected (AC2) |
| Look-alike prefix (`.fogon/Reviews/`, `.fogon/reviewsx.md`, `x/.fogon/reviews/`, no slash) | byte prefix incl. `/` | rejected (AC2) |
| `..` path segments | git tree entries cannot be `.`/`..` (GitHub fsck on push), so `filename` is a canonical path | not reachable |
| Truncated list (>= 300 files), missing `files`, 404, unparsable/cut body | fail closed | rejected (AC2, AC6, AC8; see N3) |
| Add code then revert inside the range | net tree outside prefix equals `A`'s | accepted by design: the reviewed code is the merged code |
| Required checks skipped on `P` | `ci.yml` has no path filter; gate judges checks on `P`; The Pass requires CI green on the last commit; branch rules require it to merge | covered (AC3) |
| A CI config/ignore file planted under `.fogon/reviews/` to relax a scanner or linter (`.gitleaksignore`, `.semgrepignore`, `.trivyignore`, `deny.toml`, `_typos.toml`, `clippy.toml`, `rustfmt.toml`) | these are read from the repo root or from ancestors of the file or crate being checked, never from a sibling subdirectory | no effect today; see N2 |
| Forged report after approval | the authoritative verdict is the comment, checked by author; no gate reads the report | accepted; see N1 |
| Shell injection in The Pass command | `A` comes from the author-checked `ci-gate` verdict (`clean_name`), `P` from GitHub | low; see N4 |

The CI gate stays deterministic: one GitHub read, a pure domain function, no LLM. Option 1 would not fix the
`integration` head (it is written before the CISO runs), so the choice of option 2 is sound from a security view as
well: it keeps approvals naming the code they judged.

## Non-blocking findings

- **N1 (Developer can write `.fogon/reviews/**`).** Pre-existing and not created by this change: the Developer can
  already put any `.fogon/reviews/` change into the commit it hands off. The one input any role reads from that
  directory is my own design report, which I read at `security_review`. Not deferred to an issue. For `security_review`
  I will read the design report from my own commit (`git show <design-review commit>:.fogon/reviews/<KEY>-design.md`),
  not from the PR head. Whether the Developer's write list should deny `.fogon/reviews/**` is a guard question for the
  Chief of Staff and the human, not for this spec.
- **N2 (keep `.fogon/reviews/` inert).** The QA runner already treats `Cargo.toml`, `build.rs`,
  `rust-toolchain(.toml)` and `.cargo/` under `.fogon/` as things Cargo or rustup act on
  (`fogon-core` `qa::domain::provenance::buildable_under_fogon`). Nothing runs Cargo with a working directory under
  `.fogon/reviews/` today, so the rule is safe. Cheap hardening: have `reviews_only` also return `false` when
  `buildable_under_fogon` matches a `filename` in the range, and add the same names to the domain tests. The Pass
  expression may stay as written (it fails toward a human question, not toward a merge of code).
- **N3 (test the "cut or unparsable" path).** The spec requires that a response over the 8 MiB cap or that does not
  parse is never reviews-only, and that an entry without `filename` is not dropped, but no AC tests it. Add both to
  AC8 (stand-in serving a truncated body, and a `files` entry without `filename`). I check it at `security_review`.
- **N4 (validate SHAs at The Pass).** The role text should tell the Chief of Staff to take `<pr head>` from
  `gh pr view <pr> --json headRefOid` and to run the command only if both values match `^[0-9a-f]{40}$`; anything
  else is a head mismatch.
- **N5 (`gh api` and the guard).** The guard denies `gh api` for every role unless the policy is open (D83, inside
  the microVM, GET only). The Pass command is a GET without `-f/-F/--input`, so it passes there. On a host install
  it is blocked, which fails closed (head mismatch, a human question as today). The spec should say so in The Pass
  text, so nobody "fixes" it by widening the guard. No guard change is part of this issue.

## Acceptance criteria

Every security-relevant case above is in AC1 to AC10, apart from N3. AC12 (manual check on the real FOGO-187 range)
is a good end-to-end proof that GitHub's `files` list for `ahead` behaves as the rule assumes.
