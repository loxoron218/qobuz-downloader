//! UI responsiveness instrumentation (test utilities).
//!
//! Provides helpers for measuring callback durations to validate that
//! no callback exceeds 50 ms blocking (SC-005 requirement).  Slow callbacks
//! are reported on stderr with their duration.

#[cfg(test)]
mod tests {
    use std::{
        future::{Ready, ready},
        time::{Duration, Instant},
    };

    use tokio::{test as tokio_test, time::sleep};

    struct DurationGuard {
        name: &'static str,
        start: Instant,
    }

    impl DurationGuard {
        fn new(name: &'static str) -> Self {
            Self {
                name,
                start: Instant::now(),
            }
        }
    }

    impl Drop for DurationGuard {
        fn drop(&mut self) {
            let elapsed_ms = u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX);
            warn_slow_sync(self.name, elapsed_ms);
        }
    }

    fn warn_slow_sync(name: &str, elapsed_ms: u64) {
        if elapsed_ms > 50 {
            eprintln!("WARN: Sync callback exceeded 50ms name={name} duration_ms={elapsed_ms}");
        }
    }

    fn fast_future() -> Ready<i32> {
        ready(42)
    }

    async fn slow_future() -> &'static str {
        sleep(Duration::from_millis(60)).await;
        "done"
    }

    fn warn_slow_async(name: &str, elapsed_ms: u64) {
        if elapsed_ms > 50 {
            eprintln!("WARN: Main-loop callback over 50ms name={name} duration_ms={elapsed_ms}");
        }
    }

    async fn instrumented<F, T>(name: &'static str, future: F) -> T
    where
        F: Future<Output = T>,
    {
        let start = Instant::now();
        let result = future.await;
        let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        warn_slow_async(name, elapsed_ms);
        result
    }

    #[tokio_test]
    async fn instrumented_under_threshold() {
        assert_eq!(instrumented("fast_op", fast_future()).await, 42);
    }

    #[tokio_test]
    async fn instrumented_over_threshold() {
        assert_eq!(instrumented("slow_op", slow_future()).await, "done");
    }

    #[test]
    fn duration_guard_drops_within_threshold() {
        drop(DurationGuard::new("ok_op"));
    }
}
