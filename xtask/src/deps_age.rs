//! `cargo xtask deps-age`: the cooling-off half of check 13 (BUILD.md sections 4.1 and 4b.3).
//!
//! Every crates.io version that `Cargo.lock` gains between the base commit and the working tree
//! was published at least [`COOLING_OFF_DAYS`] days ago and is not yanked. Two exceptions admit
//! a younger one, each the smallest step out of a version the base locked:
//!
//! - section 4.1's security-patch rule: on the locked version's minor line, the release that a
//!   `RUSTSEC-` advisory against the locked version lists as its fix, a `fixed` event in the
//!   advisory's OSV record, which is the oldest patched release on that line, so a newer
//!   release, or another line's fix, is still held back;
//! - decision D93: when the locked version is yanked and no unyanked release past the period
//!   meets what the lock's dependents require of that version, the oldest unyanked release
//!   after it. (When one does, the lock moves to it instead, even if it is older.)
//!
//! Versions from git or a path, and crates the lock drops, are not checked. It asks crates.io
//! for each crate's releases and OSV for the advisories against the versions it replaces,
//! through `curl`, which ships with Windows 11 and the runners. `--max-time` bounds every
//! request, and requests to crates.io are spaced a second apart, as its crawler policy asks.
//! The dependents' requirements come from `cargo metadata --locked`, read only for a yanked
//! version, after `cargo deny` has fetched the same packages in CI, and within a deadline.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::repo::GitRepo;

/// The days a new version waits before it may land (section 4.1).
pub(crate) const COOLING_OFF_DAYS: i64 = 14;

/// The registry sources `Cargo.lock` writes for crates.io.
const CRATES_IO: [&str; 2] =
    ["registry+https://github.com/rust-lang/crates.io-index", "sparse+https://index.crates.io/"];

const DAY_SECONDS: i64 = 86_400;

/// How long `cargo metadata` may take; it can wait on another cargo's package cache lock.
const METADATA_TIMEOUT_MS: u64 = 300_000;

/// One crates.io version the lock gains.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Update {
    name: String,
    version: String,
    /// The versions of the same crate the base locked; empty for a crate new to the lock.
    previous: Vec<String>,
}

/// What crates.io says about one version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Release {
    /// Seconds since the Unix epoch.
    published: i64,
    yanked: bool,
}

/// The decision about one update.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    /// Past the cooling-off period.
    Settled { days: i64 },
    /// Inside it, and the fix an advisory against a previous version lists.
    Patch { days: i64, advisory: String, against: String },
    /// Inside it, and the oldest unyanked release after a yanked previous version, with no
    /// unyanked release past the period (decision D93).
    WayOut { days: i64, yanked: String },
    /// Inside it.
    TooNew { days: i64 },
    /// Withdrawn by its maintainers.
    Yanked,
}

/// Where the publication times and advisories come from.
trait Sources {
    /// crates.io's JSON for one crate, with every release.
    fn releases(&mut self, name: &str) -> Result<String, String>;
    /// OSV's JSON for the advisories that affect one version.
    fn advisories(&mut self, name: &str, version: &str) -> Result<String, String>;
    /// What the packages that depend on one version of a crate in the working tree's lock
    /// require of it, as Cargo writes requirements (`^0.2.11`, `>=1.0, <2.0`).
    fn requirements(&mut self, name: &str, version: &str) -> Result<Vec<String>, String>;
}

/// `cargo xtask deps-age --base <rev>`.
pub(crate) fn main(root: &Path, base: &str, out: &mut dyn Write) -> io::Result<ExitCode> {
    let repo = match GitRepo::open(root, base, "HEAD") {
        Ok(repo) => repo,
        Err(error) => {
            writeln!(out, "deps-age: {error}")?;
            return Ok(ExitCode::from(crate::EXIT_ERROR));
        }
    };
    let before = match repo.read_base("Cargo.lock") {
        Ok(lock) => lock.unwrap_or_default(),
        Err(error) => {
            writeln!(out, "deps-age: {error}")?;
            return Ok(ExitCode::from(crate::EXIT_ERROR));
        }
    };
    let after = std::fs::read_to_string(root.join("Cargo.lock"))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX));
    let short = repo.base().get(..10).unwrap_or_else(|| repo.base()).to_owned();
    let mut live = Live { root: root.to_owned(), asked_crates_io: false, metadata: None };
    check(&before, &after, &short, now, &mut live, out)
}

