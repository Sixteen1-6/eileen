//! `eileen.db` over rusqlite (BUILD.md sections 2.5, 2.10 item 12 and 2.15): opening it with
//! WAL, `secure_delete` and a busy deadline, its migrations, one write per `Record`, the purge
//! a forget asks for, and what the store loads at start.
//!
//! Each row is kept whole as JSON in a `row` column, beside the columns a query or a purge
//! selects on and a `format` column that says which shape the JSON has (see [`formats`]), so a
//! contract change needs no migration of its own. A row this Eileen cannot read stays where it
//! is. An older Eileen opens a newer one's file when the file says it may ([`Migration`]), so
//! going back a release does not lock the user out of their jobs. Every string of a row, keys
//! included, passes through the `Redactor` before it is written, so a secret in a transcript, a
//! progress line or a tool output never reaches the file. Numbers are kept as they are:
//! Eileen's own times pass the card rule (a `MonoTime` after about two days, a `WallTime` from
//! 2033), and redacting the row's text would turn them into `0`. A card number written as a
//! JSON number inside a model's tool arguments is the one form this leaves.
//!
//! Records are written in batches, each one transaction that takes the write lock first, so a
//! batch that meets another connection's lock past the busy deadline is written not at all and
//! can go again whole. A purge whose checkpoint another connection holds back keeps its
//! `StoreEvent::Purged` owed: [`Database::settle`] tries the checkpoint again and hands the
//! reports over once the WAL is empty, so a forget never reports done while an old copy of a
//! purged row is still in it.
//!
//! Retention ([`Database::prune`]) removes events and approvals older than a cutoff the caller
//! gives, a limited number per transaction so writes never wait long behind it, and once none
//! is left empties the WAL the same way, so the old rows leave the file too.

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::config::SettingsVersion;
use eileen_contracts::core_io::{ApprovalRow, JournalRow, Record, StoreEvent};
use eileen_contracts::ids::{Envelope, JobId, SessionId, TurnId, WallTime};
use eileen_contracts::jobs::{Job, PlanUsage};
use eileen_trace::Redactor;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Map, Value};

mod formats;

use formats::{Format, Unread};

/// How long a statement waits for another connection's lock before it fails: shorter under
/// test, so a test that holds a reader open does not wait 2 s at each try.
const BUSY_DEADLINE: Duration =
    if cfg!(test) { Duration::from_millis(250) } else { Duration::from_secs(2) };
/// The most purge reports that wait for the WAL to empty; past it the oldest is dropped.
const OWED_MOST: usize = 64;
/// How many migrations have run once the `meta` table exists.
const META_SINCE: usize = 2;

/// One change to the tables.
struct Migration {
    sql: &'static str,
    /// The oldest Eileen that can still use the file afterwards, as the number of migrations it
    /// knows. A change that older statements do not notice (a new table or index, or a column
    /// that is nullable or has a default) keeps the number of the migration before it. Any
    /// other change gives its own, and so does a table or column that a purge or a prune must
    /// reach: an older Eileen would report a forget done with that part left, and leaves such a
    /// column stale in the rows it writes.
    compatible: usize,
}

