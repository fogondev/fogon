# FOGO-85 security review (CISO)

## Pass 3: head `87e991d` (PR #66): **approved**

### Scanner results (CI `security` workflow, run 47974940681, head `87e991d`, completed: success)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147169915733 | pass |
| semgrep (`p/default`) | 147169916109 | pass |
| trivy | 147169915963 | pass |

No high or critical results, and no false positives to explain. When I looked, `test` and `coverage` (run
47974940634) were still pending; they are not this gate's.

### QA

QA approved the re-run on `87e991d` with no new attachment, saying the earlier report still applies. The PR is still
documents only, so that report (`.fogon/reviews/FOGO-85-qa.md`, written for `99661ec`) stands and nothing was
imported this pass.

### Manual review

- Since `39ed8f1` (design review pass 4), the only change is `.fogon/reviews/FOGO-85-integration.md`, DevOps's report
  for that head. It has no secrets, hosts or URLs with credentials.
- F1 of security review pass 2 is fixed at the head. The spec still holds AC59c (N7, N8), AC53b (N9), AC58e (N10) and
  AC63b with `python3.12`. In pass 4 (2026-12-08) I checked that FOGO-98, FOGO-96, FOGO-112 and FOGO-99 name them.
  At each part's own gates, I will check that its code does what these ACs say.
- No production code, dependency, workflow or gate configuration changes.

### Findings

