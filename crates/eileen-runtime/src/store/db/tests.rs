//! `eileen.db` in a temporary folder: the pragmas and tables, each record's row, the upserts,
//! what loads at start, each row's format, an older Eileen's file brought forward, a newer one's
//! opened when it allows it and otherwise left alone, secrets kept out of every row while
//! Eileen's own times stay, a purge, also one whose checkpoint a reader holds back, and
//! retention's prune of old events and approvals, also one a reader holds back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::bus::{ApprovalSource, BusEvent};
use eileen_contracts::config::{SettingsSource, SettingsVersion};
use eileen_contracts::core_io::{ApprovalRow, JournalRow, Record, StoreEvent};
use eileen_contracts::ids::{
    ApprovalId, CallId, Envelope, JobId, MonoTime, Personal, SessionId, ToolName, TraceCtx, TurnId,
    Untrusted, WallTime,
};
use eileen_contracts::intent::SlotValue;
use eileen_contracts::jobs::{
    Cost, Depth, FanoutMode, Job, JobKind, JobSpec, JobStatus, PlanUsage, Route, Taint, Tier,
};
use eileen_trace::Redactor;
use rusqlite::Connection;

use super::{Database, Loaded, MIGRATIONS, Pruned, StoreError, formats};

const SESSION: SessionId = SessionId::from_parts(1, 1);
const CARD: &str = "4111 1111 1111 1111";

fn file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eileen-store-{}-{name}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("eileen.db")
}

fn open(path: &Path) -> Database {
    Database::open(path, Arc::new(Redactor::new()), SESSION).unwrap()
}

/// A job numbered `n`, created at `n` seconds.
pub(crate) fn job(n: u64, status: JobStatus) -> Job {
    let at = WallTime(i64::try_from(n).unwrap() * 1_000_000);
    let spec = JobSpec {
        kind: JobKind::Coding,
        task: format!("task {n}"),
        title_hint: None,
        depth: Depth::Considered,
        route: None,
        model: None,
        fanout: 1,
        mode: FanoutMode::Compete,
        subtasks: Vec::new(),
        subquestions: Vec::new(),
        repo: None,
        resume_session: None,
        skill: None,
        slots: BTreeMap::new(),
        topic: None,
        anticipated: false,
        authorized_by: TurnId::from_parts(n, 1),
        parent: None,
        chrome: false,
    };
    Job {
        id: JobId::from_parts(n, u128::from(n)),
        name: format!("job {n}"),
        slug: format!("job-{n}"),
        ordinal: None,
        spec,
        status,
        route: Route::Claude,
        model: "claude-test".to_owned(),
        session: None,
        created: at,
        updated: at,
        last_progress: None,
        progress_pct: None,
        salience_pct: 50,
        worktree: None,
        branch: None,
        snapshot_ref: None,
        cost: Cost::default(),
        grants: Vec::new(),
        taint: Taint::default(),
        focus: false,
        override_words: None,
        approval_deadline: None,
    }
}

pub(crate) fn heard(seq: u64, text: &str, turn: Option<TurnId>) -> Envelope<BusEvent> {
    Envelope {
        seq,
        at: WallTime(i64::try_from(seq).unwrap() * 1_000),
        mono: MonoTime(seq),
        ctx: TraceCtx { turn, job: None, call: None },
        body: BusEvent::Heard { text: Personal::new(text.to_owned()) },
    }
}

pub(crate) fn approval(allowed: Option<bool>) -> ApprovalRow {
    ApprovalRow {
        approval: ApprovalId::from_parts(5, 5),
        job: Some(JobId::from_parts(1, 1)),
        tier: Tier::Consequential,
        summary: "Push the branch".to_owned(),
        allowed,
        by: allowed.map(|_| ApprovalSource::Hotkey),
        asked: WallTime(10),
        resolved: allowed.map(|_| WallTime(20)),
    }
}

fn settings(version: u64) -> SettingsVersion {
    SettingsVersion {
        version,
        at: WallTime(i64::try_from(version).unwrap()),
        source: SettingsSource::Voice,
        utterance: None,
        approval: None,
        diff: Vec::new(),
        snapshot_toml: String::new(),
    }
}

