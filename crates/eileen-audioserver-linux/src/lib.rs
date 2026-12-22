//! Eileen's own client of the audio server on Linux, over the `PulseAudio` native protocol that
//! `PulseAudio` and `pipewire-pulse` serve (BUILD.md section 3.1; docs/LINUX.md section 4; WP10's
//! record, "The audio-server client on Linux"). It has no Windows twin.
//!
//! # Owns
//!
//! - The codec: [`tagstruct`]'s tagged values and [`packet`]'s frames, refusing what is over a
//!   cap or what the client never asked for, with [`fuzz_entry`] for `audioserver_packet`.
//! - [`AudioServer`] and its streams ([`RecordStream`], [`PlaybackStream`]), each on a thread of
//!   its own: the socket ([`socket_path`]), the handshake (`AUTH`, no shared memory, a cookie of
//!   zeros, then [`APPLICATION_NAME`]), requests ([`ServerInfo`]) and audio.
//! - [`AudioServerError`], which mirrors `PlatformError` and maps the server's error codes.
//!
//! # Does not own
//!
//! - The traits it will serve and `PlatformError` (`eileen-platform`, WP0); their adapters:
//!   `AudioEndpoints` in `eileen-audio-linux`, `SystemVolume` in `eileen-desktop-linux`.
//! - The server's lists, events and volume: later pull requests.
//!
//! # Invariants
//!
//! - Linux only (`cfg(target_os = "linux")`); no unsafe code (`forbid`).
//! - Every wait has the caller's deadline, the socket's connect included: the caller waits on a
//!   channel of one place with its budget, and past it drops its half without joining the thread,
//!   which ends at its next await or when the connect's path lookup returns.
//! - A request's reply is the packet with its tag; any other packet, and any audio, is dropped.
//!   16 requests may wait for the thread and 16 for replies; one past either is busy at once.
//! - A stream starts corked, moves audio through buffers allocated at its open, and its drop sends
//!   its delete and waits at most 50 ms for the reply. A record stream takes its own channel's
//!   audio alone; a playback stream fills nothing before it plays, then each request in whole
//!   sample frames, a part of one carried to the next.
//! - Nothing past a cap is read: a frame of at most [`packet::MAX_FRAME`], channel maps and
//!   volumes of at most [`tagstruct::MAX_CHANNELS`], properties of at most
//!   [`tagstruct::MAX_PROPERTY`], each length checked against the bytes left first. The fuzz
//!   target and the property tests over its corpus hold the codec to it.
//! - It never reads `~/.config/pulse/cookie` or any credential: the cookie is zeros.
//!
//! # Boundaries
//!
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`
//!   (section 3.1); uses `eileen-platform`, `eileen-stdx`, `rustix`, `thiserror` and `tokio`.
//!   `eileen-audio-linux` and `eileen-desktop-linux` may take it. Wire types: the protocol's.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-audioserver-linux`.
//! - Layers: unit tests of the codec and the socket's path; property tests over the fuzz corpus;
//!   integration tests in `tests/it/` against a fake server on a Unix socket in a folder of each
//!   test's own, which a guard removes: the handshake, the requests and the streams (`handshake`,
//!   `info`, `record`, `playback`), with what a server can do wrong; and session tests in
//!   `tests/session/` against `pipewire-pulse` on null sinks, in the Linux desktop lane alone. A bug
//!   starts as a fake server's script.
//!
//! # Traps
//!
//! - A server that checks the cookie lets the client in by the uid Linux attaches to its writes,
//!   which `SO_PASSCRED` on the client's own socket makes sure of. Without it, an `AUTH` written
//!   after the server's accept but before the server turns the option on carries no uid:
//!   `WSLg`'s `pulse/native` refused 21 of 900 such handshakes (WP10's record, Measured).
//! - A frame over the cap ends the connection: the stream would be out of step after it.
//! - A playback stream's first request is its creation reply's `missing`, and no `REQUEST` comes
//!   until those bytes are written: a client that waits for one never plays.
//! - A move is [`Trouble::Moved`], after a [`Trouble::Suspended`] on `pipewire-pulse` 1.6.2 (Ubuntu
//!   26.04) but not on 1.0.5 (24.04), so a suspension is no reason to open a stream again.
//!   `WirePlumber` moves a record stream on the default sink's monitor with the default; under
//!   `PulseAudio` it stays and hears nothing.
//! - Each connection has its own thread: the requests' one, which a process keeps one of, and one
//!   per stream, so a callback never waits behind a request, nor a request behind audio.
//!
//! # Logs and tracing
//!
//! - None yet: errors carry the call and the server's code, never a property's text.
//!
//! # Do not change without a decision record
//!
//! - That it is Eileen's own client on tokio, with no shared memory and no native library
//!   (WP10's proposed record, accepted by the amendment that added this crate's row).

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

mod client;
mod error;
pub mod fuzz_entry;
mod info;
pub mod packet;
mod playback;
mod record;
pub mod tagstruct;

pub use client::{APPLICATION_NAME, AudioServer, OLDEST_VERSION, PROTOCOL_VERSION, socket_path};
pub use error::AudioServerError;
pub use info::{ServerInfo, SinkInfo, SourceInfo};
pub use playback::{PlaybackSpec, PlaybackStream};
pub use record::{Channels, Rate, RecordSpec, RecordStream, STOP_WITHIN, Trouble};
