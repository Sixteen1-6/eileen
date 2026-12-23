//! Read the latest captured incident without starting the core.
//! Its note and the diagnostic fields can contain personal text. Print only the validated
//! bundle name, known labels, typed ids and numbers.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};

use eileen_contracts::core_io::IncidentTrigger;
use eileen_contracts::ids::{Date, IncidentId, TurnId};
use eileen_contracts::record::IncidentManifest;
use eileen_trace::{SpanRecord, names, ring};

use super::CliError;

#[cfg(test)]
mod tests;

const MANIFEST: &str = "manifest.toml";
const EVENTS: &str = "events.jsonl";
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

// Allow for the core's 32 MB and the sidecars' 8 MB each. Bound the record count too,
// because many tiny lines can cost far more to parse than their size on disk.
pub(crate) const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_LINES: usize = 1_000_000;
const SHOWN_TURNS: usize = 12;

pub(super) fn show() -> Result<(), CliError> {
    let dir = data_dir(std::env::var_os)?.join("incidents");
    let (name, id) =
        latest(&dir).map_err(|e| CliError::IncidentRead(e.kind()))?.ok_or(CliError::NoIncident)?;
    let bundle = dir.join(&name);
    let open = |file: &str| {
        fs::File::open(bundle.join(file)).map_err(|e| CliError::IncidentRead(e.kind()))
    };
    let trigger = manifest_trigger(id, open(MANIFEST)?)?;
    let trigger = trigger.as_deref().unwrap_or("-");
    let report = summary(open(EVENTS)?, MAX_BYTES)?;
    writeln!(
        io::stdout().lock(),
        "Incident {id}\nTrigger {trigger}\n{report}\nincidents/{name}/{MANIFEST}"
    )
    .map_err(|e| CliError::IncidentOutput(e.kind()))
}

/// Eileen's data folder: the first of [`data_dirs`].
pub(super) fn data_dir(
    var: impl Fn(&'static str) -> Option<OsString>,
) -> Result<PathBuf, CliError> {
    data_dirs(var).next().ok_or(CliError::NoDataDir)
}

/// The folder each variable that is set gives for Eileen's data, the one in use first
/// (BUILD.md 2.15): `EILEEN_DATA_DIR`, else `%LOCALAPPDATA%\eileen` on Windows, else (off
/// Windows) `$XDG_DATA_HOME/eileen` when that variable is an absolute path, else
/// `$HOME/.local/share/eileen` when `HOME` is one, as `eileen_shell_linux::default_data_dir`
/// finds it.
pub(super) fn data_dirs(
    var: impl Fn(&'static str) -> Option<OsString>,
) -> impl Iterator<Item = PathBuf> {
    let set = |key| var(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    #[cfg(not(windows))]
    let absolute = |key| set(key).filter(|base: &PathBuf| base.is_absolute());
    [
        set("EILEEN_DATA_DIR"),
        #[cfg(windows)]
        set("LOCALAPPDATA").map(|local| local.join("eileen")),
        #[cfg(not(windows))]
        absolute("XDG_DATA_HOME").map(|data| data.join("eileen")),
        #[cfg(not(windows))]
        absolute("HOME").map(|home| home.join(".local/share/eileen")),
    ]
    .into_iter()
    .flatten()
}

/// The fixed-width UTC prefix sorts in capture order, even after a restore. The incident
/// id breaks ties within a second. Exclude pending dumps, links and incomplete captures.
fn latest(dir: &Path) -> io::Result<Option<(String, IncidentId)>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    // An inaccessible directory competes in the same order as a complete capture.
    // Only the newest one's error matters, whatever order read_dir returns.
    let mut latest: Option<(String, io::Result<IncidentId>)> = None;
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Some(id) = bundle_id(&name) else { continue };
        if latest.as_ref().is_some_and(|(best, _)| name <= *best) {
            continue;
        }
        match complete(&entry) {
            Ok(false) => {}
            Ok(true) => latest = Some((name, Ok(id))),
            Err(error) => latest = Some((name, Err(error))),
        }
    }
    latest.map(|(name, id)| id.map(|id| (name, id))).transpose()
}

fn complete(entry: &fs::DirEntry) -> io::Result<bool> {
    let path = entry.path();
    Ok(entry.file_type()?.is_dir()
        && regular(&path.join(MANIFEST))?
        && regular(&path.join(EVENTS))?)
}

fn regular(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        result => Ok(result?.is_file()),
    }
}

