//! The store's component with a data directory in a temporary folder, on paused tokio time
//! (which stands still while SQLite works on the blocking pool): `Loaded` at start, then each
//! record written, records taken while SQLite waits on a lock, every record written at
//! shutdown, a purge a reader holds back, a refused `Loaded` sent again, a database that does
//! not open, the two queues' limits, and retention at start and every hour.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use std::collections::VecDeque;

use eileen_contracts::core_io::{Effect, Input, Record, StoreEvent};
use eileen_contracts::ids::{ApprovalId, Envelope, MonoTime, SessionId, TraceCtx, WallTime};
use eileen_contracts::jobs::JobStatus;
use eileen_contracts::ports::{
    Backpressure, Component, ComponentCtx, ComponentError, EffectSource, InputSink, ShutdownSignal,
};
use eileen_stdx::clock::{Clock, ManualClock};
use eileen_trace::Redactor;
use rusqlite::Connection;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use super::db::tests::{approval, heard, job};
use super::{DB_FILE, Database, Store, Waiting, queue_input};

const SESSION: SessionId = SessionId::from_parts(1, 1);

/// Every input the component sent, with when, and how many `Loaded` to refuse first.
#[derive(Clone, Default)]
struct Inputs {
    taken: Arc<Mutex<Vec<(Instant, Input)>>>,
    refuse: Arc<Mutex<u32>>,
    refused: Arc<AtomicBool>,
}

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        assert_eq!(input.seq, 0, "the driver stamps seq");
        let mut refuse = self.refuse.lock().unwrap_or_else(PoisonError::into_inner);
        let refused = *refuse > 0;
        *refuse = refuse.saturating_sub(1);
        drop(refuse);
        if refused {
            self.refused.store(true, Ordering::SeqCst);
            return Err(Backpressure { capacity: 1 });
        }
        self.taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((Instant::now(), input.body));
        Ok(())
    }
}

impl Inputs {
    fn all(&self) -> Vec<(Instant, Input)> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

struct Effects(mpsc::Receiver<Envelope<Effect>>);

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}

struct Stop(watch::Receiver<bool>);

impl ShutdownSignal for Stop {
    fn wait(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let mut stop = self.0.clone();
        Box::pin(async move { drop(stop.wait_for(|stop| *stop).await) })
    }
}

struct Running {
    inputs: Inputs,
    effects: mpsc::Sender<Envelope<Effect>>,
    stop: watch::Sender<bool>,
    task: JoinHandle<Result<(), ComponentError>>,
}

impl Running {
    async fn send(&self, effect: Effect) {
        let envelope = Envelope {
            seq: 0,
            at: WallTime(0),
            mono: MonoTime(0),
            ctx: TraceCtx::default(),
            body: effect,
        };
        self.effects.send(envelope).await.unwrap();
    }

    /// Closes the effects, which the component takes to the last one before it ends.
    async fn finish(self) -> Inputs {
        drop(self.effects);
        let ended = timeout(Duration::from_secs(30), self.task).await.expect("the store ends");
        assert_eq!(ended.unwrap(), Ok(()), "a clean end");
        self.inputs
    }

    /// Stops the component as the driver does: shutdown first, then the effects closed.
    async fn shut_down(self) -> Inputs {
        self.stop.send(true).unwrap();
        self.finish().await
    }

    /// Waits until `ready` holds, failing after a minute of paused time.
    async fn until(&self, what: &str, ready: impl Fn(&[(Instant, Input)]) -> bool) {
        let waited = timeout(Duration::from_secs(60), async {
            while !ready(&self.inputs.all()) {
                sleep(Duration::from_millis(10)).await;
            }
        });
        waited.await.unwrap_or_else(|_| panic!("{what} within a minute"));
    }
}

/// The store with a clock in 1970, whose 30 days end before any time the tests write.
fn start(data_dir: &Path, inputs: Inputs) -> Running {
    start_at(data_dir, inputs, Arc::new(ManualClock::new(WallTime(0))))
}