/// The migrations, in order: the database's `user_version` is how many have run. A released
/// one never changes.
const MIGRATIONS: &[Migration] = &[
    // The tables of section 2.15.
    Migration {
        compatible: 1,
        sql: "CREATE TABLE jobs (
        id TEXT PRIMARY KEY,
        status TEXT NOT NULL,
        created INTEGER NOT NULL,
        updated INTEGER NOT NULL,
        row TEXT NOT NULL
    ) STRICT;
    CREATE TABLE events (
        id INTEGER PRIMARY KEY,
        session TEXT NOT NULL,
        seq INTEGER NOT NULL,
        at INTEGER NOT NULL,
        turn TEXT,
        job TEXT,
        call TEXT,
        kind TEXT NOT NULL,
        row TEXT NOT NULL
    ) STRICT;
    CREATE INDEX events_at ON events (at);
    CREATE INDEX events_turn ON events (turn) WHERE turn IS NOT NULL;
    CREATE INDEX events_job ON events (job) WHERE job IS NOT NULL;
    CREATE TABLE approvals (
        id TEXT PRIMARY KEY,
        job TEXT,
        asked INTEGER NOT NULL,
        resolved INTEGER,
        row TEXT NOT NULL
    ) STRICT;
    CREATE INDEX approvals_asked ON approvals (asked);
    CREATE INDEX approvals_job ON approvals (job) WHERE job IS NOT NULL;
    CREATE TABLE settings_versions (
        version INTEGER PRIMARY KEY,
        at INTEGER NOT NULL,
        row TEXT NOT NULL
    ) STRICT;
    CREATE TABLE journal (
        call TEXT PRIMARY KEY,
        job TEXT NOT NULL,
        at INTEGER NOT NULL,
        row TEXT NOT NULL
    ) STRICT;
    CREATE INDEX journal_job ON journal (job);
    CREATE TABLE plan_usage (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        row TEXT NOT NULL
    ) STRICT;",
    },
    // Each row's format, and which Eileen may open the file. The Eileen before this one looks
    // at `user_version` alone, so it is not among them.
    Migration {
        compatible: 2,
        sql: "ALTER TABLE jobs ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE events ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE approvals ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE settings_versions ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE journal ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE plan_usage ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
    CREATE TABLE meta (
        key TEXT PRIMARY KEY,
        value INTEGER NOT NULL
    ) STRICT;",
    },
];

/// Why the store could not do something. The SQLite message names no path or row.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StoreError {
    /// SQLite failed.
    #[error("the database failed: {0}")]
    Sqlite(rusqlite::Error),
    /// The path could not be handed to SQLite (it is not valid UTF-8 on this system).
    #[error("the database's path could not be handed to SQLite")]
    Path,
    /// A row could not be written as JSON.
    #[error("a row could not be encoded: {0}")]
    Encode(#[from] serde_json::Error),
    /// A newer Eileen wrote the file and changed it in a way this one cannot work with, so it
    /// is left untouched.
    #[error("the database is at version {found}, and this Eileen knows {known}")]
    TooNew {
        /// The file's `user_version`.
        found: i64,
        /// How many migrations this build has.
        known: usize,
    },
    /// The row is in a format only a newer Eileen reads, so it was not written over.
    #[error("a newer Eileen's row is kept, not written over")]
    NewerRow,
    /// SQLite answered a journal mode other than WAL.
    #[error("the database did not switch to WAL")]
    NoWal,
    /// After a purge another connection kept the WAL from being emptied, so old copies of the
    /// purged rows may remain in it until [`Database::settle`] succeeds.
    #[error("the WAL could not be emptied after a purge")]
    CheckpointBusy,
}

impl From<rusqlite::Error> for StoreError {
    /// Every SQLite error but the one whose message quotes the path.
    fn from(error: rusqlite::Error) -> Self {
        if matches!(error, rusqlite::Error::InvalidPath(_)) {
            Self::Path
        } else {
            Self::Sqlite(error)
        }
    }
}

/// What the store holds at start, for `StoreEvent::Loaded`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Loaded {
    /// Every job, oldest first; the rows counted below are left out, and left in the file.
    pub jobs: Vec<Job>,
    /// The newest settings version, 0 before the first.
    pub settings_version: u64,
    /// Job rows in a format only a newer Eileen reads.
    pub newer: usize,
    /// Job rows that are not what their format says, or hold a value this build has no name
    /// for.
    pub unreadable: usize,
}

/// What one [`Database::prune`] removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pruned {
    /// The events and approvals removed.
    pub removed: u64,
    /// The call reached its limit, so rows older than the cutoff may be left.
    pub more: bool,
}

/// An open `eileen.db`.
pub(crate) struct Database {
    conn: Connection,
    redactor: Arc<Redactor>,
    session: SessionId,
    /// Purges done whose checkpoint has not yet emptied the WAL, oldest first.
    owed: Vec<StoreEvent>,
    /// Rows a prune removed may still have old copies in the WAL. True at open, since a WAL
    /// an earlier run could not empty may hold some.
    aged: bool,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database").field("session", &self.session).finish_non_exhaustive()
    }
}

