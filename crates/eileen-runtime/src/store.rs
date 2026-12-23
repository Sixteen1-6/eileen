//! The store (BUILD.md sections 2.5, 2.12 and 2.15): a component that claims
//! `EffectFamily::Persist`, opens `eileen.db` in the data directory at start, sends
//! `StoreEvent::Loaded` with the jobs and the newest settings version, and writes each
//! `Record` the core sends: jobs, bus events with their `seq`, time and `TraceCtx`, approvals,
//! the journal, settings versions and the plan usage, and for `Record::PurgeJobs` removes the
//! jobs' and turns' rows, empties the WAL and sends `StoreEvent::Purged` (see `db`).
//!
//! SQLite's calls run on the blocking pool, one batch of up to 256 records at a time in one
//! transaction, in the order the core sent them, and the component keeps taking effects
//! meanwhile into a queue of at most 4,096 records; past it a bus event goes first, then the
//! oldest record that is not a purge. A batch that does not commit (another connection held
//! the write lock past the busy deadline, a full disk) goes back to the front of the queue
//! whole and is tried again within a second. A record that fails alone is logged once per run
//! of failures and dropped, since a job's next upsert carries its whole row again, except a
//! purge, which goes back too. A purge whose checkpoint another connection holds back is
//! reported once a later try empties the WAL, so a forget reports done only when no copy is
//! left. A database that does not open (a damaged file, or a newer Eileen's that this one cannot
//! work with) is left untouched, nothing is loaded or written for the run, and the effects are
//! still taken. An input the queue refuses is sent again a second later, with any that came
//! after it; at most 8 wait, and past that the oldest `Purged` is dropped, never `Loaded`.
//!
//! Retention (section 2.15): once the database has opened and then every hour, events and
//! approvals older than 30 days by the store's clock go, at most 1,000 of each per call on the
//! blocking pool, and only while no record waits, so writes always come first; when a call
//! reaches its limit the next follows as soon as the records allow. A prune that fails is
//! logged and tried again the next hour.
//!
//! At shutdown the store takes the effects until the runtime closes them, writes every record
//! it holds and closes the database, whose own last checkpoint empties the WAL, all within
//! 4 s, under the runtime's 5 s. A report still owed then is lost with the run.
//!
//! Not built yet: the memory samples, and rewriting the log files after a purge when
//! `logging.include_personal` is on.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::path::Path;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Input, Record, StoreEvent};
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, EffectSource, InputSink};
use eileen_stdx::clock::Clock;
use eileen_trace::Redactor;
use tokio::task::{JoinError, JoinHandle};
use tokio::time::{Instant, MissedTickBehavior};

use crate::trouble::Trouble;

mod db;

use db::{Database, Pruned, StoreError};

/// The component's name, for logs.
const NAME: &str = "store";
/// The database, relative to the data directory.
pub const DB_FILE: &str = "eileen.db";
/// How often a refused input, a batch that did not commit or a held-back checkpoint is tried
/// again.
const RETRY: Duration = Duration::from_secs(1);
/// The most refused inputs that wait to be sent again.
const PENDING_MOST: usize = 8;
/// The most records that wait while SQLite works.
const WAITING_MOST: usize = 4096;
/// The most records one call on the blocking pool writes.
const BATCH_MOST: usize = 256;
/// How long a piece of work runs before the component warns that it is slow.
const SLOW: Duration = Duration::from_secs(5);
/// How long the store takes at shutdown to write what it holds and close the database.
const STOP_WITHIN: Duration = Duration::from_secs(4);
/// How long, within that, it waits for the runtime to close the effects.
const DRAIN_WITHIN: Duration = Duration::from_secs(1);
/// How long events and approvals are kept, in microseconds: 30 days.
const RETAIN_US: i64 = 30 * 24 * 60 * 60 * 1_000_000;
/// How often old events and approvals are removed.
const PRUNE_EVERY: Duration = Duration::from_hours(1);
/// The most events, and the most approvals, one call on the blocking pool removes.
const PRUNE_MOST: usize = 1000;