fn start_at(data_dir: &Path, inputs: Inputs, clock: Arc<dyn Clock>) -> Running {
    let (effects, received) = mpsc::channel(4);
    let (stop, stopped) = watch::channel(false);
    let ctx = ComponentCtx {
        inputs: Box::new(inputs.clone()),
        effects: Box::new(Effects(received)),
        data_dir: data_dir.to_path_buf(),
        session: SESSION,
        shutdown: Box::new(Stop(stopped)),
    };
    let store = Store { redactor: Arc::new(Redactor::new()), clock };
    let task = eileen_rt::task::spawn("store-test", Box::new(store).start(ctx));
    Running { inputs, effects, stop, task }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eileen-store-it-{}-{name}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn on_paused_time(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(test);
}

fn count(data_dir: &Path, table: &str) -> i64 {
    let conn = Connection::open(data_dir.join(DB_FILE)).unwrap();
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0)).unwrap()
}

#[test]
fn the_store_loads_at_start_then_writes_each_record_and_reports_a_purge() {
    let data = folder("loads");
    let mut earlier =
        Database::open(&data.join(DB_FILE), Arc::new(Redactor::new()), SESSION).unwrap();
    earlier.apply(&Record::JobUpsert(Box::new(job(1, JobStatus::Running)))).unwrap();
    drop(earlier);
    let mut inputs = Inputs::default();
    on_paused_time(async {
        let running = start(&data, Inputs::default());
        running.send(Effect::Persist(Record::JobUpsert(Box::new(job(2, JobStatus::Queued))))).await;
        running.send(Effect::Persist(Record::EventAppend(heard(1, "hello", None)))).await;
        for status in [JobStatus::Blocked, JobStatus::Completed] {
            running.send(Effect::Persist(Record::JobUpsert(Box::new(job(1, status))))).await;
        }
        let purge =
            Record::PurgeJobs { jobs: vec![job(2, JobStatus::Queued).id], turns: Vec::new() };
        running.send(Effect::Persist(purge)).await;
        inputs = running.finish().await;
    });
    let taken: Vec<Input> = inputs.all().into_iter().map(|(_, input)| input).collect();
    let loaded = Input::Store(StoreEvent::Loaded {
        jobs: vec![job(1, JobStatus::Running)],
        settings_version: 0,
    });
    let purged =
        Input::Store(StoreEvent::Purged { jobs: vec![job(2, JobStatus::Queued).id], rows: 1 });
    assert_eq!(taken, [loaded, purged], "the last run's jobs before any write, then the purge");
    assert_eq!((count(&data, "jobs"), count(&data, "events")), (1, 1), "every record written");
    let conn = Connection::open(data.join(DB_FILE)).unwrap();
    let status: String = conn
        .query_row("SELECT status FROM jobs WHERE created = 1000000", [], |row| row.get(0))
        .unwrap();
    assert_eq!(status, "completed", "in the order the core sent them");
    drop(std::fs::remove_dir_all(&data));
}

#[test]
fn a_refused_loaded_goes_again_a_second_later() {
    let data = folder("refused");
    let inputs = Inputs::default();
    *inputs.refuse.lock().unwrap() = 1;
    let mut taken = Vec::new();
    on_paused_time(async {
        let t0 = Instant::now();
        let running = start(&data, inputs.clone());
        running.until("an input", |taken| !taken.is_empty()).await;
        let at = running.inputs.all()[0].0;
        assert!(at - t0 >= Duration::from_secs(1), "sent again after 1 s, not at once");
        assert!(at - t0 < Duration::from_secs(2), "and not later: {:?}", at - t0);
        taken = running.finish().await.all();
    });
    assert!(inputs.refused.load(Ordering::SeqCst), "the first was refused");
    assert_eq!(taken.len(), 1, "one Loaded reaches the core");
    drop(std::fs::remove_dir_all(&data));
}

