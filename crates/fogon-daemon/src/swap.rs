//! A value several parts of the daemon read while one writer replaces it (the factory, the chat
//! roster, the pass's repositories after a project is added or removed).

use std::sync::{Arc, PoisonError, RwLock};

/// The current `Arc<T>`. A reader takes a snapshot with [`Swap::get`] and keeps it as long as it
/// needs; [`Swap::set`] never waits for readers and never changes a snapshot already taken.
pub(crate) struct Swap<T>(RwLock<Arc<T>>);

impl<T> Swap<T> {
    pub(crate) fn new(value: Arc<T>) -> Self {
        Self(RwLock::new(value))
    }

    /// The current value.
    pub(crate) fn get(&self) -> Arc<T> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Replaces the value; readers that already have a snapshot keep theirs.
    pub(crate) fn set(&self, value: Arc<T>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_outlives_the_replacement() {
        let swap = Swap::new(Arc::new(1));
        let old = swap.get();
        swap.set(Arc::new(2));
        assert_eq!((*old, *swap.get()), (1, 2));
    }
}
