//! What the user is shown before something is pressed, and how they stop it ([`crate::intent`]).
//!
//! The core hears them, and says so: [`Notices::hold`] when somebody begins to speak,
//! [`Notices::release`] when that was not meant for Eileen, [`Notices::cancel`] when it was. All that
//! is being shown waits, stops or goes on together, because a "no" does not say to what. What comes
//! up while somebody speaks waits too: a "no" to one press is hardly a yes to the next. And what
//! they say counts until the press begins, also once it has been shown for long enough: the app
//! can take a while to say what its button is by then.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::ids::{MonoTime, TurnId};
use eileen_stdx::clock::Clock;
use tokio::sync::Notify;
use tokio::time::sleep;

use super::{Events, Failure, lock};
use crate::intent::{ANSWER_MS, Gate, Intent, IntentWait, MAX_WAIT_MS};

/// The most turns that are remembered until the core has judged them.
const MAX_TURNS: usize = 4;

/// What is being shown, with the waits that belong to it.
pub(super) struct Notices {
    clock: Arc<dyn Clock>,
    events: Events,
    /// How long each is shown, in milliseconds.
    wait_ms: u16,
    now: Mutex<Now>,
    /// Told when the core has said something that can end a wait.
    heard: Notify,
}

#[derive(Default)]
struct Now {
    shown: BTreeMap<u64, (Intent, IntentWait)>,
    /// The turns that the core has not judged yet, with when each began, the oldest first.
    turns: Vec<(TurnId, MonoTime)>,
}

/// One that is being shown, until it begins or nobody waits for it any more.
pub(super) struct Shown {
    notices: Arc<Notices>,
    number: u64,
}

impl Drop for Shown {
    fn drop(&mut self) {
        lock(&self.notices.now).shown.remove(&self.number);
    }
}

impl Notices {
    pub(super) fn new(clock: Arc<dyn Clock>, events: Events, wait_ms: u16) -> Self {
        let wait_ms = wait_ms.min(MAX_WAIT_MS);
        Self { clock, events, wait_ms, now: Mutex::default(), heard: Notify::new() }
    }

    fn time(&self) -> MonoTime {
        self.clock.mono()
    }

    /// Shows what is about to happen, unless the user wants to see nothing of it.
    pub(super) fn show(self: &Arc<Self>, intent: Intent) -> Option<Shown> {
        if self.wait_ms == 0 {
            return None;
        }
        let time = self.time();
        let mut wait = IntentWait::start(time, self.wait_ms);
        let mut now = lock(&self.now);
        let answers = u64::from(ANSWER_MS) * 1_000_000;
        now.turns.retain(|(_, began)| time.0.saturating_sub(began.0) < answers);
        for (turn, _) in &now.turns {
            wait.hold(time, *turn);
        }
        let for_ms = if now.turns.is_empty() { self.wait_ms.into() } else { ANSWER_MS };
        let event = intent.event(for_ms);
        let number = now.shown.last_key_value().map_or(0, |(last, _)| last + 1);
        now.shown.insert(number, (intent, wait));
        drop(now);
        (self.events)(event);
        Some(Shown { notices: Arc::clone(self), number })
    }

    /// Somebody began to speak. What is being shown stays until the core has judged `turn`.
    pub(super) fn hold(&self, turn: TurnId) {
        let time = self.time();
        let mut now = lock(&self.now);
        if now.turns.iter().any(|(known, _)| *known == turn) {
            return;
        }
        if now.turns.len() >= MAX_TURNS {
            now.turns.remove(0);
        }
        now.turns.push((turn, time));
        let held = now
            .shown
            .values_mut()
            .filter_map(|(intent, wait)| wait.hold(time, turn).then(|| intent.event(ANSWER_MS)));
        let events: Vec<_> = held.collect();
        drop(now);
        for event in events {
            (self.events)(event);
        }
    }

    /// `turn` was not meant for Eileen.
    pub(super) fn release(&self, turn: TurnId) {
        let mut now = lock(&self.now);
        now.turns.retain(|(known, _)| *known != turn);
        now.shown.values_mut().for_each(|(_, wait)| wait.release(turn));
        drop(now);
        self.heard.notify_waiters();
    }

    /// The user said stop. Says whether anything still waited.
    pub(super) fn cancel(&self) -> bool {
        let mut now = lock(&self.now);
        now.turns.clear();
        let mut was_waiting = false;
        for (_, wait) in now.shown.values_mut() {
            was_waiting |= wait.cancel();
        }
        drop(now);
        self.heard.notify_waiters();
        was_waiting
    }
}

impl Shown {
    fn ask(&self, ask: impl FnOnce(&mut IntentWait) -> Gate) -> Gate {
        let mut now = lock(&self.notices.now);
        now.shown.get_mut(&self.number).map_or(Gate::Cancelled, |(_, wait)| ask(wait))
    }

    /// Waits until it may begin.
    pub(super) async fn wait(&self) -> Result<(), Failure> {
        loop {
            // From here on nothing that the core says is missed.
            let heard = self.notices.heard.notified();
            let now = self.notices.time();
            let Some(until) = may_begin(self.ask(|wait| wait.look(now)))? else { return Ok(()) };
            let pause = Duration::from_nanos(until.0.saturating_sub(now.0));
            tokio::select! {
                () = sleep(pause) => {}
                () = heard => {}
            }
        }
    }

    /// Whether it begins now, after which no word can stop it any more. When somebody has begun to
    /// speak since the wait was over, there is another one.
    pub(super) fn begins(&self) -> Result<bool, Failure> {
        let now = self.notices.time();
        Ok(may_begin(self.ask(|wait| wait.poll(now)))?.is_none())
    }
}

/// How long to wait before something may begin, if at all.
const fn may_begin(gate: Gate) -> Result<Option<MonoTime>, Failure> {
    match gate {
        Gate::Proceed => Ok(None),
        Gate::Wait(until) => Ok(Some(until)),
        Gate::Cancelled => Err(Failure::Stopped),
        Gate::Unanswered => Err(Failure::Unheard),
    }
}