#[test]
fn a_database_that_does_not_open_stores_nothing_and_keeps_taking_effects() {
    let data = folder("unopened");
    // A folder where the file goes: SQLite cannot open it.
    std::fs::create_dir_all(data.join(DB_FILE)).unwrap();
    let mut taken = Vec::new();
    on_paused_time(async {
        let running = start(&data, Inputs::default());
        // More than the queue holds: each send waits until the component takes one.
        for n in 0..10 {
            running
                .send(Effect::Persist(Record::JobUpsert(Box::new(job(n, JobStatus::Queued)))))
                .await;
        }
        taken = running.finish().await.all();
    });
    assert!(taken.is_empty(), "nothing loaded");
    assert!(data.join(DB_FILE).is_dir(), "the folder is left as it was");
    drop(std::fs::remove_dir_all(&data));
}

fn loaded(taken: &[(Instant, Input)]) -> bool {
    taken.iter().any(|(_, input)| matches!(input, Input::Store(StoreEvent::Loaded { .. })))
}

fn upsert(n: u64) -> Effect {
    Effect::Persist(Record::JobUpsert(Box::new(job(n, JobStatus::Queued))))
}

#[test]
fn records_sent_while_sqlite_waits_on_a_lock_are_taken_and_all_land() {
    let data = folder("locked");
    on_paused_time(async {
        let running = start(&data, Inputs::default());
        running.until("Loaded", loaded).await;
        let lock = Connection::open(data.join(DB_FILE)).unwrap();
        lock.execute_batch("BEGIN IMMEDIATE").unwrap();
        // The first write waits on the lock. The queue holds 4, so the other 10 go only if the
        // component takes effects meanwhile; a component that did not would leave the test
        // stuck here until the write failed on the busy deadline and its record was lost.
        let sends = timeout(Duration::from_secs(60), async {
            for n in 1..=11 {
                running.send(upsert(n)).await;
            }
        });
        sends.await.expect("the component takes every effect");
        lock.execute_batch("COMMIT").unwrap();
        drop(lock);
        running.finish().await;
    });
    assert_eq!(count(&data, "jobs"), 11, "every record landed once the lock was let go");
    drop(std::fs::remove_dir_all(&data));
}

#[test]
fn shutdown_writes_every_record_still_queued() {
    let data = folder("shutdown");
    on_paused_time(async {
        let running = start(&data, Inputs::default());
        running.until("Loaded", loaded).await;
        for n in 1..=4 {
            running.send(upsert(n)).await;
        }
        // Shutdown comes while the records still wait in the effect queue.
        running.shut_down().await;
    });
    assert_eq!(count(&data, "jobs"), 4, "none lost to shutdown");
    drop(std::fs::remove_dir_all(&data));
}

#[test]
fn a_purge_a_reader_holds_back_is_reported_once_the_reader_lets_go() {
    let data = folder("held");
    let mut taken = Vec::new();
    on_paused_time(async {
        let running = start(&data, Inputs::default());
        running.until("Loaded", loaded).await;
        running.send(upsert(1)).await;
        let reader = Connection::open(data.join(DB_FILE)).unwrap();
        let wait = timeout(Duration::from_secs(60), async {
            while count(&data, "jobs") == 0 {
                sleep(Duration::from_millis(10)).await;
            }
        });
        wait.await.expect("the job written within a minute");
        reader.execute_batch("BEGIN").unwrap();
        let seen: i64 =
            reader.query_row("SELECT count(*) FROM jobs", [], |row| row.get(0)).unwrap();
        assert_eq!(seen, 1, "the reader holds a snapshot with the job");
        let forgotten = job(1, JobStatus::Queued).id;
        let purge = Record::PurgeJobs { jobs: vec![forgotten], turns: Vec::new() };
        running.send(Effect::Persist(purge)).await;
        let gone = timeout(Duration::from_secs(60), async {
            while count(&data, "jobs") == 1 {
                sleep(Duration::from_millis(10)).await;
            }
        });
        gone.await.expect("the job's row removed within a minute");
        sleep(Duration::from_secs(3)).await;
        let purged = |taken: &[(Instant, Input)]| {
            taken.iter().any(|(_, input)| matches!(input, Input::Store(StoreEvent::Purged { .. })))
        };
        assert!(!purged(&running.inputs.all()), "no report while the WAL may hold a copy");
        reader.execute_batch("COMMIT").unwrap();
        drop(reader);
        running.until("Purged", purged).await;
        taken = running.finish().await.all();
    });
    let reports: Vec<&Input> = taken.iter().map(|(_, input)| input).skip(1).collect();
    let purged =
        Input::Store(StoreEvent::Purged { jobs: vec![job(1, JobStatus::Queued).id], rows: 1 });
    assert_eq!(reports, [&purged], "reported once, after the reader let go");
    drop(std::fs::remove_dir_all(&data));
}

