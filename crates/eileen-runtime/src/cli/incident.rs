//! Read the latest captured incident without starting the core. The manifest marks a bundle.
//! Its note and the diagnostic fields can contain personal text. Print only the validated
//! bundle name, known labels, typed ids and numbers.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};

use eileen_contracts::ids::{Date, IncidentId, TurnId};
use eileen_trace::{SpanRecord, names, ring};

use super::CliError;

#[cfg(test)]
mod tests;

// Allow for the core's 32 MB and the sidecars' 8 MB each. Bound the record count too,
// because many tiny lines can cost far more to parse than their size on disk.
const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_LINES: usize = 1_000_000;
const SHOWN_TURNS: usize = 12;

pub(super) fn show() -> Result<(), CliError> {
    let dir = data_dir(std::env::var_os)?.join("incidents");
    let (name, id) =
        latest(&dir).map_err(|e| CliError::IncidentRead(e.kind()))?.ok_or(CliError::NoIncident)?;
    let events = fs::File::open(dir.join(&name).join("events.jsonl"))
        .map_err(|e| CliError::IncidentRead(e.kind()))?;
    let report = summary(id, events, MAX_BYTES)?;
    writeln!(io::stdout().lock(), "{report}\nincidents/{name}/manifest.toml")
        .map_err(|e| CliError::IncidentOutput(e.kind()))
}

fn data_dir(var: impl Fn(&'static str) -> Option<OsString>) -> Result<PathBuf, CliError> {
    let set = |key| var(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = set("EILEEN_DATA_DIR") {
        return Ok(dir);
    }
    if let Some(local) = set("LOCALAPPDATA") {
        return Ok(local.join("eileen"));
    }
    #[cfg(not(windows))]
    {
        if let Some(state) = set("XDG_STATE_HOME") {
            return Ok(state.join("eileen"));
        }
        if let Some(home) = set("HOME") {
            return Ok(home.join(".local/state/eileen"));
        }
    }
    Err(CliError::NoDataDir)
}

/// The fixed-width UTC prefix sorts in capture order, even after a restore. The incident
/// id breaks ties within a second. Exclude pending dumps, links and incomplete captures.
fn latest(dir: &Path) -> io::Result<Option<(String, IncidentId)>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let mut latest = None;
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Some(id) = bundle_id(&name) else { continue };
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path();
        if regular(&path.join("manifest.toml"))? && regular(&path.join("events.jsonl"))? {
            latest = latest.max(Some((name, id)));
        }
    }
    Ok(latest)
}

fn regular(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        result => Ok(result?.is_file()),
    }
}

/// Section 4.3 of the observability report uses `2026-10-20T15-31-02Z_inc_<ulid>`.
fn bundle_id(name: &str) -> Option<IncidentId> {
    let (stamp, id) = name.split_once("Z_")?;
    let (date, time) = stamp.split_once('T')?;
    date.parse::<Date>().ok()?;
    let mut parts = time.split('-');
    for limit in [23, 59, 59] {
        let part = parts.next()?;
        if part.len() != 2
            || !part.bytes().all(|b| b.is_ascii_digit())
            || part.parse::<u8>().ok()? > limit
        {
            return None;
        }
    }
    if parts.next().is_some() {
        return None;
    }
    id.parse().ok()
}

fn summary(id: IncidentId, events: impl Read, limit: u64) -> Result<String, CliError> {
    let mut text = String::new();
    let mut bounded = events.take(limit.saturating_add(1));
    bounded.read_to_string(&mut text).map_err(|e| CliError::IncidentRead(e.kind()))?;
    if bounded.limit() == 0 || text.lines().nth(MAX_LINES).is_some() {
        return Err(CliError::IncidentTooLarge);
    }

    // The ring reader merges fields recorded after a span opened, including turn outcomes.
    let parsed = ring::parse_lines(text.lines());
    if parsed.spans.is_empty() && parsed.events.is_empty() {
        return Err(CliError::NoDiagnostics);
    }
    let mut lines = vec![format!("Incident {id}")];
    if let Some(trigger) = parsed.spans.iter().rev().find_map(|s| capture_trigger(s, id)) {
        lines.push(format!("Trigger {trigger}"));
    }

    let turns = parsed.spans.iter().filter(|s| s.name == names::TURN);
    let count = turns.clone().count();
    let errors = parsed.events.iter().filter(|e| e.level == "ERROR").count();
    let restarts = parsed.spans.iter().filter(|s| s.name == names::SUPERVISOR_RESTART).count();
    let stalls = parsed.spans.iter().filter(|s| s.name == names::RUNTIME_STALLED);
    let longest = stalls.clone().filter_map(|s| s.fields.get("late_ms")?.as_u64()).max();
    let stalls = stalls.count();
    let delay = longest.map(|ms| format!(" (longest {ms} ms)")).unwrap_or_default();
    lines.push(format!(
        "Turns {count}   Errors {errors}   Restarts {restarts}   Stalls {stalls}{delay}"
    ));
    if parsed.skipped > 0 {
        let noun = if parsed.skipped == 1 { "line" } else { "lines" };
        lines.push(format!("Skipped {} unreadable {noun}.", parsed.skipped));
    }

    if count > SHOWN_TURNS {
        lines.push(format!("Showing the latest {SHOWN_TURNS} turns."));
    }
    if count > 0 {
        lines.push(format!("{:<31}  {:<12}  Outcome", "Turn", "Route"));
    }
    for turn in turns.skip(count.saturating_sub(SHOWN_TURNS)) {
        lines.push(turn_row(turn, &parsed.spans));
    }
    Ok(lines.join("\n"))
}

fn label<'a>(span: &'a SpanRecord, key: &str, known: &[&str]) -> Option<&'a str> {
    span.fields.get(key)?.as_str().filter(|value| known.contains(value))
}

fn capture_trigger(span: &SpanRecord, id: IncidentId) -> Option<&str> {
    if span.name != names::INCIDENT_CAPTURE
        || span.fields.get("incident_id")?.as_str()?.parse::<IncidentId>().ok()? != id
    {
        return None;
    }
    label(
        span,
        "trigger",
        &[
            "user_report",
            "explain",
            "panic",
            "crash",
            "watchdog_trip",
            "supervisor_kill",
            "soft_assertion",
        ],
    )
}

fn turn_row(turn: &SpanRecord, spans: &[SpanRecord]) -> String {
    let id = turn
        .fields
        .get("turn_id")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<TurnId>().ok())
        .map_or_else(|| "-".to_owned(), |id| id.to_string());
    // Numeric span ids are local to a process. Only the turn's own router may name its route.
    let decision = spans.iter().rev().find(|s| {
        s.name == names::ROUTER_DECIDE && s.process == turn.process && s.parent == Some(turn.id)
    });
    let route = decision.and_then(|s| label(s, "route", &["fast_path", "brain"])).unwrap_or("-");
    let outcome = label(
        turn,
        "outcome",
        &["fast_path", "brain", "answered", "failed", "cancelled", "interrupted"],
    )
    .unwrap_or("-");
    format!("{id:<31}  {route:<12}  {outcome}")
}