/// The store's component, which claims `EffectFamily::Persist`.
pub struct Store {
    /// The redactor every row passes through: the runtime's own, so the literals it holds (a
    /// session's hook token) leave the rows too.
    pub redactor: Arc<Redactor>,
    /// The wall clock retention measures 30 days by.
    pub clock: Arc<dyn Clock>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Component for Store {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[EffectFamily::Persist]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(run(*self, ctx))
    }
}

/// Serves until shutdown, or until the runtime closes the effect source, then writes what it
/// holds. The retries come before the effects in the biased select, so steady traffic never
/// starves them.
async fn run(setup: Store, mut ctx: ComponentCtx) -> Result<(), ComponentError> {
    let path = ctx.data_dir.join(DB_FILE);
    let session = ctx.session;
    let redactor = setup.redactor;
    let clock = setup.clock;
    let mut state = State::new(eileen_rt::task::spawn_blocking("store.open", move || {
        opened(&path, redactor, session)
    }));
    let mut retry = tokio::time::interval(RETRY);
    retry.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut resend = tokio::time::interval(RETRY);
    resend.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // Its first tick is at once, so the first prune follows the open.
    let mut janitor = tokio::time::interval(PRUNE_EVERY);
    janitor.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut slow = pin!(tokio::time::sleep(SLOW));
    let mut warned = false;
    // After a refusal no input is sent before the resend's second has passed, however often
    // the component wakes meanwhile.
    let mut held = false;
    loop {
        if !held && state.send(&*ctx.inputs) {
            resend.reset();
            held = true;
        }
        if state.start_write(false) || (state.janitor.due && state.start_prune(clock.wall())) {
            slow.as_mut().reset(Instant::now().checked_add(SLOW).unwrap_or_else(Instant::now));
            warned = false;
        }
        let retrying = state.owes || state.stalled;
        let resending = !state.pending.is_empty();
        tokio::select! {
            biased;
            () = ctx.shutdown.wait() => break,
            done = step(&mut state.busy) => {
                state.busy = None;
                if state.finish(done.map_err(lost)?) {
                    retry.reset();
                }
            }
            _ = retry.tick(), if retrying => state.due = true,
            _ = resend.tick(), if resending => held = false,
            _ = janitor.tick() => state.janitor.due = true,
            effect = ctx.effects.recv() => {
                let Some(effect) = effect else { break };
                state.take(effect);
            }
            () = &mut slow, if state.busy.is_some() && !warned => {
                tracing::warn!("a store operation has taken 5 s; the records wait for it");
                warned = true;
            }
        }
    }
    let deadline = Instant::now().checked_add(STOP_WITHIN).unwrap_or_else(Instant::now);
    if tokio::time::timeout_at(deadline, state.stop(&mut *ctx.effects, &*ctx.inputs)).await.is_err()
    {
        tracing::warn!("shutdown came before eileen.db had every record; the rest are lost");
    }
    Ok(())
}

/// What one call on the blocking pool hands back.
struct Done {
    /// The database, `None` when it did not open.
    db: Option<Database>,
    /// The inputs to send: `Loaded`, and each purge's `Purged`.
    events: Vec<StoreEvent>,
    /// Each record's outcome, or the batch's when it did not commit.
    outcomes: Vec<Result<(), StoreError>>,
    /// The checkpoint's outcome, when one ran.
    checkpoint: Option<Result<(), StoreError>>,
    /// The records to try again, in order: a batch that did not commit, or a purge that failed.
    unwritten: Vec<Record>,
    /// The prune's outcome, when one ran.
    pruned: Option<Result<Pruned, StoreError>>,
}

impl Done {
    const fn new() -> Self {
        Self {
            db: None,
            events: Vec::new(),
            outcomes: Vec::new(),
            checkpoint: None,
            unwritten: Vec::new(),
            pruned: None,
        }
    }
}