#[test]
fn past_their_limits_the_queues_drop_bus_events_and_reports_before_jobs_purges_and_loaded() {
    let purge =
        |n: u64| Record::PurgeJobs { jobs: vec![job(n, JobStatus::Queued).id], turns: Vec::new() };
    let mut waiting = Waiting::new(3);
    waiting.push(Record::EventAppend(heard(1, "first", None)));
    waiting.push(purge(1));
    waiting.push(Record::JobUpsert(Box::new(job(2, JobStatus::Queued))));
    waiting.push(purge(3));
    let kinds = |waiting: &Waiting| -> Vec<&'static str> {
        waiting
            .records
            .iter()
            .map(|record| {
                if matches!(record, Record::EventAppend(_)) {
                    "event"
                } else if matches!(record, Record::PurgeJobs { .. }) {
                    "purge"
                } else {
                    "other"
                }
            })
            .collect()
    };
    assert_eq!(kinds(&waiting), ["purge", "other", "purge"], "the bus event went first");
    waiting.push(purge(4));
    assert_eq!(kinds(&waiting), ["purge", "purge", "purge"], "then the job's upsert");
    waiting.push(Record::EventAppend(heard(2, "late", None)));
    assert_eq!(kinds(&waiting), ["purge", "purge", "purge"], "and no purge for a newcomer");
    assert_eq!(waiting.dropped, 3, "each drop counted");

    let report = |n: u64| StoreEvent::Purged { jobs: vec![job(n, JobStatus::Queued).id], rows: n };
    let first = StoreEvent::Loaded { jobs: Vec::new(), settings_version: 0 };
    let mut pending = VecDeque::from([first.clone(), report(1)]);
    queue_input(&mut pending, report(2), 2);
    assert_eq!(pending, [first.clone(), report(2)], "the oldest report goes, never Loaded");
    let mut alone = VecDeque::from([first.clone()]);
    queue_input(&mut alone, report(3), 1);
    assert_eq!(alone, [first], "Loaded stays when nothing else can go");
}

#[test]
fn records_and_a_purge_another_writer_keeps_out_land_once_it_lets_go() {
    let data = folder("kept-out");
    let mut taken = Vec::new();
    on_paused_time(async {
        let running = start(&data, Inputs::default());
        running.until("Loaded", loaded).await;
        let lock = Connection::open(data.join(DB_FILE)).unwrap();
        lock.execute_batch("BEGIN IMMEDIATE").unwrap();
        let forgotten = job(1, JobStatus::Queued).id;
        running.send(upsert(1)).await;
        running.send(upsert(2)).await;
        running
            .send(Effect::Persist(Record::PurgeJobs { jobs: vec![forgotten], turns: Vec::new() }))
            .await;
        // Each try waits out the busy deadline and fails; the batch goes again every second.
        sleep(Duration::from_secs(3)).await;
        assert_eq!(count(&data, "jobs"), 0, "nothing written while the lock is held");
        lock.execute_batch("COMMIT").unwrap();
        drop(lock);
        let purged = |taken: &[(Instant, Input)]| {
            taken.iter().any(|(_, input)| matches!(input, Input::Store(StoreEvent::Purged { .. })))
        };
        running.until("Purged", purged).await;
        taken = running.finish().await.all();
    });
    let purged =
        Input::Store(StoreEvent::Purged { jobs: vec![job(1, JobStatus::Queued).id], rows: 1 });
    assert_eq!(taken.last().map(|(_, input)| input), Some(&purged), "the purge, in its place");
    assert_eq!(count(&data, "jobs"), 1, "job 2 written, job 1 written then purged");
    drop(std::fs::remove_dir_all(&data));
}

