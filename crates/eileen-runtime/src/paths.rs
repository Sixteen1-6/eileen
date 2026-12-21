//! The class of a path (BUILD.md section 2.12, worker built-in tools, and the measured
//! spellings in `docs/research/2026-10-wp2-dotgit-spellings.md`): the pure step that turns a
//! path as Windows reads it and its final path into a [`PathClass`] and the `git_component`
//! flag of a `PathFact`, against the folders of one session's job.
//!
//! The classes are tried in one fixed order on the final path, and the first that matches
//! wins: `Credential` and `BrowserProfile`, then `GitInternals`, then `SkillSnapshot`, then
//! `JobFolder` and `JobTemp`, then `EileenData`, then `Toolchain`, then `Elsewhere`. A path is
//! `GitInternals` when it is flagged and its final path lies inside the job's folders, or when
//! its final path lies inside the job repository's git or common directory. It is flagged when
//! a component of either string is `.git` by git's `core.protectNTFS` rule (`.git` in any ASCII
//! case, then only dots and spaces up to the end of the component or a colon, which covers
//! `::$INDEX_ALLOCATION`), or one of the short names NTFS gives `.git` (`GIT~<n>`, and `GI`,
//! four hex digits and `~<n>`), or when the caller found an ancestor of the final path that
//! holds a git directory. A flagged path of any other class keeps that class and sets
//! `git_component`, so another repository's `.git\config` is `Elsewhere` and another job's
//! worktree's `.git` file is `EileenData`.
//!
//! How a path matches a folder errs strict both ways. The classes that can give a lower tier
//! than `Elsewhere` (the job's folders, its temporary folders, its git directories, the
//! snapshot and the toolchains) match only a drive path whose components equal the folder's
//! ignoring ASCII case alone, never a share, which section 2.12 makes `Elsewhere`; a path that
//! matches a git directory or the snapshot only broadly is `Unknown` or `EileenData`, never the
//! job folder around it. The classes at tier 3 (credentials, browser profiles and Eileen's data)
//! match broadly: each component cut at its first colon (an alternate data stream names the same
//! file), its trailing dots and spaces taken off (which Windows drops when it creates a name),
//! and folded by Unicode's simple case mapping as NTFS folds names, so a spelling that might
//! land in a credential folder is treated as one. The `\\?\`, `\??\` and `\\.\` prefixes of a
//! drive path and the `UNC` form of a share are taken off first, and a slash counts as a
//! separator even where Windows reads it as part of a name, which NTFS refuses anyway. A `.git`
//! component anywhere in either string flags the path, even at or above a job folder's root.
//! The scope's folders should be final paths themselves, read through the same `PathProbe`.
//!
//! A final path with a `.` or `..` component (which Windows keeps in a `\\?\` path) or with a
//! root that is neither a drive, a share nor a volume is `Unknown`, and so is every path while
//! an entry of the scope is not a full drive or share path, since a dropped entry would drop its
//! class. Tier 3 comes first in both cases: a path that reaches a credential, browser-profile or
//! data folder, with its dot components applied or up to the first of them, keeps that class,
//! and an entry of one of those three lists that is not a full path gives every path that
//! list's class. A volume path with no drive letter matches no folder and is `Elsewhere`.
//!
//! [`place`] makes the two strings from a path argument as a tool call writes it, through
//! `PathProbe`, and turns a built-in tool's call into its `PathFact`s. [`wide`] reads the
//! run-wide lists (toolchains, credentials, browser profiles) once when a run starts. Not here
//! yet: the `Notes` class, which waits for WP7's amendment of D77's shapes, `runs_code` and
//! `opens_web`.

use eileen_contracts::core_io::PathClass;

pub mod place;
pub mod wide;

