//! Which apps are on this Mac, what people call each, and which process is one of them.
//!
//! An app is a folder that says of itself what it is called, also in the user's language. People say that
//! name, and its English one, an older one, or `Apple Notes` for `Notes`. `eileen-desktop` compares what
//! was said with every one of these.

use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, DirEntry};
use std::path::{Component, Path, PathBuf};

use eileen_contracts::desktop::sanitize;
use eileen_contracts::ids::Personal;
use eileen_platform::{AppEntry, AppKind};

use crate::documents::is_open_to_all;

/// The folders in which macOS keeps apps, and in which apps are installed for every user. The last one
/// has Safari, which macOS updates by itself.
const FOLDERS: [&str; 6] = [
    "/Applications",
    "/Applications/Utilities",
    "/System/Applications",
    "/System/Applications/Utilities",
    "/System/Library/CoreServices/Applications",
    "/System/Cryptexes/App/System/Applications",
];

/// The one app that people open and that is in none of them.
const FINDER: &str = "/System/Library/CoreServices/Finder.app";

/// How many folders deep in one of those an app is found, as `Native Instruments/Kontakt 8/Kontakt 8.app`
/// is.
const DEEPEST: usize = 2;

/// The most entries of folders that are looked at.
const MOST: usize = 50_000;

/// The most characters of a name that are kept.
const LONGEST: usize = 256;

/// What the bundle of an app says of it. One that nobody may read says nothing but where it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Bundle {
    pub(crate) path: String,
    pub(crate) id: Option<String>,
    /// What it is called, the name that the system shows first.
    pub(crate) names: Vec<String>,
    pub(crate) version: Option<String>,
    /// Whether it works in the background alone, where nobody opens it.
    pub(crate) is_background: bool,
}

/// The folders of the apps on this Mac, each with whether anybody can read in it without a question to
/// the user. `home` is the user's own folder.
pub(crate) fn find(home: Option<&Path>) -> Vec<(String, bool)> {
    let mut apps = inside(places(home));
    apps.push((FINDER.to_owned(), true));
    apps
}

/// Where apps are looked for. The user can have made their own folder a link to another disk.
fn places(home: Option<&Path>) -> impl Iterator<Item = PathBuf> {
    let own = home.map(|home| home.join("Applications"));
    let own = own.filter(|own| own.to_str().is_some_and(|own| is_open(Path::new(&real(own)))));
    FOLDERS.iter().map(PathBuf::from).chain(own)
}

/// The apps in these places, each once, whatever leads there. Those nearest to the top are found first,
/// should there be too many.
fn inside(places: impl Iterator<Item = PathBuf>) -> Vec<(String, bool)> {
    let mut places: VecDeque<_> = places.map(|place| (place, 0)).collect();
    let (mut apps, mut left) = (BTreeMap::new(), MOST);
    while let Some((folder, deep)) = places.pop_front() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten().take(left) {
            left -= 1;
            let Some((path, is_open)) = leads_to(&entry) else { continue };
            if path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("app")) {
                apps.extend(path.to_str().map(|path| (real(path), (path.to_owned(), is_open))));
            } else if is_open && deep < DEEPEST {
                places.push_back((path, deep + 1));
            }
        }
    }
    apps.into_values().collect()
}

/// Where a folder really is, as far as anybody can look without a question to the user. macOS reaches
/// Safari by three paths. A link into a folder of which it would ask gives the name that it has there.
pub(crate) fn real(folder: &str) -> String {
    let path = Path::new(folder);
    let target = if is_open(path) { target(path) } else { None };
    let at = target.as_deref().unwrap_or(path);
    let real = if is_open(at) { fs::canonicalize(at).ok() } else { None };
    real.as_deref().unwrap_or(at).to_str().unwrap_or(folder).to_owned()
}

/// Which folder an entry of one is, and whether anybody can read there. A file is none, and neither is
/// what is hidden.
fn leads_to(entry: &DirEntry) -> Option<(PathBuf, bool)> {
    let (kind, path) = (entry.file_type().ok()?, entry.path());
    if entry.file_name().as_encoded_bytes().starts_with(b".") {
        return None;
    }
    if !kind.is_symlink() {
        return kind.is_dir().then_some((path, true));
    }
    let target = target(&path)?;
    if !is_open(&target) {
        return Some((path, false));
    }
    let target = fs::canonicalize(target).ok()?;
    if is_open(&target) { target.is_dir().then_some((target, true)) } else { Some((path, false)) }
}

