//! How often the shortcuts holder opens a session by itself while the portal is gone or leaves its
//! calls unanswered. Each of its calls has the bus start the portal, which nothing else may do:
//! xdg-desktop-portal's unit (1.18.4 to 1.20.3) is `Type=dbus` with no `Restart=`, so one that
//! crashed comes back once something calls it. The opens are limited, since a portal that dies at
//! each of them would be started and crashed without end, with every other app's requests to it.

use std::time::Duration;

/// How long the holder waits before each session it opens by itself, in turn, once the portal
/// has gone or has left one unanswered. The first is short, so that a portal that died comes back
/// soon, and long enough that one being restarted has taken its name again first, and that a
/// portal stopped at sign-out is not started again while the session ends.
pub const PORTAL_RETRY_AFTER: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
];

/// The waits, and how the opens have gone since the desktop last answered a bind.
#[derive(Debug)]
pub(super) struct Retries {
    waits: Vec<Duration>,
    /// Every open, whatever it came to.
    opens: usize,
    /// Those that found a portal, which either served a session and went before it answered a
    /// bind, or left the open unanswered.
    met: usize,
}

impl Retries {
    /// No opens yet, with these waits between them.
    pub(super) const fn new(waits: Vec<Duration>) -> Self {
        Self { waits, opens: 0, met: 0 }
    }

    /// Counts an open, and whether it met a portal.
    pub(super) const fn opened(&mut self, met: bool) {
        self.opens = self.opens.saturating_add(1);
        if met {
            self.met = self.met.saturating_add(1);
        }
    }

    /// Starts over: the desktop has answered a bind.
    pub(super) const fn answered(&mut self) {
        (self.opens, self.met) = (0, 0);
    }

    /// How long to wait before the next open of the holder's own; `None` once there has been one
    /// more than there are waits. The first wait comes before the first open and after it, since
    /// a holder may open at once, when a backend goes, or wait first, when the portal does.
    pub(super) fn wait(&self) -> Option<Duration> {
        self.waits.get(self.opens.saturating_sub(1)).copied()
    }

    /// Whether the portal's next owner is opened on at once: until one more open than there are
    /// waits has met a portal and come to nothing. An open that met none does not count, so a
    /// portal that comes long after the last wait still gets the shortcuts.
    pub(super) const fn welcomes_an_owner(&self) -> bool {
        self.met <= self.waits.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAITS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];

    #[test]
    fn a_portal_that_leaves_every_open_unanswered_gets_one_more_than_there_are_waits() {
        let mut retries = Retries::new(WAITS.to_vec());
        assert_eq!(retries.wait(), Some(WAITS[0]), "before the first open");
        for wait in [Some(WAITS[0]), Some(WAITS[1]), None] {
            assert!(
                retries.welcomes_an_owner(),
                "a new owner is opened on at once before {wait:?}"
            );
            retries.opened(true);
            assert_eq!(retries.wait(), wait, "after another open");
        }
        assert!(!retries.welcomes_an_owner(), "nor is a new owner opened on by then");
        retries.answered();
        assert_eq!(retries.wait(), Some(WAITS[0]), "an answered bind starts the waits over");
        assert!(retries.welcomes_an_owner(), "and has new owners opened on again");
    }

    #[test]
    fn a_portal_that_comes_after_the_last_wait_is_opened_on() {
        let mut retries = Retries::new(WAITS.to_vec());
        for _ in 0..10 {
            retries.opened(false);
        }
        assert_eq!(retries.wait(), None, "no more opens while there is no portal");
        assert!(retries.welcomes_an_owner(), "one on the portal that comes in the end");
    }

    #[test]
    fn without_waits_only_a_new_owner_is_opened_on() {
        let retries = Retries::new(Vec::new());
        assert_eq!(retries.wait(), None, "none of the holder's own");
        assert!(retries.welcomes_an_owner(), "the next owner");
    }

    #[test]
    fn the_default_waits_grow_from_a_short_one() {
        assert!(PORTAL_RETRY_AFTER.is_sorted(), "{PORTAL_RETRY_AFTER:?}");
        assert!(PORTAL_RETRY_AFTER[0] > Duration::ZERO, "a restart's new owner comes first");
    }
}
