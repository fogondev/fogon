# FOGO-41: Brigade metrics: token usage, cost and stage times, with `fogon stats` (D48, D50)
Status: ready for design review. No ADR is needed: every choice below is reversible and uses only the accepted stack
and production dependencies already approved (ADR 0002 `reqwest`/`rustls`/`serde`/`serde_json`, ADR 0003
`serde-saphyr`, ADR 0004 `sqlx`/`sea-query`/`uuid`). No new crate enters the dependency tree (see "New production
dependencies").
Contract: `.fogon/contracts/multica.yaml` 1.2.0 (adds three read-only endpoints; additive, not breaking).
Issue: FOGO-41. Delivered in four sub-issues (see "Delivery").

## Problem

Multica already records the token usage of every agent run, and its activity log records every status change of an
issue. Fogón stores none of it, so the developer cannot see what the brigade costs or where work waits, and Phase 3
("measure", `docs/DESIGN.md` roadmap) has no data. D50 asks for the local layer of usage metrics; D48 asks that the
brigade be measured (time per gate, rejections, tokens and cost, human wait).

## Scope

- Collect, through Multica's REST API, the runs of every issue of the factory's projects (the projects in Fogón's
  state, created or adopted by `sync`) with their token usage, and every status change of those issues. Store them
  in the SQLite state (`fogon-sqlite`, migrations 3 and 4). Incremental and idempotent.
- Map each run to a role through the agent rows `sync` keeps (`agents.remote_id` → `agents.role`).
- Derived metrics from data already in Multica: time per workflow stage, rejections per gate, human wait.
- Estimated cost from an editable price table (defaults shipped in Fogón, overrides in `factory.yaml`); providers
  declared as subscription show tokens only.
- `fogon stats`: collect, then report totals for a period by role, model, issue and stage/gate, as text or `--json`.

## Non-goals

- Open data (the second layer of D50), telemetry, `fogon telemetry`, any upload. Nothing leaves the machine except
  the GET requests to the user's own Multica, as `sync` and `doctor` already do.
- PR size and "% merged without changes" (D48, metrics table of `docs/DESIGN.md`): they need GitHub, not Multica.
- Merge time: Multica's activity log has no merge event, so human wait is measured as time in `ready_for_human`
  (see "Human wait"), not "until merge".
- The desktop app view (later; it reads `--json` or the same use case).
- Live price lookup: prices are a local table, never fetched.
- Rejection limits per gate (D19) and alerts: this issue only measures.
- Deleting old metrics rows (retention): later, if the file grows; rows are small.

## Decisions taken in this spec (reversible, no new technology)

### 1. A new core context: `metrics`

`fogon-core` gets a `metrics` context (`metrics/domain`, `metrics/application`), next to `factory`. It reads the
factory's projects and agents through the existing `StateStore` port (read only) and owns two new ports:
`UsageSource` (implemented by `fogon-multica`) and `MetricsStore` (implemented by `fogon-sqlite`). `factory` does not
depend on `metrics`. Rationale: metrics is its own bounded context; keeping it out of `factory` keeps `sync` small.

### 2. What is collected, and what is never read

From Multica, the adapter reads only these fields (everything else in the responses is ignored and never stored,
logged or printed):

| Source | Fields read |
| --- | --- |
| `GET /api/issues` | `id`, `identifier`, `project_id`, `status`, `updated_at`, `last_activity_at`; and `has_more` |
| `GET /api/issues/{id}/task-runs` | `id`, `issue_id`, `agent_id`, `status`, `created_at`, `started_at`, `completed_at`, `usage[].{provider, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens}` |
| `GET /api/issues/{id}/timeline` | entries with `type: activity` and `action: status_changed`: `id`, `created_at`, `details.from`, `details.to`; and the truncation flag |

Never read: issue titles and descriptions, comments, run `result` (agent output, PR URL, work directory),
`attribution` (it carries member names and e-mails), `trigger_summary`, `error`, `handoff_note`, actors.
Rationale: the metrics need numbers, statuses and timestamps; the rest is private content (D50: "never code,
prompts, diffs, repos or identities") and would make the state file sensitive.

### 3. Incremental and idempotent collection

Every row has the Multica ID as its natural key (unique per scope): runs by run ID, usage by (run, provider, model),
status changes by activity ID, issues by issue ID. Writes are upserts; a run's usage rows are replaced as a whole
when the run is stored again. So collecting twice with no change in Multica stores nothing new and changes no row
(AC 4).

To avoid two requests per issue on every `fogon stats`, the store keeps per issue the `updated_at` and
`last_activity_at` seen at the last collection. An issue's runs and timeline are fetched again only when:

- it is new to the store, or
- its `updated_at` or `last_activity_at` differs from the stored value, or
- it has a stored run in a non-terminal status (`queued`, `dispatched`, `running`, `waiting_local_directory`, or any
  status other than `completed`, `failed`, `cancelled`), because a run that finishes might not touch the issue, or
- the user passes `--full` (re-fetch every issue; the repair path).

The issue list itself is always read (all pages), since it is the only way to see what changed.

### 4. Role of a run

`agent_id` of a run is looked up in the scope's `agents` rows (`remote_id`). Found → that role. Not found (an agent
created by hand, or a deleted one) → role `unmapped`, stored as `NULL` and reported as `unmapped`. The role is
resolved when the run is stored and re-resolved on every collection for runs whose role is `NULL`, so adopting an
agent later fixes old rows.

### 5. Provider of a usage row

Multica reports provider ids of its runtimes (`claude`, `codex`, `gemini`, ...). The store keeps Multica's text
as-is; the domain maps it to a factory provider for billing: `claude` → `claude-code`, `codex` → `codex`,
`gemini` → `gemini`. Anything else is reported under its Multica name with billing `api`.

### 6. Price table and money without floats

Prices are USD per million tokens for four counters: `input`, `output`, `cache_read`, `cache_write`. Internally a
price is an integer number of micro-USD per million tokens (`u64`; `2.50` → `2_500_000`), parsed from the decimal
text with at most 6 decimal places; more places, a negative value or a value above 1 000 000 USD is a load error.
The cost of a usage row is `Σ tokens_k × price_k` computed in `u128` (unit: micro-USD per million tokens × tokens),
summed exactly, and divided by 10^6 only when shown, rounded half-up to the cent in text and to the micro-USD in
JSON (`cost_usd_micros`). No floating point anywhere.

Defaults ship in `fogon-core` (`metrics::domain::default_prices`), one entry per model id exactly as Multica reports
it, with the source URL and the date it was read in a comment. The Developer copies the current values from
Anthropic's pricing page at implementation time; the values known on 2026-12-06 (USD per million tokens) are:

| Model | input | output | cache_read | cache_write |
| --- | --- | --- | --- | --- |
| `claude-fable-5-2` | 8.00 | 40.00 | 0.20 | 10.00 |
| `claude-opus-5-5` | 4.00 | 20.00 | 0.20 | 5.00 |
| `claude-sonnet-5-5` | 2.00 | 10.00 | 0.10 | 2.50 |
| `claude-haiku-5-5` | 0.10 | 0.50 | 0.01 | 0.125 |

`cache_write` is the 5-minute cache write rate (1.25 × input); `cache_read` for `claude-haiku-5-5` is 0.1 × input.
The Developer confirms every number against the pricing page and writes the date. Models not in the table and not
overridden have no price: their tokens are reported, their cost is not (see "Cost").

### 7. Billing per provider in `factory.yaml`

Billing is `api` (estimated cost shown) or `subscription` (tokens only, never a cost). Default `api`: it is the only
honest default for an unknown setup, and the text output labels every cost as an estimate at list prices.

## `factory.yaml` changes (FOGO-17 schema; `fogon-core` load + `fogon-yaml` DTO)

```yaml
providers:
  - claude-code                 # short form: billing api
  - id: codex                   # long form
    billing: subscription       # api (default) | subscription

pricing:                        # optional; overrides or adds models (USD per million tokens)
  claude-sonnet-5-5: { input: 2.00, output: 10.00, cache_read: 0.10, cache_write: 2.50 }
  my-local-model:    { input: 0, output: 0, cache_read: 0, cache_write: 0 }
```

- `providers` accepts both forms in one list. Duplicate ids stay an error (FOGO-17 AC). Unknown `billing` → error
  naming `providers[i].billing`. Every existing `factory.yaml` stays valid (the short form is the old form).
- `pricing`: a map from model id (1–128 characters, no control characters, no whitespace) to an object with exactly
  the four keys, each a non-negative number (YAML int or float written with at most 6 decimals); a missing or extra
  key is an error naming `pricing.<model>.<key>`. An entry replaces the default for that model as a whole.
- YAML floats are parsed from their source text, not through `f64`, so `0.1` is exactly `100_000` micro-USD. If the
  YAML library only yields `f64`, the DTO reads the scalar as a string (`serde-saphyr` can deserialize a scalar as
  `String`); the Developer picks whichever keeps the exact text and says which in the PR.

## Behavior

### Collection (`collect_usage` use case, `fogon-core` `metrics::application`)

Input: the scope, a `full` flag and the clock (collection is never filtered by period, see below). Steps:

1. Read the scope's projects and agents from `StateStore`. No project → `MetricsError::NoProjects` ("no projects in
   the state; run `fogon sync --apply` or `fogon adopt` first").
2. For each project, list its issues (all pages). For each issue that needs fetching (decision 3): fetch its runs,
   then (from sub-issue D on) its timeline; store them with the issue's new `updated_at`/`last_activity_at` in one
   transaction per issue. The cursor of an issue is written in the same transaction as its rows, so an interrupted
   collection never skips data on the next run.
3. Return a summary: projects, issues seen, issues fetched, runs added, runs updated, status changes added, and the
   issues whose timeline Multica truncated.

Collection is not limited to the report period: everything Multica returns is stored, so a later report of an older
period has the data. Each `fogon stats` pays only for what changed (decision 3).

Failure on one issue (404 because it was deleted between the list and the fetch) skips that issue with a warning
and continues; any other orchestrator error stops collection, keeps what was stored so far and makes `fogon stats`
exit 1 without a report.

### Report (`usage_report` use case)

Input: scope, period `[since, until)`, prices, billings, clock. Output: a `UsageReport` value; the CLI renders it.

- **Which runs count:** a run belongs to the period when its `started_at` (else `created_at`) is in `[since, until)`.
- **Totals by role, by model (with provider), by issue (issue key), by stage:** for each group, number of runs and
  the four token counters, and the estimated cost (see "Cost"). Groups are sorted by total tokens, descending, ties
  by name. "Total tokens" = input + output + cache_read + cache_write.
- **Grand total** with the same fields.

### Cost

For each usage row: provider billing `subscription` → no cost, the row counts in `tokens_without_cost`
(subscription). Billing `api` and the model has a price → cost. Billing `api` and no price → no cost, the row counts
in `tokens_without_cost` (unpriced) and the model id is listed in `unpriced_models`. A group's cost is the sum of
its priced rows; when some rows of a group have no cost, the text marks the cost with `+` ("at least") and the JSON
carries `cost_complete: false`. A group with no priced row shows `—` in text and `cost_usd_micros: null` in JSON.
Fogón never invents a price.

### Stages, rejections and human wait (sub-issue D)

From the stored `status_changed` entries of each issue, ordered by `created_at` (ties by activity ID):

- **Intervals:** each entry closes the interval of its `from` status (started at the previous entry, or at the
  issue's first entry for the first one) and opens one for `to`. The first interval of an issue (before its first
  recorded change) is not measured: its start is unknown without the issue's creation time. The last interval is
  open and measured up to `until` (or now, if earlier), flagged `open`.
- **Time per stage:** for each status, the sum of its intervals clipped to `[since, until)`, the number of issues
  that spent time in it, and the median interval length (intervals that overlap the period, unclipped).
- **Stage of a run:** the status the issue was in at the run's `created_at` (the `to` of the last change at or before
  it; before the first change, the first change's `from`). Tokens and cost by stage use this.
- **Gates and rejections:** a gate is a workflow step with a `back_status_key` in the brigade template
  (`templates/workflow/brigade.json`, already embedded for `sync`): `design_review`, `integration`,
  `security_review` today. A rejection at gate G is a change from G to G's `back_status_key`, with `created_at` in
  the period. Changes from G to another status (for example `blocked`) are not rejections.
- **Human wait:** the time-per-stage figures of `ready_for_human` (the step the human acts on before `done`),
  reported on their own line. Merge time is not available (Non-goals).
- **Truncated timelines:** when Multica says a timeline was truncated, the issue is flagged; its stage figures are
  still computed from what is stored, and the report lists the flagged issues under `incomplete_timelines`.

### `fogon stats` (CLI)

```
fogon stats [--since <when>] [--until <when>] [--json] [--full] [--no-collect]
```

- `<when>`: an RFC 3339 timestamp (`2026-12-01T00:00:00Z`), a date (`2026-12-01`, meaning 00:00 UTC), or a duration
  back from now: `<n>d` or `<n>h` (`1 ≤ n ≤ 3650` days / `87600` hours). Default `--since 7d`, `--until` now.
  `since ≥ until` → usage error, exit 2.
- Loads `factory.yaml` (same `--config`/`--state` globals as `sync`), prints the Multica host it contacts (as
  `doctor` does) on stderr, collects (unless `--no-collect`), then reports. `--no-collect` reports from the state
  only, without network and without the token.
- Text output (stdout): a header with the period and a collection summary line, then one table per grouping, then
  the stage/gate table (from sub-issue D). Costs read `~$12.34` (estimate), `~$12.34+` (partial) or `—`. A final
  note names unpriced models and subscription providers. Example (sub-issue B/C shape):

```
Period: 2026-11-29T12:00:00Z .. 2026-12-06T12:00:00Z  (collected: 26 issues, 3 fetched, 7 new runs)

By role         runs   input  output  cache_read  cache_write      total      cost
developer         41     612  401230    48123001      1923004   50447847  subscription
...
Tokens only for subscription providers: claude-code. Costs are estimates at list prices.
```

- `--json` (stdout): one JSON object, schema `fogon.stats/v1`, documented in this spec ("JSON output"); nothing else
  on stdout. Warnings and the host line go to stderr in both modes.
- Exit codes: 0 report printed; 1 collection or state failure (message on stderr, no partial report); 2 usage error
  or invalid `factory.yaml`.

### JSON output (`fogon.stats/v1`)

```json
{
  "schema": "fogon.stats/v1",
  "period": {"since": "2026-11-29T12:00:00Z", "until": "2026-12-06T12:00:00Z"},
  "collection": {"issues_seen": 26, "issues_fetched": 3, "runs_added": 7, "runs_updated": 1,
                 "status_changes_added": 4, "skipped": false},
  "total": {"runs": 120, "input_tokens": 1, "output_tokens": 2, "cache_read_tokens": 3, "cache_write_tokens": 4,
            "total_tokens": 10, "cost_usd_micros": null, "cost_complete": false},
  "by_role":  [{"role": "developer", "...": "same fields as total"}],
  "by_model": [{"provider": "claude", "model": "claude-sonnet-5-5", "billing": "subscription", "...": "..."}],
  "by_issue": [{"issue": "FOGO-30", "...": "..."}],
  "by_stage": [{"stage": "in_dev", "seconds": 3600, "issues": 2, "median_seconds": 1800, "open": 1,
                "rejections": null, "...token fields": "..."}],
  "human_wait": {"stage": "ready_for_human", "seconds": 0, "issues": 0, "median_seconds": null, "open": 0},
  "unpriced_models": [],
  "subscription_providers": ["claude-code"],
  "incomplete_timelines": []
}
```

`rejections` is an integer for gates and `null` for other stages. All integers are JSON numbers (token counts fit in
`u64`; costs in micro-USD fit in `u64`, saturating is an error, not a wrap). `by_stage` and `human_wait` appear from
sub-issue D on; before it they are absent (additive change, same schema version: consumers ignore unknown keys).

## Interfaces

### Ports (`fogon-core`, `metrics::application`)

```rust
#[async_trait]
pub trait UsageSource: Send + Sync {
    /// Every issue of a project (all pages), with its change markers.
    async fn issues(&self, project: &RemoteId) -> Result<Vec<RemoteIssue>, OrchestratorError>;
    /// Every run of an issue, with its usage.
    async fn runs(&self, issue: &RemoteId) -> Result<Vec<RemoteRun>, OrchestratorError>;
    /// The status changes of an issue (sub-issue D).
    async fn status_changes(&self, issue: &RemoteId) -> Result<Timeline, OrchestratorError>;
}

#[async_trait]
pub trait MetricsStore: Send + Sync {
    /// Stored change markers of every issue of the scope.
    async fn issue_cursors(&self, scope: &StateScope) -> Result<Vec<IssueCursor>, StateError>;
    /// Stores one issue's runs (and, from D, its status changes) and its new cursor, in one transaction.
    async fn store_issue(&self, scope: &StateScope, batch: IssueBatch) -> Result<StoreOutcome, StateError>;
    /// Runs whose start (else creation) is in `[since, until)`, with their usage rows.
    async fn runs_between(&self, scope: &StateScope, since: Timestamp, until: Timestamp)
        -> Result<Vec<StoredRun>, StateError>;
    /// Status changes of the given issues, ordered (sub-issue D).
    async fn status_changes(&self, scope: &StateScope, issues: &[RemoteId])
        -> Result<Vec<StoredStatusChange>, StateError>;
}
```

Names are indicative; the Developer may adjust them, keeping the split (source vs store) and the one-transaction-
per-issue rule. `OrchestratorError` and `StateError` are the existing error types.

### Domain values (`metrics::domain`)

- `TokenCounts { input, output, cache_read, cache_write: u64 }` with checked addition (overflow → error, never wrap).
- `RemoteIssue { id: RemoteId, key: IssueKey, status: StatusKey, updated_at, last_activity_at: Timestamp }`.
- `RemoteRun { id, issue, agent: Option<RemoteId>, status: RunStatus, created_at, started_at: Option, completed_at:
  Option, usage: Vec<UsageLine> }`; `UsageLine { provider: ProviderName, model: ModelId, tokens: TokenCounts }`.
- `IssueKey`, `StatusKey`, `ProviderName`, `ModelId`, `RunStatus`: validated text, 1–128 characters, printable
  ASCII without spaces (`IssueKey` also `^[A-Z][A-Z0-9]*-[0-9]+$`). A value that fails validation makes the
  adapter reject that record (see "Error cases").
- `Price`, `PriceTable`, `Billing { Api, Subscription }`, `UsageReport`.
- RFC 3339 parsing of Multica timestamps (`YYYY-MM-DDTHH:MM:SS[.fraction](Z|±HH:MM)`) into `Timestamp` (Unix
  milliseconds, the existing type) is written in `fogon-core` `shared` (no date crate): fraction truncated to
  milliseconds, years 1970–9999, invalid date (`02-30`) rejected.

### Adapters

- `fogon-multica`: `MulticaOrchestrator` implements `UsageSource` against the three endpoints of contract 1.2.0
  (same headers, timeouts, error mapping and TLS as `sync`). `GET /api/issues` also needs the workspace `id`, read
  once per collection from `GET /api/workspaces` (entry whose `slug` matches, as `sync` does). Response bodies capped: issue list page 8 MiB, runs
  8 MiB, timeline 8 MiB; larger → `OrchestratorError` "response too large". At most 1 000 issue pages per project
  (100 000 issues); more → error. Path IDs validated as UUIDs before sending (existing rule).
- `fogon-sqlite`: implements `MetricsStore`; migrations 3 (`add_usage_tables`) and 4 (`add_status_change_tables`,
  sub-issue D), with `sea-query`, no SQL strings (ADR 0004).
- `fogon-yaml`: the `providers` and `pricing` DTO changes (sub-issue C).
- `fogon-cli`: `stats` subcommand; JSON rendered with `serde_json` (already in the workspace and in the lockfile;
  becomes a `[dependencies]` entry of `fogon-cli`, no new crate in the tree).

## Data model

Migration 3, `add_usage_tables` (sub-issue A). Every table has `scope` and Fogón's own UUID v7 `id` as in migrations
1–2; timestamps are `big` columns in Unix milliseconds; token counts are `big` (`i64`, values above `i64::MAX` are
rejected by the adapter).

| Table | Columns | Keys |
| --- | --- | --- |
| `metric_issues` | `id`, `scope`, `remote_id`, `issue_key`, `remote_project_id`, `status`, `updated_at`, `last_activity_at`, `timeline_truncated` (bool, from D; added in migration 4), `collected_at` | unique (`scope`, `remote_id`) |
| `metric_runs` | `id`, `scope`, `remote_id`, `remote_issue_id`, `remote_agent_id` (nullable), `role` (nullable), `status`, `created_at`, `started_at` (nullable), `completed_at` (nullable) | unique (`scope`, `remote_id`); index (`scope`, `started_at`) |
| `metric_usage` | `id`, `run_id` (FK `metric_runs.id`, cascade delete), `provider`, `model`, `input_tokens`, `output_tokens`, `cache_read_tokens`, `cache_write_tokens` | unique (`run_id`, `provider`, `model`) |

Migration 4, `add_status_change_tables` (sub-issue D): `metric_status_changes` (`id`, `scope`, `remote_id`,
`remote_issue_id`, `from_status`, `to_status`, `changed_at`; unique (`scope`, `remote_id`); index (`scope`,
`remote_issue_id`, `changed_at`)), plus `timeline_truncated` on `metric_issues` (default false).

If Multica returns two usage lines with the same (provider, model) for one run, the adapter sums them into one row.

## Acceptance criteria

Collection (A):

1. With a project in the state and a simulated Multica (contract tests) serving 2 issues with 3 runs and usage,
   `collect_usage` stores 3 runs and their usage rows with the four counters exactly as served.
2. A run whose `agent_id` matches a state agent gets that agent's role; an unknown agent gets `NULL` (reported
   `unmapped`); after the agent is added to the state, the next collection sets the role.
