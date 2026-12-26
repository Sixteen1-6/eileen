//! What a person at the terminal of `eileen mesh serve` reads while that runs ([`News`]): who is
//! paired, then who comes and who goes.
//!
//! - **A home that does not come is told of once**, when it was not there for [`HOMES_COME`] after
//!   the start: why not, where it was looked for, and what to do. This computer keeps the address at
//!   which it paired, and nobody at the home can see that another one is dialled.
//! - **It looks when it tells**, so a terminal that stood still for an hour is not told then of a home
//!   that has come meanwhile.
//!
//! # Prior art
//!
//! Read on 2026-12-25.
//!
//! - Taken: a fault is shown only once it has lasted for a while, so nobody reads of one that passes
//!   by itself (Tailscale, 71dd0c84df, `Warnable.TimeToVisible` in `health/health.go`). Whatever
//!   writes has a thread of its own, and the end waits for that one for a short time only (tracing's
//!   appender, 17d0fa510b, `tracing-appender/src/non_blocking.rs`).
//! - Better here: the line says where the home was looked for, so a person sees at once when that is
//!   its old address.

use std::future::{Future, pending};
use std::io::Write;
use std::pin::pin;
use std::time::Duration;

use eileen_mesh::backend::{Carry as _, Happened, MeshEvent, Reach};
use eileen_mesh::serve::Node;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::{Instant, sleep_until};

use super::places;

/// How long a home has time to be there before a person is told that it is not.
const HOMES_COME: Duration = Duration::from_secs(15);

/// What a node has to tell a person.
#[derive(Debug)]
pub(super) struct News {
    node: Node,
    /// What they read first.
    first: Option<String>,
    events: broadcast::Receiver<MeshEvent>,
    /// When to look for the homes, until that is done.
    look: Option<Instant>,
}

impl News {
    /// What `node` has to tell from now on, after `first`.
    pub(super) fn new(node: &Node, first: String) -> Self {
        let look = Some(Instant::now() + HOMES_COME);
        Self { node: node.clone(), first: Some(first), events: node.events(), look }
    }

    /// Writes them into `shown` until `over`. That holds up whoever runs this for as long as nobody
    /// takes what is written.
    pub(super) async fn show<W: Write>(mut self, mut shown: W, over: impl Future<Output = ()>) {
        let mut over = pin!(over);
        loop {
            tokio::select! {
                biased;
                () = &mut over => return,
                // Nobody can read it when it cannot be written.
                lines = self.next() => drop(writeln!(shown, "{lines}")),
            }
        }
    }

    /// The next lines. Dropping the future loses none.
    pub(super) async fn next(&mut self) -> String {
        if let Some(first) = self.first.take() {
            return first;
        }
        loop {
            let lines = tokio::select! {
                biased;
                () = until(self.look) => {
                    self.look = None;
                    who_is_missing(&self.node)
                }
                event = self.events.recv() => match event {
                    Ok(event) => who_comes(&self.node, &event),
                    // So much happened that some of it was missed.
                    Err(RecvError::Lagged(_)) => None,
                    Err(RecvError::Closed) => pending().await,
                },
            };
            if let Some(lines) = lines {
                return lines;
            }
        }
    }
}

async fn until(due: Option<Instant>) {
    match due {
        Some(due) => sleep_until(due).await,
        None => pending().await,
    }
}

/// Who came or went, if `event` is that.
fn who_comes(node: &Node, event: &MeshEvent) -> Option<String> {
    let how = match event.what {
        Happened::Up => "is connected",
        Happened::Away => "is away",
        Happened::News(_) | Happened::Lost { .. } | Happened::Gone { .. } => return None,
    };
    let mut paired = node.paired().into_iter().map(|(paired, _)| paired);
    let one = paired.find(|one| one.machine() == Some(&event.machine))?;
    Some(format!("{} {how}.", one.label()))
}

/// The homes that were not there since the start, if any, and what to do about each.
fn who_is_missing(node: &Node) -> Option<String> {
    let missing = node.paired().into_iter().filter_map(|(home, reach)| match reach {
        Reach::Away { since: None, why } if home.home() => {
            let why = why.map(|why| format!(": {why}")).unwrap_or_default();
            Some(format!(
                "{} is not there yet{why}. Does `eileen mesh serve` run there, and is it still at \
                 {}? If its address has changed, pair the two again. This computer goes on trying.",
                home.label(),
                places(&home)
            ))
        }
        Reach::Up { .. } | Reach::Away { .. } => None,
    });
    let lines = missing.collect::<Vec<_>>().join("\n");
    (!lines.is_empty()).then_some(lines)
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use eileen_mesh::roster::Roster;
    use eileen_rt::task::spawn;
    use tokio::time::timeout;

    use super::super::tests::node;
    use super::*;
    use crate::mesh::pairing::Nobody;

    #[tokio::test(start_paused = true)]
    async fn a_home_that_does_not_come_is_told_of_once() {
        let mut roster = Roster::new([0; 16], [200; 32]).unwrap();
        let key = |number| Roster::new([number; 16], [number; 32]).unwrap().keys().public();
        roster.pair(key(1), "desk", Some("192.0.2.7:46370")).unwrap();
        roster.pair(key(2), "laptop", None).unwrap();
        roster.pair(key(3), "tower", Some("tower.local:1")).unwrap();
        for runs in [false, true] {
            let roster = Roster::read(&roster.write()).unwrap();
            let (node, service) = node(roster, Nobody, Nobody);
            let runs = runs.then(|| spawn("test.node", service.run(None, pending())));
            let mut news = News::new(&node, "Hello.".to_owned());
            assert_eq!(news.next().await, "Hello.");
            assert!(timeout(HOMES_COME / 2, news.next()).await.is_err(), "it may still come");
            let missing = timeout(HOMES_COME, news.next()).await.unwrap();
            // Why is known once it was dialled.
            let why = if runs.is_some() { ": the other computer could not be reached" } else { "" };
            let line = |home: &str, place: &str| {
                format!(
                    "{home} is not there yet{why}. Does `eileen mesh serve` run there, and is it \
                     still at {place}? If its address has changed, pair the two again. This \
                     computer goes on trying."
                )
            };
            let lines = [line("desk", "192.0.2.7:46370"), line("tower", "tower.local:1")];
            assert_eq!(missing, lines.join("\n"));
            let more = timeout(Duration::from_hours(1), news.next()).await;
            assert!(more.is_err(), "once is enough: {more:?}");
            if let Some(runs) = runs {
                runs.abort();
            }
        }
    }
}
