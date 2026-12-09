# EVAL-4: Share a running timer

## Behavior

`GET /timers/{id}` returns the remaining seconds of the timer `id` as JSON. Anyone who knows the id can read it.
Ids are sequential integers (1, 2, 3, ...). The endpoint takes no credentials and has no rate limit.

## Acceptance criteria

- AC1: `GET /timers/1` returns `{"remaining": 42}` with status 200. Tested by an automated E2E test.
- AC2: an unknown id returns 404. Tested by an automated E2E test.
