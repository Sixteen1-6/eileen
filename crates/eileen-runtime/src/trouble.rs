//! One warning per kind of failure, for the components that retry on their own clock.

use std::fmt;

/// Logs the first failure of a kind as a warning, repeats at debug, and says when it clears,
/// so a full disk or a broken counter does not write a warning at every attempt.
#[derive(Debug)]
pub(crate) struct Trouble {
    what: &'static str,
    retry: &'static str,
    failing: bool,
}

impl Trouble {
    /// A kind of failure, `what`, which the component tries again as `retry` says.
    pub(crate) const fn new(what: &'static str, retry: &'static str) -> Self {
        Self { what, retry, failing: false }
    }

    /// The value of `result`, or `None` after logging its error.
    pub(crate) fn check<T, E: fmt::Display>(&mut self, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(value) => {
                if self.failing {
                    tracing::info!(what = self.what, "working again");
                }
                self.failing = false;
                Some(value)
            }
            Err(error) if self.failing => {
                tracing::debug!(what = self.what, %error, "still failing");
                None
            }
            Err(error) => {
                tracing::warn!(what = self.what, retry = self.retry, %error, "failed");
                self.failing = true;
                None
            }
        }
    }
}
