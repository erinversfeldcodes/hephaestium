//! Waiting without missing a stop.

use std::time::{Duration, Instant};

/// How often a wait looks to see whether it was told to stop.
const SLICE: Duration = Duration::from_millis(50);

/// Wait `wait`, or until the executor is told to stop, whichever is first.
pub fn sleep_unless_cancelled(wait: Duration) {
    let deadline = Instant::now().checked_add(wait);
    while deadline.is_none_or(|deadline| Instant::now() < deadline) && !heph::process::cancelled() {
        let left = deadline.map_or(SLICE, |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        std::thread::sleep(SLICE.min(left));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::sleep_unless_cancelled;

    #[test]
    fn a_wait_lasts_as_long_as_it_was_given_and_no_wait_is_none() {
        let began = Instant::now();
        sleep_unless_cancelled(Duration::from_millis(120));
        assert!(began.elapsed() >= Duration::from_millis(120));

        let began = Instant::now();
        sleep_unless_cancelled(Duration::ZERO);
        assert!(began.elapsed() < Duration::from_millis(50));
    }
}
