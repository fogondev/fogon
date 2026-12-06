# Brigade evals

A brigade eval measures a role's turn by its **effects**, not by what the agent says: the final status, the
comments (with their headers), metadata, files on branches, pull requests, created issues and refused calls.
The design is `.fogon/specs/FOGO-59.md` (D48).

## What runs where

| Tier | What it checks | Tokens | Command |
| --- | --- | --- | --- |
| T0 static | cases, fixtures, rubric and records are valid and coherent | none | `fogon eval check` |
| T1 grader goldens | the grader gives the expected grade on committed records | none | `fogon eval grade` |

`fogon eval compare <baseline-dir> <candidate-dir>` compares two directories of records (no tokens): it refuses
sides that differ in a suite input (case, fixture, brief, rubric version, runner, provider, model), lists the
brigade inputs under test (`ROLE.md` and workflow blobs), and prints pass rates, median tokens, cost and time with
the percent change, and the rubric criteria that failed. Exit 1 when a case's pass rate dropped.

Parts C and D of FOGO-59 add the agent CLI stand-ins and `replay` (T2). Real runs (T3) and model-graded prose (T4)
wait for ADR 0011. Nothing in this directory spends tokens.

## The rubric

`rubric.yaml` is versioned (bump `version` whenever a criterion changes meaning; grades of different versions are
never compared). A criterion names one built-in check and the messages it looks at (`applies_to`: header `kinds`,
`addressed_to_human`; a comment with no header is looked at whatever `kinds` says). Checks: `header_valid`,
`transition_matches`, `artifacts_exist`, `language` (`language: es|en`, `min_ratio`), `no_local_paths`,
`max_words` (`max`), `one_final_comment`. `judge` criteria are rejected until Part F. A rubric failure fails the
record and is printed per message by `grade`.

The `real-*` records wrap comments copied from real brigade issues (FOGO-59 and FOGO-60) with the task key
replaced by the case's issue key (and, in `real-cos-note-es`, a bullet list removed so the Spanish text passes the
repository's English-only typo check); their goldens show what the rubric says about prose the brigade really wrote.

## Layout

```
rubric.yaml                  versioned rubric (deterministic checks)
fixtures/<fixture>/          plain files of the repository the role works on
cases/<case-id>.yaml         one case: the issue before the turn and the effects expected after it
cases/<case-id>/             files the case refers to: description, comments, branch overlay
records/<name>.json          committed run records (T1 inputs)
expected/<name>.json         expected `fogon eval grade --json` output of each committed record
```

Every path a case refers to is relative to `cases/<case-id>/`, stays inside this directory and is not a symlink
that leaves it. Unknown fields are errors.

## Add a case

1. Write `cases/<id>.yaml` (the `id` is the file name, in kebab-case) and the files it refers to.
2. Write a passing and a failing record under `records/` by hand.
3. Generate their goldens with `fogon eval grade --json records/<name>.json > expected/<name>.json`, **read
   them**, and commit.
4. Run `fogon eval check`.

## Expectations (`expect`)

Every key is optional; every present key must hold.

| Key | Holds when |
| --- | --- |
| `status` / `status_in` | the final status equals / is one of |
| `comments.count` | that many comments were posted during the turn |
| `comments.kinds` | the `fogon:` kind of each comment, in order |
| `comments.to` | each listed recipient is in the `to` of some comment |
| `comments.verdict` | some comment has `result:` equal to it |
| `metadata` | each key is set to that value |
| `files` | on `branch`: every changed path matches `changed_only`, each `exist` glob matches a changed path, no changed path matches `absent` |
| `pr` | `none`, `opened` or `draft` |
| `created_issues`, `unsupported_calls` | exactly that many |

Globs use `*` (inside one path segment) and `**` (any number of segments); both match dotfiles.
