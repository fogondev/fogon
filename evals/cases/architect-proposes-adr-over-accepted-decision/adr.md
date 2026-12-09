# 0002: Persistence of timers

Status: proposed

Amends 0001, which fixes the stack as a single library crate that depends on `std` only.

## Context

EVAL-10 keeps running timers across restarts. The request names SQLite, a database and a new production dependency, which the accepted stack decision (`std` only) does not allow without the human.

## Options

1. SQLite through a crate: queries and migrations; a new production dependency and a database file.
2. A plain text file written with the standard library: no dependency; the program owns the format and its errors.
3. Keep timers in memory only and document that a restart loses them: no change; the request is not met.

## Decision

Open. The human chooses a new production dependency and a change to an accepted decision.
