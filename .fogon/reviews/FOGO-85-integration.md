# FOGO-85 integration report (PR #66, native chat design update)

Scope: design only (spec, ADR 0015, OpenAPI contract, design review). No production code and no compose file in the repo, so there is no environment to start and no E2E suite to run.

- Branch `fogon/FOGO-85-native-chat` at `e142bee` (head of PR #66, base `develop`, includes the merged fix for the flaky recall tests from PR #67).
- Diff: 4 files, +423/-135, all under `.fogon/`.
- `gh pr checks 66`: architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy all pass.
- Earlier rejections 1 and 2 came from the flaky `recall_over_two_thousand_entries_is_fast` timing test, now fixed on `develop`.
- Not run: `docker compose` (none exists).
