//! What uv says of a server on `PyPI` (BUILD.md section 2.5, "Accepting an MCP server"), the
//! `pypi_install` fuzz target's subject.
//!
//! uv installs it into an environment of its own. Four of uv's answers count for that, and each is
//! read for one thing only, since much of what stands in them was written by publishers:
//!
//! - `pythons`: which Pythons this computer has.
//! - [`check_list`]: which packages the server needs. Eileen reads that list before any of them is
//!   installed.
//! - `program`: which program starts the server.
//! - `cause`: what went wrong. uv has no codes for that, as npm does, so this goes by how a line
//!   begins, where uv and the parts it is made of put words of their own. Those were the same in
//!   eight versions, 0.6 to 0.14. A line that Eileen does not know leaves the reason to the log.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

use serde::Deserialize;

use super::failure::{InstallFailure, Source};
use super::lock::LockRefusal;
use super::{pep440_ok, pypi_name_ok};

/// The most that is read of one of uv's answers. The longest list of 293 real servers had 299 KB.
pub(crate) const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;
/// The most packages a server may need, itself included. The most among those servers was 170.
pub(crate) const MAX_PACKAGES: usize = 2_000;
/// The most Pythons that uv is asked to find the packages for.
pub(crate) const MAX_PYTHONS: usize = 8;
/// The longest name of a Python or of a program accepted.
const MAX_NAME: usize = 100;

/// One entry of uv's list of Pythons.
#[derive(Deserialize)]
struct Python {
    /// uv's name for it, such as `cpython-3.13.18-windows-x86_64-none`.
    key: String,
    version: String,
    implementation: String,
    /// `default`, unless it was built in another way, such as without its lock for threads.
    variant: String,
    /// The kind of processor it is made for.
    arch: String,
}

impl Python {
    /// Its minor and its patch version, if it is one that servers are made for: a `CPython` 3 as it
    /// is usually built, and no version from before a release.
    fn release(&self) -> Option<(u32, u32)> {
        let numbers = self.version.split('.').map(str::parse);
        let numbers = numbers.collect::<Result<Vec<u32>, _>>().ok()?;
        let usual = self.implementation == "cpython" && self.variant == "default";
        match *numbers.as_slice() {
            [3, minor, patch] if usual && plain(&self.key) => Some((minor, patch)),
            _ => None,
        }
    }
}

/// The Pythons on this computer that a server can be installed for, by uv's names for them: the
/// newest of each minor version for each kind of processor, the newest last. `None` if this is no
/// list of uv's.
pub(crate) fn pythons(said: &[u8]) -> Option<Vec<String>> {
    let listed: Vec<Python> = serde_json::from_slice(said).ok()?;
    let usable = listed.into_iter().filter_map(|python| Some((python.release()?, python)));
    let mut usable: Vec<_> = usable.collect();
    // Of two with the same version, uv lists the one first that suits the computer better.
    usable.sort_by_key(|(release, _)| Reverse(*release));
    let mut seen = BTreeSet::new();
    usable.retain(|((minor, _), python)| seen.insert((*minor, python.arch.clone())));
    usable.truncate(MAX_PYTHONS);
    Some(usable.into_iter().rev().map(|(_, python)| python.key).collect())
}

/// What uv is to install for a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PypiInstall {
    /// How many packages there are, the server's own included.
    pub packages: usize,
    /// The list to install from: one version of each package, with the checksums of its files.
    pub list: String,
    /// The digest of that list, `blake3:<hex>`, for the setting.
    pub digest: String,
}

/// Checks the list of packages that uv worked out for `identifier` at `version`.
///
/// uv asks only `PyPI` for them, takes no package that it would have to build, and installs no file
/// whose checksum is not on the list. So a list is as it should be when it has the approved version,
/// and nothing but packages with one version and checksums each: neither another address, which the
/// form of such a list allows, nor an option of uv's.
pub fn check_list(
    list: &[u8],
    identifier: &str,
    version: &str,
) -> Result<PypiInstall, InstallFailure> {
    const UNREADABLE: InstallFailure = InstallFailure::NoList;
    if list.len() > MAX_ANSWER_BYTES {
        return Err(LockRefusal::TooLarge.into());
    }
    let list = str::from_utf8(list).map_err(|_| UNREADABLE)?;
    let one_a_line = list.replace(" \\\n    --hash=", " --hash=");
    let mut packages = BTreeMap::new();
    for line in one_a_line.split_terminator('\n') {
        let mut words = line.split(' ');
        let (name, version) = words
            .next()
            .and_then(|package| package.split_once("=="))
            .filter(|(name, _)| pypi_name_ok(name) && *name == normal(name))
            .filter(|(_, version)| pep440_ok(version))
            .ok_or(UNREADABLE)?;
        let checksums = words.clone().count();
        if checksums == 0 || !words.all(is_a_checksum) || packages.insert(name, version).is_some() {
            return Err(UNREADABLE);
        }
    }
    if packages.len() > MAX_PACKAGES {
        return Err(LockRefusal::TooMany.into());
    }
    let own = packages.get(normal(identifier).as_str());
    if own.is_none_or(|own| normal_version(own) != normal_version(version)) {
        return Err(UNREADABLE);
    }
    Ok(PypiInstall {
        packages: packages.len(),
        digest: format!("blake3:{}", blake3::hash(list.as_bytes()).to_hex()),
        list: list.to_owned(),
    })
}

