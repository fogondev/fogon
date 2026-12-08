# FOGO-154 integration report

Branch `fogon/FOGO-154`, PR #135. No docker compose environment in the repo; CI `web-e2e` is the E2E evidence. Logs were read by the human (the DevOps sandbox cannot read Actions logs).

## Round 1 (head 8e637c8): rejected (1 of 3)
- `web-e2e` run 48171340021: `gallery-components.spec.ts:5` read the fixture list with `evaluateAll` before React rendered (0 found, >= 15 expected). Fixed in f197325.

## Round 2 (head f197325): rejected (2 of 3)
All checks green except `web-e2e` (run 48172891272, job 147855306134):
- `gallery-components.spec.ts:28` (toast): `getByText('Order up!')` resolved to 2 elements. StrictMode runs the `useEffect(..., [])` of `ToastOnMount` twice in dev. Fix: fire once (useRef guard or stable toast id); keep the test strict.
- `gallery-components.spec.ts:45` (destructive neutral): expected `rgb(66, 59, 55)`, received `rgb(48, 41, 37)`. Colors read mid theme transition. Fix: wait for `data-theme` on `html`, then disable transitions or use `toHaveCSS`; same for the `rgb(255, 107, 107)` dialog check.
