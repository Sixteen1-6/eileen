//! What the fuzz target `npm_lock` checks. It works out itself what the server of a lockfile needs,
//! and holds the lockfile that Eileen writes against that.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value};

use crate::install::lock::{
    LockRefusal, MAX_LOCK_BYTES, MAX_LOCK_PACKAGES, NpmInstall, check_lock,
};
use crate::install::platform::Platform;

/// The folder every lockfile is checked for.
const LOCK_FOLDER: &str = "/mcp/resolve";
/// The package a lockfile is checked for when its root names none.
const LOCK_PACKAGE: &str = "@modelcontextprotocol/server-filesystem";
/// The platforms a lockfile is checked for, one after the other as it grows: the OS, the
/// processor and the C library.
const LOCK_PLATFORMS: [[&str; 3]; 4] = [
    ["win32", "x64", ""],
    ["darwin", "arm64", ""],
    ["linux", "x64", "glibc"],
    ["linux", "arm64", "musl"],
];
/// The fields an entry of a written lockfile may have.
const NPM_FIELDS: [&str; 6] = ["name", "version", "resolved", "integrity", "bin", "dependencies"];
/// The words for an OS in the names of packages, and those for a processor or a C library.
const OS_WORDS: &str = "aix android darwin macos osx freebsd linux linuxmusl netbsd openbsd \
     openharmony sunos win32 windows wasm32";
const OTHER_WORDS: &str = "arm armv6 armv7 arm64 aarch64 ia32 loong64 mips64el ppc64 ppc64le riscv64 \
     s390x x64 amd64 wasm32 glibc gnu gnueabihf musl musleabihf";

/// Checks `data` as a lockfile for the package that its root names, and what was made of it.
pub(super) fn holds(data: &[u8]) -> Result<(), &'static str> {
    let lock = serde_json::from_slice::<Value>(data).unwrap_or_default();
    let listed = lock.get("packages").and_then(Value::as_object);
    let asked =
        listed.and_then(|listed| listed.get("")?.get("dependencies")?.as_object()?.iter().next());
    let (name, version) = asked.map_or((LOCK_PACKAGE, ""), |(name, version)| {
        (name.as_str(), version.as_str().unwrap_or_default())
    });
    let turn = data.len() % LOCK_PLATFORMS.len();
    let words = *LOCK_PLATFORMS.get(turn).ok_or("there is no platform to check for")?;
    let platform = Platform::read(&words.join(" ")).ok_or("a platform's words were not read")?;
    let checked = check_lock(data, name, version, LOCK_FOLDER, &platform);
    if (checked == Err(LockRefusal::TooLarge)) != (data.len() > MAX_LOCK_BYTES) {
        return Err("the size of a lockfile did not decide whether it is too large");
    }
    let Ok(install) = checked else { return Ok(()) };
    let own_key = format!("node_modules/{name}");
    let own_folder = Path::new(LOCK_FOLDER).join("node_modules").join(name);
    let is_inside = |script: &PathBuf| {
        *script != own_folder
            && script.starts_with(&own_folder)
            && script.components().all(|part| part != Component::ParentDir)
    };
    // The server's own `package.json` says what npm's lockfile does, or anything else.
    let own = listed.and_then(|listed| listed.get(&own_key)).map(Value::to_string);
    let same = own.and_then(|own| install.script(own.as_bytes()));
    if install.own != own_folder || !same.is_some_and(|script| is_inside(&script)) {
        return Err("the server has no start script, or one outside its folder");
    }
    if install.script(data).is_some_and(|script| !is_inside(&script)) {
        return Err("a server's own file starts a script outside its folder");
    }
    if !install.is_there(data) {
        return Err("a record of every package does not show a whole install");
    }
    let mut less = lock.clone();
    let packages = less.get_mut("packages").and_then(Value::as_object_mut);
    packages.and_then(|packages| packages.remove(&own_key));
    if install.is_there(less.to_string().as_bytes()) {
        return Err("an install without the server itself passes for a whole one");
    }
    let listed = listed.ok_or("a lockfile without packages was accepted")?;
    written_is_sound(listed, &own_key, words, &install)
}

