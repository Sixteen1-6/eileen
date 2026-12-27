//! What a person at the terminal of `eileen mesh serve` reads while that runs ([`News`]): who is
//! paired, then who comes and who goes.
//!
//! - **A home that does not come is told of once**, when it was not there for [`HOMES_COME`] after
//!   the start: why not, where it was looked for, and what to do. This computer keeps the address at
//!   which it paired, and nobody at the home can see that another one is dialled.
//! - **It looks when it tells**, so a terminal that stood still for an hour is not told then of a home
//!   that has come meanwhile.
//! - **No computer fills the terminal** by coming and going. After a few lines about that the person
//!   reads how it is once every [`TURNS`].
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

use std::collections::BTreeMap;
use std::future::pending;
use std::time::Duration;

use eileen_mesh::backend::{Carry as _, Happened, MeshEvent, Reach};
use eileen_mesh::node::MachineId;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::Node;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::{Instant, sleep_until};

use super::places;
use crate::mesh::asks::name;

/// How long a home has time to be there before a person is told that it is not.
const HOMES_COME: Duration = Duration::from_secs(15);
/// How often the person reads in [`TURNS`] that one computer came or went.
const MAX_TURNS: u32 = 8;
const TURNS: Duration = Duration::from_mins(10);

/// What a node has to tell a person.
#[derive(Debug)]
pub(super) struct News {
    node: Node,
    /// What they read first.
    first: Option<String>,
    events: broadcast::Receiver<MeshEvent>,
    /// When to look for the homes, until that is done.
    look: Option<Instant>,
    /// Since when it is counted how often each computer came or went, and how often that was.
    turns: BTreeMap<MachineId, (Instant, u32)>,
}

impl News {
    /// What `node` has to tell from now on, after `first`.
    pub(super) fn new(node: &Node, first: String) -> Self {
        let look = Some(Instant::now() + HOMES_COME);
        let (first, events) = (Some(first), node.events());
        Self { node: node.clone(), first, events, look, turns: BTreeMap::new() }
    }

    /// The next lines, of which the first come at once. Dropping the future loses none.
    pub(super) async fn next(&mut self) -> String {
        if let Some(first) = self.first.take() {
            return first;
        }
        loop {
            let turns_end = self.turns.values().map(|(since, _)| *since + TURNS).min();
            let lines = tokio::select! {
                biased;
                () = until(self.look) => {
                    self.look = None;
                    who_is_missing(&self.node)
                }
                () = until(turns_end) => self.how_it_is(),
                event = self.events.recv() => match event {
                    Ok(event) => self.who_comes(&event),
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

    /// Who came or went, if `event` is that and the person did not read so too often.
    fn who_comes(&mut self, event: &MeshEvent) -> Option<String> {
        let is_there = match event.what {
            Happened::Up => true,
            Happened::Away => false,
            Happened::News(_) | Happened::Lost { .. } | Happened::Gone { .. } => return None,
        };
        let mut paired = self.node.paired().into_iter().map(|(paired, _)| paired);
        let one = paired.find(|one| one.machine() == Some(&event.machine))?;
        let turns = self.turns.entry(event.machine.clone());
        let (_, count) = turns.or_insert_with(|| (Instant::now(), 0));
        *count = count.saturating_add(1);
        let line = comes(&one, is_there);
        if *count == MAX_TURNS {
            let minutes = TURNS.as_secs() / 60;
            return Some(format!(
                "{line} It comes and goes all the time, so this is told again in {minutes} minutes."
            ));
        }
        (*count < MAX_TURNS).then_some(line)
    }

    /// How it is with the computers that came and went without a line since, once their time is over.
    fn how_it_is(&mut self) -> Option<String> {
        let now = Instant::now();
        let over = self.turns.extract_if(.., |_, (since, _)| *since + TURNS <= now);
        let untold = over.filter(|(_, (_, count))| *count > MAX_TURNS).map(|(machine, _)| machine);
        let untold: Vec<_> = untold.collect();
        let paired = self.node.paired().into_iter();
        let is_untold = |one: &Paired| one.machine().is_some_and(|one| untold.contains(one));
        let lines = paired.filter(|(one, _)| is_untold(one));
        let lines = lines.map(|(one, reach)| comes(&one, matches!(reach, Reach::Up { .. })));
        let lines = lines.collect::<Vec<_>>().join("\n");
        (!lines.is_empty()).then_some(lines)
    }
}

async fn until(due: Option<Instant>) {
    match due {
        Some(due) => sleep_until(due).await,
        None => pending().await,
    }
}

fn comes(one: &Paired, is_there: bool) -> String {
    let how = if is_there { "is connected" } else { "is away" };
    format!("{} {how}.", name(one.label()))
}

/// The homes that were not there since the start, if any, and what to do about each.
fn who_is_missing(node: &Node) -> Option<String> {
    let missing = node.paired().into_iter().filter_map(|(home, reach)| match reach {
        Reach::Away { since: None, why } if home.home() => {
            let why = why.map(|why| format!(": {why}")).unwrap_or_default();
            Some(format!(
                "{} is not there yet{why}. Does `eileen mesh serve` run there, and is it still at \
                 {}? If its address has changed, pair the two again. This computer goes on trying.",
                name(home.label()),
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
    use std::num::NonZeroUsize;

    use eileen_mesh::roster::Roster;
    use eileen_rt::channel;
    use eileen_rt::task::spawn;
    use tokio::time::timeout;

    use super::super::tests::node;
    use super::*;
    use crate::mesh::pairing::Nobody;

    #[tokio::test(start_paused = true)]
    async fn a_computer_that_comes_and_goes_without_end_is_told_of_a_few_times() {
        let machine = MachineId::from_random([2; 16]);
        let mut roster = Roster::new([0; 16], [200; 32]).unwrap();
        let laptop = Roster::new([2; 16], [2; 32]).unwrap().keys().public();
        roster.pair(laptop, "laptop", None).unwrap();
        roster.met(laptop, &machine).unwrap();
        let (node, _service) = node(roster, Nobody, Nobody);
        let (tells, events) = channel::broadcast(NonZeroUsize::new(64).unwrap());
        let mut news = News { first: None, look: None, events, ..News::new(&node, String::new()) };
        for _ in 0..2 {
            let begins = Instant::now();
            for what in [Happened::Up, Happened::Away].into_iter().cycle().take(40) {
                assert!(tells.send(MeshEvent { machine: machine.clone(), what }).is_ok());
            }
            let mut read = Vec::new();
            for _ in 0..MAX_TURNS {
                read.push(news.next().await);
            }
            assert_eq!(read[..2], ["laptop is connected.", "laptop is away."]);
            let last = "laptop is away. It comes and goes all the time, so this is told again in 10 \
                        minutes.";
            assert_eq!(read[7], last);
            assert_eq!(begins.elapsed(), Duration::ZERO);
            // The rest of them is not told, but how it is then.
            assert_eq!(news.next().await, "laptop is away.");
            assert_eq!(begins.elapsed(), TURNS);
        }
        // Nor is it told again how it is with one that was told of each time.
        assert!(tells.send(MeshEvent { machine, what: Happened::Up }).is_ok());
        assert_eq!(news.next().await, "laptop is connected.");
        let more = timeout(3 * TURNS, news.next()).await;
        assert!(more.is_err(), "{more:?}");
    }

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
