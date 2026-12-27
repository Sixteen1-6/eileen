//! What an npm server needs of the packages in its folder (BUILD.md section 2.5, "Accepting an MCP
//! server").
//!
//! `Needed::of` goes from the server to each package that it asks for, finds it where Node.js
//! would, and goes on from there. What it does not come to is of no use to the server here, and npm
//! would not install most of that either.
//!
//! npm fails when it does not get a package, but not when that is optional, or when only an optional
//! one asks for it: then it goes on without, whatever the reason, and says nothing. So such a
//! package has to be there in a version that was asked for, or else be for other platforms.
//! Otherwise it is lost. Any other may be there in another version, which is npm's own choice, as
//! where two packages do not agree on a peer.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;

use serde_json::{Map, Value};

use super::platform::Platform;
use super::{MAX_NPM_NAME, range};

/// The folder npm puts packages in, in the install's folder and in a package's own.
pub(super) const NODE_MODULES: &str = "node_modules/";
/// What stands between a package and one inside it.
const NESTED: &str = "/node_modules/";
/// The most `node_modules` folders a package may sit in, one inside the other.
pub(super) const MAX_DEPTH: usize = 16;

/// A package that is needed.
#[derive(Clone, Copy)]
pub(super) struct Package<'a> {
    /// Its own name. Under an alias its folder has another.
    pub name: &'a str,
    /// What the tree says of it, in the fields of its `package.json`.
    pub entry: &'a Value,
}

/// What a server needs of a tree. The keys say where a package is: `node_modules/a`, and
/// `node_modules/a/node_modules/b` for one in the folder of `a`.
#[derive(Default)]
pub(super) struct Needed<'a> {
    /// The packages, the server itself among them.
    pub packages: BTreeMap<&'a str, Package<'a>>,
    /// The packages that npmjs.org cannot have, as they are asked for by where they are or have
    /// names that no package has. They stand here by their keys, or by their names if they are not
    /// there.
    pub elsewhere: BTreeSet<&'a str>,
    /// Whether one that is asked for is not there.
    pub lost: bool,
}

impl<'a> Needed<'a> {
    /// What the server at `own_key` needs of `tree` on `platform`. A package `is_settled` when it is
    /// there as it is, whatever was asked for.
    pub(super) fn of(
        tree: &'a Map<String, Value>,
        own_key: &str,
        platform: &Platform,
        is_settled: impl Fn(&str, &Value) -> bool,
    ) -> Self {
        let mut needed = Self::default();
        // Those that npm fails without, and those that it can go on without. These come last, so a
        // package that is asked for in both ways is not one of them.
        let mut sure: Vec<_> = tree.get_key_value(own_key).into_iter().collect();
        let mut unsure = Vec::new();
        // Those that somebody asks for by their own name.
        let mut named: BTreeSet<&str> = sure.iter().map(|(key, _)| key.as_str()).collect();
        while let Some(((key, entry), may_lack)) =
            sure.pop().map(|next| (next, false)).or_else(|| Some((unsure.pop()?, true)))
        {
            if needed.packages.contains_key(key.as_str()) {
                continue;
            }
            let Some(name) = folder_name(key).and_then(|folder| own_name(folder, entry)) else {
                needed.elsewhere.insert(key);
                continue;
            };
            needed.packages.insert(key, Package { name, entry });
            for (folder, need) in needs(entry) {
                if !tree_name_ok(folder) {
                    needed.elsewhere.insert(folder);
                    continue;
                }
                let may_lack = may_lack || need.optional;
                let found = find(tree, key, folder);
                let settled = found.filter(|(key, entry)| is_settled(key, entry));
                let fits = |(_, entry): &(_, &Value)| {
                    !need.is_elsewhere() && (!may_lack || need.takes(entry))
                };
                match settled.or_else(|| found.filter(fits)) {
                    Some((_, entry)) if need.optional && !platform.suits(entry) => {}
                    Some((key, entry)) => {
                        if settled.is_some() || own_name(folder, entry) == Some(need.name) {
                            named.insert(key);
                        }
                        if may_lack { &mut unsure } else { &mut sure }.push((key, entry));
                    }
                    None if need.optional && platform.is_named_elsewhere(folder) => {}
                    None if need.is_elsewhere() => {
                        needed.elsewhere.insert(found.map_or(folder, |(key, _)| key));
                    }
                    None => needed.lost = true,
                }
            }
        }
        // Under an alias a package serves everyone who asks for that name, as npm has it. But
        // somebody has to ask for the alias.
        needed.lost |= needed.packages.keys().any(|key| !named.contains(key));
        needed
    }
}