/// Whether an entry has this field and it is `true`.
fn is(entry: &Value, field: &str) -> bool {
    entry.get(field).and_then(Value::as_bool) == Some(true)
}

/// Whether npm installs an optional package on a platform, by the entry's own words.
fn npm_installs(entry: &Value, platform: [&str; 3]) -> bool {
    ["os", "cpu", "libc"].iter().zip(platform).all(|(field, own)| {
        let Some(rule) = entry.get(*field) else { return true };
        let words: Vec<&Value> =
            rule.as_array().map_or_else(|| vec![rule], |rule| rule.iter().collect());
        let no = format!("!{own}");
        let forbids = |word: &&Value| word.as_str().is_some_and(|word| word.starts_with('!'));
        !own.is_empty()
            && words.iter().all(|word| word.is_string())
            && (words == ["any"]
                || words.iter().all(|word| **word != no)
                    && (words.iter().any(|word| *word == own) || words.iter().all(forbids)))
    })
}

/// Whether the name of a package has a word for an OS and another for a platform, and one of them
/// is not for this one.
fn names_another(name: &str, platform: [&str; 3]) -> bool {
    let words = || name.rsplit('/').next().unwrap_or_default().split(['-', '_', '.']);
    let is_one = |word: &str, of: &str| of.split(' ').any(|one| one == word);
    words().any(|word| is_one(word, OS_WORDS))
        && words().any(|word| is_one(word, OTHER_WORDS))
        && words().any(|word| {
            (is_one(word, OS_WORDS) || is_one(word, OTHER_WORDS)) && !platform.contains(&word)
        })
}

/// The three numbers of a plain version.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let numbers: Vec<u32> = version.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
    let plain = version.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    numbers.try_into().ok().filter(|_| plain && version.len() <= 16)
}

/// What an alias, such as `npm:zod@^3.0.0`, stands for.
fn alias(spec: &str) -> Option<&str> {
    let is_alias = spec.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("npm:"));
    spec.get(4..).filter(|_| is_alias)
}

/// Whether a package can be one that was asked for like this, going by the plainest ranges alone:
/// `1.2.3`, and `^1.2.3` with a first number that is not zero.
fn may_do(spec: &str, entry: &Value) -> bool {
    let Some(version) = entry.get("version").and_then(Value::as_str) else { return false };
    let spec = alias(spec).map_or(spec, |alias| alias.rsplit('@').next().unwrap_or(alias));
    let Some(version) = numbers(version) else { return true };
    match (numbers(spec), spec.strip_prefix('^').and_then(numbers)) {
        (Some(exact), _) => version == exact,
        (None, Some(least)) if least.first() > Some(&0) => {
            version.first() == least.first() && version >= least
        }
        _ => true,
    }
}

/// What a package asks for: the name, what is said of the version, and whether npm goes on without
/// it. The last list that has a name counts.
fn asks(entry: &Value) -> BTreeMap<&String, (&str, bool)> {
    let list = |field: &str, optional: bool| {
        let asked = entry.get(field).and_then(Value::as_object).into_iter().flatten();
        asked.map(move |(name, spec)| (name, (spec.as_str().unwrap_or_default(), optional)))
    };
    let can_do_without = |name: &String| {
        let peer = entry.get("peerDependenciesMeta").and_then(|peers| peers.get(name));
        let optional = peer.and_then(|peer| peer.get("optional")).cloned().unwrap_or_default();
        let is_nothing = ["null", "false", "\"\""].contains(&&*optional.to_string());
        !is_nothing && optional.as_f64() != Some(0.0)
    };
    let peers = list("peerDependencies", false).filter(|(name, _)| !can_do_without(name));
    peers.chain(list("dependencies", false)).chain(list("optionalDependencies", true)).collect()
}

/// The packages that npm fails without: those that the server asks for and does not call optional,
/// and those that these ask for in the same way.
fn never_lost<'a>(listed: &'a Map<String, Value>, own: &'a str) -> BTreeSet<&'a str> {
    let (mut sure, mut left) = (BTreeSet::new(), vec![own]);
    while let Some(key) = left.pop() {
        if sure.insert(key) {
            let needs = listed.get(key).map(asks).unwrap_or_default().into_iter();
            let needs = needs.filter(|(_, (_, optional))| !optional);
            left.extend(needs.filter_map(|(name, _)| Some(nearest(listed, key, name)?.0.as_str())));
        }
    }
    sure
}