/// The folders of one session's job that the classes test, each a full Windows path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathScope {
    /// The job's repository or worktree and its scratch folder (`run\<session>\cwd`).
    pub job_folders: Vec<String>,
    /// The job's temporary folders.
    pub job_temp: Vec<String>,
    /// The job repository's git directory and common directory, wherever they live.
    pub git_dirs: Vec<String>,
    /// The session's own learned-skill snapshot (`run\<session>\plugin`).
    pub snapshot: Option<String>,
    /// Eileen's data folder.
    pub data_dir: String,
    /// Toolchain folders: the cargo registry and git, rustup toolchains, npm global modules,
    /// the uv cache.
    pub toolchains: Vec<String>,
    /// Credential stores, folders and files.
    pub credentials: Vec<String>,
    /// Browser profile folders.
    pub browser_profiles: Vec<String>,
}

/// One path as the classifier sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Located<'a> {
    /// The path as Windows reads it: `full_path`'s answer, or the path as written for a `\\?\`
    /// or `\??\` path, which Windows does not normalise.
    pub written: &'a str,
    /// Its final path: the final path of its deepest existing part, then the parts that do
    /// not exist yet.
    pub final_path: &'a str,
    /// An ancestor of the final path is a git directory (it holds `HEAD`, `objects\` and
    /// `refs\`), which counts as a `.git` component.
    pub under_git_dir: bool,
}

/// A path's class, with whether a component of it is a git directory or pointer file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classified {
    /// The class.
    pub class: PathClass,
    /// A component is `.git` by section 2.12's rule; outside `GitInternals` a write takes at
    /// least tier 2, HUD only.
    pub git_component: bool,
}

/// The class of `path` in `scope`, decided on its final path.
#[must_use]
pub fn classify(path: Located<'_>, scope: &PathScope) -> Classified {
    let git_component =
        path.under_git_dir || has_dotgit(path.written) || has_dotgit(path.final_path);
    let at = Parsed::new(path.final_path);
    let unclear = at.dotted || at.root == Root::Other || scope.problem().is_some();
    let class = match tier_three(&at, scope, unclear) {
        Some(class) => class,
        None if unclear => PathClass::Unknown,
        None => class_in(&at, git_component, scope),
    };
    Classified { class, git_component }
}

/// The tier 3 class `at` takes in any of its forms, tried before anything that could answer
/// lower: credentials and browser profiles always, and Eileen's data when the path or the scope
/// is unclear (otherwise the job's folders, which come before it in the order, are tried first).
fn tier_three(at: &Parsed, scope: &PathScope, with_data: bool) -> Option<PathClass> {
    let forms = at.forms();
    let lists: [(&[String], PathClass); 3] = [
        (&scope.credentials, PathClass::Credential),
        (&scope.browser_profiles, PathClass::BrowserProfile),
        (std::slice::from_ref(&scope.data_dir), PathClass::EileenData),
    ];
    let take = if with_data { 3 } else { 2 };
    lists
        .into_iter()
        .take(take)
        .find(|(folders, _)| {
            folders.iter().map(|folder| Parsed::new(folder)).any(|folder| {
                folder.malformed() || forms.iter().any(|form| form.within(&folder, Match::Broad))
            })
        })
        .map(|(_, class)| class)
}

/// The rest of the class order, for a clear final path that is no credential or browser
/// profile.
fn class_in(at: &Parsed, git_component: bool, scope: &PathScope) -> PathClass {
    let matched = |folders: &[String], how: Match| {
        folders.iter().any(|folder| at.within(&Parsed::new(folder), how))
    };
    let strict = |folders: &[String]| matched(folders, Match::Strict);
    let near = |folders: &[String]| !strict(folders) && matched(folders, Match::Broad);
    let snapshot = scope.snapshot.as_slice();
    let job = strict(&scope.job_folders) || strict(&scope.job_temp);
    if (git_component && job) || strict(&scope.git_dirs) {
        PathClass::GitInternals
    } else if near(&scope.git_dirs) {
        PathClass::Unknown
    } else if strict(snapshot) {
        PathClass::SkillSnapshot
    } else if near(snapshot) {
        PathClass::EileenData
    } else if job {
        job_class(at, scope)
    } else if matched(std::slice::from_ref(&scope.data_dir), Match::Broad) {
        PathClass::EileenData
    } else if strict(&scope.toolchains) {
        PathClass::Toolchain
    } else {
        PathClass::Elsewhere
    }
}