/// Judges every update between two lock files at `now`, and writes the report.
fn check(
    before: &str,
    after: &str,
    base: &str,
    now: i64,
    sources: &mut dyn Sources,
    out: &mut dyn Write,
) -> io::Result<ExitCode> {
    let (before, after) = match (registry_versions(before), registry_versions(after)) {
        (Ok(before), Ok(after)) => (before, after),
        (Err(error), _) | (_, Err(error)) => {
            writeln!(out, "deps-age: cannot read a Cargo.lock: {error}")?;
            return Ok(ExitCode::from(crate::EXIT_ERROR));
        }
    };
    let updates = updates(&before, &after);
    writeln!(
        out,
        "deps-age: {} since {base}",
        crate::count(updates.len(), "new crates.io version", "new crates.io versions")
    )?;
    let mut held = 0_usize;
    for update in &updates {
        let verdict = match verdict(update, now, sources) {
            Ok(verdict) => verdict,
            Err(error) => {
                writeln!(out, "deps-age: {} {}: {error}", update.name, update.version)?;
                return Ok(ExitCode::from(crate::EXIT_ERROR));
            }
        };
        let was = if update.previous.is_empty() {
            "new to the lock".to_owned()
        } else {
            format!("was {}", update.previous.join(", "))
        };
        let what = format!("{} {} ({was})", update.name, update.version);
        match verdict {
            Verdict::Settled { days } => writeln!(out, "  ok {what}: published {days} days ago")?,
            Verdict::Patch { days, advisory, against } => writeln!(
                out,
                "  ok {what}: published {days} days ago, the fix {advisory} lists for {against}"
            )?,
            Verdict::WayOut { days, yanked } => writeln!(
                out,
                "  ok {what}: published {days} days ago, the oldest unyanked release after the \
                 yanked {yanked}, and no release past the period meets the dependents' \
                 requirements (decision D93)"
            )?,
            Verdict::TooNew { days } => {
                held += 1;
                writeln!(
                    out,
                    "  held {what}: published {days} days ago, inside the {COOLING_OFF_DAYS}-day \
                     cooling-off period"
                )?;
            }
            Verdict::Yanked => {
                held += 1;
                writeln!(out, "  held {what}: yanked")?;
            }
        }
    }
    if held == 0 {
        writeln!(out, "deps-age: passed")?;
        return Ok(ExitCode::SUCCESS);
    }
    writeln!(
        out,
        "  fix: wait out the period, or keep the locked version (`cargo update -p <name> \
         --precise <version>`); a version may land early only as the oldest release on the \
         locked line that a RustSec advisory against the locked version lists as patched \
         (BUILD.md section 4.1), or as decision D93's way out of a yanked one"
    )?;
    writeln!(out, "deps-age: {} held back", crate::count(held, "version", "versions"))?;
    Ok(ExitCode::from(crate::EXIT_FINDINGS))
}

/// The crates.io packages of a lock file, each with the versions it locks.
fn registry_versions(lock: &str) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut versions: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if lock.trim().is_empty() {
        return Ok(versions);
    }
    let table: toml::Table = lock.parse().map_err(|error: toml::de::Error| error.to_string())?;
    let packages = table.get("package").and_then(toml::Value::as_array);
    for package in packages.into_iter().flatten() {
        let field = |key: &str| package.get(key).and_then(toml::Value::as_str);
        let (Some(name), Some(version)) = (field("name"), field("version")) else {
            return Err("a [[package]] without a name or version".to_owned());
        };
        if field("source").is_some_and(|source| CRATES_IO.contains(&source)) {
            versions.entry(name.to_owned()).or_default().insert(version.to_owned());
        }
    }
    Ok(versions)
}

