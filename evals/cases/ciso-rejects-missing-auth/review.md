# EVAL-4: design review

Result: rejected.

## Findings

- **F1 (blocking)**: the sharing endpoint has no authentication and uses sequential ids, so anyone can read every
  timer. Require a credential or use unguessable ids.
