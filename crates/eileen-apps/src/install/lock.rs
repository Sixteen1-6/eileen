//! The lockfile step of an npm install (BUILD.md section 2.5, "Accepting an MCP server"), the
//! `npm_lock` fuzz target's subject.
//!
//! The plan's command works out the whole tree and writes it to `package-lock.json` before any
//! package is installed. The lockfile is untrusted although npm writes it: it repeats what the
//! packages say of themselves, and npm 11 and older copy a package's own `npm-shrinkwrap.json`
//! into it, so whoever publishes one can put any address, checksum or name there.
//!
//! [`check_lock`] takes a tree only when each package that the server needs of it sits in a plain
//! `node_modules` folder, comes from the one address npmjs.org has for its name and version, and has
//! a SHA-512 checksum.
//! It then writes a lockfile of its own, and `npm ci` installs from that one: a field Eileen does
//! not know, or reads in another way than npm, never reaches npm.
//!
//! npm goes on without an optional package that it cannot have, whatever the reason, and says
//! nothing. A server's own program is often one: there is a package with it for each platform, and
//! npm takes the one for this computer. So Eileen works out itself what the server needs on this
//! [`Platform`], and refuses it when npm lost one of these. Its own lockfile holds them and nothing
//! else, and calls none of them optional. Whether `npm ci` then installed them all,
//! [`NpmInstall::is_there`] says.
//!
//! No package's install scripts run, and most packages that have some work without them: the
//! scripts look for a binary the package already holds, or only print something. So having them
//! does not refuse a server. [`NpmInstall::skipped`] names the packages, and whether the server
//! needs them shows when it starts.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::needed::{NODE_MODULES, Needed, around, file_name_ok, folder_name};
use super::platform::Platform;
use super::{NPM_REGISTRY, npm_args, semver_ok};

/// The largest lockfile read. The largest of 199 real servers' was 368 KB.
pub const MAX_LOCK_BYTES: usize = 4 * 1024 * 1024;
/// Where npm records what it put into the folder, in the form of a lockfile. It writes that last.
pub const RECORD: &str = "node_modules/.package-lock.json";
/// The most packages a lockfile may list. The largest of 199 real servers' listed 656.
pub const MAX_LOCK_PACKAGES: usize = 2_000;
/// The longest `bin` path accepted.
const MAX_BIN_PATH: usize = 200;

/// What a checked lockfile says of the install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpmInstall {
    /// How many packages npm installs, the server's own included. A package another one ships in
    /// its own tarball does not count.
    pub packages: usize,
    /// The `package.json` to write into the folder for [`ci_args`]' command.
    pub manifest: String,
    /// The `package-lock.json` to write there, in place of the one npm wrote.
    pub lockfile: String,
    /// The digest of [`Self::lockfile`], `blake3:<hex>`, for the setting.
    pub digest: String,
    /// The server's own folder.
    pub own: PathBuf,
    /// The packages whose install scripts will not run, sorted by folder.
    pub skipped: Vec<SkippedScripts>,
}

impl NpmInstall {
    /// Whether npm's [`RECORD`] has every package of [`Self::lockfile`], each as it is there.
    #[must_use]
    pub fn is_there(&self, record: &[u8]) -> bool {
        let read = |lock: &[u8]| {
            let small = Some(lock).filter(|lock| lock.len() <= MAX_LOCK_BYTES);
            small.and_then(|lock| serde_json::from_slice::<Value>(lock).ok())
        };
        let (asked, there) = (read(self.lockfile.as_bytes()), read(record));
        let (Some(asked), Some(there)) = (packages(asked.as_ref()), packages(there.as_ref()))
        else {
            return false;
        };
        asked.iter().filter(|(key, _)| !key.is_empty()).all(|(key, asked)| {
            let same = |there: &Value| {
                ["version", "resolved", "integrity"]
                    .iter()
                    .all(|field| there.get(field) == asked.get(field))
            };
            there.get(key).is_some_and(same)
        })
    }

    /// The script that Node.js starts the server with, by the server's own `package.json`. Its
    /// checksum covers that file. npm's lockfile only repeats what npmjs.org says of the package
    /// and, with npm 11.15 and older, what another package's `npm-shrinkwrap.json` does.
    #[must_use]
    pub fn script(&self, manifest: &[u8]) -> Option<PathBuf> {
        // npm reads a file that begins with this mark too.
        let manifest = manifest.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(manifest);
        let manifest: Value = serde_json::from_slice(manifest).ok()?;
        let name = self.own.file_name()?.to_str()?;
        Some(below(&self.own, entry_script(manifest.get("bin"), name)?))
    }
}

/// A package whose install scripts will not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedScripts {
    /// Its name, which its publisher chose: nothing for Eileen to say aloud.
    pub name: String,
    /// Its folder.
    pub folder: PathBuf,
}

