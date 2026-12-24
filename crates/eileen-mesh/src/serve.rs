//! This computer's node: its connections to the person's other computers (decision D96, BUILD.md
//! section 6.13, stage S2). [`Node`] is what the commands and the tools hold, and its [`Service`]
//! dials, listens and keeps the connections while it runs.
//!
//! - **One task keeps each paired computer**, whichever of the two dials. The computer that joined
//!   dials, since it knows where its home is.
//! - **The newest connection counts**, once it has greeted. A computer that returns with another
//!   address is taken at once, however long the old connection seems to live.
//! - **A quiet connection is doubted.** The home is dialled again beside it, and the old connection
//!   goes on until the new one has greeted.
//! - **Only a home gives orders.** Any other computer is refused ([`NOT_ALLOWED`]) whatever it asks.
//! - **Orders come first.** What the other computer asks is settled before it is told more news, so
//!   an agent that never stops writing can still be stopped.
//! - A home that reads too slowly for what happens is cut off ([`End::Cut`]), since it would not
//!   see the last entries missing. It dials again and reads on from the last it has.
//! - A home hears how each agent ended before a computer that closes says goodbye.
//!
//! # Prior art
//!
//! Read on 2026-12-24: Syncthing `lib/connections` (3875bc4), Tailscale `control/controlhttp` and
//! `derp/derphttp/mesh_client.go` (71dd0c8), and rust-libp2p `swarm/src/connection` (d1d9a59).
//!
//! - Taken: all places are dialled at once, each a little after the one before, and the first on
//!   which the computer proves itself wins (all three).
//! - Better here: the newest connection takes the place of the older, where Syncthing refuses it
//!   until the old one has been silent for five minutes. A quiet connection is replaced before it
//!   is given up, where all three first wait for its end. And strangers who hold every place that
//!   is not linked yet lose them to whoever comes, where Syncthing and libp2p refuse the newcomer.

mod dial;
mod keep;
mod link;
mod listen;
mod net;
mod node;
mod several;
#[cfg(test)]
mod tests;

pub use self::listen::MAX_STRANGERS;
pub use self::net::{Listener, Network, Stream, Tcp, Way, Wire};
pub use self::node::{Node, NodeError, Parts, Service};
#[cfg(doc)]
use crate::conn::End;

/// Refused: the asking computer is not one this computer takes orders from.
pub const NOT_ALLOWED: &str = "not_allowed";