/// The packages that the server asks for, those that these ask for and so on, its own included, and
/// what the lockfile says of each. Whatever `written` does not have of these must come along in
/// the tarball of another, or be optional and for other platforms.
fn asked_for(
    listed: &Map<String, Value>,
    own: &str,
    platform: [&str; 3],
    written: &Map<String, Value>,
) -> Result<Map<String, Value>, &'static str> {
    let mut asked = Map::new();
    let mut left = vec![own];
    // The packages that somebody asks for by their own name.
    let mut named = BTreeSet::from([own]);
    let sure = never_lost(listed, own);
    let brings_list: Vec<String> = listed
        .iter()
        .filter(|(_, entry)| is(entry, "hasShrinkwrap"))
        .map(|(key, _)| format!("{key}/node_modules/"))
        .collect();
    while let Some(key) = left.pop() {
        let entry = listed.get(key).ok_or("the server itself is not listed")?;
        if asked.insert(key.to_owned(), entry.clone()).is_some() {
            continue;
        }
        if is(entry, "extraneous") {
            return Err("a package that nothing asks for was taken for one that the server needs");
        }
        for (name, (spec, optional)) in asks(entry) {
            let elsewhere = optional && names_another(name, platform);
            let Some((place, found)) = nearest(listed, key, name) else {
                if elsewhere {
                    continue;
                }
                return Err("a package needs one that npm lost");
            };
            let settled =
                comes_along(found) || brings_list.iter().any(|outer| place.starts_with(outer));
            if optional && !npm_installs(found, platform) {
                continue;
            }
            if !comes_along(found) && !written.contains_key(place) {
                if elsewhere {
                    continue;
                }
                return Err("a package that the server needs here was left out");
            }
            let own_name = found.get("name").and_then(Value::as_str).unwrap_or(name);
            let after_name = alias(spec).and_then(|alias| alias.strip_prefix(own_name));
            if settled
                || own_name == name
                || after_name.is_some_and(|rest| rest.is_empty() || rest.starts_with('@'))
            {
                named.insert(place);
            }
            let address = alias(spec).is_none() && spec.contains([':', '/']);
            let may_lack = optional || !sure.contains(key);
            if !elsewhere && !settled && (address || may_lack && !may_do(spec, found)) {
                return Err("a package that nobody asked for took the place of one that npm lost");
            }
            left.push(place);
        }
    }
    if asked.keys().any(|key| !named.contains(key.as_str())) {
        return Err("a package has the name of another, and nobody asked for that one");
    }
    Ok(asked)
}

/// The package that Node.js finds under a name for the one at `key`: of all that sit in its own
/// folder or in one around it, the one furthest in.
fn nearest<'a>(
    listed: &'a Map<String, Value>,
    key: &str,
    name: &str,
) -> Option<(&'a String, &'a Value)> {
    let looks_in = |around: &str| {
        key.strip_prefix(around)
            .is_some_and(|inside| inside.is_empty() || inside.starts_with("/node_modules/"))
    };
    listed
        .iter()
        .filter(|(place, _)| match place.rsplit_once("/node_modules/") {
            Some((around, folder)) => folder == name && looks_in(around),
            None => place.strip_prefix("node_modules/") == Some(name),
        })
        .max_by_key(|(place, _)| place.len())
}

/// Whether npm does not download a package by itself, since another one brings it along.
fn comes_along(entry: &Value) -> bool {
    is(entry, "inBundle") && entry.get("resolved").is_none()
}