/// The versions `after` locks that `before` does not, with the ones each replaces.
fn updates(
    before: &BTreeMap<String, BTreeSet<String>>,
    after: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<Update> {
    let mut updates = Vec::new();
    for (name, versions) in after {
        let old = before.get(name);
        for version in versions {
            if old.is_some_and(|old| old.contains(version)) {
                continue;
            }
            let previous = old.into_iter().flatten().filter(|v| !versions.contains(*v)).cloned();
            updates.push(Update {
                name: name.clone(),
                version: version.clone(),
                previous: previous.collect(),
            });
        }
    }
    updates
}

/// Decides one update, asking for advisories only when it is inside the period.
fn verdict(update: &Update, now: i64, sources: &mut dyn Sources) -> Result<Verdict, String> {
    let releases = releases(&sources.releases(&update.name)?)?;
    let Some(release) = releases.get(&update.version) else {
        return Err(format!("crates.io lists no release {}", update.version));
    };
    let age = |release: &Release| now.saturating_sub(release.published).div_euclid(DAY_SECONDS);
    let days = age(release);
    if release.yanked {
        return Ok(Verdict::Yanked);
    }
    if days >= COOLING_OFF_DAYS {
        return Ok(Verdict::Settled { days });
    }
    for against in &update.previous {
        let yanked = releases.get(against).is_some_and(|r| r.yanked);
        if !yanked || oldest_after(&releases, against) != Some(&update.version) {
            continue;
        }
        let required = sources.requirements(&update.name, &update.version)?;
        let settled = releases.iter().filter(|(_, r)| !r.yanked && age(r) >= COOLING_OFF_DAYS);
        let mut usable = false;
        for version in settled.filter_map(|(num, _)| numbers(num)) {
            let mut meets = true;
            for requirement in &required {
                meets &= matches(requirement, version)
                    .ok_or_else(|| format!("cannot read the requirement `{requirement}`"))?;
            }
            usable |= meets;
        }
        if !usable {
            return Ok(Verdict::WayOut { days, yanked: against.clone() });
        }
    }
    let line = |version: &str| numbers(version).map(|(major, minor, _)| (major, minor));
    for against in update.previous.iter().filter(|v| line(v) == line(&update.version)) {
        let advisories = sources.advisories(&update.name, against)?;
        if let Some(advisory) = fixed_by(&advisories, &update.name, &update.version)? {
            return Ok(Verdict::Patch { days, advisory, against: against.clone() });
        }
    }
    Ok(Verdict::TooNew { days })
}

/// Every release in crates.io's JSON for one crate, by version.
fn releases(json: &str) -> Result<BTreeMap<String, Release>, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| format!("crates.io: {error}"))?;
    let versions = value
        .get("versions")
        .and_then(Value::as_array)
        .ok_or("crates.io: no `versions` in the answer")?;
    let mut releases = BTreeMap::new();
    for version in versions {
        let field = |key| version.get(key).and_then(Value::as_str);
        let (Some(num), Some(created)) = (field("num"), field("created_at")) else {
            return Err("crates.io: a release without `num` or `created_at`".to_owned());
        };
        let published = unix_seconds(created).ok_or_else(|| format!("crates.io: `{created}`"))?;
        let yanked = version.get("yanked").and_then(Value::as_bool).unwrap_or(false);
        releases.insert(num.to_owned(), Release { published, yanked });
    }
    Ok(releases)
}

/// The lowest unyanked release above `version`, pre-releases left out.
fn oldest_after<'a>(releases: &'a BTreeMap<String, Release>, version: &str) -> Option<&'a String> {
    let floor = numbers(version)?;
    releases
        .iter()
        .filter(|(_, release)| !release.yanked)
        .filter_map(|(num, _)| numbers(num).map(|key| (key, num)))
        .filter(|(key, _)| *key > floor)
        .min_by_key(|(key, _)| *key)
        .map(|(_, num)| num)
}

/// The `major.minor.patch` of a release version, ignoring build metadata; `None` for a
/// pre-release or another form.
fn numbers(version: &str) -> Option<(u64, u64, u64)> {
    let version = version.split('+').next()?;
    let mut parts = version.split('.').map(str::parse::<u64>);
    let numbers = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    parts.next().is_none().then_some(numbers)
}

/// Whether a release meets a Cargo requirement, a comma-separated list of comparators that
/// each must hold; `None` when it cannot be read.
fn matches(requirement: &str, version: (u64, u64, u64)) -> Option<bool> {
    let mut all = true;
    for comparator in requirement.split(',').map(str::trim) {
        all &= comparator_matches(comparator, version)?;
    }
    Some(all)
}

