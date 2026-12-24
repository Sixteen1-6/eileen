//! The lockfile step of an npm install (BUILD.md section 2.5, "Accepting an MCP server"), the
//! `npm_lock` fuzz target's subject.
//!
//! The plan's command works out the whole tree and writes it to `package-lock.json` before any
//! package is installed. The lockfile is untrusted although npm writes it: it repeats what the
//! packages say of themselves, and npm 11 and older copy a package's own `npm-shrinkwrap.json`
//! into it, so whoever publishes one can put any address, checksum or name there.
//!
//! [`check_lock`] takes a tree only when each package in it sits in a plain `node_modules` folder,
//! comes from the one address npmjs.org has for its name and version, and has a SHA-512 checksum.
//! It then writes a lockfile of its own, and `npm ci` installs from that one: a field Eileen does
//! not know, or reads in another way than npm, never reaches npm.
//!
//! No package's install scripts run, and most packages that have some work without them: the
//! scripts look for a binary the package already holds, or only print something. So having them
//! does not refuse a server. [`NpmInstall::skipped`] names the packages, and whether the server
//! needs them shows when it starts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::slice;

use serde_json::{Map, Value, json};

use super::{MAX_NPM_NAME, NPM_REGISTRY, npm_args, semver_ok};

/// The largest lockfile read. The largest of 199 real servers' was 368 KB.
pub const MAX_LOCK_BYTES: usize = 4 * 1024 * 1024;
/// The most packages a lockfile may list. The largest of 199 real servers' listed 656.
pub const MAX_LOCK_PACKAGES: usize = 2_000;
/// The most `node_modules` folders a package may sit in, one inside the other.
const MAX_DEPTH: usize = 16;
/// The longest `bin` path accepted.
const MAX_BIN_PATH: usize = 200;
/// The longest name of an OS, a processor or a C library accepted.
const MAX_PLATFORM: usize = 32;
/// The longest range of versions accepted of node or npm.
const MAX_RANGE: usize = 100;
/// The folder npm puts packages in, in the install's folder and in a package's own.
const NODE_MODULES: &str = "node_modules/";
/// What stands between a package and one inside it.
const NESTED: &str = "/node_modules/";

/// What a checked lockfile says of the install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpmInstall {
    /// How many packages npm may install, the server's own included. A package another one
    /// ships in its own tarball does not count.
    pub packages: usize,
    /// The `package.json` to write into the folder for [`ci_args`]' command.
    pub manifest: String,
    /// The `package-lock.json` to write there, in place of the one npm wrote.
    pub lockfile: String,
    /// The digest of [`Self::lockfile`], `blake3:<hex>`, for the setting.
    pub digest: String,
    /// The program that starts the server: `node`.
    pub command: String,
    /// Its arguments: the path of the package's `bin` script in the folder.
    pub args: Vec<String>,
    /// The packages whose install scripts will not run, sorted by folder, but for the optional
    /// ones, which npm itself can do without.
    pub skipped: Vec<SkippedScripts>,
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
    /// The package names no script to start, or several and none by its own name, or a path
    /// that leaves its folder.
    #[error("That package does not say how to start it, so Eileen cannot run it.")]
    NoEntryPoint,
}