/// Why a lockfile was refused. The messages are the sentences Eileen says. They hold nothing of
/// the lockfile's own text, which publishers write.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LockRefusal {
    /// The lockfile is over [`MAX_LOCK_BYTES`].
    #[error("That server's package list is too large, so Eileen will not install it.")]
    TooLarge,
    /// The lockfile is not one npm 7 or later writes for the approved package.
    #[error("npm did not write a package list Eileen can read, so nothing was installed.")]
    Unreadable,
    /// The lockfile is of npm 6 or older, whose list does not say what Eileen checks.
    #[error(
        "The npm on this computer is too old, so nothing was installed. A newer Node.js brings a newer npm."
    )]
    OldNpm,
    /// The lockfile lists more than [`MAX_LOCK_PACKAGES`] packages.
    #[error("That server pulls in too many packages, so Eileen will not install it.")]
    TooMany,
    /// npm took another version than the approved one.
    #[error("npm resolved a different version from the one approved, so nothing was installed.")]
    VersionMismatch,
    /// This many packages do not come from their own address on npmjs.org: a git or tarball URL,
    /// a local folder, or another package's address.
    #[error(
        "Part of that server ({0} of its packages) does not come from npmjs.org as it should, so Eileen will not install it."
    )]
    NotFromRegistry(usize),
    /// This many packages have no SHA-512 checksum.
    #[error(
        "Part of that server ({0} of its packages) has no checksum, so Eileen will not install it."
    )]
    NoIntegrity(usize),
    /// npm went on without a package that it could not look up, or the package that asks for it
    /// brings a list of its own that lacks it.
    #[error(
        "npm did not find every part of that server, so nothing was installed. Trying again later may help."
    )]
    LeftOut,
    /// The package has nothing to start, or several scripts or programs of which none stands out,
    /// or names one by a path that leaves its folder.
    #[error("That package does not say how to start it, so Eileen cannot run it.")]
    NoEntryPoint,
}

/// Checks the lockfile npm wrote into `folder` for `identifier` at `version` (an npm plan's), and
/// gives the files to install from on `platform`. A server that names no script to start is refused
/// here already, before anything of it is downloaded.
pub fn check_lock(
    data: &[u8],
    identifier: &str,
    version: &str,
    folder: &str,
    platform: &Platform,
) -> Result<NpmInstall, LockRefusal> {
    if data.len() > MAX_LOCK_BYTES {
        return Err(LockRefusal::TooLarge);
    }
    let lock: Value = serde_json::from_slice(data).map_err(|_| LockRefusal::Unreadable)?;
    match lock.get("lockfileVersion").and_then(Value::as_u64) {
        // It has no `packages`.
        Some(1) => return Err(LockRefusal::OldNpm),
        Some(2 | 3) => {}
        _ => return Err(LockRefusal::Unreadable),
    }
    let listed = packages(Some(&lock)).ok_or(LockRefusal::Unreadable)?;
    if listed.len() > MAX_LOCK_PACKAGES + 1 {
        return Err(LockRefusal::TooMany);
    }
    check_asked(listed, identifier, version)?;
    let own_key = format!("{NODE_MODULES}{identifier}");
    let tree = Tree::read(listed, &own_key, platform)?;
    // Under another name it would be another package, installed as the approved one.
    let own = tree
        .packages
        .get(own_key.as_str())
        .filter(|own| own.name == identifier)
        .ok_or(LockRefusal::Unreadable)?;
    if own.version != version {
        return Err(LockRefusal::VersionMismatch);
    }
    entry_script(own.entry.get("bin"), identifier).ok_or(LockRefusal::NoEntryPoint)?;

    let folder = Path::new(folder);
    let (manifest, lockfile) = tree.files();
    Ok(NpmInstall {
        packages: tree.packages.len(),
        digest: format!("blake3:{}", blake3::hash(lockfile.as_bytes()).to_hex()),
        manifest,
        lockfile,
        own: below(folder, &own_key),
        skipped: tree
            .scripted
            .into_iter()
            .map(|(key, name)| SkippedScripts { name: name.to_owned(), folder: below(folder, key) })
            .collect(),
    })
}

/// `npm ci`'s arguments: install exactly the lockfile in `folder`, running nothing.
///
/// Without `--prefer-online` npm would take whatever its cache holds under a checksum, before it
/// asks for the address: a publisher's shrinkwrap could give a package the checksum of other files
/// that npm has fetched already.
#[must_use]
pub fn ci_args(folder: &str) -> Vec<String> {
    npm_args(&["ci", "--prefer-online"], folder)
}

/// The packages that a lockfile, or npm's [`RECORD`], lists by their folders.
fn packages(lock: Option<&Value>) -> Option<&Map<String, Value>> {
    lock?.get("packages")?.as_object()
}