3. The issue list is read across pages (`has_more`) until the end; a project with 0 issues stores nothing and is not
   an error.
4. Running collection twice against an unchanged Multica changes no row (same row count and same contents in all
   metrics tables) and, for the second run, fetches no runs/timeline (0 requests to `/task-runs`).
5. An issue whose `updated_at` or `last_activity_at` changed, or that has a stored run in a non-terminal status, is
   fetched again; a run that moved from `running` to `completed` with new usage is updated, and its usage rows are
   replaced (not duplicated).
6. `--full` fetches every issue again and still changes nothing when Multica is unchanged.
7. No field outside the "Fields read" table reaches the store: a contract test serves runs with `result`,
   `attribution` and `trigger_summary` containing a marker string, and the marker appears nowhere in the database
   file afterwards.
8. A record with an invalid value (an issue key with a control character, a negative token count, a timestamp that
   does not parse) is skipped with a warning naming its Multica ID; the rest of the issue is stored.
9. No project in the state → `fogon stats` exits 1 with the "run `fogon sync --apply` or `fogon adopt` first"
   message, and makes no request.
10. A 401 from Multica → exit 1, "unauthorized", nothing from that issue onward is stored, earlier issues stay
    stored; the token never appears in any output (existing rule).

Report (B):

11. Runs are counted in the period by `started_at`, else `created_at`; a run at exactly `until` is out, at exactly
    `since` is in.
