//! This computer's node: its connections to the person's other computers (decision D96, BUILD.md
//! section 6.13, stage S2). [`Node`] is what the commands and the tools hold, and its [`Service`]
//! dials, listens and keeps the connections while it runs.
//!
//! - **One task keeps each paired computer**, whichever of the two dials. The computer that joined
//!   dials, since it knows where its home is. A fault in this program ends that task, which begins
//!   again a few seconds later. One that comes while somebody is answered ends that connection.
//! - **The newest connection counts**, once it has greeted, and no other one to that computer runs. A
//!   computer that returns with another address is taken at once, however long the old connection
//!   seems to live.
//! - **A quiet connection is doubted.** The home is dialled again beside it, and the old connection
//!   goes on until the new one has greeted.
//! - **Strangers wait outside.** Whoever connects has a few seconds to prove who it is, in one of
//!   [`MAX_STRANGERS`] places. Once those are taken the newcomer gets the oldest of whoever holds
//!   the most, so somebody elsewhere keeps no paired computer out, however fast they connect.
//!   Somebody at its own address, behind the same router for one, or with an address for each
//!   place, has to take all places while it proves itself. Where what is sent takes 50 ms that is
//!   about 500 connections a second.
//! - **Pairing takes a code and two yeses.** One computer shows a code ([`Node::invite`]), which is
//!   typed on the other ([`Node::join`]). Then both show one value ([`Candidate::comparison`]), and
//!   at each a person says yes if it is the same on both. The one that showed the code is the
//!   other's home from then on.
//! - **Only a home gives orders.** Any other computer is refused ([`NOT_ALLOWED`]) whatever it asks.
//! - **The bypass mode counts here only while something here shows it** ([`Node::modes`]). Home hears
//!   at once when somebody here ends it.
//! - **Orders come first.** What the other computer asks is settled before it is told more news, so
//!   an agent that never stops writing can still be stopped.
//! - A home that reads too slowly for what happens is cut off ([`End::Cut`]), since it would not
//!   see the last entries missing. It dials again and reads on from the last it has.
//! - A home that has read all it missed hears how each agent ended before a computer that closes
//!   says goodbye, if it takes that in within [`LAST_NEWS_DEADLINE`] and was not more than 1024
//!   entries behind. Any other hears from the computer's next run that those agents are gone.
//!
//! # Prior art
//!
//! Read on 2026-12-24: Syncthing `lib/connections` (3875bc4), Tailscale `control/controlhttp` and
//! `derp/derphttp/mesh_client.go` (71dd0c84d), and rust-libp2p `swarm/src/connection` (d1d9a59).
//!
//! - Taken: all places are dialled at once, each a little after the one before, and the first on
//!   which the computer proves itself wins (all three).
//! - Better here: the newest connection takes the place of the older, where Syncthing refuses it
//!   until the old one has been silent for five minutes. And a quiet connection is replaced before
//!   it is given up, where Syncthing and Tailscale first wait for its end.

mod dial;
mod keep;
mod link;
mod listen;
mod log;
mod modes;
mod net;
mod node;
mod pair;
mod permits;
mod several;
#[cfg(test)]
mod tests;

use std::time::Duration;

pub use self::listen::MAX_STRANGERS;
pub use self::modes::{Modes, Shown};
pub use self::net::{Later, Listener, Network, Stream, Tcp, Way, Wire};
pub use self::node::{Keep, Node, NodeError, Parts, Random, Service};
pub use self::pair::{Candidate, Guest, Invite};
pub use self::permits::{Permits, Request, Started};
#[cfg(doc)]
use crate::conn::End;
pub use crate::remote::Shows;

/// Refused: the asking computer is not one this computer takes orders from.
pub const NOT_ALLOWED: &str = "not_allowed";
/// How long a home has to take in what it was not told yet, once this computer's host has closed.
pub const LAST_NEWS_DEADLINE: Duration = Duration::from_secs(5);
/// How long a node that ends waits until it is stored who is paired.
pub const LAST_STORE_DEADLINE: Duration = Duration::from_secs(1);