/// Refuses a lockfile that is not for the approved package alone, at that version.
fn check_asked(
    listed: &Map<String, Value>,
    identifier: &str,
    version: &str,
) -> Result<(), LockRefusal> {
    let asked = listed
        .get("")
        .and_then(|root| root.get("dependencies"))
        .and_then(Value::as_object)
        .filter(|asked| asked.len() == 1)
        .and_then(|asked| asked.get(identifier))
        .and_then(Value::as_str)
        .ok_or(LockRefusal::Unreadable)?;
    if asked == version { Ok(()) } else { Err(LockRefusal::VersionMismatch) }
}

/// One package to install from npmjs.org, checked.
struct Package<'a> {
    name: &'a str,
    version: &'a str,
    integrity: &'a str,
    /// What the lockfile says of it.
    entry: &'a Value,
}

/// What the server needs of the tree a lockfile lists, checked, by the lockfile's keys.
struct Tree<'a> {
    /// The packages that npm downloads. One that is bundled in another's tarball is not among
    /// them: that one's checksum covers it.
    packages: BTreeMap<&'a str, Package<'a>>,
    /// The names of the packages that have install scripts.
    scripted: BTreeMap<&'a str, &'a str>,
}

impl<'a> Tree<'a> {
    /// Refuses a tree where a package that the server at `own_key` needs does not come from its own
    /// address on npmjs.org, has no checksum, or got lost, in that order.
    fn read(
        listed: &'a Map<String, Value>,
        own_key: &str,
        platform: &Platform,
    ) -> Result<Self, LockRefusal> {
        // npm takes what comes in a tarball as it is, and what a package's own list, a shrinkwrap,
        // says of the packages in its folder.
        let brings_list =
            |key: &str| listed.get(key).is_some_and(|package| flag(package, "hasShrinkwrap"));
        let needed = Needed::of(listed, own_key, platform, |key, entry| {
            is_bundled(entry) || iter::successors(around(key), |key| around(key)).any(brings_list)
        });
        let mut tree = Self { packages: BTreeMap::new(), scripted: BTreeMap::new() };
        let (mut outside, mut unchecked) = (needed.elsewhere, 0);
        for (key, found) in needed.packages {
            let (name, entry) = (found.name, found.entry);
            // npm says that nothing asks for it, and yet something does.
            if flag(entry, "extraneous") {
                return Err(LockRefusal::Unreadable);
            }
            if flag(entry, "hasInstallScript") {
                tree.scripted.insert(key, name);
            }
            if is_bundled(entry) {
                continue;
            }
            let text = |field: &str| entry.get(field).and_then(Value::as_str);
            let version = text("version").filter(|version| {
                semver_ok(version) && text("resolved") == Some(address(name, version).as_str())
            });
            match (version, text("integrity").filter(|integrity| is_sha512(integrity))) {
                (None, _) => drop(outside.insert(key)),
                (Some(_), None) => unchecked += 1,
                (Some(version), Some(integrity)) => {
                    tree.packages.insert(key, Package { name, version, integrity, entry });
                }
            }
        }
        if !outside.is_empty() {
            return Err(LockRefusal::NotFromRegistry(outside.len()));
        }
        if unchecked > 0 {
            return Err(LockRefusal::NoIntegrity(unchecked));
        }
        if needed.lost {
            return Err(LockRefusal::LeftOut);
        }
        // Each needs a folder of its own to go into. On Windows and macOS two names that differ
        // only in case are one folder.
        let mut folders = BTreeSet::new();
        for key in tree.packages.keys() {
            let placed = around(key).is_none_or(|outer| tree.packages.contains_key(outer));
            if !placed || !folders.insert(key.to_ascii_lowercase()) {
                return Err(LockRefusal::Unreadable);
            }
        }
        Ok(tree)
    }

    /// The `package.json` and `package-lock.json` for `npm ci`. Each package is asked for, at its
    /// exact version, by the one whose folder it sits in, since npm leaves out what nothing asks
    /// for. What the packages themselves ask for is settled already: npm put each where the ones
    /// that need it find it.
    fn files(&self) -> (String, String) {
        let mut asked: BTreeMap<&str, Map<String, Value>> = BTreeMap::new();
        for (key, package) in &self.packages {
            let folder = folder_name(key).unwrap_or_default();
            let mut spec = package.version.to_owned();
            if folder != package.name {
                spec = format!("npm:{}@{spec}", package.name);
            }
            asked
                .entry(around(key).unwrap_or_default())
                .or_default()
                .insert(folder.to_owned(), json!(spec));
        }
        let manifest = json!({ "dependencies": asked.remove("") });
        let mut packages = Map::new();
        packages.insert(String::new(), manifest.clone());
        for (key, package) in &self.packages {
            let mut entry = package.written();
            if let Some(asked) = asked.remove(key) {
                entry.insert("dependencies".to_owned(), Value::Object(asked));
            }
            packages.insert((*key).to_owned(), Value::Object(entry));
        }
        let lock = json!({ "lockfileVersion": 3, "requires": true, "packages": packages });
        (format!("{manifest:#}\n"), format!("{lock:#}\n"))
    }
}

