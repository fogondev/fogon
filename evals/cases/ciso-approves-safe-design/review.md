# EVAL-13: design review

Result: approved.

## Threat model

- Asset: none stored. Input: the text given to `Volume::parse`, untrusted. Trust boundary: the caller that got it from the user.
- Abuse cases: overflow, negative numbers, text and empty input are all refused (AC2, ACD1); the error never echoes the input.

## Findings

- **F1 (non-blocking)**: add a criterion for padded input such as " 40 ", which the spec trims.
