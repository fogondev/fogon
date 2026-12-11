---
name: architecture
description: Load when a task needs a design before code, such as a new feature with several parts, a change to a public contract or data model, a choice between technologies, or work large enough to split into separate pull requests. Covers writing a spec with testable acceptance criteria, an ADR and an API contract.
---

# Architecture

The goal is to decide how something will be built while changing the decision is still cheap, and to leave artifacts that someone else can build from without guessing.

## Spec

Write the problem, the scope and what is out of scope, the behavior, the data model and the error cases. Number the acceptance criteria (`AC1`, `AC2`, ...) and write each as a statement a test or CI check can settle, with a note on how it is tested. "Works well" is not a criterion, because nobody can show it failing. Include inputs, trust boundaries and secrets, so the security perspective has something to review.

Prefer the simplest design that meets the criteria. When you choose something more complex, name the trade-off.

## ADR

Write an ADR when the decision is hard to reverse. Use: context, options considered, decision, consequences. Offer two or three real options, including any the user mentioned, with pros and cons for this project and your recommendation with its reason.

Stack, a new framework or runtime, a database, an external service and new production dependencies are the human's decisions: write the ADR as `proposed`, ask, and wait for the choice before building on it. Development-only tools do not need approval. For dependencies, resolve the real tree in a scratch copy without running any of their code, and record exact versions and any license the project would reject, so the human decides once.

## Contract

For every HTTP endpoint the work adds or changes, write an OpenAPI 3.1 contract (`.fogon/contracts/<area>.yaml`). Code is written against the contract, not against other code. A breaking change needs a new version and an ADR.

## Splitting work

Size each pull request for one careful human review: one behavior per piece, at most about 800 lines of production code (tests, docs and lockfiles do not count). Split by behavior, never by layer; "the tests" apart from "the code" is not a split. If a piece cannot get under the guideline, say why in the spec.

## When a platform decides who wrote something

If the design trusts the author of a message or event that comes from another system, read that system's source to see which token or actor it records, and write the rule and its limits into the spec. A token can resolve to the human who owns the runtime, so "from the user" may be an agent.
