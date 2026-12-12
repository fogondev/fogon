# Secrets for agents and projects

Secrets are end to end encrypted (S6, D143): the orchestrator keeps ciphertext only, so its database and logs never hold
a plaintext secret. Only the runtimes you pick can open them.

## How it works

1. Each runtime makes an age (X25519) keypair at `fogon runtime register`. The public key goes to the orchestrator; the
   private key stays on the runtime's machine, stored like its token: the keychain, else the systemd credential
   `fogon-runtime-key`, else a 0600 file passed with `fogon runtime serve --key-file`. With `register --print-token`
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

## Rules

- Scope: `--agent <name>` (every run of that agent) or `--project <name>` (every run of that project). When both define
  the same name, the project secret wins.
- Name: 1 to 64 letters, digits or `_`, not starting with a digit, never `FOGON_*`.
- Value: one line of UTF-8 text, at most 16 KiB. Multi-line values are refused (an env file cannot carry them).
- Setting a secret again replaces all its ciphertexts. Deleting an agent deletes its secrets.
- Runtimes are matched by name. A runtime that registers again, or runs `fogon runtime key` and gets a new key, can no
  longer open its old ciphertexts: set them again.
- A runtime added after a secret was set has no ciphertext for it until the secret is set again: the orchestrator cannot
  encrypt on your behalf (it never sees the value). `fogon secret ls` shows which runtimes hold each secret.

## Redaction

Every value of a run is replaced by `[redacted:<name>]` before it leaves the runtime: in the run's events, its result,
its failure text and the arguments its agent sends through the tool gateway (a delivered result, a reported problem, a
memory note). Redaction matches the value as written (and its JSON-escaped spelling): a value the agent encodes
(base64, URL encoding) or splits is not recognized, and a very short value redacts every place it appears, so give
secrets real length.
