# fogon-provider-emulator

A scripted stand-in for a provider CLI such as `claude` (D48), so tests and PR demos exercise host probes without a
real login and without spending tokens. Dev and test tool: never a normal dependency of another crate, never
published. Design: `.fogon/specs/FOGO-54.md` (decisions 8 and 9).

To pose as `claude`, put a symlink or copy named `claude` that points to the binary first in `PATH`, and set
`FOGON_PROVIDER_EMULATOR_SCRIPT` to a script such as `examples/claude-brigade.json`.

Script (version 1): `rules` are tried in order and the first whose `args` equal the invocation's arguments and whose
`env` conditions (`equals`, `suffix`, `unset`) all hold wins. A rule gives optional `sleep_ms` (0-60000), `stdout`,
`stderr` and a required `exit`. Optional `log` (absolute path) gets one JSON line per invocation with `args`,
`config_dir`, `oauth_token_set` and `rule`; no variable value is logged except `CLAUDE_CONFIG_DIR`.

Exit 97: no rule matched. Exit 98: script variable unset, or script missing or invalid (unknown fields are rejected).

The `demo.sh` that runs `fogon doctor --host` against this emulator comes with Part C of FOGO-54.