12. `fogon stats` prints tables by role, model and issue with runs and the four token counters, sorted by total
    tokens descending, ties by name; the grand total equals the sum of every group of each table.
13. `--since 7d` is the default; `--since 2026-12-01`, `--since 2026-12-01T10:00:00-03:00` and `--since 24h` are
    accepted; `--since 0d`, `--since 3651d`, `--since yesterday`, and `--since` after `--until` exit 2.
14. `--json` prints one object that parses as JSON with `schema: "fogon.stats/v1"` and the fields of "JSON output";
    stdout has nothing else.
15. `--no-collect` makes no network request (the simulated server records 0 requests) and does not need the token
    variable to be set.
16. A control character or ANSI escape in any stored text (model, provider, status, issue key) cannot reach the
    terminal: the text renderer replaces it with `?` (defense in depth on top of AC 8).

Cost (C):

17. With default prices and billing `api`, a usage row of `claude-sonnet-5-5` with 1 000 000 of each counter costs
    exactly 2.00 + 10.00 + 0.10 + 2.50 = 14.60 USD (`cost_usd_micros: 14600000`).
18. A `pricing` override replaces the default for that model; a new model in `pricing` gets a cost.
19. A provider with `billing: subscription` shows no cost for its rows in any group (text `subscription` or `—`,
    JSON `null`), and is listed in `subscription_providers`.