fn journal() -> JournalRow {
    JournalRow {
        job: JobId::from_parts(1, 1),
        call: CallId::from_parts(4, 4),
        tool: ToolName::new("apps_media").unwrap(),
        op: None,
        inverse: None,
        output: None,
        at: WallTime(30),
    }
}

fn count(path: &Path, table: &str) -> i64 {
    let conn = Connection::open(path).unwrap();
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0)).unwrap()
}

/// Every text in the file and its WAL, read raw.
fn raw(path: &Path) -> String {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let mut bytes = std::fs::read(path).unwrap_or_default();
    bytes.extend(std::fs::read(PathBuf::from(wal)).unwrap_or_default());
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn a_new_database_is_wal_with_secure_delete_and_every_table() {
    let path = file("new");
    let db = open(&path);
    let pragma = |name: &str| -> String {
        db.conn
            .query_row(&format!("PRAGMA {name}"), [], |row| row.get::<_, rusqlite::types::Value>(0))
            .map(|value| format!("{value:?}"))
            .unwrap()
    };
    assert_eq!(pragma("journal_mode"), "Text(\"wal\")", "WAL");
    assert_eq!(pragma("secure_delete"), "Integer(1)", "deleted rows are overwritten");
    assert_eq!(pragma("user_version"), format!("Integer({})", MIGRATIONS.len()), "migrated");
    let mut statement = db
        .conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap();
    let tables: Vec<String> =
        statement.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    let expected =
        ["approvals", "events", "jobs", "journal", "meta", "plan_usage", "settings_versions"];
    assert_eq!(tables, expected, "the tables of section 2.15");
}

#[test]
fn each_record_lands_in_its_table_and_an_upsert_replaces_its_row() {
    let path = file("records");
    let mut db = open(&path);
    let turn = TurnId::from_parts(7, 7);
    let records = [
        Record::JobUpsert(Box::new(job(1, JobStatus::Queued))),
        Record::JobUpsert(Box::new(job(1, JobStatus::Running))),
        Record::JobUpsert(Box::new(job(2, JobStatus::Queued))),
        Record::EventAppend(heard(3, "hello", Some(turn))),
        Record::ApprovalRow(approval(None)),
        Record::ApprovalRow(approval(Some(true))),
        Record::JournalRow(JournalRow {
            job: JobId::from_parts(1, 1),
            call: CallId::from_parts(4, 4),
            tool: ToolName::new("apps_media").unwrap(),
            op: None,
            inverse: None,
            output: Some(Untrusted::new(serde_json::json!({ "ok": true }))),
            at: WallTime(30),
        }),
        Record::SettingsVersion(settings(1)),
        Record::SettingsVersion(settings(2)),
        Record::PlanUsage(PlanUsage {
            five_hour_pct: Some(10),
            seven_day_pct: None,
            resets_at: None,
        }),
        Record::PlanUsage(PlanUsage {
            five_hour_pct: Some(20),
            seven_day_pct: None,
            resets_at: None,
        }),
    ];
    for record in &records {
        db.apply(record).unwrap();
    }
    let counts = ["jobs", "events", "approvals", "journal", "settings_versions", "plan_usage"]
        .map(|table| (table, count(&path, table)));
    let expected = [
        ("jobs", 2),
        ("events", 1),
        ("approvals", 1),
        ("journal", 1),
        ("settings_versions", 2),
        ("plan_usage", 1),
    ];
    assert_eq!(counts, expected, "an upsert keeps one row per job, approval and usage");

    let conn = Connection::open(&path).unwrap();
    let status: String = conn
        .query_row("SELECT status FROM jobs WHERE created = 1000000", [], |row| row.get(0))
        .unwrap();
    assert_eq!(status, "running", "the newest upsert wins");
    let event: (String, i64, Option<String>, String) = conn
        .query_row("SELECT session, seq, turn, kind FROM events", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap();
    assert_eq!(
        event,
        (SESSION.to_string(), 3, Some(turn.to_string()), "heard".to_owned()),
        "an event's columns"
    );
    let resolved: Option<i64> =
        conn.query_row("SELECT resolved FROM approvals", [], |row| row.get(0)).unwrap();
    assert_eq!(resolved, Some(20), "the answered approval replaced the open one");
}

#[test]
fn the_jobs_and_the_newest_settings_version_load_after_a_restart() {
    let path = file("loaded");
    {
        let mut db = open(&path);
        assert_eq!(
            db.loaded().unwrap(),
            Loaded { jobs: Vec::new(), settings_version: 0, newer: 0, unreadable: 0 },
            "an empty store"
        );
        for record in [
            Record::JobUpsert(Box::new(job(2, JobStatus::Running))),
            Record::JobUpsert(Box::new(job(1, JobStatus::Completed))),
            Record::SettingsVersion(settings(4)),
            Record::SettingsVersion(settings(3)),
        ] {
            db.apply(&record).unwrap();
        }
    }
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO jobs (id, status, created, updated, row)
         VALUES ('job_x', 'running', 9, 9, 'not json')",
        [],
    )
    .unwrap();
    drop(conn);
    let loaded = open(&path).loaded().unwrap();
    assert_eq!(
        loaded,
        Loaded {
            jobs: vec![job(1, JobStatus::Completed), job(2, JobStatus::Running)],
            settings_version: 4,
            newer: 0,
            unreadable: 1,
        },
        "oldest first, the damaged row counted"
    );
}

#[test]
fn a_newer_eileens_database_is_left_untouched() {
    let path = file("newer");
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();
    let refused = Database::open(&path, Arc::new(Redactor::new()), SESSION);
    assert!(
        matches!(
            refused,
            Err(StoreError::TooNew { found: 99, known }) if known == MIGRATIONS.len()
        ),
        "refused: {refused:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before, "not a byte changed, the journal mode's");
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    assert!(!PathBuf::from(wal).exists(), "and no WAL was made beside it");

    // A newer Eileen's file is in WAL mode already: still not a byte of it changes.
    let path = file("newer-wal");
    let conn = Connection::open(&path).unwrap();
    conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get::<_, String>(0)).unwrap();
    conn.execute_batch("CREATE TABLE later (x INTEGER)").unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();
    let refused = Database::open(&path, Arc::new(Redactor::new()), SESSION);
    assert!(matches!(refused, Err(StoreError::TooNew { found: 99, .. })), "refused: {refused:?}");
    drop(refused);
    assert_eq!(std::fs::read(&path).unwrap(), before, "a WAL file is left as it was too");
}

/// The file's `user_version` and what `meta` says of older Eileens.
fn versions(path: &Path) -> (i64, i64) {
    let conn = Connection::open(path).unwrap();
    let version = conn.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
    let compatible = conn
        .query_row("SELECT value FROM meta WHERE key = 'compatible'", [], |row| row.get(0))
        .unwrap();
    (version, compatible)
}

#[test]
fn a_file_from_before_formats_keeps_its_jobs() {
    let path = file("before-formats");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(MIGRATIONS[0].sql).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    let saved = job(1, JobStatus::Completed);
    conn.execute(
        "INSERT INTO jobs (id, status, created, updated, row) VALUES (?1, 'completed', 1, 1, ?2)",
        [saved.id.to_string(), serde_json::to_string(&saved).unwrap()],
    )
    .unwrap();
    drop(conn);
    assert_eq!(open(&path).loaded().unwrap().jobs, [saved], "the job is still there");
    assert_eq!(versions(&path), (2, 2), "and the file has moved on");
}

#[test]
fn a_newer_eileens_file_opens_when_it_says_this_one_may_use_it() {
    let path = file("newer-compatible");
    let known = i64::try_from(MIGRATIONS.len()).unwrap();
    drop(open(&path));
    // A later release added a column and a table, neither of which this build's statements
    // notice, and saved a job in a format this build does not know.
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("ALTER TABLE jobs ADD COLUMN later TEXT; CREATE TABLE later (x INTEGER)")
        .unwrap();
    let later = JobId::from_parts(8, 8);
    conn.execute(
        "INSERT INTO jobs (id, status, created, updated, row, format, later)
         VALUES (?1, 'dreaming', 8, 8, '{\"shape\":\"to come\"}', 99, 'kept')",
        [later.to_string()],
    )
    .unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);
    {
        let mut db = open(&path);
        db.apply(&Record::JobUpsert(Box::new(job(1, JobStatus::Running)))).unwrap();
        db.apply(&Record::EventAppend(heard(1, "hello", None))).unwrap();
        let loaded = db.loaded().unwrap();
        let mine = vec![job(1, JobStatus::Running)];
        let expected = Loaded { jobs: mine, settings_version: 0, newer: 1, unreadable: 0 };
        assert_eq!(loaded, expected, "its own job loads, the newer one is counted");
    }
    assert_eq!(versions(&path), (99, known), "the file stays the newer Eileen's");
    let conn = Connection::open(&path).unwrap();
    let row: (String, i64, String) = conn
        .query_row("SELECT row, format, later FROM jobs WHERE id = ?1", [later.to_string()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    let kept = ("{\"shape\":\"to come\"}".to_owned(), 99, "kept".to_owned());
    assert_eq!(row, kept, "and so does its job");
    drop(conn);
    // A forget reaches it all the same.
    let mut db = open(&path);
    db.apply(&Record::PurgeJobs { jobs: vec![later], turns: Vec::new() }).unwrap();
    drop(db);
    assert_eq!(count(&path, "jobs"), 1, "purged by its id");
}

#[test]
fn a_newer_eileens_file_that_needs_a_newer_eileen_is_refused() {
    for (name, oldest) in [("just-too-new", Some(MIGRATIONS.len() + 1)), ("silent", None)] {
        let path = file(name);
        drop(open(&path));
        let conn = Connection::open(&path).unwrap();
        conn.execute("DELETE FROM meta", []).unwrap();
        if let Some(oldest) = oldest.and_then(|oldest| i64::try_from(oldest).ok()) {
            conn.execute("INSERT INTO meta VALUES ('compatible', ?1)", [oldest]).unwrap();
        }
        conn.pragma_update(None, "user_version", 99).unwrap();
        drop(conn);
        let before = std::fs::read(&path).unwrap();
        let refused = Database::open(&path, Arc::new(Redactor::new()), SESSION);
        assert!(matches!(refused, Err(StoreError::TooNew { found: 99, .. })), "{name}");
        drop(refused);
        assert_eq!(std::fs::read(&path).unwrap(), before, "{name}: not a byte changed");
    }
}

#[test]
fn each_migration_says_which_eileen_may_still_open_the_file() {
    let mut before = 0;
    for (number, migration) in (1..).zip(MIGRATIONS) {
        let allowed = before.max(1)..=number;
        assert!(allowed.contains(&migration.compatible), "migration {number}");
        before = migration.compatible;
    }
    let path = file("compatible");
    drop(open(&path));
    let known = i64::try_from(MIGRATIONS.len()).unwrap();
    assert_eq!(versions(&path), (known, i64::try_from(before).unwrap()), "as the file says");
}

#[test]
fn every_row_says_its_format() {
    let path = file("formats");
    let mut db = open(&path);
    // A row in another format must not keep that format's number once it is written again.
    db.apply(&Record::JobUpsert(Box::new(job(1, JobStatus::Queued)))).unwrap();
    db.apply(&Record::ApprovalRow(approval(None))).unwrap();
    db.apply(&Record::SettingsVersion(settings(1))).unwrap();
    db.apply(&Record::PlanUsage(PlanUsage::default())).unwrap();
    db.apply(&Record::EventAppend(heard(1, "hello", None))).unwrap();
    db.apply(&Record::JournalRow(journal())).unwrap();
    let upserted = ["jobs", "approvals", "settings_versions", "plan_usage", "journal"];
    for table in upserted {
        db.conn.execute(&format!("UPDATE {table} SET format = 0"), []).unwrap();
    }
    db.apply(&Record::JobUpsert(Box::new(job(1, JobStatus::Running)))).unwrap();
    db.apply(&Record::ApprovalRow(approval(Some(true)))).unwrap();
    db.apply(&Record::SettingsVersion(settings(1))).unwrap();
    db.apply(&Record::PlanUsage(PlanUsage::default())).unwrap();
    db.apply(&Record::JournalRow(journal())).unwrap();
    for (table, format) in [
        ("jobs", &formats::JOBS),
        ("events", &formats::EVENTS),
        ("approvals", &formats::APPROVALS),
        ("settings_versions", &formats::SETTINGS),
        ("plan_usage", &formats::PLAN_USAGE),
        ("journal", &formats::JOURNAL),
    ] {
        let found: i64 = db
            .conn
            .query_row(&format!("SELECT format FROM {table}"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(found, format.newest(), "{table}");
    }
}

#[test]
fn a_newer_eileens_row_is_never_written_over() {
    let path = file("newer-row");
    let mut db = open(&path);
    let first = Record::JobUpsert(Box::new(job(1, JobStatus::Queued)));
    let journal = Record::JournalRow(journal());
    let records =
        [first, Record::ApprovalRow(approval(None)), Record::SettingsVersion(settings(1)), journal];
    for record in &records {
        db.apply(record).unwrap();
    }
    for table in ["jobs", "approvals", "settings_versions", "journal"] {
        db.conn.execute(&format!("UPDATE {table} SET format = 2, row = 'theirs'"), []).unwrap();
    }
    for record in &records {
        assert!(matches!(db.apply(record), Err(StoreError::NewerRow)), "{record:?}");
    }
    for table in ["jobs", "approvals", "settings_versions", "journal"] {
        let kept: (i64, String) = db
            .conn
            .query_row(&format!("SELECT format, row FROM {table}"), [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(kept, (2, "theirs".to_owned()), "{table}");
    }
    let gone = db.apply(&Record::PurgeJobs { jobs: vec![JobId::from_parts(1, 1)], turns: vec![] });
    assert!(gone.is_ok(), "a forget still removes it");
    assert_eq!(count(&path, "jobs") + count(&path, "approvals") + count(&path, "journal"), 0);
}

#[test]
fn no_secret_reaches_any_row() {
    let path = file("secrets");
    let redactor = Arc::new(Redactor::new());
    let token = "hook-token-0123456789abcdef";
    let _guard = redactor.add_literal(token).unwrap();
    let mut db = Database::open(&path, Arc::clone(&redactor), SESSION).unwrap();
    let mut progress = job(1, JobStatus::Running);
    progress.last_progress = Some(Untrusted::new(format!("found {token} in the logs")));
    let mut asked = approval(None);
    asked.summary = format!("Pay with {CARD}");
    for record in [
        Record::EventAppend(heard(1, &format!("my card is {CARD}"), None)),
        Record::JobUpsert(Box::new(progress)),
        Record::ApprovalRow(asked),
    ] {
        db.apply(&record).unwrap();
    }
    drop(db);
    let text = raw(&path);
    assert!(!text.contains(CARD) && !text.contains("4111111111111111"), "no card number");
    assert!(!text.contains(token), "no registered literal");
    assert!(text.contains("[redacted:card]"), "the card's place is marked");
}

#[test]
fn a_purge_removes_the_jobs_and_turns_rows_from_the_file_and_its_wal() {
    let path = file("purge");
    let mut db = open(&path);
    let canary = "purge canary 7d1e";
    let forgotten = JobId::from_parts(1, 1);
    let turn = TurnId::from_parts(9, 9);
    let mut first = job(1, JobStatus::Completed);
    first.last_progress = Some(Untrusted::new(canary.to_owned()));
    let mut of_job = heard(1, canary, None);
    of_job.ctx.job = Some(forgotten);
    // An event that names the job only in its body.
    let mut accepted = heard(4, "", None);
    accepted.body = BusEvent::JobAccepted {
        job: forgotten,
        name: canary.to_owned(),
        ordinal: None,
        kind: JobKind::Coding,
        route: Route::Claude,
        model: "claude-test".to_owned(),
        reason: String::new(),
    };
    let mut asked = approval(Some(true));
    asked.summary = canary.to_owned();
    let journal = JournalRow {
        job: forgotten,
        call: CallId::from_parts(4, 4),
        tool: ToolName::new("apps_media").unwrap(),
        op: None,
        inverse: None,
        output: Some(Untrusted::new(serde_json::json!({ "said": canary }))),
        at: WallTime(30),
    };
    for record in [
        Record::JobUpsert(Box::new(first)),
        Record::JobUpsert(Box::new(job(2, JobStatus::Completed))),
        Record::EventAppend(of_job),
        Record::EventAppend(accepted),
        Record::EventAppend(heard(2, canary, Some(turn))),
        Record::EventAppend(heard(3, "kept", Some(TurnId::from_parts(8, 8)))),
        Record::ApprovalRow(asked),
        Record::JournalRow(journal),
    ] {
        db.apply(&record).unwrap();
    }
    assert!(raw(&path).contains(canary), "the canary was written before the purge");
    let purge = Record::PurgeJobs { jobs: vec![forgotten], turns: vec![turn] };
    let purged = db.apply(&purge).unwrap();
    assert_eq!(
        purged,
        [StoreEvent::Purged { jobs: vec![forgotten], rows: 6 }],
        "the job's row, approval and journal entry, two events of the job and one of the turn"
    );
    let counts = ["jobs", "events", "approvals", "journal"].map(|table| count(&path, table));
    assert_eq!(counts, [1, 1, 0, 0], "the other job and the other turn's event stay");
    assert!(!raw(&path).contains(canary), "no copy left in the file or its WAL");
}

#[test]
fn eileen_s_own_times_stay_while_the_text_around_them_is_redacted() {
    let path = file("times");
    let redactor = Arc::new(Redactor::new());
    let token = "hook-token-fedcba9876543210";
    let _guard = redactor.add_literal(token).unwrap();
    let mut db = Database::open(&path, Arc::clone(&redactor), SESSION).unwrap();
    // Both pass the card rule: a `MonoTime` 4.4 days in, and a `WallTime` in 2100.
    let mut event = heard(1, &format!("card {CARD}"), None);
    event.mono = MonoTime(378_282_246_310_005);
    event.at = WallTime(4_111_111_111_111_111);
    let mut keyed = job(1, JobStatus::Running);
    keyed.spec.slots.insert(token.to_owned(), SlotValue::Resolved(Untrusted::new("x".into())));
    for record in [Record::EventAppend(event.clone()), Record::JobUpsert(Box::new(keyed))] {
        db.apply(&record).unwrap();
    }
    let row: String = db.conn.query_row("SELECT row FROM events", [], |row| row.get(0)).unwrap();
    let kept: Envelope<BusEvent> = serde_json::from_str(&row).unwrap();
    assert_eq!((kept.at, kept.mono), (event.at, event.mono), "the times read back as written");
    assert!(row.contains("[redacted:card]"), "the card in the text is gone: {row}");
    drop(db);
    assert!(!raw(&path).contains(token), "a secret as a map's key is redacted too");
}

#[test]
fn a_purge_whose_checkpoint_a_reader_holds_back_is_reported_once_it_lets_go() {
    let path = file("held");
    let mut db = open(&path);
    let canary = "held canary 52c0";
    let mut first = job(1, JobStatus::Completed);
    first.last_progress = Some(Untrusted::new(canary.to_owned()));
    db.apply(&Record::JobUpsert(Box::new(first))).unwrap();
    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let seen: i64 = reader.query_row("SELECT count(*) FROM jobs", [], |row| row.get(0)).unwrap();
    assert_eq!(seen, 1, "the reader holds a snapshot with the job in it");
    let forgotten = JobId::from_parts(1, 1);
    let purge = Record::PurgeJobs { jobs: vec![forgotten], turns: Vec::new() };
    let held = db.apply(&purge);
    assert!(matches!(held, Err(StoreError::CheckpointBusy)), "held back: {held:?}");
    assert!(db.owes(), "the report is owed");
    assert_eq!(count(&path, "jobs"), 0, "the row itself is gone already");
    assert!(matches!(db.settle(), Err(StoreError::CheckpointBusy)), "still held");
    reader.execute_batch("COMMIT").unwrap();
    drop(reader);
    let purged = db.settle().unwrap();
    assert_eq!(purged, [StoreEvent::Purged { jobs: vec![forgotten], rows: 1 }], "reported");
    assert!(!db.owes() && db.settle().unwrap().is_empty(), "and only once");
    assert!(!raw(&path).contains(canary), "no copy left in the file or its WAL");
}

/// An event heard at `at` microseconds, saying `text`.
fn heard_at(seq: u64, at: i64, text: &str) -> Record {
    let mut event = heard(seq, text, None);
    event.at = WallTime(at);
    Record::EventAppend(event)
}

/// An approval numbered `n`, asked at `asked` microseconds, summarised as `summary`.
fn asked_at(n: u64, asked: i64, summary: &str) -> Record {
    let mut row = approval(Some(true));
    row.approval = ApprovalId::from_parts(n, u128::from(n));
    row.asked = WallTime(asked);
    row.resolved = Some(WallTime(asked));
    row.summary = summary.to_owned();
    Record::ApprovalRow(row)
}

#[test]
fn a_prune_removes_old_events_and_approvals_a_limit_at_a_time_from_the_file_and_its_wal() {
    let path = file("prune");
    let mut db = open(&path);
    let (first, last) = ("first aged canary 3f9b", "last aged canary 8a21");
    for record in [
        Record::JobUpsert(Box::new(job(1, JobStatus::Completed))),
        heard_at(1, 1_000, first),
        heard_at(2, 2_000, first),
        heard_at(3, 3_000, last),
        heard_at(4, 5_000, "at the cutoff"),
        heard_at(5, 9_000, "recent"),
        asked_at(1, 10, first),
        asked_at(2, 9_000, "recent"),
    ] {
        db.apply(&record).unwrap();
    }
    let cutoff = WallTime(5_000);
    assert_eq!(db.prune(cutoff, 2).unwrap(), Pruned { removed: 3, more: true }, "the oldest");
    assert!(raw(&path).contains(first), "the WAL keeps their copies until none is left");
    assert_eq!(db.prune(cutoff, 2).unwrap(), Pruned { removed: 1, more: false });
    assert_eq!(db.prune(cutoff, 2).unwrap(), Pruned { removed: 0, more: false });
    let counts = ["jobs", "events", "approvals"].map(|table| count(&path, table));
    assert_eq!(counts, [1, 2, 1], "jobs stay, and so does what is not older than the cutoff");
    let text = raw(&path);
    assert!(!text.contains(first) && !text.contains(last), "no copy left in the file or its WAL");
}

#[test]
fn old_rows_a_reader_holds_in_the_wal_leave_it_at_the_next_prune_once_it_lets_go() {
    let path = file("prune-held");
    let mut db = open(&path);
    let canary = "held aged canary 51c0";
    db.apply(&heard_at(1, 1_000, canary)).unwrap();
    db.apply(&asked_at(1, 1_000, canary)).unwrap();
    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN; SELECT count(*) FROM events;").unwrap();
    assert_eq!(db.prune(WallTime(2_000), 10).unwrap(), Pruned { removed: 2, more: false });
    assert_eq!(count(&path, "events"), 0, "the rows are gone");
    assert!(raw(&path).contains(canary), "while the reader holds the old copies in place");
    reader.execute_batch("COMMIT").unwrap();
    drop(reader);
    assert_eq!(db.prune(WallTime(2_000), 10).unwrap(), Pruned { removed: 0, more: false });
    assert!(!raw(&path).contains(canary), "the next prune empties the WAL");
}
