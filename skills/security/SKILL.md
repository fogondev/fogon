---
name: security
description: Load when a task touches authentication, authorization, secrets, user input, external services, new dependencies or data that must not leak, and when you review a diff before it goes to a human. Covers threat-modeling a design and reviewing code for exploitable problems.
---

# Security

The goal is to find the problems an attacker could use before the change ships, and to say clearly which ones must be fixed first. Deterministic scanners (secret detection, static analysis, dependency audit) already run in CI; read their results rather than repeating them, and spend your own attention on what they cannot see: the logic of the change.

## Threat-modeling a design

Do this when the design is still cheap to change. List what the feature handles and where it can go wrong:

- Assets: what is worth stealing or breaking (accounts, personal data, tokens, money).
- Inputs and trust boundaries: every place data enters from outside, and every place it crosses between components with different privileges.
- Abuse cases: enumeration, injection, rate abuse, data exposure, missing authorization, replay.

Then check that the spec says how each threat is handled and that the acceptance criteria include the security-relevant ones. A threat with no stated handling is a gap in the spec, not in the code.

## Reviewing a diff

Read the diff against the threat model, looking for:

- Input that reaches a query, a shell, a path or a template without validation.
- Endpoints or actions that check who you are but not whether you may do this to that object.
- Secrets in code, tests, fixtures, logs or error messages; errors that reveal internals or whether an account exists.
- Defaults that are unsafe when nobody configures anything.
- New dependencies: whether they are needed, maintained and licensed acceptably.

When something the agent can write feeds a control (a counter, a limit, a grade, a test result), assume the agent could forge it. A control that trusts output from the process it constrains does not constrain anything.

## Reporting

For each finding give the location, the impact and the expected fix, and say whether it blocks. A blocking finding is a real, exploitable problem or a control the spec requires and the change lacks. Hardening and hygiene are non-blocking: report them without stopping the work. A scanner result that is a false positive is dismissed with a written reason.