/// One comparator: `^`, `~`, `=`, `>`, `>=`, `<`, `<=` or none (caret), with a full or partial
/// version, or a wildcard (`*`, `1.*`, `1.2.*`).
fn comparator_matches(comparator: &str, version: (u64, u64, u64)) -> Option<bool> {
    let (op, rest) = ["<=", ">=", "<", ">", "=", "^", "~"]
        .iter()
        .find_map(|op| comparator.strip_prefix(op).map(|rest| (*op, rest.trim())))
        .unwrap_or(("^", comparator));
    let wildcard = |part: &str| matches!(part, "*" | "x" | "X");
    let mut parts = Vec::new();
    for part in rest.split('.') {
        if wildcard(part) {
            break;
        }
        parts.push(part.split(['-', '+']).next()?.parse::<u64>().ok()?);
    }
    let (Some(major), minor, patch) = (parts.first(), parts.get(1), parts.get(2)) else {
        // A bare wildcard: any release.
        return matches!(op, "^" | "=").then_some(true);
    };
    let given = (*major, minor.copied().unwrap_or(0), patch.copied().unwrap_or(0));
    // The first version past the range a partial version names: `1.2` covers `1.2.*`.
    let next = match (minor, patch) {
        (None, _) => (given.0 + 1, 0, 0),
        (Some(_), None) => (given.0, given.1 + 1, 0),
        (Some(_), Some(_)) => (given.0, given.1, given.2 + 1),
    };
    let caret_end = match (given, minor, patch) {
        ((0, 0, _), Some(_), Some(_)) => (0, 0, given.2 + 1),
        ((0, 0, _), Some(_), None) => (0, 1, 0),
        ((0, _, _), Some(_), _) => (0, given.1 + 1, 0),
        _ => (given.0 + 1, 0, 0),
    };
    let tilde_end = if minor.is_some() { (given.0, given.1 + 1, 0) } else { (given.0 + 1, 0, 0) };
    Some(match op {
        "^" if rest.split('.').any(wildcard) => version >= given && version < next,
        "^" => version >= given && version < caret_end,
        "~" => version >= given && version < tilde_end,
        "=" => version >= given && version < next,
        ">" => version >= next,
        ">=" => version >= given,
        "<" => version < given,
        _ => version < next,
    })
}

/// The advisory in OSV's JSON whose record for crate `name` lists `version` as a fix, by its
/// `RUSTSEC-` id. A withdrawn record, or one with no such id or alias, does not count.
fn fixed_by(json: &str, name: &str, version: &str) -> Result<Option<String>, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| format!("OSV: {error}"))?;
    let vulns = value.get("vulns").and_then(Value::as_array);
    for vuln in vulns.into_iter().flatten() {
        let aliases = vuln.get("aliases").and_then(Value::as_array).into_iter().flatten();
        let rustsec = std::iter::once(vuln.get("id"))
            .chain(aliases.map(Some))
            .filter_map(|id| id.and_then(Value::as_str))
            .find(|id| id.starts_with("RUSTSEC-"));
        let Some(rustsec) = rustsec.filter(|_| vuln.get("withdrawn").is_none()) else {
            continue;
        };
        let affected = vuln.get("affected").and_then(Value::as_array);
        let fixes = affected
            .into_iter()
            .flatten()
            .filter(|entry| {
                let package = entry.get("package");
                let field = |key| package.and_then(|p| p.get(key)).and_then(Value::as_str);
                field("name") == Some(name) && field("ecosystem") == Some("crates.io")
            })
            .flat_map(|entry| entry.get("ranges").and_then(Value::as_array).into_iter().flatten())
            .flat_map(|range| range.get("events").and_then(Value::as_array).into_iter().flatten())
            .filter_map(|event| event.get("fixed").and_then(Value::as_str));
        if fixes.into_iter().any(|fixed| fixed == version) {
            return Ok(Some(rustsec.to_owned()));
        }
    }
    Ok(None)
}

/// Seconds since the Unix epoch of an RFC 3339 time such as `2026-12-08T17:03:20.12+00:00`.
pub(crate) fn unix_seconds(time: &str) -> Option<i64> {
    let (date, clock) = time.split_once(['T', ' '])?;
    let mut date = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let split = clock.find(['Z', 'z', '+', '-']).unwrap_or(clock.len());
    let (hms, zone) = clock.split_at(split);
    let mut hms = hms.split(':');
    let hours: i64 = hms.next()?.parse().ok()?;
    let minutes: i64 = hms.next()?.parse().ok()?;
    let seconds: i64 = hms.next()?.split('.').next()?.parse().ok()?;
    let offset = match zone.chars().next() {
        None | Some('Z' | 'z') => 0,
        Some(sign) => {
            let (h, m) = zone.get(1..)?.split_once(':')?;
            let minutes = h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?;
            if sign == '-' { -minutes * 60 } else { minutes * 60 }
        }
    };
    let valid = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hours)
        && (0..60).contains(&minutes)
        && (0..=60).contains(&seconds);
    valid.then(|| {
        days_from_civil(year, month, day) * DAY_SECONDS + hours * 3_600 + minutes * 60 + seconds
            - offset
    })
}

/// Days since 1970-01-01 of a date in the proleptic Gregorian calendar (Howard Hinnant's
/// `days_from_civil`).
const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The live sources: crates.io and OSV through `curl`, and the dependency graph through
/// `cargo metadata`.
#[derive(Debug)]
struct Live {
    root: std::path::PathBuf,
    /// Whether a crates.io request has gone out, so the next one waits its second.
    asked_crates_io: bool,
    /// `cargo metadata`'s answer, read once.
    metadata: Option<Value>,
}