/// Opens the database and reads what it holds, on the blocking pool.
fn opened(path: &Path, redactor: Arc<Redactor>, session: SessionId) -> Done {
    let mut done = Done::new();
    match Database::open(path, redactor, session).and_then(|db| Ok((db.loaded()?, db))) {
        Ok((loaded, db)) => {
            if loaded.newer > 0 {
                let rows = loaded.newer;
                tracing::warn!(rows, "jobs a newer Eileen saved are kept for it, not loaded");
            }
            if loaded.unreadable > 0 {
                let rows = loaded.unreadable;
                tracing::warn!(rows, "job rows in eileen.db did not parse; they are kept");
            }
            let settings_version = loaded.settings_version;
            done.events.push(StoreEvent::Loaded { jobs: loaded.jobs, settings_version });
            done.db = Some(db);
        }
        Err(error) => tracing::error!(%error, "eileen.db did not open; nothing is stored this run"),
    }
    done
}

/// Writes `batch`, then checkpoints when a purge in it committed or `settle` says so, on the
/// blocking pool.
fn written(mut db: Database, batch: Vec<Record>, settle: bool) -> Done {
    let mut done = Done::new();
    let mut purged = false;
    match db.write(&batch) {
        Ok(outcomes) => {
            for (record, outcome) in batch.into_iter().zip(outcomes) {
                let purge = matches!(record, Record::PurgeJobs { .. });
                purged |= purge && outcome.is_ok();
                if purge && outcome.is_err() {
                    done.unwritten.push(record);
                }
                done.outcomes.push(outcome);
            }
        }
        Err(error) => {
            done.unwritten = batch;
            done.outcomes.push(Err(error));
        }
    }
    if (settle || purged) && db.owes() {
        let settled = db.settle();
        done.checkpoint = Some(settled.map(|events| done.events.extend(events)));
    }
    done.db = Some(db);
    done
}

/// Removes events and approvals older than `cutoff`, on the blocking pool.
fn pruned(mut db: Database, cutoff: WallTime) -> Done {
    let mut done = Done::new();
    done.pruned = Some(db.prune(cutoff, PRUNE_MOST));
    done.db = Some(db);
    done
}

/// The component's state between calls on the blocking pool.
struct State {
    /// The database while no call holds it.
    db: Option<Database>,
    /// The call that holds it. With neither, the database did not open, and records are
    /// dropped.
    busy: Option<JoinHandle<Done>>,
    /// Purge reports wait for the WAL to empty.
    owes: bool,
    /// The last call left records to try again, so the next waits for a retry.
    stalled: bool,
    /// A retry is due.
    due: bool,
    janitor: Janitor,
    waiting: Waiting,
    /// Inputs for the core, at most [`PENDING_MOST`].
    pending: VecDeque<StoreEvent>,
    writes: Trouble,
    checkpoint: Trouble,
}

/// Retention's state.
struct Janitor {
    /// A prune is due: the hour has come, or the last one reached its limit.
    due: bool,
    trouble: Trouble,
}

impl State {
    const fn new(opening: JoinHandle<Done>) -> Self {
        Self {
            db: None,
            busy: Some(opening),
            owes: false,
            stalled: false,
            due: false,
            janitor: Janitor {
                due: false,
                trouble: Trouble::new("eileen.db retention", "every hour"),
            },
            waiting: Waiting::new(WAITING_MOST),
            pending: VecDeque::new(),
            writes: Trouble::new("eileen.db writes", "a batch that did not commit, within 1 s"),
            checkpoint: Trouble::new("eileen.db checkpoint after a purge", "every second"),
        }
    }