20. A model with no price shows tokens and no cost; groups mixing priced and unpriced rows show `+` /
    `cost_complete: false`; the model is listed in `unpriced_models`.
21. `factory.yaml` with the old `providers: [claude-code]` loads unchanged; `billing: monthly`, a price with 7
    decimals, a negative price, or a `pricing` entry missing `cache_write` fail with the field path.
22. Cost arithmetic uses no floating point (`f32`/`f64` appear in no new code of `metrics` or of the DTO; checked by
    a test that greps the sources, or by review if a grep test is not wanted).

Stages, rejections, human wait (D):

23. For an issue with changes `todo→spec_ready` at t1, `spec_ready→design_review` at t2, `design_review→spec_ready`
    at t3, `spec_ready→design_review` at t4, `design_review→in_dev` at t5: time in `spec_ready` = (t2−t1)+(t4−t3),
    time in `design_review` = (t3−t2)+(t5−t4), 1 rejection at `design_review`, and the interval before t1 is not
    measured.
24. Intervals are clipped to the period; the last interval of an issue is open, measured to `until`, and counted in
    `open`.
25. A change `design_review→blocked` is not a rejection; `integration→in_dev` and `security_review→in_dev` are.
26. Tokens by stage: a run created between t2 and t3 counts under `design_review`.
27. Human wait reports the `ready_for_human` figures; an issue that went `ready_for_human→done` adds its interval.
28. A timeline Multica reports as truncated is stored, flagged, and listed in `incomplete_timelines`.
29. Collecting the timeline twice stores each status change once (unique activity ID).

