//! Media sessions over MPRIS against fake players on a private bus (`fake`): the listing and
//! the control calls (`sessions`), the stream of changes (`watch`), the `MediaSessions` trait
//! through the bridge (`media`), and the trait's conformance suite on it (`conformance`).

mod conformance;
mod fake;
mod media;
mod sessions;
mod watch;
