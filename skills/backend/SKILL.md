---
name: backend
description: Load when a task changes server-side code, such as HTTP endpoints, business logic, persistence, background jobs, or integration with external services. Covers implementing against a contract, test-first work and keeping a pull request reviewable.
---

# Backend

The goal is working, tested server code that matches the spec and the contract, in a change small enough for one careful review.

- The spec's acceptance criteria and the API contract are the source of truth. Implement them; do not redesign them. If the contract is wrong, ask for it to change instead of editing it yourself.
- For each criterion, write the failing test first, make it pass, then clean up. A bug fix starts with a test that reproduces the bug. Tests go through the public interface (the endpoint, the command), so they survive refactors.
- Validate input at the boundary and make errors say what is wrong without revealing internals. Handle the failure cases the contract lists.
- Configuration comes from environment variables, documented in `.env.example`. Secrets never appear in code, tests, fixtures or commits.
- Add a dependency only when the spec or an ADR allows it; the standard library comes first.
- Before handing off, run locally what CI runs: formatters, linters, unit and integration tests, and the E2E suite when the change touches it. All green, no skipped tests.
- Keep the change focused and at most about 800 lines of production code. If your estimate is well above that, ask for a split before writing it.