/// What a link names. A look at that can be what macOS asks the user about, so its name is judged first.
fn target(link: &Path) -> Option<PathBuf> {
    Some(straight(&link.parent()?.join(fs::read_link(link).ok()?)))
}

fn is_open(folder: &Path) -> bool {
    folder.is_absolute() && folder.to_str().is_some_and(is_open_to_all)
}

/// A path without the steps up in it.
fn straight(path: &Path) -> PathBuf {
    let mut straight = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                straight.pop();
            }
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => straight.push(part),
        }
    }
    straight
}

/// The apps, each once for every one of its names, all with the same identifier and path. The first
/// name is the one that it is shown under.
///
/// Of copies of one app the one that counts comes first: the one that is shown under the name with the
/// fewest letters, so that `Xcode` does before `Xcode-beta`, then one without a number in it, and then
/// the newest.
pub(crate) fn entries(bundles: Vec<Bundle>) -> Vec<AppEntry> {
    let apps = bundles.into_iter().filter(|bundle| !bundle.is_background);
    let mut apps: Vec<_> = apps.map(|bundle| (names(&bundle), bundle)).collect();
    apps.sort_by_cached_key(|(names, bundle)| {
        let shown = names.first().map(String::as_str).unwrap_or_default();
        let letters = shown.chars().filter(|letter| letter.is_alphabetic()).count();
        let is_numbered = shown.chars().any(char::is_numeric);
        (letters, is_numbered, Reverse(version(bundle)), bundle.path.clone())
    });
    let entry = |(names, Bundle { path, id, .. }): (Vec<String>, Bundle)| {
        let id = id.unwrap_or_else(|| path.clone());
        names.into_iter().map(move |name| AppEntry {
            id: id.clone(),
            name,
            kind: AppKind::Desktop,
            path: Some(Personal::new(path.clone())),
        })
    };
    apps.into_iter().flat_map(entry).collect()
}

/// What people can call an app: what it says, the name of its file, and with it the maker of Apple's own.
fn names(bundle: &Bundle) -> Vec<String> {
    let said = bundle.names.iter().filter(|name| !is_left_open(name)).map(String::as_str);
    let mut names: Vec<String> = Vec::new();
    for name in said.chain(bundle.path.rsplit('/').next()) {
        let name = sanitize(name.strip_suffix(".app").unwrap_or(name), LONGEST).into_inner();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    let is_apples = bundle.id.as_deref().is_some_and(|id| id.starts_with("com.apple."));
    let shown = names.first().filter(|name| is_apples && !name.starts_with("Apple"));
    let with_its_maker = shown.map(|name| format!("Apple {name}"));
    let is_new = |name: &String| !names.contains(name);
    names.extend(with_its_maker.filter(is_new));
    names
}

/// Whether its maker has left a name open, as `ALTERNATE_NAME_1` in Apple's own Maps on macOS 27.
fn is_left_open(name: &str) -> bool {
    let is_part =
        |letter: char| letter.is_ascii_uppercase() || letter.is_ascii_digit() || letter == '_';
    name.contains('_') && name.chars().all(is_part)
}

/// The numbers of an app's version. A later one is greater: `26.10` is after `26.9`.
fn version(bundle: &Bundle) -> Vec<u64> {
    let version = bundle.version.as_deref().unwrap_or_default();
    let numbers = version.split(|letter: char| !letter.is_ascii_digit());
    numbers.filter_map(|number| number.parse().ok()).collect()
}

/// Which process is the app from this folder, of those that run under its identifier, each with its own
/// folder. Both are [`real`] ones. Of several it is the one in front.
pub(crate) fn process(running: &[(u32, String)], folder: &str, front: Option<u32>) -> Option<u32> {
    let file = |path: &str| path.rsplit('/').next().map(str::to_owned);
    // macOS runs an app that was downloaded and never moved from a place of its own.
    let is_moved = |at: &str| at.contains("/AppTranslocation/") && file(at) == file(folder);
    let there = running.iter().filter(|(_, at)| at == folder || is_moved(at)).map(|(pid, _)| *pid);
    there.clone().find(|pid| Some(*pid) == front).or_else(|| there.clone().next())
}

/// Why the system did not open an app, from what it `said`. That is a quotation, because it has the app's
/// name in it, which whoever made the app has chosen. Where the app is on the user's disk stays out, and
/// so do the details, which can have that place in a spelling of their own.
pub(crate) fn why(said: &str, places: &[&str], name: &str) -> String {
    let said = said.split(", error=").next().unwrap_or(said);
    let said = places.iter().fold(said.to_owned(), |said, place| said.replace(place, name));
    format!("macOS says {said:?}")
}

#[cfg(test)]
mod tests;
