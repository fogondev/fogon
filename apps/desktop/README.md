# Fogón desktop

Tauri 2 shell with a React app. The webview talks to `fogond` itself; the Rust side only finds (or starts) the daemon
and checks it (`fogond_connection`, `fogond_start`).

## Finding `fogond`

On launch the app reads `~/.fogon/fogond.json`. With no live daemon it starts `fogond` once (and again from the
"Start fogond" button). The binary is looked up only in `~/.fogon/bin`, `~/.cargo/bin`, `/opt/homebrew/bin` and `/usr/local/bin`
(never `PATH`) and is refused unless it is a regular executable of your user or root that nobody else can write. Its
output goes to `~/.fogon/fogond.log`.

## Build the `.dmg`

```sh
pnpm --filter desktop tauri build
```

The `.dmg` lands in `src-tauri/target/release/bundle/dmg/` (the `.app` is in `bundle/macos/`). It is signed ad hoc
(`signingIdentity: "-"`, D56): no Apple Developer account and no notarization. The `.dmg` step drives Finder with
AppleScript; on a headless session run it with `CI=true` to skip that cosmetic step.

## Open it the first time

macOS blocks an app that is not notarized. Drag Fogon to Applications and open it once; when macOS refuses, open
System Settings, Privacy & Security, scroll to the message about Fogon and click "Open Anyway", then confirm. After
that it opens normally.
