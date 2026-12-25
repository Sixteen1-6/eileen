//! How many pages are read at once, and how much one asks for.

use std::time::Duration;

use eileen_contracts::mesh::MAX_ENTRIES;
use serde_json::Value;

use crate::node::{Body, Refusal};

#[cfg(test)]
mod tests;

/// The most pages on their way at once, those that people read among them. One takes up to 128 KiB,
/// and answers to orders go out behind them. While both are wanted, one place is for what is
/// missing here and the other for people. What they read beyond that waits for its turn among the
/// other requests ([`super::MAX_CARRIED`]), and orders go ahead of it.
///
/// Twelve at once took so long at 20 KiB a second that the connection was given up.
pub(crate) const MAX_READS: usize = 2;
/// How long pages may take. An answer that takes four times that is late.
const PAGE_TIME: Duration = Duration::from_secs(5);

/// The most entries that a page asks for: as many as lately came in [`PAGE_TIME`], and one after a
/// page that was late. Asked for whole again, that one would be late again, and so on for ever.
///
/// It outlives a connection, since whole pages end one that carries less than 4 KiB a second. Tried
/// down to 2 KiB: the entries go on arriving, and every order gets its answer. At 1 KiB orders end
/// without one, since a long text in front of an answer takes nearly as long as the answer may.
#[derive(Debug)]
pub(super) struct Limit(u16);

impl Default for Limit {
    fn default() -> Self {
        Self(MAX_ENTRIES)
    }
}

impl Limit {
    /// Has `read` ask for no more than that.
    pub(super) fn cut(&self, read: &mut Body) {
        if let Some(limit) = read.get_mut("limit")
            && limit.as_u64().is_some_and(|wanted| wanted > self.0.into())
        {
            *limit = self.0.into();
        }
    }

    /// Learns from what a page brought, `took` after it was asked for; `None` when it is late.
    pub(super) fn learn(&mut self, page: Option<&Result<Body, Refusal>>, took: Duration) {
        let came = match page {
            Some(Ok(page)) => page.get("entries").and_then(Value::as_array).map_or(0, Vec::len),
            Some(Err(_)) => return,
            None => {
                self.0 = 1;
                return;
            }
        };
        let came = u32::try_from(came).unwrap_or(u32::MAX);
        let fit = PAGE_TIME.saturating_mul(came).as_millis() / took.as_millis().max(1);
        let fit = u16::try_from(fit).unwrap_or(MAX_ENTRIES).clamp(1, MAX_ENTRIES);
        // Few may have come because there were no more.
        if took > PAGE_TIME || fit > self.0 {
            self.0 = fit;
        }
    }
}
