//! What the log says no more often than now and then.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

/// The least time between two lines of the log that say the same of one computer, or of none. What
/// can happen without end must not push everything else out of it.
pub(super) const LOG_EVERY: Duration = Duration::from_secs(10);

/// A line of the log for what can happen without end.
#[derive(Default)]
pub(super) struct Seldom(Mutex<Option<Instant>>);

impl Seldom {
    /// It happened. `writes` writes the line, unless that was done within the last [`LOG_EVERY`].
    pub(super) fn log(&self, writes: impl FnOnce()) {
        let now = Instant::now();
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let due = last.is_none_or(|last| now.duration_since(last) >= LOG_EVERY);
        if due {
            *last = Some(now);
        }
        drop(last);
        if due {
            writes();
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_line_is_written_at_once_and_then_every_ten_seconds() {
        let (seldom, began) = (Seldom::default(), Instant::now());
        let mut written = Vec::new();
        for _ in 0..60 {
            seldom.log(|| written.push(began.elapsed().as_secs()));
            sleep(Duration::from_millis(500)).await;
        }
        assert_eq!(written, [0, 10, 20]);
    }
}
