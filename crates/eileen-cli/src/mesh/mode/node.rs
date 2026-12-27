//! What whoever sits at a computer reads of the bypass mode that its homes have turned on for their
//! agents there, in the terminal of `eileen mesh serve` (BUILD.md sections 2.20 and 6.13, stage S2).
//!
//! - **It has two halves.** The agents hear that a time is over only while somebody waits for that
//!   ([`Modes::changed`]), and a terminal takes no line for as long as somebody holds it. So [`Link`]
//!   waits beside the node, and [`Board`] is the [`Side`] that shows on the terminal's own thread
//!   what it passes on.
//! - **Nothing is allowed before a person could read that it is.** The node hears that one stands
//!   ([`Modes::stands`]) once the terminal has shown its line, and only then does its home hear that
//!   it is on here.
//! - **Nothing goes on that nobody could see.** All of it ends once a line about it cannot be
//!   written, and within some seconds once the terminal has gone. So it does once the terminal has
//!   stood still for too long ([`STILL`]), as while somebody selects text in a Windows console or has
//!   stopped it with Ctrl+S: what is typed there then, `off` too, is not heard either.
//! - **Whoever sits there ends it** with one line and without a question, whether its home can be
//!   reached or not. A line that comes while nothing is on ends nothing later.
//!
//! # Prior art
//!
//! `RustDesk` (c73b624d42, `src/server/connection.rs`), read on 2026-12-25, shows each connection in
//! a window at the computer that is controlled. If that window does not open within some seconds,
//! the connection ends on Windows and goes on unseen elsewhere. Here it ends everywhere, and each of
//! its lines says until when it lasts and how to end it.

use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, pending};
use std::io::Write;
use std::mem;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::BypassId;
use eileen_mesh::serve::{Later, Modes, Shown};
use tokio::sync::{Notify, watch};
use tokio::time::{Instant, sleep};

use super::{On, SAYS_AGAIN, left};
use crate::mesh::asks::name;
use crate::mesh::asks::terminal::Side;
use crate::mesh::talk::Talk;

/// How often the time that is left is looked at. A timer for its end would ring late after a sleep.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How long the terminal can stand still while anything is on, or before it has shown that it is.
const STILL: Duration = Duration::from_secs(10);

/// What is on here: [`Modes`], or a test's own.
pub(in crate::mesh) trait Source {
    /// [`Modes::now`].
    fn now(&self) -> Vec<Shown>;
    /// [`Modes::changed`].
    fn changed(&mut self) -> impl Future<Output = ()> + Send;
    /// [`Modes::stands`].
    fn stands(&self, id: BypassId);
    /// [`Modes::end`].
    fn end(&self, id: BypassId);
}

impl Source for Modes {
    fn now(&self) -> Vec<Shown> {
        Self::now(self)
    }

    async fn changed(&mut self) {
        Self::changed(self).await;
    }

    fn stands(&self, id: BypassId) {
        Self::stands(self, id);
    }

    fn end(&self, id: BypassId) {
        Self::end(self, id);
    }
}

/// The two halves that show these `modes` in one terminal.
pub(in crate::mesh) fn halves<S: Source>(modes: S) -> (Link<S>, Board) {
    let (passes, on) = watch::channel(Passed::default());
    let (tells, seen) = watch::channel(Seen::default());
    let off = Arc::new(Notify::new());
    let there = There { on, seen: tells, off: Arc::clone(&off) };
    let board = Board { there: Some(there), ..Board::default() };
    (Link { modes, on: passes, seen, off, waits: None, told: BTreeSet::new() }, board)
}

/// What the half beside the node passes on.
#[derive(Debug, Default)]
struct Passed {
    /// Goes up by one each time.
    number: u64,
    on: Vec<Shown>,
}

/// What the half in the terminal has shown.
#[derive(Debug, Default)]
struct Seen {
    /// The number of the last that it took.
    number: u64,
    /// What stands there.
    stand: BTreeSet<BypassId>,
}

