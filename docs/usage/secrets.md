# Secrets for agents and projects

Secrets are end to end encrypted (S6, D143): the orchestrator keeps ciphertext only, so its database and logs never hold
a plaintext secret. Only the runtimes you pick can open them.

## How it works

1. Each runtime makes an age (X25519) keypair at `fogon runtime register`. The public key goes to the orchestrator; the
   private key stays on the runtime's machine, stored like its token: the keychain, else the systemd credential
   `fogon-runtime-key`, else a 0600 file passed with `fogon runtime serve --key-file`. With `register --save-token`
   (no keychain) pass `--key-file <path>` to `register` to write the new key to that file.
2. `fogon secret set` reads the value from standard input, encrypts it once for each chosen runtime and uploads the
   ciphertexts. By default that is every runtime of the workspace that has a key; `--runtime <name>` (repeatable)
   narrows it.
3. When a run is claimed, the runtime gets only its own ciphertexts for the run's agent and project, decrypts them with
   its key and passes them to the agent process as environment variables (the private env file of the launcher; never
   an argument, never the prompt).
4. Every secret value is replaced by `[redacted:<NAME>]` in the run's events, result and failure text before they leave
   the runtime.

If a secret has no ciphertext for the runtime that claimed the run (or the runtime has no key, or the key changed), the
run fails before anything is launched, with an error that names the secret and the runtime.

## In the desktop app

The **Secrets** screen does the same as `fogon secret set/ls/rm` for the selected workspace and adds the
pending state: a secret is pending for every runtime that has a key and no ciphertext of it (a runtime that registered
after the secret was set). The value is typed into a masked field, sent once to `fogond` over the local connection
and encrypted there with the same code the CLI uses, to every runtime with a key or the ones you tick; only ciphertext
reaches the orchestrator. `fogond` never answers, logs or stores the value. A value or name that the CLI refuses is
refused with the same words. Local mode answers `501 not_supported`. See `docs/usage/desktop.md`.

## Rules

- Scope: `--agent <name>` (every run of that agent) or `--project <name>` (every run of that project). When both define
  the same name, the project secret wins.
- Name: 1 to 64 letters, digits or `_`, not starting with a digit, never `FOGON_*`.
- Value: one line of UTF-8 text, at most 16 KiB. Multi-line values are refused (an env file cannot carry them).
- Setting a secret again replaces all its ciphertexts: a runtime left out (unticked in the app, or not named with
  `--runtime`) loses it. Deleting an agent deletes its secrets.
- Runtimes are matched by name. A runtime that registers again, or runs `fogon runtime key` and gets a new key, can no
  longer open its old ciphertexts: set them again.
- A runtime added after a secret was set has no ciphertext for it until the secret is set again: the orchestrator cannot
  encrypt on your behalf (it never sees the value). `fogon secret ls` shows which runtimes hold each secret.

## MCP servers

An agent's MCP servers name the secrets they need (`fogon agent mcp add --secret ACME_TOKEN`). The run resolves each from
the workspace's secrets: a `stdio` server gets an environment variable with the secret's name, an `http` server gets
`Authorization: Bearer <value>`. A missing secret fails the run with `secret_missing` (naming the server and the secret)
before anything starts. Declared servers never receive `FOGON_RUN_SECRET`. See [Guardrails](guardrails.md#mcp-servers-and-their-tools).

## Redaction

Every value of a run is replaced by `[redacted:<name>]` before it leaves the runtime: in the run's events, its result,
its failure text and the arguments its agent sends through the tool gateway (a delivered result, a reported problem, a
memory note). Redaction matches the value as written (and its JSON-escaped spelling): a value the agent encodes
(base64, URL encoding) or splits is not recognized, and a very short value redacts every place it appears, so give
secrets real length.

## The check on a pull request

Inside a run, `fogon check` fails when a secret of the run appears in the lines the pull request adds (D102, S6).

- The runtime exports `FOGON_SECRET_NAMES` next to the secrets, a comma separated list of their names (never values).
  `fogon check` reads the values from those variables, reads the pull request's diff with `gh pr diff` and looks for
  each value as written, base64-encoded and URL-encoded in the added lines only (removing a secret passes).
- The failure names the secret and the place, for example `API_KEY in src/config.rs:4 (as written)`; it never prints
  the value. The exit code is 1; with `--json` the verdict has a `secret_scan` entry with the same findings. If the
  diff cannot be read, the exit code is 4 (could not be checked), never a pass.
- Outside a run (no `FOGON_SECRET_NAMES`) the scan is skipped and `fogon check` says so in one line on stderr; nothing
  else changes.

Limits: values shorter than 8 bytes are not scanned (they match by chance; the check says which ones it skipped), and
so are values the agent transforms in any other way (split, reversed, encrypted, hex, base64 of a longer text that does
not align with the value). Give secrets real length. The scan is a net, not a guarantee: keep secrets out of the
repository on purpose too. The host does not refuse `link_pr` by scanning the work directory (not done yet).