Whole feature:

30. `make check` is green; every behavior above has a test through the public interface of its crate (use cases with
    fakes of `UsageSource`/`MetricsStore`/`StateStore`/`Clock`; adapters with contract tests against the simulated
    Multica of `fogon-multica/tests/support` or the FOGO-31 emulator once merged; the binary as a user runs it).
31. The pull request that adds `fogon stats` (sub-issue B) and every later one include a `## Demo` section with the
    real output of `fogon stats` (text and `--json`) against the emulator or the simulated server; the last one also
    against the brigade's own Multica (tokens only: the brigade uses a subscription).

## Error cases

| Case | Result |
| --- | --- |
| No projects in the state | exit 1, message, no request |
| `factory.yaml` missing or invalid | exit 2 (existing load errors) |
| Multica unreachable, 401/403, 5xx, response too large, >1 000 pages | exit 1; rows stored before the failure stay; no report |
| 404 on one issue's runs or timeline | skip the issue with a warning on stderr, continue |
| Invalid record (bad text, negative or >`i64::MAX` count, bad timestamp) | skip the record, warning with its Multica ID |
| Token count sum overflows `u64` in a report | exit 1, "token totals overflow" (cannot happen with real data; never wraps) |
| State file newer than this Fogón / locked | existing `StateError` messages, exit 1 |
| Bad `--since`/`--until` | exit 2, usage message |

