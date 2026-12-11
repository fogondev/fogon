# fogon-provider-emulator

A scripted stand-in for a provider CLI such as `claude` (D48), so tests and PR demos exercise host probes without a
real login and without spending tokens. Dev and test tool: never a normal dependency of another crate, never
published. Design: spec FOGO-54 (decisions 8 and 9), in git history.

To pose as `claude`, put a symlink or copy named `claude` that points to the binary first in `PATH`. The script is the
file named by `FOGON_PROVIDER_EMULATOR_SCRIPT`; when that variable is unset (as in the cleared environment of
`fogon doctor`'s second probe) the emulator reads `fogon-provider-emulator.json` from the directory it was invoked by,
when it was invoked by an absolute path.

Script (version 1): `rules` are tried in order and the first whose `args` equal the invocation's arguments (or, with
`args_contain`, whose arguments include every one of those, in any position; a rule needs one of the two) and whose
`env` conditions (`equals`, `suffix`, `unset`) all hold wins. A rule gives optional `sleep_ms` (0-60000), `stdout`,
`stderr` and a required `exit`. Optional `log` (absolute path) gets one JSON line per invocation with `args`,
`config_dir`, `oauth_token_set` and `rule`; no variable value is logged except `CLAUDE_CONFIG_DIR`.

Exit 97: no rule matched. Exit 98: no script, or the script is missing or invalid (unknown fields are rejected).

Examples, with the answers of the real Claude Code 2.1.337 (`claude auth status` prints JSON; exit 0 logged in, 1 not):

- `examples/claude-project.json`: every project agent logs in with `CLAUDE_CODE_OAUTH_TOKEN` (the Mac mini today); without the
  token none is logged in.
- `examples/claude-mixed.json`: `fogon` has a login of its own, `web` is not logged in even with the token, the
  others log in with the token.

`examples/demo.sh` runs `fogon doctor --host local` against the Multica emulator and these scripts:

```sh
cargo build -p fogon-cli -p fogon-multica-emulator -p fogon-provider-emulator
crates/fogon-provider-emulator/examples/demo.sh
```
