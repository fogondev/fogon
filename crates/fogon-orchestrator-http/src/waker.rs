//! The long-poll's wake-up with tokio (the core only says when to wake).

use std::time::Duration;

use async_trait::async_trait;
use fogon_core::work::application::QueueWaker;
use tokio::sync::Notify;

/// A [`QueueWaker`] on a tokio [`Notify`]: `wake` rouses every claim waiting now, `wait` sleeps
/// until then or until its cap.
#[derive(Debug, Default)]
pub struct TokioWaker(Notify);

#[async_trait]
impl QueueWaker for TokioWaker {
    fn wake(&self) {
        self.0.notify_waiters();
    }

    async fn wait(&self, max_ms: u64) {
        // `notified()` is registered at its first poll, which the claim handler makes before it
        // looks at the queue, so a wake between the look and the wait is not lost.
        let notified = self.0.notified();
        let _ = tokio::time::timeout(Duration::from_millis(max_ms), notified).await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use super::*;

    #[tokio::test]
    async fn a_wake_ends_the_wait_and_the_cap_ends_it_too() {
        let waker = Arc::new(TokioWaker::default());
        let waiting = {
            let waker = waker.clone();
            tokio::spawn(async move {
                let started = Instant::now();
                waker.wait(10_000).await;
                started.elapsed()
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        waker.wake();
        assert!(waiting.await.expect("task") < Duration::from_secs(5));
        let started = Instant::now();
        waker.wait(30).await;
        assert!(started.elapsed() >= Duration::from_millis(25));
    }
}