/// The half beside the node. It runs for as long as that does.
#[derive(Debug)]
pub(in crate::mesh) struct Link<S = Modes> {
    modes: S,
    on: watch::Sender<Passed>,
    seen: watch::Receiver<Seen>,
    /// Told when whoever sits there ends all of it.
    off: Arc<Notify>,
    /// The number of the first that the terminal had not taken when this looked last, and since when
    /// it waits.
    waits: Option<(u64, Instant)>,
    /// What the node has heard of that it stands.
    told: BTreeSet<BypassId>,
}

impl<S: Source> Link<S> {
    /// Passes on what is on until nobody shows it any more, and then ends it.
    pub(in crate::mesh) async fn runs(mut self) {
        loop {
            let on = self.modes.now();
            self.looks_at(&on);
            let is_on = !on.is_empty();
            self.passes(on);
            tokio::select! {
                () = self.modes.changed() => {}
                () = sleep(LOOK_EVERY), if is_on => {}
                () = self.off.notified() => {
                    tracing::info!("somebody at this computer ends the bypass mode here");
                    self.ends();
                }
                seen = self.seen.changed() => if seen.is_err() {
                    return;
                },
            }
        }
    }

    /// Passes on what is `on`, and logs what has changed.
    fn passes(&mut self, on: Vec<Shown>) {
        let (number, before) = {
            let last = self.on.borrow();
            (last.number + 1, last.on.clone())
        };
        let is_in = |all: &[Shown], one: &Shown| all.iter().any(|other| other.id == one.id);
        for one in on.iter().filter(|one| !is_in(&before, one)) {
            let agent = one.agent.as_ref().map(|(agent, _)| agent.to_string());
            tracing::info!(id = %one.id, home = %one.home, agent, "the bypass mode is on here");
        }
        for one in before.iter().filter(|one| !is_in(&on, one)) {
            tracing::info!(id = %one.id, home = %one.home, "the bypass mode is over here");
        }
        if on.is_empty() {
            self.waits = None;
        } else {
            self.waits.get_or_insert_with(|| (number, Instant::now()));
        }
        self.on.send_replace(Passed { number, on });
    }

    /// Says once of each that is `on` that it stands, as soon as it does in the terminal, and ends
    /// all of it once that has stood still for too long.
    fn looks_at(&mut self, on: &[Shown]) {
        let seen = self.seen.borrow();
        self.told.retain(|id| on.iter().any(|one| one.id == *id));
        for one in on.iter().filter(|one| seen.stand.contains(&one.id)) {
            if self.told.insert(one.id) {
                self.modes.stands(one.id);
            }
        }
        self.waits.take_if(|(number, _)| *number <= seen.number);
        drop(seen);
        if self.waits.is_some_and(|(_, since)| since.elapsed() >= STILL) {
            tracing::warn!("the terminal stands still, so the bypass mode ends here");
            self.ends();
        }
    }

    /// Ends all that is on.
    fn ends(&self) {
        for one in self.modes.now() {
            self.modes.end(one.id);
        }
    }
}

/// What the half in the terminal has of the other one.
#[derive(Debug)]
struct There {
    on: watch::Receiver<Passed>,
    seen: watch::Sender<Seen>,
    off: Arc<Notify>,
}

/// The half in the terminal. Dropping it ends all that is on here. Without the other half nothing is
/// on here at any time.
#[derive(Debug, Default)]
pub(in crate::mesh) struct Board {
    there: Option<There>,
    /// What stands in the terminal.
    shown: BTreeMap<BypassId, Shown>,
    /// When all of it was told last.
    told: Option<Instant>,
}

