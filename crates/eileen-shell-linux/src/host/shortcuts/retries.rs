//! How often the shortcuts holder opens a session by itself while the portal is gone or leaves its
//! calls unanswered.

use std::time::Duration;

/// How long the holder waits before each session it opens by itself.
pub const PORTAL_RETRY_AFTER: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
];
