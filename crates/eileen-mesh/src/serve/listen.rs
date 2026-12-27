//! Answering whoever connects to this computer.

use std::convert::Infallible;
use std::future::{Future, poll_fn};
use std::io;
use std::net::{IpAddr, Ipv6Addr};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use eileen_rt::task::panic_message;
use tokio::time::{Instant, sleep_until};

use super::Node;
use super::log::Seldom;
use super::net::{Listener, Wire};
use super::several::Several;
use crate::conn::{Accepted, accept};

/// The most connections that have not linked yet. Each is an open file, of which a program that was
/// started from a terminal on macOS may often have 256 and no more.
pub const MAX_STRANGERS: usize = 128;
/// The pause after an accept that failed, most often since the process has too many files open.
const ACCEPT_AGAIN: Duration = Duration::from_secs(1);

/// Answers whoever connects, for as long as it is polled.
///
/// Anybody can connect and say nothing, and has a few seconds to prove more. Once all places are
/// taken a new connection gets the oldest one of whoever holds the most. So whoever does it over
/// and over takes places from itself, unless it counts as one with a paired computer
/// ([`origin`]) or as very many: then it keeps that computer out by taking all places while that
/// one proves itself.
pub(super) async fn listen(node: &Node, mut listener: Box<dyn Listener>) -> Infallible {
    let mut strangers = Several::new();
    let mut from = Instant::now();
    let (faults, failures) = (Seldom::default(), Seldom::default());
    loop {
        let accepts = async {
            sleep_until(from).await;
            listener.accept().await
        };
        let accepted = tokio::select! {
            biased;
            Some(ended) = strangers.next() => {
                if let Err(fault) = ended {
                    faults.log(|| {
                        tracing::error!("pii.message" = %fault, "a fault ended a connection");
                    });
                }
                continue;
            }
            accepted = accepts => accepted,
        };
        match accepted {
            Ok((stream, address)) => {
                if strangers.names().len() >= MAX_STRANGERS {
                    let place = crowded(&strangers.names());
                    strangers.end(place);
                }
                strangers.push(origin(address), contained(answer(node, stream)));
            }
            // Only that one connection failed.
            Err(error) if is_one_connections(&error) => {}
            Err(error) => {
                failures.log(|| {
                    tracing::warn!(%error, "no connection from another computer could be taken");
                });
                from = Instant::now() + ACCEPT_AGAIN;
            }
        }
    }
}

/// Whom a connection counts for. One computer can have as many addresses of one IPv6 network as it
/// wants.
fn origin(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V4(address) => address.into(),
        IpAddr::V6(address) => Ipv6Addr::from_bits(address.to_bits() & (u128::MAX << 64)).into(),
    }
}

/// The oldest place of whoever holds the most, or of those who do.
fn crowded<'a>(places: &(impl Iterator<Item = &'a IpAddr> + Clone)) -> usize {
    let held = |one: &IpAddr| places.clone().filter(|other| *other == one).count();
    let most = places.clone().map(held).max();
    places.clone().position(|one| Some(held(one)) == most).unwrap_or_default()
}

fn is_one_connections(error: &io::Error) -> bool {
    use io::ErrorKind::{ConnectionAborted, ConnectionRefused, ConnectionReset, InvalidInput};
    // macOS gives no address for a connection over IPv6 that was reset already, which mio takes
    // for wrong input. A listener that is broken gives that kind too, with the system's code.
    let no_address = error.kind() == InvalidInput && error.raw_os_error().is_none();
    no_address || [ConnectionAborted, ConnectionRefused, ConnectionReset].contains(&error.kind())
}

/// Runs `answers`, or gives what it said when it panicked. Whoever connects is answered in the task
/// that runs the node, so a fault in this program must end that one connection and nothing else.
async fn contained(answers: impl Future<Output = ()>) -> Result<(), String> {
    let mut answers = pin!(answers);
    poll_fn(|context| {
        catch_unwind(AssertUnwindSafe(|| answers.as_mut().poll(context).map(Ok)))
            .unwrap_or_else(|panic| Poll::Ready(Err(panic_message(&*panic))))
    })
    .await
}

async fn answer(node: &Node, stream: Wire) {
    let mut guests = None;
    let accepted = match node.fresh() {
        Ok(fresh) => {
            let offer = || {
                let (offer, to) = node.front().offer()?;
                guests = Some(to);
                Some(offer)
            };
            accept(stream, &node.roster(), node.about(), offer, fresh).await
        }
        Err(end) => Err(end),
    };
    match accepted {
        Ok(Accepted::Linked(conn)) => match node.met(conn.key(), conn.peer()) {
            Ok(()) => node.connected(*conn).await,
            Err(error) => {
                // Unless it was forgotten just now.
                if let Some(contact) = node.contact(conn.key()) {
                    contact.let_go(error);
                }
                conn.close().await;
            }
        },
        Ok(Accepted::Meeting(guest)) => {
            // To whoever showed the code that it knew, and to nobody if that one waits no more.
            drop(guests.map(|guests| guests.try_send(guest)));
        }
        Err(end) => tracing::debug!(why = %end, "a connection ended before it was linked"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_place_of_whoever_holds_the_most_is_given_away() {
        let crowded = |holders: &[u8]| {
            let places: Vec<IpAddr> = holders.iter().map(|end| [10, 0, 0, *end].into()).collect();
            crowded(&places.iter())
        };
        assert_eq!(crowded(&[1, 2, 2, 3]), 1);
        assert_eq!(crowded(&[1, 2, 3, 3, 2, 3]), 2);
        assert_eq!(crowded(&[1, 2, 3]), 0, "among equals the oldest of all");
    }

    #[test]
    fn a_network_of_addresses_that_one_computer_can_use_counts_as_one() {
        let origin = |text: &str| origin(text.parse().unwrap()).to_string();
        assert_eq!(origin("2001:db8:1:2:aaaa::1"), origin("2001:db8:1:2:bbbb::2"));
        assert_ne!(origin("2001:db8:1:2::1"), origin("2001:db8:1:3::1"));
        assert_ne!(origin("10.0.0.1"), origin("10.0.0.2"));
        assert_eq!(origin("::ffff:10.0.0.1"), "10.0.0.1", "however the listener writes it");
    }
}