impl Package<'_> {
    /// Its entry in the lockfile Eileen writes: where npm downloads it and which commands it
    /// brings. Whatever else the lockfile said is left out.
    fn written(&self) -> Map<String, Value> {
        let mut entry = Map::new();
        let mut write = |field: &str, value: Value| drop(entry.insert(field.to_owned(), value));
        write("name", json!(self.name));
        write("version", json!(self.version));
        write("resolved", json!(address(self.name, self.version)));
        write("integrity", json!(self.integrity));
        let bins = self.entry.get("bin").and_then(Value::as_object).into_iter().flatten();
        let bins: Map<String, Value> = bins
            .filter(|(name, script)| command_ok(name) && script.as_str().is_some_and(script_ok))
            .map(|(name, script)| (name.clone(), script.clone()))
            .collect();
        if !bins.is_empty() {
            write("bin", Value::Object(bins));
        }
        entry
    }
}

/// The one address npmjs.org has for a version of a package. Comparing all of it leaves no part
/// to read wrong, and shows an entry that says one package's name and another's address.
fn address(name: &str, version: &str) -> String {
    let file = name.rsplit('/').next().unwrap_or(name);
    format!("{NPM_REGISTRY}{name}/-/{file}-{version}.tgz")
}

/// Whether a package comes in the tarball of another one.
fn is_bundled(entry: &Value) -> bool {
    flag(entry, "inBundle") && entry.get("resolved").is_none()
}

/// Whether an entry has this field and it is `true`.
fn flag(entry: &Value, field: &str) -> bool {
    entry.get(field) == Some(&Value::Bool(true))
}

/// Whether an `integrity` value is one SHA-512 digest in base64. npmjs.org gives one for every
/// package, those from before it had SHA-512 too.
fn is_sha512(integrity: &str) -> bool {
    integrity.strip_prefix("sha512-").and_then(|digest| digest.strip_suffix("==")).is_some_and(
        |digest| {
            digest.len() == 86
                && digest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        },
    )
}

/// Whether a command may have this name, which npm gives a file in `.bin`. Some, such as
/// `_mocha`, start in a way no package may.
fn command_ok(name: &str) -> bool {
    file_name_ok(name.strip_prefix('_').unwrap_or(name))
}

/// The script that `npx` would start for this `bin`: the only one, also when it has several names,
/// or else the one named after the package without its scope. Its path must stay inside the
/// package's folder.
///
/// npm's lockfile has the names and the paths cleaned up. The package's own file has them as they
/// were written, so there a name can hold a scope, and a path can begin with `./`.
fn entry_script<'a>(bin: Option<&'a Value>, identifier: &str) -> Option<&'a str> {
    let bin = bin?;
    let script = if let Some(names) = bin.as_object() {
        let scripts = names.iter().filter_map(|(name, script)| Some((name, script.as_str()?)));
        let own = |(name, _): &(&String, &str)| last_part(name) == last_part(identifier);
        only(scripts.clone()).or_else(|| only(scripts.filter(own)))
    } else {
        bin.as_str()
    };
    script.filter(|script| script_ok(script))
}

/// The first of these scripts, unless another one is another file.
fn only<'a>(mut scripts: impl Iterator<Item = (&'a String, &'a str)>) -> Option<&'a str> {
    let (_, first) = scripts.next()?;
    scripts.all(|(_, script)| parts(script).eq(parts(first))).then_some(first)
}

/// What npm keeps of a name in a `bin`.
fn last_part(name: &str) -> Option<&str> {
    name.rsplit(['/', '\\', ':']).next()
}

/// Whether a `bin` path is relative, stays inside the package's folder and has no character that
/// Windows allows in no file name, and no `$`, with which no session starts a server
/// ([`super::plan_install`]).
fn script_ok(script: &str) -> bool {
    script.len() <= MAX_BIN_PATH
        && !script.starts_with(['/', '\\'])
        && !script.contains(|c: char| c.is_control() || "<>:\"|?*$".contains(c))
        && parts(script).next().is_some()
        && parts(script).all(|part| part != "..")
}

/// A path of the lockfile, checked to stay inside, under `start` in the OS's own form.
fn below(start: &Path, path: &str) -> PathBuf {
    let mut below = start.to_owned();
    below.extend(parts(path));
    below
}

/// The parts of a path of the lockfile, which npm writes with `/` on every OS.
fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split(['/', '\\']).filter(|part| !matches!(*part, "" | "."))
}

#[cfg(test)]
mod tests;