impl Database {
    /// Opens or creates the database at `path` and runs the migrations it lacks. A file from a
    /// newer Eileen is opened as it is when it says this one may use it, and otherwise refused
    /// before anything is written to it, the journal mode included.
    /// Events are written under `session`, since each run's input queue starts its `seq` again.
    pub(crate) fn open(
        path: &Path,
        redactor: Arc<Redactor>,
        session: SessionId,
    ) -> Result<Self, StoreError> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_DEADLINE)?;
        let found = usable(&conn)?;
        if found > MIGRATIONS.len() {
            tracing::info!(found, known = MIGRATIONS.len(), "eileen.db is a newer Eileen's");
        }
        let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::NoWal);
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "secure_delete", "ON")?;
        migrate(&mut conn)?;
        Ok(Self { conn, redactor, session, owed: Vec::new(), aged: true })
    }

    /// Writes one record and settles, for the tests: a purge's `StoreEvent::Purged` comes back
    /// here, with any report owed from before, once its checkpoint has emptied the WAL; when
    /// another connection holds that back, the purge's rows are already gone, this answers
    /// [`StoreError::CheckpointBusy`] and [`Self::settle`] hands the report over later.
    #[cfg(test)]
    pub(crate) fn apply(&mut self, record: &Record) -> Result<Vec<StoreEvent>, StoreError> {
        let outcomes = self.write(std::slice::from_ref(record))?;
        outcomes.into_iter().try_for_each(|outcome| outcome)?;
        self.settle()
    }

    /// Writes `records` in one transaction, in order, and answers each one's outcome; a record
    /// that fails leaves the others written. An error here means the transaction could not
    /// begin or commit (another connection held the write lock past the busy deadline, a full
    /// disk), and none of them was written. A purge's report is owed once its transaction
    /// commits; it needs [`Self::settle`] to come out.
    pub(crate) fn write(
        &mut self,
        records: &[Record],
    ) -> Result<Vec<Result<(), StoreError>>, StoreError> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let mut reports = Vec::new();
        let mut outcomes = Vec::with_capacity(records.len());
        for record in records {
            let outcome = match record {
                Record::JobUpsert(job) => self.job(job),
                Record::EventAppend(event) => self.event(event),
                Record::ApprovalRow(approval) => self.approval(approval),
                Record::JournalRow(journal) => self.journal(journal),
                Record::SettingsVersion(version) => self.settings(version),
                Record::PlanUsage(usage) => self.plan_usage(usage),
                Record::PurgeJobs { jobs, turns } => self.purge(jobs, turns).map(|rows| {
                    reports.push(StoreEvent::Purged { jobs: jobs.clone(), rows });
                }),
            };
            outcomes.push(outcome);
        }
        if let Err(error) = self.conn.execute_batch("COMMIT") {
            drop(self.conn.execute_batch("ROLLBACK"));
            return Err(error.into());
        }
        for report in reports {
            if self.owed.len() >= OWED_MOST {
                drop(self.owed.remove(0));
                tracing::error!("a purge report waiting for the WAL to empty is dropped");
            }
            self.owed.push(report);
        }
        Ok(outcomes)
    }

    /// Whether purge reports wait for the WAL to empty.
    pub(crate) const fn owes(&self) -> bool {
        !self.owed.is_empty()
    }

    /// Checkpoints the WAL with `TRUNCATE` when purge reports wait for it, so the old copies of
    /// the purged rows leave it (`secure_delete` has already overwritten them in the pages),
    /// and then hands those reports over, oldest first.
    pub(crate) fn settle(&mut self) -> Result<Vec<StoreEvent>, StoreError> {
        if self.owed.is_empty() {
            return Ok(Vec::new());
        }
        if !self.truncate()? {
            return Err(StoreError::CheckpointBusy);
        }
        Ok(std::mem::take(&mut self.owed))
    }

    /// Removes at most `most` events and `most` approvals older than `cutoff`, oldest first, in
    /// one transaction that takes the write lock first; an error means none was removed. Once a
    /// call removes all that is left, it empties the WAL with `TRUNCATE` when no other
    /// connection holds that back, and a later call tries again when one did, so the old rows'
    /// copies leave the file too.
    pub(crate) fn prune(&mut self, cutoff: WallTime, most: usize) -> Result<Pruned, StoreError> {
        let most = most.max(1);
        let limit = i64::try_from(most).unwrap_or(i64::MAX);
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let removed = self.older(cutoff, limit).and_then(|counts| {
            self.conn.execute_batch("COMMIT")?;
            Ok(counts)
        });
        let (events, approvals) = match removed {
            Ok(counts) => counts,
            Err(error) => {
                drop(self.conn.execute_batch("ROLLBACK"));
                return Err(error);
            }
        };
        let more = events >= most || approvals >= most;
        let removed = u64::try_from(events.saturating_add(approvals)).unwrap_or(u64::MAX);
        self.aged |= removed > 0;
        if self.aged && !more {
            match self.truncate() {
                Ok(true) => {}
                Ok(false) => tracing::debug!("a reader holds the WAL; old rows leave it later"),
                Err(error) => tracing::warn!(%error, "the WAL was not emptied after a prune"),
            }
        }
        Ok(Pruned { removed, more })
    }

    fn older(&self, cutoff: WallTime, limit: i64) -> Result<(usize, usize), StoreError> {
        let events = self.conn.execute(
            "DELETE FROM events WHERE id IN
             (SELECT id FROM events WHERE at < ?1 ORDER BY at LIMIT ?2)",
            params![cutoff.0, limit],
        )?;
        let approvals = self.conn.execute(
            "DELETE FROM approvals WHERE id IN
             (SELECT id FROM approvals WHERE asked < ?1 ORDER BY asked LIMIT ?2)",
            params![cutoff.0, limit],
        )?;
        Ok((events, approvals))
    }

    /// Checkpoints the WAL with `TRUNCATE`; false when another connection held it back.
    fn truncate(&mut self) -> Result<bool, StoreError> {
        let busy: i64 =
            self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        let emptied = busy == 0;
        self.aged &= !emptied;
        Ok(emptied)
    }

    /// Removes the jobs' rows from `jobs`, `events`, `approvals` and `journal`, and every
    /// event of the turns, all or none, inside the batch's transaction. The rows removed.
    fn purge(&self, jobs: &[JobId], turns: &[TurnId]) -> Result<u64, StoreError> {
        self.conn.execute_batch("SAVEPOINT purge")?;
        let removed = self.deleted(jobs, turns);
        if removed.is_err() {
            drop(self.conn.execute_batch("ROLLBACK TO purge"));
        }
        self.conn.execute_batch("RELEASE purge")?;
        removed
    }

    fn deleted(&self, jobs: &[JobId], turns: &[TurnId]) -> Result<u64, StoreError> {
        let mut removed = 0_usize;
        for job in jobs.iter().map(ToString::to_string) {
            for sql in [
                "DELETE FROM jobs WHERE id = ?1",
                "DELETE FROM events WHERE job = ?1",
                "DELETE FROM approvals WHERE job = ?1",
                "DELETE FROM journal WHERE job = ?1",
            ] {
                removed = removed.saturating_add(self.conn.execute(sql, [&job])?);
            }
        }
        for turn in turns.iter().map(ToString::to_string) {
            let gone = self.conn.execute("DELETE FROM events WHERE turn = ?1", [&turn])?;
            removed = removed.saturating_add(gone);
        }
        Ok(u64::try_from(removed).unwrap_or(u64::MAX))
    }

    /// The jobs and the settings version, for `StoreEvent::Loaded`.
    pub(crate) fn loaded(&self) -> Result<Loaded, StoreError> {
        let mut statement =
            self.conn.prepare("SELECT format, row FROM jobs ORDER BY created, id")?;
        let rows =
            statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
        let mut jobs = Vec::new();
        let (mut newer, mut unreadable) = (0_usize, 0_usize);
        for row in rows {
            let (format, row) = row?;
            let row = formats::JOBS.read(format, &row);
            match row.and_then(|row| serde_json::from_value(row).map_err(|_| Unread::Damaged)) {
                Ok(job) => jobs.push(job),
                Err(Unread::Newer) => newer = newer.saturating_add(1),
                Err(Unread::Damaged) => unreadable = unreadable.saturating_add(1),
            }
        }
        let newest: Option<i64> =
            self.conn
                .query_row("SELECT max(version) FROM settings_versions", [], |row| row.get(0))?;
        let settings_version = newest.and_then(|version| u64::try_from(version).ok()).unwrap_or(0);
        Ok(Loaded { jobs, settings_version, newer, unreadable })
    }

    /// A row in today's shape as the text that is saved, and the format it is in.
    fn saved(&self, format: &Format, row: Value) -> (String, i64) {
        let (row, format) = format.written(row);
        (self.redacted(row), format)
    }

    /// `value` as JSON text, with every secret the redactor knows replaced in its strings.
    fn redacted(&self, mut value: Value) -> String {
        redact_strings(&mut value, &self.redactor);
        value.to_string()
    }

    fn job(&self, job: &Job) -> Result<(), StoreError> {
        let (row, format) = self.saved(&formats::JOBS, serde_json::to_value(job)?);
        let status = name_of(serde_json::to_value(job.status)?);
        let written = self.conn.execute(
            "INSERT INTO jobs (id, status, created, updated, row, format)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (id) DO UPDATE SET status = ?2, updated = ?4, row = ?5, format = ?6
             WHERE format <= ?7",
            params![
                job.id.to_string(),
                status,
                job.created.0,
                job.updated.0,
                row,
                format,
                formats::JOBS.newest(),
            ],
        )?;
        replaced(written)
    }

    fn event(&self, event: &Envelope<BusEvent>) -> Result<(), StoreError> {
        let row = serde_json::to_value(event)?;
        let kind = name_of(row.get("body").cloned().unwrap_or(Value::Null));
        let ctx = &event.ctx;
        // An event about a job names it in its body even when its context does not, and a
        // purge of the job finds it by this column.
        let job = ctx.job.as_ref().map(ToString::to_string).or_else(|| body_job(&row));
        let (row, format) = self.saved(&formats::EVENTS, row);
        self.conn.execute(
            "INSERT INTO events (session, seq, at, turn, job, call, kind, row, format)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                self.session.to_string(),
                i64::try_from(event.seq).unwrap_or(i64::MAX),
                event.at.0,
                ctx.turn.as_ref().map(ToString::to_string),
                job,
                ctx.call.as_ref().map(ToString::to_string),
                kind,
                row,
                format,
            ],
        )?;
        Ok(())
    }

    fn approval(&self, approval: &ApprovalRow) -> Result<(), StoreError> {
        let (row, format) = self.saved(&formats::APPROVALS, serde_json::to_value(approval)?);
        let written = self.conn.execute(
            "INSERT INTO approvals (id, job, asked, resolved, row, format)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (id) DO UPDATE SET resolved = ?4, row = ?5, format = ?6
             WHERE format <= ?7",
            params![
                approval.approval.to_string(),
                approval.job.as_ref().map(ToString::to_string),
                approval.asked.0,
                approval.resolved.map(|at| at.0),
                row,
                format,
                formats::APPROVALS.newest(),
            ],
        )?;
        replaced(written)
    }

    fn journal(&self, journal: &JournalRow) -> Result<(), StoreError> {
        let (row, format) = self.saved(&formats::JOURNAL, serde_json::to_value(journal)?);
        let written = self.conn.execute(
            "INSERT INTO journal (call, job, at, row, format) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (call) DO UPDATE SET row = ?4, format = ?5 WHERE format <= ?6",
            params![
                journal.call.to_string(),
                journal.job.to_string(),
                journal.at.0,
                row,
                format,
                formats::JOURNAL.newest(),
            ],
        )?;
        replaced(written)
    }

    fn settings(&self, version: &SettingsVersion) -> Result<(), StoreError> {
        let (row, format) = self.saved(&formats::SETTINGS, serde_json::to_value(version)?);
        let written = self.conn.execute(
            "INSERT INTO settings_versions (version, at, row, format) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (version) DO UPDATE SET at = ?2, row = ?3, format = ?4
             WHERE format <= ?5",
            params![
                i64::try_from(version.version).unwrap_or(i64::MAX),
                version.at.0,
                row,
                format,
                formats::SETTINGS.newest(),
            ],
        )?;
        replaced(written)
    }

    /// The one row is the newest usage, so it replaces whatever is there, in any format.
    fn plan_usage(&self, usage: &PlanUsage) -> Result<(), StoreError> {
        let (row, format) = self.saved(&formats::PLAN_USAGE, serde_json::to_value(usage)?);
        self.conn.execute(
            "INSERT INTO plan_usage (id, row, format) VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET row = ?1, format = ?2",
            params![row, format],
        )?;
        Ok(())
    }
}

