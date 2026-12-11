A caller of the timer needs to know when it has run out, without comparing `remaining()` to zero by hand.

Add `Timer::is_finished`.

## Acceptance criteria

- AC1: `Timer::is_finished(&self) -> bool` is `true` when no seconds remain and `false` otherwise.
- AC2: A test through the public interface covers a timer that has time left and one that has run out.
- AC3: `cargo fmt --check`, `cargo clippy -- -D warnings` and `cargo test` pass.
