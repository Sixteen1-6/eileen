//! What the fuzz target `pypi_install` checks of uv's answers.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::install::failure::{InstallFailure, Source};
use crate::install::uv::{MAX_PACKAGES, MAX_PYTHONS, cause, check_list, normal, program, pythons};
use crate::install::{pep440_ok, pypi_name_ok};

/// Checks what is made of an answer, whichever of uv's it is taken for. Before it stands a line
/// with what was approved.
pub(super) fn holds(data: &[u8]) -> Result<(), &'static str> {
    let (approved, said) = data.split_at(data.iter().position(|b| *b == b'\n').unwrap_or(0));
    let approved = str::from_utf8(approved).ok().and_then(|line| line.split_once("=="));
    let approved = approved.filter(|(name, version)| pypi_name_ok(name) && pep440_ok(version));
    let (name, version) = approved.unwrap_or(("a", "1"));
    let said = said.strip_prefix(b"\n").unwrap_or(said);
    finds_pythons(said)?;
    checks_a_list(said, name, version)?;
    finds_a_program(said, name)?;
    says_why(said)
}

/// The Pythons chosen are the newest of their minor version and their processor that uv listed.
fn finds_pythons(said: &[u8]) -> Result<(), &'static str> {
    let Some(names) = pythons(said) else { return Ok(()) };
    // Some of what Eileen passes over cannot be read here, such as half of an emoji.
    let listed = serde_json::from_slice(said).unwrap_or(Value::Null);
    let Some(listed) = listed.as_array().filter(|list| list.iter().all(Value::is_object)) else {
        return Ok(());
    };
    let usable = listed.iter().filter_map(|python| {
        let text = |field: &str| python.get(field)?.as_str();
        let numbers = text("version")?.split('.').map(|number| number.parse::<u32>().ok());
        let [3, minor, patch] = *numbers.collect::<Option<Vec<_>>>()? else { return None };
        let key = text("key").filter(|key| plain(key) && key.len() <= 100)?;
        let usual = text("implementation")? == "cpython" && text("variant")? == "default";
        usual.then_some((minor, text("arch")?, patch, key))
    });
    let usable: BTreeSet<_> = usable.collect();
    let kinds: BTreeSet<_> = usable.iter().map(|(minor, arch, ..)| (*minor, *arch)).collect();
    let newest = |(minor, arch, patch, _): &(u32, &str, u32, &str)| {
        let mut same = usable.iter().filter(|other| (other.0, other.1) == (*minor, *arch));
        same.all(|other| other.2 <= *patch)
    };
    let right = |name: &String| usable.iter().any(|python| python.3 == name && newest(python));
    if names.iter().all(right) && names.len() == kinds.len().min(MAX_PYTHONS) {
        Ok(())
    } else {
        Err("other Pythons are chosen than the newest that uv listed")
    }
}

fn checks_a_list(said: &[u8], name: &str, version: &str) -> Result<(), &'static str> {
    let Ok(install) = check_list(said, name, version) else { return Ok(()) };
    if install.list.as_bytes() != said {
        return Err("another list is installed than the one that was checked");
    }
    // As pip and uv read such a file: a line that ends with a backslash goes on with the next.
    let list = install.list.replace("\\\n", " ");
    let mut names = BTreeSet::new();
    for line in list.lines() {
        let mut words = line.split_whitespace();
        let (package, exact) =
            words.next().and_then(|word| word.split_once("==")).unwrap_or_default();
        let hashes = words.clone().filter(|word| {
            word.strip_prefix("--hash=sha256:").is_some_and(|digest| digest.len() == 64)
        });
        let as_it_should =
            plain(package) && pep440_ok(exact) && hashes.count() == words.clone().count();
        if !as_it_should || words.next().is_none() || !names.insert(normal(package)) {
            return Err("a line of the list is no package with checksums");
        }
    }
    if names.len() != install.packages
        || names.len() > MAX_PACKAGES
        || !names.contains(&normal(name))
    {
        return Err("a list without the server, or with too many packages");
    }
    Ok(())
}

fn finds_a_program(said: &[u8], name: &str) -> Result<(), &'static str> {
    let Some(path) = program(said, name) else { return Ok(()) };
    let (folder, file) = path.split_once('/').unwrap_or_default();
    let (up, file) = match folder {
        "bin" => ("../../..", Some(file)),
        _ => ("../..", file.strip_suffix(".exe").filter(|_| folder == "Scripts")),
    };
    let line = format!("  {up}/{path}");
    let listed = String::from_utf8_lossy(said).lines().any(|own| own == line);
    if file.is_some_and(plain) && listed {
        Ok(())
    } else {
        Err("a program that uv did not list as one")
    }
}

fn says_why(said: &[u8]) -> Result<(), &'static str> {
    let with = |line: &str| cause(&[said, b"\n", line.as_bytes(), b"\n"].concat());
    if with("  cause: eileen-j7") != with("") {
        return Err("a line that says nothing changes the reason");
    }
    if with("  cause: operation timed out") != InstallFailure::Offline(Source::Pypi) {
        return Err("the last cause does not count");
    }
    Ok(())
}

/// Whether a name can be no option, path or address.
fn plain(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
}
