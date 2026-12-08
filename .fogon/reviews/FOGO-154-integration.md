# FOGO-154 integration report

Branch `fogon/FOGO-154`, PR #135 (head 8e637c8). Result: rejected (1 of 3).

- Environment: no docker compose environment in the repo; CI `web-e2e` is the E2E evidence.
- CI: all checks green except `web-e2e` (run 48171340021, job 147849910598).
- Failure (log read by the human): `e2e/gallery-components.spec.ts:5` "every base-component fixture renders in both themes": `expect(names.length).toBeGreaterThanOrEqual(15)` received 0. `evaluateAll` runs right after `goto`, before React renders; the test races.
- Fix: wait with a web-first assertion (`toBeVisible` on the first fixture or `toHaveCount`) before reading, also after each `goto` in the theme loop.