impl<W: Write> Side<W> for Board {
    fn news(&mut self) -> Later<'_, ()> {
        Box::pin(async {
            if let Some(there) = &mut self.there
                && there.on.changed().await.is_ok()
            {
                return;
            }
            pending::<()>().await;
        })
    }

    fn shows(&mut self, talk: &mut Talk<W>) {
        let Some(there) = &self.there else { return };
        let (number, on) = {
            let last = there.on.borrow();
            (last.number, last.on.clone())
        };
        let lines = self.tells(on, Instant::now(), talk.hears());
        // A window that was closed says so only to whoever asks, and the next line can be minutes away.
        let mut is_there = talk.is_there();
        if is_there && !lines.is_empty() {
            // A terminal that was stopped may take a line and not show it.
            is_there = talk.say(&lines.join("\n")).and_then(|()| talk.drains()).is_ok();
        }
        if !is_there {
            // Nobody can read the next one either.
            *self = Self::default();
        }
        if let Some(there) = &self.there {
            there.seen.send_if_modified(|seen| {
                seen.number = number;
                let stands = !self.shown.keys().eq(&seen.stand);
                if stands {
                    seen.stand = self.shown.keys().copied().collect();
                }
                // The other half passes on what is on whenever it wakes, so a number does not wake it.
                stands
            });
        }
    }

    fn on(&mut self) -> Vec<On> {
        let on = self.shown.values();
        on.map(|one| On { what: format!("everything allowed for {}", whom(one)), left: one.left })
            .collect()
    }

    fn off(&mut self, _: &mut Talk<W>) -> bool {
        // Also what came a moment ago and does not stand here yet.
        let is_on = |there: &&There| !there.on.borrow().on.is_empty();
        self.there.as_ref().filter(is_on).map(|there| there.off.notify_one()).is_some()
    }
}

impl Board {
    /// The lines about what is `on` by `now`, if any is due. `can_type` says whether somebody could
    /// end it here.
    fn tells(&mut self, on: Vec<Shown>, now: Instant, can_type: bool) -> Vec<String> {
        let off = if can_type { " Type `off` to end it." } else { "" };
        let on: BTreeMap<_, _> = on.into_iter().map(|one| (one.id, one)).collect();
        let before = mem::replace(&mut self.shown, on);
        let over = before.iter().filter(|(id, _)| !self.shown.contains_key(id));
        let mut lines: Vec<_> = over
            .map(|(_, one)| {
                format!("The bypass mode is over for {}. What already runs goes on.", whom(one))
            })
            .collect();
        for one in self.shown.values().filter(|one| !before.contains_key(&one.id)) {
            lines.push(format!(
                "The bypass mode is on for {}, {}. It was turned on at {}.\nEverything is allowed for \
                 them on this computer, and nobody is asked, unless it wipes a home folder or a \
                 disk.{off}",
                whom(one),
                until(one),
                name(&one.computer),
            ));
        }
        let told = if before.is_empty() { now } else { self.told.unwrap_or(now) };
        self.told = Some(told);
        // One line of each that goes on, so that all of them are due at once again.
        if now.saturating_duration_since(told) >= SAYS_AGAIN {
            self.told = Some(now);
            for one in self.shown.values().filter(|one| before.contains_key(&one.id)) {
                let (whom, until) = (whom(one), until(one));
                lines.push(format!("The bypass mode is still on for {whom}, {until}.{off}"));
            }
        }
        lines
    }
}

/// Whose agents it is for.
fn whom(one: &Shown) -> String {
    let computer = name(&one.computer);
    match one.agent.as_ref().map(|(_, label)| label.get().trim()) {
        None => format!("the agents from {computer}"),
        Some("") => format!("an agent from {computer}"),
        Some(label) => format!("the agent {} from {computer}", name(label)),
    }
}

/// How long it lasts yet.
fn until(one: &Shown) -> String {
    one.left.map_or_else(
        || "until somebody turns it off".to_owned(),
        |time| format!("for {} from now", left(time)),
    )
}

#[cfg(test)]
mod tests;