    /// Sends the waiting inputs; true when one was refused, so the resend starts its second.
    fn send(&mut self, inputs: &dyn InputSink) -> bool {
        while let Some(event) = self.pending.pop_front() {
            if let Err(full) = inputs.send(envelope(Input::Store(event.clone()))) {
                tracing::debug!(%full, "a store input was refused; sent again in 1 s");
                self.pending.push_front(event);
                return true;
            }
        }
        false
    }

    /// Hands the database the next batch, with a checkpoint when a retry is due and reports
    /// are owed. After a stall it waits for the retry, unless `now` says so. True when a call
    /// started.
    fn start_write(&mut self, now: bool) -> bool {
        if self.busy.is_some() || (self.stalled && !self.due && !now) {
            return false;
        }
        let settle = self.due && self.owes;
        if self.waiting.records.is_empty() && !settle {
            return false;
        }
        let Some(db) = self.db.take() else { return false };
        let take = BATCH_MOST.min(self.waiting.records.len());
        let batch: Vec<Record> = self.waiting.records.drain(..take).collect();
        self.due = false;
        self.stalled = false;
        self.busy = Some(eileen_rt::task::spawn_blocking("store.write", move || {
            written(db, batch, settle)
        }));
        true
    }

    /// Hands the database a prune of what is older than 30 days before `now`, when one is due
    /// and nothing is held back. The loop tries [`Self::start_write`] first, so a prune starts
    /// only when no record waits. True when a call started.
    fn start_prune(&mut self, now: WallTime) -> bool {
        if !self.janitor.due || self.busy.is_some() || self.stalled {
            return false;
        }
        let Some(db) = self.db.take() else { return false };
        self.janitor.due = false;
        let cutoff = WallTime(now.0.saturating_sub(RETAIN_US));
        self.busy =
            Some(eileen_rt::task::spawn_blocking("store.prune", move || pruned(db, cutoff)));
        true
    }

    /// Takes back the database from a finished call; true when something now waits for a
    /// retry that did not before.
    fn finish(&mut self, done: Done) -> bool {
        let waited = self.owes || self.stalled;
        if let Some(db) = done.db {
            self.owes = db.owes();
            self.db = Some(db);
        } else {
            self.waiting.records.clear();
        }
        for outcome in done.outcomes {
            self.writes.check(outcome);
        }
        if let Some(checkpoint) = done.checkpoint {
            self.checkpoint.check(checkpoint);
        }
        if let Some(Pruned { removed, more }) =
            done.pruned.and_then(|pruned| self.janitor.trouble.check(pruned))
        {
            tracing::debug!(removed, "events and approvals past 30 days removed from eileen.db");
            self.janitor.due |= more;
        }
        self.stalled = !done.unwritten.is_empty();
        self.waiting.restore(done.unwritten);
        if self.waiting.records.is_empty() {
            self.waiting.caught_up();
        }
        for event in done.events {
            queue_input(&mut self.pending, event, PENDING_MOST);
        }
        !waited && (self.owes || self.stalled)
    }

    /// Takes one effect.
    fn take(&mut self, effect: Envelope<Effect>) {
        let family = effect.body.family();
        let Effect::Persist(record) = effect.body else {
            tracing::debug!(?family, "not a store effect");
            return;
        };
        if self.db.is_none() && self.busy.is_none() {
            tracing::debug!("a record is dropped: eileen.db is not open");
            return;
        }
        self.waiting.push(record);
    }