/// What a package asks for under a name.
struct Need<'a> {
    /// The package: the one of that name, or the one that an alias says.
    name: &'a str,
    /// The versions that will do. For npm a tag, such as `latest`, is any version.
    versions: &'a str,
    /// Whether npm goes on without it.
    optional: bool,
}

impl<'a> Need<'a> {
    fn new(name: &'a str, spec: &'a str, optional: bool) -> Self {
        // An alias is `npm:string-width@^4.2.0`. A scope starts with an `@` of its own.
        let alias = spec.split_once(':').filter(|(kind, _)| kind.eq_ignore_ascii_case("npm"));
        let alias = alias.map(|(_, alias)| {
            alias.rsplit_once('@').filter(|(name, _)| !name.is_empty()).unwrap_or((alias, ""))
        });
        let (name, versions) = alias.unwrap_or((name, spec));
        Self { name, versions, optional }
    }

    /// Whether this package has a version that will do. npm goes by that alone, not by its name.
    fn takes(&self, entry: &Value) -> bool {
        let version = entry.get("version").and_then(Value::as_str);
        version.is_some_and(|version| range::takes(self.versions, version) != Some(false))
    }

    /// Whether it is asked for by where it is, such as a git repository or a folder.
    fn is_elsewhere(&self) -> bool {
        self.versions.contains([':', '/'])
    }
}

/// What a package asks for, by the names of the folders. A peer is one that it shares with the
/// package that uses it, and an optional peer one that it uses if it is there. Where a name is in
/// several lists, the last one counts, as for npm.
fn needs(entry: &Value) -> BTreeMap<&str, Need<'_>> {
    let mut needs = BTreeMap::new();
    let is_optional_peer = |name: &str| {
        let peer = entry.get("peerDependenciesMeta").and_then(|peers| peers.get(name));
        peer.and_then(|peer| peer.get("optional")).is_some_and(is_true)
    };
    for list in ["peerDependencies", "dependencies", "optionalDependencies"] {
        for (name, spec) in entry.get(list).and_then(Value::as_object).into_iter().flatten() {
            if list == "peerDependencies" && is_optional_peer(name) {
                continue;
            }
            let spec = spec.as_str().unwrap_or_default();
            needs.insert(name.as_str(), Need::new(name, spec, list == "optionalDependencies"));
        }
    }
    needs
}

/// Whether JavaScript takes a value for true.
fn is_true(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// The package that the one at `key` gets under this name, where Node.js looks for it: in its own
/// folder, then in the one it sits in, and so on.
fn find<'a>(
    tree: &'a Map<String, Value>,
    key: &str,
    name: &str,
) -> Option<(&'a String, &'a Value)> {
    iter::successors(Some(key), |key| around(key))
        .map(|key| format!("{key}{NESTED}{name}"))
        .chain([format!("{NODE_MODULES}{name}")])
        .find_map(|key| tree.get_key_value(&key))
}

/// The name of the package in this folder. An alias sits in a folder of another name, and its entry
/// says its own.
fn own_name<'a>(folder: &'a str, entry: &'a Value) -> Option<&'a str> {
    entry.get("name").map_or(Some(folder), |own| own.as_str().filter(|own| tree_name_ok(own)))
}

/// The name of the folder a key stands for: `node_modules/a/node_modules/@s/b` is `@s/b`. `None`
/// when the key is anything but packages inside one another: a workspace, a local folder, or a path
/// that climbs out with `..`.
pub(super) fn folder_name(key: &str) -> Option<&str> {
    let names: Vec<&str> = key.strip_prefix(NODE_MODULES)?.split(NESTED).collect();
    let plain = names.len() <= MAX_DEPTH && names.iter().all(|name| tree_name_ok(name));
    names.last().copied().filter(|_| plain)
}

/// The key of the package in whose folder this one sits. `None` for one at the top.
pub(super) fn around(key: &str) -> Option<&str> {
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
pub(super) fn file_name_ok(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '_'])
        && !name.ends_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
}

#[cfg(test)]
mod tests;