#[test]
fn events_and_approvals_past_30_days_go_once_the_store_opens_and_then_every_hour() {
    const DAY_US: i64 = 24 * 60 * 60 * 1_000_000;
    let now = 20_000 * DAY_US;
    let data = folder("retention");
    let event = |seq: u64, age_days: i64| {
        let mut event = heard(seq, "said", None);
        event.at = WallTime(now - age_days * DAY_US);
        Record::EventAppend(event)
    };
    let asked = |n: u64, age_days: i64| {
        let mut row = approval(Some(true));
        row.approval = ApprovalId::from_parts(n, u128::from(n));
        row.asked = WallTime(now - age_days * DAY_US);
        Record::ApprovalRow(row)
    };
    let mut earlier =
        Database::open(&data.join(DB_FILE), Arc::new(Redactor::new()), SESSION).unwrap();
    for record in [
        Record::JobUpsert(Box::new(job(1, JobStatus::Completed))),
        event(1, 31),
        event(2, 29),
        event(3, 1),
        asked(1, 40),
        asked(2, 29),
    ] {
        earlier.apply(&record).unwrap();
    }
    drop(earlier);
    let clock = Arc::new(ManualClock::new(WallTime(now)));
    let rows = |data: &Path| ["jobs", "events", "approvals"].map(|table| count(data, table));
    on_paused_time(async {
        let running = start_at(&data, Inputs::default(), Arc::<ManualClock>::clone(&clock));
        let pruned = timeout(Duration::from_secs(60), async {
            while rows(&data) != [1, 2, 1] {
                sleep(Duration::from_millis(10)).await;
            }
        });
        pruned.await.expect("the rows past 30 days go once the store opens");
        clock.advance(Duration::from_hours(48));
        sleep(Duration::from_mins(30)).await;
        assert_eq!(rows(&data), [1, 2, 1], "nothing more goes before the hour");
        sleep(Duration::from_mins(31)).await;
        let hourly = timeout(Duration::from_secs(60), async {
            while rows(&data) != [1, 1, 0] {
                sleep(Duration::from_millis(10)).await;
            }
        });
        hourly.await.expect("the next hour takes what has passed 30 days since");
        running.shut_down().await;
    });
    drop(std::fs::remove_dir_all(&data));
}

#[test]
fn past_a_thousand_old_events_the_next_prune_follows_at_once() {
    const DAY_US: i64 = 24 * 60 * 60 * 1_000_000;
    let now = 20_000 * DAY_US;
    let data = folder("retention-many");
    let mut earlier =
        Database::open(&data.join(DB_FILE), Arc::new(Redactor::new()), SESSION).unwrap();
    let old: Vec<Record> = (1..=2_500_u64)
        .map(|seq| {
            let mut event = heard(seq, "said", None);
            event.at = WallTime(now - 31 * DAY_US);
            Record::EventAppend(event)
        })
        .collect();
    assert!(earlier.write(&old).unwrap().iter().all(Result::is_ok));
    drop(earlier);
    on_paused_time(async {
        let clock = Arc::new(ManualClock::new(WallTime(now)));
        let running = start_at(&data, Inputs::default(), clock);
        let pruned = timeout(Duration::from_secs(60), async {
            while count(&data, "events") > 0 {
                sleep(Duration::from_millis(10)).await;
            }
        });
        pruned.await.expect("three calls of at most 1,000 each, well before the hour");
        running.shut_down().await;
    });
    drop(std::fs::remove_dir_all(&data));
}