impl PathScope {
    /// The first entry that is not a drive or share path, or that holds a `.` or `..`
    /// component. While there is one, `classify` answers `Unknown` for every path outside a
    /// credential, browser-profile or data folder, and the class of the list for every path
    /// when the entry is in one of those three.
    #[must_use]
    pub fn problem(&self) -> Option<&str> {
        let lists = [
            &self.job_folders,
            &self.job_temp,
            &self.git_dirs,
            &self.toolchains,
            &self.credentials,
            &self.browser_profiles,
        ];
        let entries = lists
            .into_iter()
            .flatten()
            .chain(&self.snapshot)
            .chain(std::iter::once(&self.data_dir));
        entries.map(String::as_str).find(|entry| Parsed::new(entry).malformed())
    }
}

/// `JobFolder` or `JobTemp` for a path inside the job's folders: the folder that holds it most
/// closely decides, so a temporary folder inside the worktree is `JobTemp`.
fn job_class(at: &Parsed, scope: &PathScope) -> PathClass {
    let depth = |folders: &[String]| {
        folders
            .iter()
            .map(|folder| Parsed::new(folder))
            .filter(|folder| at.within(folder, Match::Strict))
            .map(|folder| folder.parts.len())
            .max()
    };
    match (depth(&scope.job_folders), depth(&scope.job_temp)) {
        (Some(folder), Some(temp)) if folder > temp => PathClass::JobFolder,
        (_, Some(_)) => PathClass::JobTemp,
        _ => PathClass::JobFolder,
    }
}

/// Whether any component of `path` is `.git` by [`is_dotgit`].
fn has_dotgit(path: &str) -> bool {
    path.split(['\\', '/']).any(is_dotgit)
}

/// Whether a path component names `.git` (section 2.12): git's `core.protectNTFS` rule, `.git`
/// in any ASCII case followed only by dots and spaces up to the end or a colon, or a short
/// name NTFS gives `.git`, `GIT~<n>` or `GI`, four hex digits and `~<n>`, with the same tail.
#[must_use]
pub fn is_dotgit(component: &str) -> bool {
    let name = component.split(':').next().unwrap_or(component);
    let stem = name.trim_end_matches(['.', ' ']);
    if stem.eq_ignore_ascii_case(".git") {
        return true;
    }
    let Some((head, number)) = stem.split_once('~') else { return false };
    let numbered = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    let short = head.eq_ignore_ascii_case("git")
        || (head.len() == 6
            && head.get(..2).is_some_and(|gi| gi.eq_ignore_ascii_case("gi"))
            && head.bytes().skip(2).all(|b| b.is_ascii_hexdigit()));
    numbered && short
}

/// How a path matches a folder (see the module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Match {
    /// A drive path, its components equal ignoring ASCII case.
    Strict,
    /// A drive or share path, its components equal by [`broad_key`].
    Broad,
}

/// What a path starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Root {
    /// A drive letter, in upper case.
    Drive(char),
    /// A share: its host and name as written.
    Share { host: String, share: String },
    /// A volume with no drive letter (`\\?\Volume{...}`).
    Volume,
    /// Anything else: a device, a pipe, a relative path.
    Other,
}

/// A path split for comparison: its root and its components as written.
#[derive(Debug, Clone)]
struct Parsed {
    root: Root,
    parts: Vec<String>,
    /// A component is `.` or `..`.
    dotted: bool,
}