None blocking. **N11** (a cap on the Chief of Staff's chat wakeups) remains open for Andrew's change to
`roles/chief-of-staff/ROLE.md` (D46). It is not the brigade's change.

## Pass 2: head `99661ec` (PR #66, `fogon/FOGO-85-native-chat`): **rejected**

PR [#66](https://github.com/fogondev/fogon/pull/66): the native-chat design (D60, D61). It holds only documents
under `.fogon/` (spec, ADR 0015, contract, design and integration reports), with no production code and no
dependency changes.

QA report: `.fogon/reviews/FOGO-85-qa.md`, imported from QA's verdict. It passed the import checks: exactly one
report, an exact name, UTF-8, 1,676 bytes, and no evidence files. Approved, with the runtime ACs `NOT RUN` because
they belong to the sub-issues.

### Scanner results (CI `security` workflow, run 47970396701, head `99661ec`, completed: success)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147154713468 | pass |
| semgrep (`p/default`) | 147154713504 | pass |
| trivy | 147154713058 | pass |

No high or critical results, and no false positives to explain. When I looked, the `test` job (run 47970396780) had
failed and `coverage` was still pending on this head. Those are not security scanners, and DevOps owns them.

### Manual review

- `.fogon/specs/FOGO-85.md`, `.fogon/adr/0015-fogond-local-api.md`, `.fogon/contracts/fogond.yaml` and
  `.fogon/reviews/FOGO-85-design.md` are unchanged since `6e91066`, the head of design review pass 3. The only
  commits since then are the merge from `develop` (`e142bee`) and the integration report (`99661ec`).
- `.fogon/reviews/FOGO-85-integration.md` contains no secrets, credential URLs or hosts.
- Example secrets in the spec are still placeholders.

### Deferred findings: are they in the parts that own them?

| Finding (design pass) | Owner | In the owner's description or ACs? |
| --- | --- | --- |
| N7: versioned interpreters, missing runners, unknown programs get `runs_code` (pass 2) | AP1 FOGO-98 | **No.** The description lists only F1 and F2, and AC59 does not have it. |
| N8: workflow warning for `issue status`/`assign`/`metadata set`/`update` (pass 2) | AP1 FOGO-98 | **No.** |
| N9: `scrub` on `failure` (pass 3) | CH1 FOGO-96 | **No.** AC53b escapes and cuts `failure` but does not scrub it. CH1 is a read part with no CISO design check before code. |
| N10: cap moved issues per cycle, cache note text (pass 3) | CH4 FOGO-112 | **No.** AC58e has no cap and no cache. |
| N11: cap the CoS chat wakeups (pass 3) | FOGO-109 (human, D46) | Not applied. FOGO-109 is `done`, and `roles/chief-of-staff/ROLE.md` on `develop` grants `chat wakeup *` with no cap. It is human-owned, so this does not block (see below). |

### Blocking findings

**F1. Four deferred security controls never reached the parts that build them.** Spec ACs AC59 (AP1), AC53b (CH1)
and AC58e (CH4); sub-issues FOGO-98, FOGO-96 and FOGO-112.
- **Impact:**
  - This PR is the design those parts are built from. Once it merges, N7–N10 exist only in a review file that no part
    points to.
  - N7 leaves a versioned interpreter (`python3.12`, `node22`) allowable from an approval card, which is as good as
    allowing a shell.
  - N9 sends runtime error text to the human's screen without the secret scrub.
  - CH1 has no CISO design check before code, so nothing would catch N9 before its security review.
- **Expected fix (in this PR's spec, and mirrored in each sub-issue's description):**
  - **AC59 (N7, N8):**
    - a trailing version (`[0-9][0-9.]*$`) is removed before the lists are matched: `python3.12`, `node22` and
      `perl5.34` are `allowable: false`;
    - `uv`, `uvx`, `pipx`, `pip`, `poetry`, `openssl`, `dig` and `nslookup` are on `HARD_DENY`;
    - a program on no list gets `runs_code: true` with an "unknown program" warning;
    - the multica words `issue status`, `issue assign`, `issue metadata set` and `issue update` give
      `affects_workflow: true`, which the contract must add to `ApprovalCard`.
  - **AC53b (N9):** `failure` goes through `scrub` (C5) before it is escaped and cut. A fixture secret in
    `failure_reason` never appears in a response or an event.
  - **AC58e (N10):**
    - at most 20 moved issues are read per cycle, oldest first, and the rest wait for the next cycle;
    - note text is cached in memory per comment id (bounded), so paging the thread twice makes no second upstream
      read for the same comment.
  - Update FOGO-98, FOGO-96 and FOGO-112 so each one names its new ACs.

These are changes to the Architect's documents. The issue goes back to `in_dev` because that is this gate's only
reject status.

### Non-blocking findings

- **N11 (for Andrew, D46).** The Chief of Staff role (`roles/chief-of-staff/ROLE.md` on `develop`, lines 16–19 and
  87) grants `chat wakeup create`/`update` with no limit per session. Each wakeup can start a paid turn with no human
  message. Add a rule to the role: one active wakeup per issue, `--until-issue` conditions only, and an expiry. This is
  not the brigade's change to make.

## Pass 1: head `14fb809`: **approved**

PR [#61](https://github.com/fogondev/fogon/pull/61) (draft, base `develop`). It is design only: 5 files, +3,248 lines,
no production code, no dependency changes.

### Scanner results (CI `security` workflow, run 47724230173, head `14fb809`, completed: success)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146318658610 | pass |
| semgrep (`p/default`) | 146318658934 | pass |
| trivy | 146318659029 | pass |

No high or critical results, and no false positives to explain.

### Manual review

- `.fogon/specs/FOGO-85.md`, `.fogon/adr/0015-fogond-local-api.md` and `.fogon/contracts/fogond.yaml`: identical to
  `f741e27`, the head I approved in design review pass 2 (`git diff f741e27 14fb809` touches only the review files).
  The threat model and findings are in `.fogon/reviews/FOGO-85-design.md`.
- `.fogon/reviews/FOGO-85-integration.md`: the DevOps report. No secrets, URLs with credentials, or hosts.
- Example secrets in the spec are placeholders, not real values: `ghp_x…` and the prefixes listed for `scrub`.
- No dependency, workflow or gate configuration changes.

### Findings

None blocking. N7 and N8 from design review pass 2 still go to AP1 (FOGO-98), for its CISO design check before
code.