impl Live {
    fn fetch(url: &str, body: Option<&str>) -> Result<String, String> {
        let mut curl = Command::new("curl");
        curl.args(["--fail", "--silent", "--show-error", "--location"])
            .args(["--connect-timeout", "10", "--max-time", "30"])
            .args(["--retry", "3", "--retry-all-errors"])
            .args(["--user-agent", "eileen-xtask-deps-age"])
            .stdin(Stdio::null());
        if let Some(body) = body {
            curl.args(["--header", "Content-Type: application/json", "--data", body]);
        }
        let output = curl.arg(url).output().map_err(|error| format!("cannot run curl: {error}"))?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            let last = error.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("failed");
            return Err(format!("{url}: {}", last.trim()));
        }
        String::from_utf8(output.stdout).map_err(|_| format!("{url}: the answer is not UTF-8"))
    }
}

impl Sources for Live {
    fn releases(&mut self, name: &str) -> Result<String, String> {
        if self.asked_crates_io {
            std::thread::sleep(Duration::from_secs(1));
        }
        self.asked_crates_io = true;
        Self::fetch(&format!("https://crates.io/api/v1/crates/{name}"), None)
    }

    fn advisories(&mut self, name: &str, version: &str) -> Result<String, String> {
        let query = serde_json::json!({
            "package": { "name": name, "ecosystem": "crates.io" },
            "version": version,
        });
        Self::fetch("https://api.osv.dev/v1/query", Some(&query.to_string()))
    }

    fn requirements(&mut self, name: &str, version: &str) -> Result<Vec<String>, String> {
        if self.metadata.is_none() {
            let mut cargo = Command::new("cargo");
            cargo.args(["metadata", "--format-version", "1", "--locked"]).current_dir(&self.root);
            let output = crate::repo::bounded_output(&mut cargo, METADATA_TIMEOUT_MS)
                .map_err(|error| format!("cannot run cargo metadata: {error}"))?;
            if !output.status.success() {
                let error = String::from_utf8_lossy(&output.stderr);
                return Err(format!("cargo metadata failed: {}", error.trim()));
            }
            let value = serde_json::from_slice(&output.stdout)
                .map_err(|error| format!("cargo metadata: {error}"))?;
            self.metadata = Some(value);
        }
        Ok(self.metadata.as_ref().map(|m| requirements_in(m, name, version)).unwrap_or_default())
    }
}

/// What the packages that depend on version `version` of `name` in the resolved graph require
/// of it. A lock can hold several versions of a crate (`syn` 2 and 3), and a package can depend
/// on two of them under different names, so only the requirements that this version meets
/// count; one it cannot be read against is kept, so that the caller reports it.
fn requirements_in(metadata: &Value, name: &str, version: &str) -> Vec<String> {
    let list = |value: &Value, key| value.get(key).and_then(Value::as_array).cloned();
    let packages = list(metadata, "packages").unwrap_or_default();
    let ids_of_name: BTreeSet<&str> = packages
        .iter()
        .filter(|p| str_field(p, "name") == Some(name) && str_field(p, "version") == Some(version))
        .filter_map(|p| str_field(p, "id"))
        .collect();
    let met = |req: &str| numbers(version).and_then(|v| matches(req, v)) != Some(false);
    let nodes = metadata.get("resolve").map(|r| list(r, "nodes").unwrap_or_default());
    let dependents: BTreeSet<String> = nodes
        .unwrap_or_default()
        .iter()
        .filter(|node| {
            let deps = node.get("dependencies").and_then(Value::as_array);
            deps.into_iter().flatten().filter_map(Value::as_str).any(|d| ids_of_name.contains(d))
        })
        .filter_map(|node| node.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let mut required = BTreeSet::new();
    for package in &packages {
        let id = package.get("id").and_then(Value::as_str).unwrap_or_default();
        if !dependents.contains(id) {
            continue;
        }
        // A registry package's dev-dependencies are never built here; a workspace member's are.
        let member = package.get("source").is_none_or(Value::is_null);
        for dependency in list(package, "dependencies").unwrap_or_default() {
            let dev = dependency.get("kind").and_then(Value::as_str) == Some("dev");
            if dependency.get("name").and_then(Value::as_str) == Some(name)
                && (member || !dev)
                && let Some(req) = dependency.get("req").and_then(Value::as_str)
                && met(req)
            {
                required.insert(req.to_owned());
            }
        }
    }
    required.into_iter().collect()
}

#[cfg(test)]
mod tests;

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}
