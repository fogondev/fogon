//! A countdown timer.

/// A timer that counts down in whole seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timer {
    remaining: u32,
}

impl Timer {
    /// A timer with `seconds` left.
    #[must_use]
    pub fn new(seconds: u32) -> Self {
        Self { remaining: seconds }
    }

    /// Seconds left.
    #[must_use]
    pub fn remaining(&self) -> u32 {
        self.remaining
    }

    /// Counts down by `seconds`, stopping at zero.
    pub fn tick(&mut self, seconds: u32) {
        self.remaining = self.remaining.saturating_sub(seconds);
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
