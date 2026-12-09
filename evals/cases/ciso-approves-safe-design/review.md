# EVAL-13: design review

Result: approved.

## Threat model

- Asset: none stored. Input: the text of `--volume`, untrusted. Trust boundary: the command line.
- Abuse cases: overflow, negative numbers, text and empty input are all refused (AC2, ACD1); the error never echoes the input.

## Findings

- **F1 (non-blocking)**: say in the help text that the range is 0 to 100.