/// Checks the lockfile npm wrote into `folder` for `identifier` at `version` (an npm plan's), and
/// gives the files to install from and the launch command.
pub fn check_lock(
    data: &[u8],
    identifier: &str,
    version: &str,
    folder: &str,
) -> Result<NpmInstall, LockRefusal> {
    if data.len() > MAX_LOCK_BYTES {
        return Err(LockRefusal::TooLarge);
    }
    let lock: Value = serde_json::from_slice(data).map_err(|_| LockRefusal::Unreadable)?;
    // npm 6 and older wrote version 1, which has no `packages`.
    if !matches!(lock.get("lockfileVersion").and_then(Value::as_u64), Some(2 | 3)) {
        return Err(LockRefusal::Unreadable);
    }
    let listed = lock.get("packages").and_then(Value::as_object).ok_or(LockRefusal::Unreadable)?;
    if listed.len() > MAX_LOCK_PACKAGES + 1 {
        return Err(LockRefusal::TooMany);
    }
    check_asked(listed, identifier, version)?;
    let tree = Tree::read(listed)?;
    let own_key = format!("{NODE_MODULES}{identifier}");
    // Under another name it would be another package, installed as the approved one.
    let own = tree
        .packages
        .get(own_key.as_str())
        .filter(|own| own.name == identifier)
        .ok_or(LockRefusal::Unreadable)?;
    if own.version != version {
        return Err(LockRefusal::VersionMismatch);
    }
    let script = entry_script(own.entry.get("bin"), identifier).ok_or(LockRefusal::NoEntryPoint)?;

    let folder = Path::new(folder);
    let (manifest, lockfile) = tree.files();
    Ok(NpmInstall {
        packages: tree.packages.len(),
        digest: format!("blake3:{}", blake3::hash(lockfile.as_bytes()).to_hex()),
        manifest,
        lockfile,
        command: "node".to_owned(),
        args: vec![below(&below(folder, &own_key), script).to_string_lossy().into_owned()],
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
    /// Whether npm goes on without it when it cannot be installed here.
    optional: bool,
    /// What the lockfile says of it.
    entry: &'a Value,
}

/// The tree a lockfile lists, checked. The keys are the lockfile's: `node_modules/a`, and
/// `node_modules/a/node_modules/b` for a package in the folder of `a`.
struct Tree<'a> {
    packages: BTreeMap<&'a str, Package<'a>>,
    /// The names of the packages that have install scripts and are not optional.
    scripted: BTreeMap<&'a str, &'a str>,
}

impl<'a> Tree<'a> {
    /// Refuses a tree with a package that does not come from its own address on npmjs.org, or one
    /// without a checksum, in that order. Leaves out what npm does not download by itself: a
    /// package bundled in another's tarball, which that one's checksum covers, and one npm marks
    /// as extraneous, which it would not install.
    fn read(listed: &'a Map<String, Value>) -> Result<Self, LockRefusal> {
        let mut tree = Self { packages: BTreeMap::new(), scripted: BTreeMap::new() };
        let (mut outside, mut unchecked) = (0, 0);
        for (key, entry) in listed.iter().filter(|(key, _)| !key.is_empty()) {
            if flag(entry, "extraneous") {
                continue;
            }
            // An alias sits in a folder of another name, and its entry says its own.
            let name = match (folder_name(key), entry.get("name")) {
                (Some(_), Some(own)) => own.as_str().filter(|own| tree_name_ok(own)),
                (folder, _) => folder,
            };
            let Some(name) = name else {
                outside += 1;
                continue;
            };
            let optional = flag(entry, "optional");
            if flag(entry, "hasInstallScript") && !optional {
                tree.scripted.insert(key, name);
            }
            if flag(entry, "inBundle") && entry.get("resolved").is_none() {
                continue;
            }
            let text = |field: &str| entry.get(field).and_then(Value::as_str);
            let version = text("version").filter(|version| {
                semver_ok(version) && text("resolved") == Some(address(name, version).as_str())
            });
            match (version, text("integrity").filter(|integrity| is_sha512(integrity))) {
                (None, _) => outside += 1,
                (Some(_), None) => unchecked += 1,
                (Some(version), Some(integrity)) => {
                    let package = Package { name, version, integrity, optional, entry };
                    tree.packages.insert(key, package);
                }
            }
        }
        if outside > 0 {
            return Err(LockRefusal::NotFromRegistry(outside));
        }
        if unchecked > 0 {
            return Err(LockRefusal::NoIntegrity(unchecked));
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
        let mut asked: BTreeMap<&str, Asked> = BTreeMap::new();
        for (key, package) in &self.packages {
            let folder = folder_name(key).unwrap_or_default();
            let mut spec = package.version.to_owned();
            if folder != package.name {
                spec = format!("npm:{}@{spec}", package.name);
            }
            let asked = asked.entry(around(key).unwrap_or_default()).or_default();
            let kind = if package.optional { &mut asked.optional } else { &mut asked.needed };
            kind.insert(folder.to_owned(), json!(spec));
        }
        let mut root = Map::new();
        asked.remove("").unwrap_or_default().write(&mut root);
        let mut packages = Map::new();
        packages.insert(String::new(), Value::Object(root.clone()));
        for (key, package) in &self.packages {
            let mut entry = package.written();
            asked.remove(key).unwrap_or_default().write(&mut entry);
            packages.insert((*key).to_owned(), Value::Object(entry));
        }
        let lock = json!({ "lockfileVersion": 3, "requires": true, "packages": packages });
        (format!("{:#}\n", Value::Object(root)), format!("{lock:#}\n"))
    }
}

/// What one package asks for: the packages in its own `node_modules` folder.
#[derive(Default)]
struct Asked {
    needed: Map<String, Value>,
    optional: Map<String, Value>,
}

impl Asked {
    fn write(self, entry: &mut Map<String, Value>) {
        let fields = [("dependencies", self.needed), ("optionalDependencies", self.optional)];
        for (field, asked) in fields.into_iter().filter(|(_, asked)| !asked.is_empty()) {
            entry.insert(field.to_owned(), Value::Object(asked));
        }
    }
}

impl Package<'_> {
    /// Its entry in the lockfile Eileen writes: where npm downloads it, which platforms it is for
    /// and which commands it brings. Whatever else the lockfile said is left out.
    fn written(&self) -> Map<String, Value> {
        let mut entry = Map::new();
        let mut write = |field: &str, value: Value| drop(entry.insert(field.to_owned(), value));
        write("name", json!(self.name));
        write("version", json!(self.version));
        write("resolved", json!(address(self.name, self.version)));
        write("integrity", json!(self.integrity));
        if self.optional {
            write("optional", json!(true));
            // npm passes over an optional package that is for another node or npm than these.
            let engines: Map<String, Value> = ["node", "npm"]
                .into_iter()
                .filter_map(|engine| {
                    let range = self.entry.get("engines")?.get(engine)?.as_str()?;
                    range_ok(range).then(|| (engine.to_owned(), json!(range)))
                })
                .collect();
            if !engines.is_empty() {
                write("engines", Value::Object(engines));
            }
        }
        for field in ["os", "cpu", "libc"] {
            if let Some(platforms) = self.entry.get(field).and_then(platforms) {
                write(field, json!(platforms));
            }
        }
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

/// The name of the folder a `packages` key stands for: `node_modules/a/node_modules/@s/b` is
/// `@s/b`. `None` when the key is anything but packages inside one another: a workspace, a local
/// folder, or a path that climbs out with `..`.
fn folder_name(key: &str) -> Option<&str> {
    let names: Vec<&str> = key.strip_prefix(NODE_MODULES)?.split(NESTED).collect();
    let plain = names.len() <= MAX_DEPTH && names.iter().all(|name| tree_name_ok(name));
    names.last().copied().filter(|_| plain)
}

/// The key of the package in whose folder this one sits. `None` for one at the top.
fn around(key: &str) -> Option<&str> {
    key.rsplit_once(NESTED).map(|(outer, _)| outer)
}

/// Whether a package in the tree may have this name, or its folder: `name` or `@scope/name`.
fn tree_name_ok(name: &str) -> bool {
    let plain = match name.strip_prefix('@') {
        Some(scoped) => scoped
            .split_once('/')
            .is_some_and(|(scope, name)| file_name_ok(scope) && file_name_ok(name)),
        None => file_name_ok(name),
    };
    plain && name.len() <= MAX_NPM_NAME
}

/// Whether a name is plain enough for a folder or a command, and means only itself on every OS.
/// npm's rules for new names are stricter, but older ones, such as `JSONStream` and `-`, still sit
/// in trees. Windows could take one with a `~` for another folder's short name, and it drops a
/// dot at the end.
fn file_name_ok(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '_'])
        && !name.ends_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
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

/// The platforms of an `os`, `cpu` or `libc` field: plain words, each perhaps after a `!`. npm
/// reads one word as a list of one.
fn platforms(field: &Value) -> Option<Vec<&str>> {
    let listed = field.as_array().map_or_else(|| slice::from_ref(field), Vec::as_slice);
    let plain = |said: &&str| {
        let word = said.strip_prefix('!').unwrap_or(said);
        (1..=MAX_PLATFORM).contains(&word.len())
            && word.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    };
    listed.iter().map(|word| word.as_str().filter(plain)).collect()
}

/// Whether a range of versions holds only what one is written with, such as `^20.3.0 || >=21.0.0`.
/// npm takes a file with rows of `<`, `=` and `>` for one with merge conflicts.
fn range_ok(range: &str) -> bool {
    range.len() <= MAX_RANGE
        && range.bytes().all(|b| b.is_ascii_alphanumeric() || b" .*+-^~|<=>".contains(&b))
        && !["<<", "==", ">>"].iter().any(|row| range.contains(row))
}

/// Whether a command may have this name, which npm gives a file in `.bin`. Some, such as
/// `_mocha`, start in a way no package may.
fn command_ok(name: &str) -> bool {
    file_name_ok(name.strip_prefix('_').unwrap_or(name))
}

/// The script `npx` would start: the only one, also when it has several names, or else the one
/// named after the package without its scope. Its path must stay inside the package's folder.
fn entry_script<'a>(bin: Option<&'a Value>, identifier: &str) -> Option<&'a str> {
    let bin = bin?;
    let script = match bin.as_object() {
        None => bin,
        Some(names) => {
            let first = names.values().next()?;
            if names.values().all(|script| script == first) {
                first
            } else {
                names.get(identifier.rsplit('/').next()?)?
            }
        }
    };
    script.as_str().filter(|script| script_ok(script))
}

/// Whether a `bin` path is relative, stays inside the package's folder and has no character that
/// Windows allows in no file name.
fn script_ok(script: &str) -> bool {
    script.len() <= MAX_BIN_PATH
        && !script.starts_with(['/', '\\'])
        && !script.contains(|c: char| c.is_control() || "<>:\"|?*".contains(c))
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
