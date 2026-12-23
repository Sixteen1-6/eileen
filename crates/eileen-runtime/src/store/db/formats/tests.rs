//! Each table's saved samples, read as this build reads them; the steps between formats, on a
//! format made for the test; and rows no build here can read.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::config::SettingsVersion;
use eileen_contracts::core_io::{ApprovalRow, JournalRow};
use eileen_contracts::ids::Envelope;
use eileen_contracts::jobs::{Job, PlanUsage};
use serde_json::{Value, from_value, json, to_value};

use super::{APPROVALS, EVENTS, Format, JOBS, JOURNAL, PLAN_USAGE, SETTINGS, Step, Unread};

/// One table: its formats, how a row in today's shape is parsed and written back, and the
/// samples of each format, the oldest first. A sample is never edited once a release has
/// written its format: it stands for the rows people have.
struct Table {
    name: &'static str,
    format: &'static Format,
    again: fn(Value) -> serde_json::Result<Value>,
    samples: &'static [&'static [&'static str]],
}

impl Table {
    /// A row in format `number`, read as this build reads it and written back.
    fn round(&self, number: i64, row: &str) -> Value {
        let row = self.format.read(number, row).unwrap();
        (self.again)(row).unwrap_or_else(|e| panic!("{} format {number}: {e}", self.name))
    }
}

const TABLES: [Table; 6] = [
    Table {
        name: "jobs",
        format: &JOBS,
        again: |row| from_value::<Job>(row).and_then(to_value),
        samples: &[&[
            include_str!("../samples/jobs-1.json"),
            include_str!("../samples/jobs-1-bare.json"),
        ]],
    },
    Table {
        name: "events",
        format: &EVENTS,
        again: |row| from_value::<Envelope<BusEvent>>(row).and_then(to_value),
        samples: &[&[include_str!("../samples/events-1.json")]],
    },
    Table {
        name: "approvals",
        format: &APPROVALS,
        again: |row| from_value::<ApprovalRow>(row).and_then(to_value),
        samples: &[&[include_str!("../samples/approvals-1.json")]],
    },
    Table {
        name: "settings_versions",
        format: &SETTINGS,
        again: |row| from_value::<SettingsVersion>(row).and_then(to_value),
        samples: &[&[include_str!("../samples/settings_versions-1.json")]],
    },
    Table {
        name: "journal",
        format: &JOURNAL,
        again: |row| from_value::<JournalRow>(row).and_then(to_value),
        samples: &[&[include_str!("../samples/journal-1.json")]],
    },
    Table {
        name: "plan_usage",
        format: &PLAN_USAGE,
        again: |row| from_value::<PlanUsage>(row).and_then(to_value),
        samples: &[&[include_str!("../samples/plan_usage-1.json")]],
    },
];

/// The first place where `now` lacks something `then` had, or has it with another value. A
/// field `now` adds is no difference.
fn lost(then: &Value, now: &Value, at: &str) -> Option<String> {
    match (then, now) {
        (Value::Object(then), Value::Object(now)) => then.iter().find_map(|(key, value)| {
            let at = format!("{at}.{key}");
            now.get(key).map_or_else(|| Some(at.clone()), |now| lost(value, now, &at))
        }),
        (Value::Array(then), Value::Array(now)) if then.len() == now.len() => {
            then.iter().zip(now).find_map(|(then, now)| lost(then, now, &format!("{at}[]")))
        }
        _ => (then != now).then(|| at.to_owned()),
    }
}

#[test]
fn every_format_has_a_sample_and_this_build_reads_it() {
    for table in TABLES {
        let newest = table.format.newest();
        assert_eq!(i64::try_from(table.samples.len()).unwrap(), newest, "{}", table.name);
        let writes = table.format.writes;
        assert!(
            writes == newest || writes + 1 == newest,
            "{}: written in the newest format or the one before",
            table.name
        );
        for (number, samples) in (1..).zip(table.samples) {
            assert!(!samples.is_empty(), "{} format {number} has a sample", table.name);
            for sample in *samples {
                // What is read is what the next save must give back, whichever format it uses.
                let today = table.round(number, sample);
                let (row, format) = table.format.written(today.clone());
                let again = table.round(format, &row.to_string());
                assert_eq!(again, today, "{} format {number} saved again", table.name);
            }
        }
    }
}

#[test]
fn a_row_keeps_every_field_of_its_format_so_an_older_eileen_still_reads_it() {
    // A field of the samples that the contract renames, removes or makes required without a
    // new format fails here. An event variant or an enum value no sample holds is not covered;
    // a change to one shows in the contracts' schema snapshots.
    for table in TABLES {
        for sample in *table.samples.last().unwrap() {
            let then: Value = serde_json::from_str(sample).unwrap();
            let now = table.round(table.format.newest(), sample);
            assert_eq!(lost(&then, &now, table.name), None, "written back whole");
        }
    }
}

fn renamed(mut row: Value, from: &str, to: &str) -> Option<Value> {
    let value = row.as_object_mut()?.remove(from)?;
    row.as_object_mut()?.insert(to.to_owned(), value);
    Some(row)
}

fn moved(mut row: Value, by: i64) -> Option<Value> {
    let place = row.get("place")?.as_i64()?.checked_add(by).filter(|place| *place >= 0)?;
    row.as_object_mut()?.insert("place".to_owned(), json!(place));
    Some(row)
}

/// Format 2 renamed `title` to `name`; format 3 counts from one, and its 0 means no place,
/// which format 2 cannot say. The release that adds format 3 still writes format 2.
const LATER: Format = Format {
    steps: &[
        Step { up: |row| renamed(row, "title", "name"), down: |row| renamed(row, "name", "title") },
        Step { up: |row| moved(row, 1), down: |row| moved(row, -1) },
    ],
    writes: 2,
};

#[test]
fn a_row_is_saved_in_the_format_before_so_that_release_reads_it() {
    let row = json!({ "name": "a", "place": 1 });
    let (saved, format) = LATER.written(row.clone());
    assert_eq!((&saved, format), (&json!({ "name": "a", "place": 0 }), 2), "one step down");
    assert_eq!(LATER.read(format, &saved.to_string()), Ok(row.clone()), "and back whole");
    let first = Format { writes: 1, ..LATER };
    assert_eq!(first.written(row.clone()), (json!({ "title": "a", "place": 0 }), 1), "two");
    let today = Format { writes: 3, ..LATER };
    assert_eq!(today.written(row.clone()), (row, 3), "none");
    let unplaced = json!({ "name": "a", "place": 0 });
    let kept = (unplaced.clone(), 3);
    assert_eq!(LATER.written(unplaced), kept, "what format 2 cannot hold stays in format 3");
}

#[test]
fn an_older_row_takes_each_step_it_lacks_in_order() {
    let read = |format, row: Value| LATER.read(format, &row.to_string());
    let today = Ok(json!({ "name": "a", "place": 1 }));
    assert_eq!(read(1, json!({ "title": "a", "place": 0 })), today, "both steps");
    assert_eq!(read(2, json!({ "name": "a", "place": 0 })), today, "the second alone");
    assert_eq!(read(3, json!({ "name": "a", "place": 1 })), today, "none");
}

#[test]
fn a_row_that_cannot_be_read_says_whether_a_newer_eileen_wrote_it() {
    let read = |format, row: &str| LATER.read(format, row);
    assert_eq!(read(4, "{}"), Err(Unread::Newer), "a format still to come");
    assert_eq!(read(i64::MAX, "not json"), Err(Unread::Newer), "and never looked into");
    assert_eq!(read(1, "{}"), Err(Unread::Damaged), "a step that finds no title");
    assert_eq!(read(3, "not json"), Err(Unread::Damaged), "no JSON");
    for format in [0, -1, i64::MIN] {
        assert_eq!(read(format, "{}"), Err(Unread::Damaged), "no such format: {format}");
    }
}
