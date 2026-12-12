# Triggers: waking an agent from GitHub

A trigger makes an agent start work when something happens on GitHub (S13, D159). One `Trigger` port, two ways in:

| Where the orchestrator runs | How GitHub events arrive |
| --- | --- |
| Deployed, with a public URL | GitHub POSTs a **signed webhook** to the orchestrator. |
| On your machine (no public URL) | The orchestrator **polls** GitHub with your own `gh`. Off by default. |

Fogón has no built-in tunnel: exposing a local orchestrator to the internet (ngrok, Cloudflare Tunnel, a reverse proxy)
is your choice. Without one, use polling.

Both ways make the same thing: one ticket for the configured agent, with a run queued. The agent's maximum of parallel
runs (`max_parallel_runs`) and the project's cap hold for triggered runs like any other: extra runs wait queued.

## Create a trigger

```sh
fogon trigger add issues --agent dev --project shop --repo acme/shop \
  --event issues.opened --event pull_request --orchestrator <url>
# webhook /v1/workspaces/default/triggers/issues/github     (stdout, with the secret below)
# secret fgw_...                                            (shown once)
fogon trigger ls --orchestrator <url>
fogon trigger rotate-secret issues --orchestrator <url>     # a new secret, shown once; the old one stops working
fogon trigger rm issues --orchestrator <url>
```

- `--event` (required, repeatable): `issues`, `pull_request` or `issue_comment`, optionally with an action
  (`issues.opened`). Anything else is answered `202` and ignored.
- `--repo` (repeatable, `owner/name`): only these repositories. None means every repository.
- `--title` and `--body`: templates with `{{repo}} {{event}} {{title}} {{url}} {{number}} {{sender}} {{text}}`.
  The default title is `{{repo}}: {{title}}`.
- The agent must be assigned to the project. Needs an admin token; `ls` needs a member's.

The event text (issue title, body, comment) is written by whoever can open an issue. Treat it as untrusted input: a
trigger on a public repository lets strangers put words in front of your agent. Pair it with the guardrails
(`guardrails.md`).

## Set the GitHub webhook (deployed orchestrator)

In the repository: Settings, Webhooks, Add webhook.

- Payload URL: `<orchestrator URL>/v1/workspaces/<workspace>/triggers/<name>/github` (the `webhook` line `trigger add`
  printed).
- Content type: `application/json`.
- Secret: the `fgw_...` value from `trigger add` (or `rotate-secret`).
- Events: the ones you listed with `--event`.

The orchestrator checks `X-Hub-Signature-256` (HMAC-SHA256 of the raw body, compared in constant time). A missing or
wrong signature, a wrong secret and an unknown trigger all answer the same `401 invalid_signature`, and nothing is
created. A body over 1 MiB is refused (`413`). GitHub's `X-GitHub-Delivery` makes it idempotent: a redelivery answers
`200` with the first ticket and makes no second one. A `ping` answers `200`.

Use HTTPS (a TLS proxy in front, see [orchestrator-and-runtimes.md](orchestrator-and-runtimes.md)).

## Poll GitHub (local orchestrator)

```sh
fogon orchestrator serve --poll-github 45      # seconds, 30 to 60
```

Every pass reads the events feed of each repository some trigger lists, with the `gh` of this machine and a
conditional request (`If-None-Match`), so a quiet repository costs a `304`. The first read of a repository only marks
where it is: older events never make tickets. That mark lives in memory, so events that happen while the
orchestrator is stopped are skipped too. GitHub delays that feed (minutes at times) and shows only recent
activity; for fast, complete delivery use the webhook.

## Apply and export

Triggers are part of the file of `fogon apply` / `fogon export` (see [cli.md](cli.md)), under `triggers:`. The file
never holds a secret. A trigger that `apply` creates gets a secret the orchestrator makes; run
`fogon trigger rotate-secret <name>` to read one. Re-applying keeps the secret it has.

## How the secret is kept

The webhook secret is not an agent secret: the orchestrator must read it to check each signature, so it cannot be
end-to-end encrypted like those in [secrets.md](secrets.md). It lives in its own table of the state database, in plain
text, and is never listed, exported or returned after creation. Protect the database file and its backups like a
token store. Encrypting it at rest needs a key store of the orchestrator itself, which is still to be decided.

The text of an event (an issue's title and body, a comment) is written by whoever opened it: the ticket carries it as
untrusted text, and the agent should treat it as such. Keep the trigger's agent on tight guardrails.

## Testing note

Real GitHub deliveries cannot be proven from this repository's tests. They send HTTP requests to the server with
signatures computed by an independent HMAC, and run the poller against a `gh` stand-in. After setting a webhook, use
GitHub's "Recent deliveries" to confirm a `200`/`201`.
