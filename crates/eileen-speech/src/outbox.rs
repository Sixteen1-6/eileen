//! Not built yet: the listening events on their way to the core, in one queue of at most 1,024.
//!
//! The core drops an end of turn once a newer turn of its source has started, so no event may
//! pass an end of its own source that still waits for its words. Such an end goes out with the
//! number of the window that ended the turn
//! ([`Replies::event_at`](crate::pipe::Replies::event_at)), and until then the turn counts as
//! open. When the queue is full, the oldest waiting end goes out without its words. A break in
//! capture drops the turn that is open, never an end already here.