    /// At shutdown: takes the effects until the runtime closes them, lets the call in
    /// progress end, writes every record held (giving up after a second stall), offers the
    /// core what it has not yet taken (the runtime refuses it once its queue is closed), and
    /// closes the database on the blocking pool, where its last checkpoint runs.
    async fn stop(&mut self, effects: &mut dyn EffectSource, inputs: &dyn InputSink) {
        let drain = async {
            while let Some(effect) = effects.recv().await {
                self.take(effect);
            }
        };
        if tokio::time::timeout(DRAIN_WITHIN, drain).await.is_err() {
            tracing::warn!("the effects stayed open after shutdown; writing what came");
        }
        self.due = false;
        let mut stalls = 0_u8;
        loop {
            if let Some(call) = self.busy.take() {
                let Ok(done) = call.await else {
                    tracing::warn!("a store operation did not finish at shutdown");
                    return;
                };
                self.finish(done);
                stalls = if self.stalled { stalls.saturating_add(1) } else { 0 };
            }
            if stalls > 1 || !self.start_write(true) {
                break;
            }
        }
        if self.send(inputs) {
            tracing::debug!(left = self.pending.len(), "store inputs left unsent at shutdown");
        }
        if let Some(db) = self.db.take() {
            drop(eileen_rt::task::spawn_blocking("store.close", move || drop(db)).await);
        }
    }
}

impl Drop for State {
    /// A run that ends without [`State::stop`] (the task aborted) still closes the database on
    /// the blocking pool, since closing it runs a checkpoint.
    fn drop(&mut self) {
        let Some(db) = self.db.take() else { return };
        if tokio::runtime::Handle::try_current().is_ok() {
            drop(eileen_rt::task::spawn_blocking("store.close", move || drop(db)));
        }
    }
}

/// The call in progress, or never when there is none.
async fn step(busy: &mut Option<JoinHandle<Done>>) -> Result<Done, JoinError> {
    match busy {
        Some(call) => call.await,
        None => std::future::pending().await,
    }
}

/// Queues `event` on `pending`, at most `most`: past that the oldest `Purged` goes, and when
/// none waits the new event, so `Loaded` is never dropped.
fn queue_input(pending: &mut VecDeque<StoreEvent>, event: StoreEvent, most: usize) {
    if pending.len() >= most {
        tracing::warn!("a store input waiting for the queue is dropped");
        match pending.iter().position(|old| matches!(old, StoreEvent::Purged { .. })) {
            Some(index) => drop(pending.remove(index)),
            None => return,
        }
    }
    pending.push_back(event);
}

/// The records waiting for SQLite, oldest first, at most `most`.
struct Waiting {
    records: VecDeque<Record>,
    most: usize,
    /// Records dropped since the queue last emptied, for one warning per overload.
    dropped: u64,
}

impl Waiting {
    const fn new(most: usize) -> Self {
        Self { records: VecDeque::new(), most, dropped: 0 }
    }

    /// Queues `record` last.
    fn push(&mut self, record: Record) {
        self.records.push_back(record);
        self.trim();
    }

    /// Puts `records` back in front, in their order, to go first.
    fn restore(&mut self, records: Vec<Record>) {
        for record in records.into_iter().rev() {
            self.records.push_front(record);
        }
        self.trim();
    }

    /// Past the limit: the oldest bus event goes first, then the oldest record that is not a
    /// purge, and when only purges wait, the newest.
    fn trim(&mut self) {
        while self.records.len() > self.most {
            if self.dropped == 0 {
                tracing::warn!(most = self.most, "eileen.db is behind; records are dropped");
            }
            self.dropped = self.dropped.saturating_add(1);
            let event = self.records.iter().position(|old| matches!(old, Record::EventAppend(_)));
            let other =
                || self.records.iter().position(|old| !matches!(old, Record::PurgeJobs { .. }));
            let newest = self.records.len().saturating_sub(1);
            drop(self.records.remove(event.or_else(other).unwrap_or(newest)));
        }
    }

    /// The queue has emptied: says how many records the overload cost.
    fn caught_up(&mut self) {
        if self.dropped > 0 {
            tracing::info!(dropped = self.dropped, "eileen.db has caught up");
        }
        self.dropped = 0;
    }
}

/// The error for a piece of blocking work that panicked or was cancelled.
fn lost(_: JoinError) -> ComponentError {
    ComponentError { component: NAME, message: "a store operation did not finish".to_owned() }
}

/// An input for the driver to stamp.
fn envelope(body: Input) -> Envelope<Input> {
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

#[cfg(test)]
mod tests;