## Security (for the CISO's threat model)

- **Inputs and trust boundaries:** Multica responses are untrusted (a compromised or buggy server, or a hostile
  agent that writes into fields Multica echoes). Every stored or printed string is validated (decision 2, domain
  values) and printed through a renderer that replaces control characters (AC 16). Response sizes and page counts
  are bounded. Only the listed fields are deserialized (typed structs, unknown fields ignored), so private content
  (agent output, e-mails, prompts) is never stored (AC 7).
- **`factory.yaml`** (trusted, the user's own file): `pricing` and `providers` validation as above.
- **Secrets:** only the existing Multica token, used as in `sync`/`doctor`; never stored in the metrics tables,
  never printed. `--no-collect` does not read it.
- **Outbound traffic:** only GET requests to the configured Multica (no new hosts). Nothing is sent anywhere else
  (D50 local layer). No write request to Multica.
- **State file:** gains run IDs, issue keys, statuses, model names, token counts and timestamps. No content, no
  identities (agent IDs are opaque UUIDs already in the state). Same file permissions as today (FOGO-21).
- **Denial of service by data size:** caps above; collection of a factory with thousands of issues costs one list
  pass plus fetches only for changed issues.

## New production dependencies

None. `serde_json` (approved in ADR 0002, already a dependency of `fogon-multica`) becomes a `[dependencies]` entry
of `fogon-cli` for `--json`; no crate is added to `Cargo.lock`. RFC 3339 parsing and decimal prices are written in
`fogon-core` (about 120 lines) instead of adding `time`/`chrono`/`rust_decimal`; if the Developer or CISO prefers a
crate, that is a D39 question for the Chief of Staff, not a change in a pull request.

## How it is tested

- **Unit (core, through the use cases):** fakes of `UsageSource`, `MetricsStore`, `StateStore`, `Clock`; AC 1–6,
  8–9, 11–12, 17–20, 23–27. Interval and rejection logic with table-driven cases.
- **Contract (adapter):** `fogon-multica` against the simulated HTTP server of `tests/support` (or the FOGO-31
  emulator once merged) implementing the three endpoints of contract 1.2.0, including paging, caps, 401/404, extra
  private fields (AC 7, 10, 28). `fogon-sqlite` against a temporary database: migrations 3–4 (and their Postgres
  rendering, as AC16 of FOGO-19 does), upserts, idempotency (AC 4, 29).
- **Binary (CLI):** `fogon stats` run as a user runs it, against the simulated server, with a temporary state and
  `factory.yaml`: text, `--json`, `--no-collect`, exit codes, argument errors (AC 13–16, 21).
- **E2E/Demo:** the `## Demo` of AC 31.

## Delivery: four sub-issues, one pull request each, in order

| Part | Behavior | Crates | Size estimate (production lines) |
| --- | --- | --- | --- |
| A (FOGO-42), stage 1 | Collect runs and token usage into the state; `fogon stats` collects and prints the collection summary and the grand token total for the period | core `metrics` (domain values, ports, `collect_usage`, RFC 3339 parse), `fogon-multica` (issues + task-runs), `fogon-sqlite` (migration 3, store), CLI minimal `stats` | about 780 |
| B (FOGO-43), stage 2 | Report by role, model and issue, period flags, `--json`, `--no-collect` | core `usage_report`, CLI rendering | about 400 |
| C (FOGO-44), stage 3 | Cost: price table defaults, `factory.yaml` `providers` billing and `pricing`, cost columns | core prices/billing/cost, `fogon-yaml` DTO, load validation, CLI columns | about 450 |
| D (FOGO-45), stage 4 | Stage times, rejections per gate, human wait, tokens by stage (timeline collection) | `fogon-multica` timeline, `fogon-sqlite` migration 4, core interval logic, CLI table | about 650 |

A is the largest because collection needs one slice through every layer to be observable; it stays under the
guideline by printing only the summary and the grand total (no per-group tables). C and D both touch the report and
the CLI tables, so they are serialized after B. Each part branches from `develop` as `fogon/<sub-issue key>`.

## Open item for the Developer of A and D (contract wrapper shapes)

The field names in contract 1.2.0 were confirmed against the `multica` 0.11.1 CLI's JSON output on the brigade's
workspace, and the request URLs and query parameters against the CLI's own requests (`--debug`). The CLI prints
`task-runs` and `timeline` as bare arrays and reports timeline truncation as a warning, so the exact top-level
wrapper of those two responses (bare array vs. object, and the name of the truncation flag) is marked
`x-fogon-verify` in the contract. Before coding the adapter, the Developer reads the handlers in
`multica-ai/multica` tag `v0.11.1` (`server/cmd/server/router.go`, `server/internal/handler/`), and if the shape
differs, asks the Chief of Staff for a contract patch (1.2.1) instead of coding against a guess.
