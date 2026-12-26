//! What the user is shown before something is pressed, and how they stop it ([`crate::intent`]).
//!
//! The core hears them, and says so: [`Notices::hold`] when somebody begins to speak,
//! [`Notices::release`] when that was not meant for Eileen, [`Notices::cancel`] when it was. All that
//! is being shown waits, stops or goes on together, because a "no" does not say to what. What comes
//! up while somebody speaks waits too: a "no" to one press is hardly a yes to the next.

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
    /// Told when the core has said something.
    heard: Notify,
}

#[derive(Default)]
struct Now {
    shown: BTreeMap<u64, (Intent, IntentWait)>,
    /// The turns that the core has not judged yet, with when each began, the oldest first.
    turns: Vec<(TurnId, MonoTime)>,
}

/// One that is being shown, until it ends or nobody waits for it any more.
struct Shown<'a> {
    notices: &'a Notices,
    number: u64,
}

impl Drop for Shown<'_> {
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

    /// Shows what is about to happen, and waits until it may.
    pub(super) async fn show(&self, intent: Intent) -> Result<(), Failure> {
        if self.wait_ms == 0 {
            return Ok(());
        }
        let shown = self.begin(intent);
        loop {
            let heard = self.heard.notified();
            tokio::pin!(heard);
            // From here on nothing that the core says is missed.
            heard.as_mut().enable();
            let now = self.time();
            match shown.poll(now) {
                Gate::Proceed => return Ok(()),
                Gate::Cancelled => return Err(Failure::Stopped),
                Gate::Unanswered => return Err(Failure::Unheard),
                Gate::Wait(until) => {
                    let pause = Duration::from_nanos(until.0.saturating_sub(now.0));
                    tokio::select! {
                        () = sleep(pause) => {}
                        () = heard => {}
                    }
                }
            }
        }
    }

    fn begin(&self, intent: Intent) -> Shown<'_> {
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
        Shown { notices: self, number }
    }

    /// Somebody began to speak. What is being shown stays until the core has judged `turn`.
    pub(super) fn hold(&self, turn: TurnId) {
        let time = self.time();
        let mut now = lock(&self.now);
        if !now.turns.iter().any(|(known, _)| *known == turn) {
            if now.turns.len() >= MAX_TURNS {
                now.turns.remove(0);
            }
            now.turns.push((turn, time));
        }
        let held = now
            .shown
            .values_mut()
            .filter_map(|(intent, wait)| wait.hold(time, turn).then(|| intent.event(ANSWER_MS)));
        let events: Vec<_> = held.collect();
        drop(now);
        for event in events {
            (self.events)(event);
        }
        self.heard.notify_waiters();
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

impl Shown<'_> {
    fn poll(&self, time: MonoTime) -> Gate {
        let mut now = lock(&self.notices.now);
        now.shown.get_mut(&self.number).map_or(Gate::Cancelled, |(_, wait)| wait.poll(time))
    }
}
