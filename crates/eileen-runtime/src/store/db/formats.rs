//! The formats of `eileen.db`'s rows (BUILD.md section 2.15): which each table's rows are
//! written in, which this build reads, and how an older row becomes today's.
//!
//! A row holds a contract type as JSON, and the contract changes while the row does not. Its
//! `format` column says which shape it has. A row in an older format goes up through
//! [`Format`]'s steps, one format at a time, before it is parsed; one in a newer format is
//! never parsed by guess. It is left as it is: only a forget and retention's age limit, which
//! go by the columns beside it, remove it.
//!
//! When to add a format:
//!
//! - A new field that is an `Option` or has `#[serde(default)]` needs none: rows without it
//!   still read, and an older Eileen passes over it, dropping it if it writes the row again.
//!   Neither does a new enum value; an older Eileen counts a row that holds one as unread and
//!   keeps it.
//! - Any other change does: a field renamed, removed, made required or given a new meaning, and
//!   a new field that changes what the others mean (an expiry on a grant) or must not be lost.
//!   The first release adds the step here and keeps `writes` at the old format, so its rows go
//!   back down the step before they are saved; the next one raises `writes`. So the release
//!   before reads what this one writes, but for a row the old format cannot hold, which is
//!   saved in the new one and which that release leaves alone.
//! - A step, once released, never changes, and neither does its sample in `samples/`, which
//!   the tests read on every build.

use serde_json::Value;

/// The change between one format and the next.
pub(super) struct Step {
    /// Turns a row of the older format into the newer one. `None` when the row is not what it
    /// says.
    up: fn(Value) -> Option<Value>,
    /// Turns a row of the newer format into the older one, such that `up` gives it back whole.
    /// `None` when the older format cannot hold it.
    down: fn(Value) -> Option<Value>,
}

/// The formats of one table's rows.
pub(super) struct Format {
    /// The steps, in order: the first is between formats 1 and 2. The contract type has the
    /// shape of the format after the last.
    steps: &'static [Step],
    /// The format new rows are written in: the newest this build reads, or the one before
    /// while the release that will write it is still to come.
    writes: i64,
}

/// `jobs`.
pub(super) const JOBS: Format = Format { steps: &[], writes: 1 };
/// `events`.
pub(super) const EVENTS: Format = Format { steps: &[], writes: 1 };
/// `approvals`.
pub(super) const APPROVALS: Format = Format { steps: &[], writes: 1 };
/// `settings_versions`.
pub(super) const SETTINGS: Format = Format { steps: &[], writes: 1 };
/// `journal`.
pub(super) const JOURNAL: Format = Format { steps: &[], writes: 1 };
/// `plan_usage`.
pub(super) const PLAN_USAGE: Format = Format { steps: &[], writes: 1 };

/// Why a row was not read. It stays in the file either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unread {
    /// A newer Eileen wrote it, in a format this one does not know.
    Newer,
    /// It is not what its format says.
    Damaged,
}

impl Format {
    /// The newest format this build reads.
    pub(super) fn newest(&self) -> i64 {
        i64::try_from(self.steps.len()).unwrap_or(i64::MAX).saturating_add(1)
    }

    /// A row in today's shape as it is saved, and the format it is then in: `writes`, or the
    /// nearest newer one that can hold it.
    pub(super) fn written(&self, mut row: Value) -> (Value, i64) {
        let mut format = self.newest();
        for step in self.steps.iter().rev() {
            if format <= self.writes {
                break;
            }
            let Some(older) = (step.down)(row.clone()) else { break };
            row = older;
            format = format.saturating_sub(1);
        }
        (row, format)
    }

    /// One row as JSON in today's shape, brought up from an older format where it needs it.
    pub(super) fn read(&self, format: i64, row: &str) -> Result<Value, Unread> {
        let taken = usize::try_from(format).ok().and_then(|format| format.checked_sub(1));
        let taken = taken.ok_or(Unread::Damaged)?;
        let steps = self.steps.get(taken..).ok_or(Unread::Newer)?;
        let row: Value = serde_json::from_str(row).map_err(|_| Unread::Damaged)?;
        steps.iter().try_fold(row, |row, step| (step.up)(row)).ok_or(Unread::Damaged)
    }
}

#[cfg(test)]
mod tests;