/// What must hold for the lockfile Eileen writes, read again without [`check_lock`]'s own helpers.
/// It holds the packages that the server needs, but for those npm does not download by itself,
/// with the version, address and checksum that npm listed, and no field that npm could read as
/// anything else.
/// Every address is npmjs.org's for that name, and every package is asked for from around it.
fn written_is_sound(
    listed: &Map<String, Value>,
    own: &str,
    platform: [&str; 3],
    install: &NpmInstall,
) -> Result<(), &'static str> {
    if install.digest != format!("blake3:{}", blake3::hash(install.lockfile.as_bytes()).to_hex()) {
        return Err("the digest is not the written lockfile's");
    }
    // npm takes a file with rows of these for one with merge conflicts.
    if install.lockfile.contains("<<") || install.lockfile.contains(">>") {
        return Err("npm could read the written lockfile as one with merge conflicts");
    }
    let read = |text: &str| serde_json::from_str::<Value>(text).unwrap_or_default();
    let written = read(&install.lockfile);
    let packages = written
        .get("packages")
        .and_then(Value::as_object)
        .filter(|packages| packages.get("") == Some(&read(&install.manifest)))
        .ok_or("the two written files do not agree")?;
    let needed = asked_for(listed, own, platform, packages)?;
    let kept = needed.values().filter(|entry| !comes_along(entry)).count();
    if (install.packages, packages.len()) != (kept, kept + 1) || kept > MAX_LOCK_PACKAGES {
        return Err("a package was added that the server does not need here");
    }
    let mut folders = BTreeSet::new();
    for (key, entry) in packages.iter().filter(|(key, _)| !key.is_empty()) {
        if key.contains('~') || key.split('/').any(|part| part.ends_with('.')) {
            return Err("Windows could take a package's folder for another");
        }
        if !folders.insert(key.to_ascii_lowercase()) {
            return Err("two packages share a folder on Windows and macOS");
        }
        let text = |field: &str| entry.get(field).and_then(Value::as_str).unwrap_or_default();
        let said = needed.get(key).ok_or("a package that the server does not need here")?;
        if ["version", "resolved", "integrity"]
            .iter()
            .any(|field| said.get(field) != entry.get(field))
        {
            return Err("a package is not the one npm listed there");
        }
        only_what_npm_needs(entry)?;
        let inside = key
            .strip_prefix("node_modules/")
            .filter(|_| !key.contains('\\'))
            .filter(|_| key.split('/').all(|part| !matches!(part, "" | "." | "..")))
            .ok_or("a package sits outside node_modules")?;
        let (around, folder) = key.rsplit_once("/node_modules/").unwrap_or(("", inside));
        let (name, version) = (text("name"), text("version"));
        let file = text("resolved")
            .strip_prefix("https://registry.npmjs.org/")
            .and_then(|rest| rest.strip_prefix(name)?.strip_prefix("/-/")?.strip_suffix(".tgz"));
        if name.is_empty() || file.is_none_or(|file| file.contains(['/', '?', '#'])) {
            return Err("a package comes from another address than its own");
        }
        if !text("integrity").starts_with("sha512-") || text("integrity").len() != 95 {
            return Err("a package has no checksum");
        }
        let asked = packages
            .get(around)
            .and_then(|around| around.get("dependencies")?.get(folder)?.as_str())
            .ok_or("nothing needs a package, so npm would go on without it")?;
        let exact =
            if folder == name { version.to_owned() } else { format!("npm:{name}@{version}") };
        if asked != exact {
            return Err("a package is asked for at another version than its own");
        }
    }
    let scripted = needed.values().filter(|entry| is(entry, "hasInstallScript"));
    if install.skipped.len() != scripted.count() {
        return Err("a package whose scripts will not run went unnamed");
    }
    Ok(())
}

/// What must hold for the fields of one entry of the written lockfile that a publisher filled in.
fn only_what_npm_needs(entry: &Value) -> Result<(), &'static str> {
    let fields = entry.as_object().ok_or("an entry is not an object")?;
    if fields.keys().any(|field| !NPM_FIELDS.contains(&field.as_str())) {
        return Err("npm is told more than it needs");
    }
    let Some(bin) = fields.get("bin") else { return Ok(()) };
    let inside = |(name, script): (&String, &Value)| {
        let script = script.as_str().unwrap_or("..");
        let mut parts = script.split(['/', '\\']);
        !name.is_empty()
            && !name.starts_with('.')
            && !name.contains(['/', '\\'])
            && !script.starts_with(['/', '\\'])
            && !script.contains(':')
            && parts.all(|part| part != "..")
    };
    if bin.as_object().is_none_or(|bin| !bin.iter().all(inside)) {
        return Err("a command leaves its package's folder");
    }
    Ok(())
}