/// Whether a word of the list is the SHA-256 checksum of a file.
fn is_a_checksum(word: &str) -> bool {
    word.strip_prefix("--hash=sha256:").is_some_and(|digest| {
        digest.len() == 64 && digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The program that starts `identifier`, by its path in the environment: `bin/<name>`, or
/// `Scripts/<name>.exe` on Windows. `said` is what uv says of the files that the package has there.
///
/// `uvx` starts the one with the package's name, and 246 of 300 servers have it. 16 write that name
/// in another way (`pgtuner_mcp` in pgtuner-mcp), 17 have a single program with another one, and
/// in 9 more a single one ends as a server's does (`apc-mcp` beside `apc`). That is as far as the
/// guess goes, since one that sets something up would do so when it is started.
pub(crate) fn program(said: &[u8], identifier: &str) -> Option<String> {
    let said = String::from_utf8_lossy(said);
    let programs: BTreeMap<&str, String> = said
        .lines()
        .skip_while(|line| *line != "Files:")
        .filter_map(|line| {
            // From the folder with the packages, which is one level less deep on Windows.
            let on_windows = || line.strip_prefix("  ../../Scripts/")?.strip_suffix(".exe");
            line.strip_prefix("  ../../../bin/")
                .map(|name| (name, format!("bin/{name}")))
                .or_else(|| on_windows().map(|name| (name, format!("Scripts/{name}.exe"))))
        })
        .filter(|(name, _)| plain(name))
        .collect();
    let only = |fits: &dyn Fn(&str) -> bool| {
        let mut all = programs.iter().filter(|(name, _)| fits(name)).map(|(_, path)| path);
        all.next().filter(|_| all.next().is_none()).cloned()
    };
    let ends = |name: &str, end: &str| normal(name).ends_with(end);
    only(&|name| name == identifier)
        .or_else(|| only(&|name| normal(name) == normal(identifier)))
        .or_else(|| only(&|_| true))
        .or_else(|| only(&|name| ends(name, "-mcp") || ends(name, "-mcp-server")))
}

/// Why uv did not do what it was asked, by what it wrote to stderr.
pub(crate) fn cause(said: &[u8]) -> InstallFailure {
    let said = String::from_utf8_lossy(said);
    // Before uv's words stand a mark or an arrow, or one of these. The last cause is the closest.
    let causes = || {
        said.lines().rev().map(|line| {
            let line = line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
            let after = |start| line.strip_prefix(start);
            ["error: ", "cause: ", "Caused by: ", "hint: "]
                .into_iter()
                .find_map(after)
                .unwrap_or(line)
        })
    };
    causes().find_map(known).or_else(|| of_the_os(&said)).unwrap_or(InstallFailure::Other)
}

/// What a cause means that begins as uv's own words do, or those of the parts that it is made of.
fn known(cause: &str) -> Option<InstallFailure> {
    [
        ("Wheels are required for ", InstallFailure::NeedsBuilding),
        ("No solution found when resolving dependencies", InstallFailure::NoFit),
        ("invalid peer certificate", InstallFailure::NotTrusted(Source::Pypi)),
        ("client error (Connect)", InstallFailure::Offline(Source::Pypi)),
        ("operation timed out", InstallFailure::Offline(Source::Pypi)),
        ("HTTP status ", InstallFailure::Registry(Source::Pypi)),
        ("Hash mismatch for ", InstallFailure::WrongChecksum),
    ]
    .into_iter()
    .find_map(|(start, failure)| cause.starts_with(start).then_some(failure))
}

/// What the last error means that uv gives the OS's number for, such as `(os error 28)`, if it is
/// about a file. Older versions can break the line between any two of these words, and draw a bar
/// in front of the rest.
fn of_the_os(said: &str) -> Option<InstallFailure> {
    said.rmatch_indices("(os").find_map(|(at, _)| {
        let words = said.get(at..)?.split(|c: char| c.is_whitespace() || c == '│');
        let mut words = words.filter(|word| !word.is_empty());
        let mut next = || words.next();
        let (Some("(os"), Some("error"), Some(code)) = (next(), next(), next()) else {
            return None;
        };
        let error = io::Error::from_raw_os_error(code.split_once(')')?.0.parse().ok()?);
        Some(InstallFailure::of_write(error.kind())).filter(|why| *why != InstallFailure::Other)
    })
}

/// A name as `PyPI` compares it: `Resolve.MCP` and `resolve__mcp` are both `resolve-mcp`.
pub(crate) fn normal(name: &str) -> String {
    let words = name.split(['-', '_', '.']).filter(|word| !word.is_empty());
    words.map(str::to_ascii_lowercase).collect::<Vec<_>>().join("-")
}

/// A version as `PyPI` compares it: `1.0.0rc1`, `1.0rc01` and `0!1rc1` are all `1rc1`.
fn normal_version(version: &str) -> String {
    let mut normal = String::with_capacity(version.len());
    for c in version.chars() {
        // A zero counts only after another digit.
        if c != '0' || normal.ends_with(|last: char| last.is_ascii_digit()) {
            normal.push(c);
        }
    }
    let normal = normal.strip_prefix('!').unwrap_or(&normal);
    let end = normal.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(normal.len());
    let (release, rest) = normal.split_at_checked(end).unwrap_or((normal, ""));
    format!("{}{rest}", release.trim_end_matches('.'))
}

/// Whether a name is safe as an argument and as a file: letters, digits, `.`, `_`, `-` and `+`, and
/// neither an option nor a hidden file.
fn plain(name: &str) -> bool {
    name.len() <= MAX_NAME
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
}

#[cfg(test)]
mod tests;
