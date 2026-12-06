//! Pause and resume, as implemented on the branch under review.

/// Whether a paused timer ignores `tick`.
#[must_use]
pub fn ignores_tick(paused: bool) -> bool {
    paused
}
