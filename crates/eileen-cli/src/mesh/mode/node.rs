//! What whoever sits at a computer reads of the bypass mode that its homes have turned on for their
//! agents there, in the terminal of `eileen mesh serve` (BUILD.md sections 2.20 and 6.13, stage S2).
//!
//! - **It has two halves.** The agents hear that a time is over only while somebody waits for that
//!   ([`Modes::changed`]), and a terminal takes no line for as long as somebody holds it. So [`Link`]
//!   waits beside the node, and [`Board`] shows on the terminal's own thread what it passes on.
//! - **Nothing goes on that nobody could see.** All of it ends once the terminal has gone or a line
//!   about it cannot be written. So does one whose first line no terminal took in time
//!   ([`SEEN_WITHIN`]), as while somebody selects text in a Windows console.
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
use eileen_mesh::serve::{Modes, Shown};
use tokio::sync::{Notify, watch};
use tokio::time::{Instant, sleep};

use super::{On, SAYS_AGAIN, is_off, left, title};
use crate::mesh::asks::name;
use crate::mesh::talk::Talk;

/// How often the time that is left is looked at. A timer for its end would ring late after a sleep.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How long one can be on before a terminal has taken the line that says so.
const SEEN_WITHIN: Duration = Duration::from_secs(10);

/// What is on here: [`Modes`], or a test's own.
pub(in crate::mesh) trait Source {
    /// [`Modes::now`].
    fn now(&self) -> Vec<Shown>;
    /// [`Modes::changed`].
    fn changed(&mut self) -> impl Future<Output = ()> + Send;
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

    fn end(&self, id: BypassId) {
        Self::end(self, id);
    }
}

/// The two halves that show these `modes` in one terminal.
pub(in crate::mesh) fn halves<S: Source>(modes: S) -> (Link<S>, Board) {
    let (passes, on) = watch::channel(Vec::new());
    let (stand, seen) = watch::channel(BTreeSet::new());
    let off = Arc::new(Notify::new());
    let there = There { on, stand, off: Arc::clone(&off) };
    let board = Board { there: Some(there), ..Board::default() };
    (Link { modes, on: passes, seen, off }, board)
}

/// The half beside the node. It runs for as long as that does.
#[derive(Debug)]
pub(in crate::mesh) struct Link<S = Modes> {
    modes: S,
    on: watch::Sender<Vec<Shown>>,
    /// What stands in the terminal.
    seen: watch::Receiver<BTreeSet<BypassId>>,
    /// Told when whoever sits there ends all of it.
    off: Arc<Notify>,
}

impl<S: Source> Link<S> {
    /// Passes on what is on until nobody shows it any more, and then ends it.
    pub(in crate::mesh) async fn runs(mut self) {
        let mut unseen = BTreeMap::new();
        loop {
            let on = self.modes.now();
            self.ends_unseen(&on, &mut unseen);
            let is_on = !on.is_empty();
            self.passes(on);
            tokio::select! {
                () = self.modes.changed() => {}
                () = sleep(LOOK_EVERY), if is_on => {}
                () = self.off.notified() => {
                    tracing::info!("somebody at this computer ends the bypass mode here");
                    for one in self.modes.now() {
                        self.modes.end(one.id);
                    }
                }
                seen = self.seen.changed() => if seen.is_err() {
                    return;
                },
            }
        }
    }

    /// Passes on what is `on`, and logs what has changed.
    fn passes(&self, on: Vec<Shown>) {
        let before = self.on.borrow().clone();
        let is_in = |all: &[Shown], one: &Shown| all.iter().any(|other| other.id == one.id);
        for one in on.iter().filter(|one| !is_in(&before, one)) {
            let agent = one.agent.as_ref().map(|(agent, _)| agent.to_string());
            tracing::info!(id = %one.id, home = %one.home, agent, "the bypass mode is on here");
        }
        for one in before.iter().filter(|one| !is_in(&on, one)) {
            tracing::info!(id = %one.id, home = %one.home, "the bypass mode is over here");
        }
        self.on.send_replace(on);
    }

    /// Ends what is `on` for too long and stands in no terminal. `unseen` says since when each does
    /// not.
    fn ends_unseen(&self, on: &[Shown], unseen: &mut BTreeMap<BypassId, Instant>) {
        let (seen, now) = (self.seen.borrow().clone(), Instant::now());
        unseen.retain(|id, _| on.iter().any(|one| one.id == *id) && !seen.contains(id));
        for id in on.iter().map(|one| one.id).filter(|id| !seen.contains(id)) {
            let since = *unseen.entry(id).or_insert(now);
            if now.saturating_duration_since(since) >= SEEN_WITHIN {
                tracing::warn!(%id, "the terminal takes no line, so the bypass mode ends here");
                self.modes.end(id);
            }
        }
    }
}

/// What the half in the terminal has of the other one.
#[derive(Debug)]
struct There {
    on: watch::Receiver<Vec<Shown>>,
    stand: watch::Sender<BTreeSet<BypassId>>,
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

impl Board {
    /// Waits until there is something to [show](Self::shows). Dropping the future loses nothing.
    pub(in crate::mesh) async fn news(&mut self) {
        if let Some(there) = &mut self.there
            && there.on.changed().await.is_ok()
        {
            return;
        }
        pending::<()>().await;
    }

    /// Shows in `talk` what is on: what has changed as lines, and the time that is left in the
    /// window's title.
    pub(in crate::mesh) fn shows<W: Write>(&mut self, talk: &mut Talk<W>) {
        let Some(there) = &mut self.there else { return };
        let on = there.on.borrow_and_update().clone();
        let lines = self.tells(on, Instant::now(), talk.hears());
        if !lines.is_empty() && talk.say(&lines.join("\n")).is_err() {
            // Nobody can read the next one either.
            *self = Self::default();
        }
        talk.title(title(&self.on()).as_deref());
        if let Some(there) = &self.there {
            let stand: BTreeSet<_> = self.shown.keys().copied().collect();
            there.stand.send_if_modified(|seen| mem::replace(seen, stand.clone()) != stand);
        }
    }

    /// Takes a `line` that somebody typed if it ends what stands here.
    pub(in crate::mesh) fn takes(&self, line: &str) -> bool {
        let ends = !self.shown.is_empty() && is_off(line);
        if let Some(there) = self.there.as_ref().filter(|_| ends) {
            there.off.notify_one();
        }
        ends
    }

    /// What stands here, for the title.
    fn on(&self) -> Vec<On> {
        let on = self.shown.values();
        on.map(|one| On { what: format!("everything allowed for {}", whom(one)), left: one.left })
            .collect()
    }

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
                 them on this computer, and nobody is asked.{off}",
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
pub(in crate::mesh) mod tests;