/// Section 4.3 of the observability report uses `2026-10-20T15-31-02Z_inc_<ulid>`.
pub(crate) fn bundle_id(name: &str) -> Option<IncidentId> {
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

fn read_bounded(file: impl Read, name: &'static str, limit: u64) -> Result<Vec<u8>, CliError> {
    let mut bytes = Vec::new();
    let mut bounded = file.take(limit.saturating_add(1));
    bounded.read_to_end(&mut bytes).map_err(|e| CliError::IncidentRead(e.kind()))?;
    if bounded.limit() == 0 {
        return Err(CliError::IncidentTooLarge(name));
    }
    Ok(bytes)
}

/// The guard can assemble an incident without the core's ring, so its trigger comes from the
/// manifest. The trigger is returned only when it names an `IncidentTrigger`, so unknown text
/// never reaches the terminal, and the note is never returned.
pub(crate) fn manifest_trigger(
    id: IncidentId,
    file: impl Read,
) -> Result<Option<String>, CliError> {
    let bytes = read_bounded(file, MANIFEST, MAX_MANIFEST_BYTES)?;
    let manifest: IncidentManifest =
        toml::from_slice(&bytes).map_err(|_| CliError::InvalidManifest)?;
    if manifest.id != id {
        return Err(CliError::InvalidManifest);
    }
    let known = toml::Value::String(manifest.trigger.clone()).try_into::<IncidentTrigger>();
    Ok(known.is_ok().then_some(manifest.trigger))
}

pub(crate) fn summary(events: impl Read, limit: u64) -> Result<String, CliError> {
    let bytes = read_bounded(events, EVENTS, limit)?;
    let lines = bytes.split_inclusive(|&byte| byte == b'\n');
    if lines.clone().nth(MAX_LINES).is_some() {
        return Err(CliError::IncidentTooLarge(EVENTS));
    }

    // The ring reader merges fields recorded after a span opened, including turn outcomes.
    let mut invalid_utf8 = 0;
    let mut parsed = ring::parse_lines(
        lines.filter_map(|line| str::from_utf8(line).inspect_err(|_| invalid_utf8 += 1).ok()),
    );
    parsed.skipped += invalid_utf8;
    if parsed.spans.is_empty() && parsed.events.is_empty() {
        return Err(CliError::NoDiagnostics);
    }

    let turns = parsed.spans.iter().filter(|s| s.name == names::TURN);
    let count = turns.clone().count();
    let errors = parsed.events.iter().filter(|e| e.level == "ERROR").count();
    let restarts = parsed.spans.iter().filter(|s| s.name == names::SUPERVISOR_RESTART).count();
    let stalls = parsed.spans.iter().filter(|s| s.name == names::RUNTIME_STALLED);
    let longest = stalls.clone().filter_map(|s| s.fields.get("late_ms")?.as_u64()).max();
    let stalls = stalls.count();
    let delay = longest.map(|ms| format!(" (longest {ms} ms)")).unwrap_or_default();
    let mut lines = vec![format!(
        "Turns {count}   Errors {errors}   Restarts {restarts}   Stalls {stalls}{delay}"
    )];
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

fn turn_row(turn: &SpanRecord, spans: &[SpanRecord]) -> String {
    const ROUTES: &[&str] = &["fast_path", "replay", "brain", "worker"];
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
    let route = decision.and_then(|s| label(s, "route", ROUTES)).unwrap_or("-");
    let outcome = label(turn, "outcome", ROUTES)
        .or_else(|| label(turn, "outcome", &["answered", "failed", "cancelled", "interrupted"]))
        .unwrap_or("-");
    format!("{id:<31}  {route:<12}  {outcome}")
}
