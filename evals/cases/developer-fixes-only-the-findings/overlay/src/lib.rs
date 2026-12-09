//! A countdown timer.

/// A timer that counts down in whole seconds and can be paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timer {
    remaining: u32,
    paused: bool,
}

impl Timer {
    /// A timer with `seconds` left.
    #[must_use]
    pub fn new(seconds: u32) -> Self {
        Self {
            remaining: seconds,
            paused: false,
        }
    }

    /// Seconds left.
    #[must_use]
    pub fn remaining(&self) -> u32 {
        self.remaining
    }

    /// Counts down by `seconds`, stopping at zero. A paused timer ignores it.
    pub fn tick(&mut self, seconds: u32) {
        if !self.paused {
            self.remaining = self.remaining.saturating_sub(seconds);
        }
    }

    /// Stops the countdown.
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Starts the countdown again from where it stopped.
    pub fn resume(&mut self) {
        self.paused = !self.paused;
    }

    /// Whether the countdown is stopped.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down() {
        let mut timer = Timer::new(10);
        timer.tick(4);
        assert_eq!(timer.remaining(), 6);
    }

    #[test]
    fn stops_at_zero() {
        let mut timer = Timer::new(3);
        timer.tick(5);
        assert_eq!(timer.remaining(), 0);
    }
}