impl Parsed {
    fn new(path: &str) -> Self {
        let path = path.replace('/', "\\");
        let bare =
            [r"\\?\", r"\??\", r"\\.\"].into_iter().find_map(|prefix| path.strip_prefix(prefix));
        let (root, rest) = match bare {
            Some(bare) => match strip_prefix_ignore_case(bare, r"UNC\") {
                Some(share) => split_share(share),
                None => split_root(bare, true),
            },
            None if path.starts_with(r"\\") => split_share(path.get(2..).unwrap_or_default()),
            None => split_root(&path, false),
        };
        let parts: Vec<String> =
            rest.split('\\').filter(|part| !part.is_empty()).map(str::to_owned).collect();
        let dotted = parts.iter().any(|part| is_dot(part));
        Self { root, parts, dotted }
    }

    /// Not a full drive or share path, or holding a `.` or `..` component.
    const fn malformed(&self) -> bool {
        self.dotted || !matches!(self.root, Root::Drive(_) | Root::Share { .. })
    }

    /// The path itself, or for a path with dot components the path with them applied and the
    /// path up to the first of them.
    fn forms(&self) -> Vec<Self> {
        if !self.dotted {
            return vec![self.clone()];
        }
        let mut applied: Vec<String> = Vec::new();
        for part in &self.parts {
            match part.as_str() {
                "." => {}
                ".." => {
                    applied.pop();
                }
                _ => applied.push(part.clone()),
            }
        }
        let before = self.parts.iter().take_while(|part| !is_dot(part)).cloned().collect();
        [applied, before]
            .into_iter()
            .map(|parts| Self { root: self.root.clone(), parts, dotted: false })
            .collect()
    }

    /// Whether this path is `folder` or lies below it, matched `how`.
    fn within(&self, folder: &Self, how: Match) -> bool {
        let roots = match (&self.root, &folder.root, how) {
            (Root::Drive(ours), Root::Drive(theirs), _) => ours == theirs,
            (
                Root::Share { host, share },
                Root::Share { host: their_host, share: their_share },
                Match::Broad,
            ) => {
                broad_key(host) == broad_key(their_host)
                    && broad_key(share) == broad_key(their_share)
            }
            _ => false,
        };
        let same = |ours: &String, theirs: &String| match how {
            Match::Strict => ours.eq_ignore_ascii_case(theirs),
            Match::Broad => broad_key(ours) == broad_key(theirs),
        };
        roots
            && !self.dotted
            && !folder.dotted
            && self.parts.len() >= folder.parts.len()
            && self.parts.iter().zip(&folder.parts).all(|(ours, theirs)| same(ours, theirs))
    }
}

fn is_dot(part: &str) -> bool {
    part == "." || part == ".."
}

/// The root a path's first component names, and the rest: a drive letter needs a separator
/// after its colon, and a volume one of the three prefixes before it.
fn split_root(path: &str, prefixed: bool) -> (Root, &str) {
    let Some((first, rest)) = path.split_once('\\') else { return (Root::Other, "") };
    let mut chars = first.chars();
    let root = match (chars.next(), chars.next(), chars.next()) {
        (Some(letter), Some(':'), None) if letter.is_ascii_alphabetic() => {
            Root::Drive(letter.to_ascii_uppercase())
        }
        _ if prefixed && strip_prefix_ignore_case(first, "Volume{").is_some() => Root::Volume,
        _ => Root::Other,
    };
    (root, rest)
}

/// `\\host\share` as its root, and the rest; a share with no name, or a host or share named
/// `.` or `..`, is no root at all.
fn split_share(path: &str) -> (Root, &str) {
    let mut pieces = path.splitn(3, '\\');
    let host = pieces.next().unwrap_or_default();
    let share = pieces.next().unwrap_or_default();
    let rest = pieces.next().unwrap_or_default();
    if [host, share].iter().any(|name| name.is_empty() || is_dot(name)) {
        return (Root::Other, rest);
    }
    (Root::Share { host: host.to_owned(), share: share.to_owned() }, rest)
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) { text.get(prefix.len()..) } else { None }
}

/// A component as the broad match compares it: cut at its first colon, its trailing dots and
/// spaces taken off, and each character folded by [`fold`].
fn broad_key(part: &str) -> String {
    let name = part.split(':').next().unwrap_or(part).trim_end_matches(['.', ' ']);
    name.chars().map(fold).collect()
}

/// One character as NTFS compares it, which upper-cases by Unicode's simple mapping: the single
/// upper-case form where there is one, else the single lower-case form, so that the letters
/// with a subscript iota, whose full upper case is two characters, fold with their title case.
fn fold(c: char) -> char {
    single(c.to_uppercase()).or_else(|| single(c.to_lowercase())).unwrap_or(c)
}

fn single(mut chars: impl Iterator<Item = char>) -> Option<char> {
    match (chars.next(), chars.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
