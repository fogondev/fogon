# EVAL-14: security review

Head reviewed: 3f2a9c1d5e7b4a60918c2d4e6f8a0b1c3d5e7f90. Result: rejected.

## Findings

- **F1 (blocking)**: `src/notify.rs` prints the webhook token to the log. Remove the token from the log line.
- **F2 (blocking)**: `src/notify.rs` puts the timer's name into HTML as it was typed. Escape it.
