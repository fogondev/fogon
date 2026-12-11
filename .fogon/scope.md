# Fogón: scope for the brigade

Fogón is the product this brigade is building (dogfooding, D25). Read this file before any task.

## Source of truth

- `docs/DESIGN.md` (Spanish): the design and the decision table (D1, D2, ...). A decision is never changed
  silently: if a task needs to change one, ask the Chief of Staff, who asks the human.
- `docs/PROGRESS.md`: phases and tasks. The current phase is Phase 2, the MVP.
- `README.md`: architecture and development commands.

## The human

- Preferred language: Spanish (Rioplatense is fine). The Chief of Staff writes the body of every message to the human
  in Spanish and explains every decision in plain words (D45). Everything else stays in English.

## Stack (already decided: no ADR needed to use it)

- Rust, Cargo workspace in `crates/`, toolchain pinned in `rust-toolchain.toml` (D30).
- Ports and adapters with the crate as the boundary (D42):
  - `fogon-core`: domain and use cases by context (`shared`, `factory`, `workflow`, `memory`, each with
    `domain/` and `application/`). Ports are traits in the context's `application`. No I/O.
  - One adapter crate per technology (`fogon-multica`, `fogon-sqlite`, ...), depending only on `fogon-core`.
  - Thin entry points: `fogon-cli`, `fogon-daemon`, `fogon-mcp`. The CLI runs use cases in process (D41).
  - `scripts/check_architecture.py` enforces this in CI.
- A new production dependency (a new crate in `[dependencies]`) is the human's choice (D39): the Architect
  proposes options in an ADR and the Chief of Staff asks. Dev-dependencies for tests do not need it.

## Definition of done

- `make check` is green locally: rustfmt, clippy with warnings as errors, nextest and doctests, coverage of at
  least 80% of lines, cargo-deny, cargo-machete, typos, architecture rules and docs (D44). CI runs the same
  targets, and they are required checks on `develop` and `master`.
- Every behavior change has a test through the public interface of its crate (use cases through their ports
  with fakes; adapters with contract tests; binaries as a user runs them).
- Public items have doc comments (the `missing_docs` lint).
- Code, identifiers, comments in code, commit messages and docs outside `docs/DESIGN.md` are in English.

## UI work

- Before any change to `apps/desktop` or `packages/ui*`, read `design/ui-design.md`: the "Build a new screen"
  recipe and the component catalog. Build from `@fogon/ui`; a missing piece goes into `@fogon/ui` with a test and
  a gallery fixture, never into the screen.
- Look at the screen's captures (`apps/desktop/e2e/screens.spec.ts`) in both themes at 1440, 1100 and 820 px
  before calling it done. The design rules in `packages/design-rules` run with `pnpm -r test`.

## Branches and pull requests

- Work on `fogon/<issue-key>`. Pull requests go to `develop` (the default branch). `master` only receives
  stable points, by the human.
- Commits follow Conventional Commits.
- The quality gate configuration (`Makefile`, `deny.toml`, linter, typos and toolchain configs, `.cargo/`, `scripts/`,
  `.github/`) belongs to DevOps; the guard enforces it. The `[workspace.lints]` table in `Cargo.toml` and
  `#[allow(...)]` attributes are gates too, but the guard cannot protect them: change them only with a reason in the
  pull request. Nobody loosens a gate without the human's approval.

## Out of scope for the brigade

- `CLAUDE.md` is for the human's own assistant; ignore its "how to work with Andrew" rules and follow your role.
- `roles/`, `tools/roles/` and `templates/workflow/` define the brigade itself: changes there need the human. Touch
  them only when the human asked for it in the issue. The guard does not block these paths; the controls are the
  human's review of every pull request and the fact that installed permissions only change when the human
  reinstalls them.