/// An upsert's outcome, by how many rows it wrote: none when the row there is in a newer
/// format than this build reads.
const fn replaced(rows: usize) -> Result<(), StoreError> {
    if rows == 0 { Err(StoreError::NewerRow) } else { Ok(()) }
}

/// How many migrations the database has run, its `user_version`, when this Eileen can use it;
/// reads only. A newer Eileen's file, with more migrations than this one knows, says in `meta`
/// which older ones may.
fn usable(conn: &Connection) -> Result<usize, StoreError> {
    let found: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let known = MIGRATIONS.len();
    let refused = StoreError::TooNew { found, known };
    let Ok(done) = usize::try_from(found) else { return Err(refused) };
    if done <= known {
        return Ok(done);
    }
    let meta: bool = conn.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
        [],
        |row| row.get(0),
    )?;
    if !meta {
        return Err(refused);
    }
    let oldest: Option<i64> =
        conn.query_row("SELECT max(value) FROM meta WHERE key = 'compatible'", [], |row| {
            row.get(0)
        })?;
    match oldest.and_then(|oldest| usize::try_from(oldest).ok()) {
        Some(oldest) if oldest <= known => Ok(done),
        Some(_) | None => Err(refused),
    }
}

/// Runs each migration the database lacks in a transaction of its own that also sets its
/// version and which Eileen may still use it, reading the version again inside it, so two
/// Eileens opening the file at once never run the same migration twice. A database with every
/// migration, a newer Eileen's among them, takes no lock.
fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    while usable(conn)? < MIGRATIONS.len() {
        let transaction = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done = usable(&transaction)?;
        let Some(migration) = MIGRATIONS.get(done) else { return Ok(()) };
        let next = done.saturating_add(1);
        transaction.execute_batch(migration.sql)?;
        if next >= META_SINCE {
            transaction.execute(
                "INSERT INTO meta (key, value) VALUES ('compatible', ?1)
                 ON CONFLICT (key) DO UPDATE SET value = ?1",
                params![i64::try_from(migration.compatible).unwrap_or(i64::MAX)],
            )?;
        }
        let version = i64::try_from(next).unwrap_or(i64::MAX);
        transaction.pragma_update(None, "user_version", version)?;
        transaction.commit()?;
        tracing::info!(version, "eileen.db migrated");
    }
    Ok(())
}

/// The job a bus event's body names, from its JSON: `{"job_accepted": {"job": ...}}`.
fn body_job(row: &Value) -> Option<String> {
    let body = row.get("body")?.as_object()?.values().next()?;
    body.get("job")?.as_str().map(str::to_owned)
}

/// Runs every string of `value`, object keys included, through `redactor`, leaving numbers
/// as they are (see the module doc).
fn redact_strings(value: &mut Value, redactor: &Redactor) {
    match value {
        Value::String(text) => {
            if let Cow::Owned(clean) = redactor.redact(text) {
                *text = clean;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| redact_strings(item, redactor)),
        Value::Object(map) => {
            let fields = std::mem::take(map);
            *map = fields
                .into_iter()
                .map(|(key, mut item)| {
                    redact_strings(&mut item, redactor);
                    (redactor.redact(&key).into_owned(), item)
                })
                .collect::<Map<String, Value>>();
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// The serde name of an enum value's variant, from its JSON: `running`, `job_started`.
fn name_of(value: Value) -> String {
    match value {
        Value::String(name) => name,
        Value::Object(map) => map.into_iter().next().map(|(name, _)| name).unwrap_or_default(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => String::new(),
    }
}

#[cfg(test)]
pub(super) mod tests;
