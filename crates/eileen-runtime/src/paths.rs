//! The class of a path (BUILD.md section 2.12, worker built-in tools, and the measured
//! spellings in `docs/research/2026-10-wp2-dotgit-spellings.md`): the pure step that turns a
//! path as its OS reads it and its final path into a [`PathClass`] and the `git_component`
//! flag of a `PathFact`, against the folders of one session's job. A path and its scope are
//! written in one grammar, the [`PathForm`] [`classify`] takes, so both OSes' tables run on
//! every OS. What follows holds in both forms where it names neither.
//!
//! The classes are tried in one fixed order on the final path, and the first that matches
//! wins: `Credential` and `BrowserProfile`, then `GitInternals`, then `SkillSnapshot`, then
//! `ProgramSettings`, then `JobFolder` and `JobTemp`, then `EileenData`, then `Toolchain`, then
//! `Elsewhere`. A path is `GitInternals` when it is flagged and its final path lies inside the
//! job's folders, or when its final path lies inside the job repository's git or common
//! directory. It is flagged when a component of either string is `.git` by git's
//! `core.protectNTFS` rule (`.git` in any ASCII case, then only dots and spaces up to the end of
//! the component or a colon, which covers `::$INDEX_ALLOCATION`), or one of the short names NTFS
//! gives `.git` (`GIT~<n>`, and `GI`, four hex digits and `~<n>`), or when the caller found an
//! ancestor of the final path that holds a git directory. A flagged path of any other class keeps
//! that class and sets `git_component`, so another repository's `.git\config` is `Elsewhere` and
//! another job's worktree's `.git` file is `EileenData`.
//!
//! A path whose final path lies inside the job's folders is `ProgramSettings` when it has a name
//! from which programs start by themselves, such as `.vscode` or `.envrc`. One that is `Elsewhere`
//! keeps that class with such a name and sets the flag `program_settings`, and there more names
//! count, such as `~/.config/nvim` and `/etc`. The module `program_settings` has both lists with
//! their reasons and says which names of either string count.
//!
//! How a path matches a folder errs strict both ways. The classes that can give a lower tier
//! than `Elsewhere` (the job's folders, its temporary folders, its git directories, the
//! snapshot and the toolchains) match only a drive path whose components equal the folder's
//! ignoring ASCII case alone, never a share, which section 2.12 makes `Elsewhere`, or in
//! Linux's form a path whose components are the folder's exactly; a path that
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
//! list's class; a scope that names no data folder counts as one with such an entry. A volume
//! path with no drive letter matches no folder and is `Elsewhere`.
//!
//! Linux's form has one root, `/`, and `/` alone separates: a backslash, a colon, a newline and
//! a trailing dot are part of a name, so `/home/u/job\x` is a folder beside `/home/u/job`, and
//! `C:\x` is a relative path, `Unknown`. Only the `.git` flag still reads a backslash as a
//! separator there, as git does on every OS when it checks a path for its index (`verify_path`
//! in its `read-cache.c`), since a flag only makes a path stricter. On top of the rules above:
//!
//! - A path in a process's folder of `/proc` (`/proc/<pid>`, `self`, `thread-self`) is
//!   `Credential` whatever the scope: its `environ` holds a session's tokens, and its `root`,
//!   `cwd` and `fd` give other files a second name. Either string counts, since `self` is
//!   whoever reads it.
//! - Any other path off Linux's allow-list ([`PathForm::allow_listed`]) is `Unknown`: `/dev`,
//!   `/sys` and the rest of `/proc`. Either string counts here too.
//! - A path or a scope entry that holds U+FFFD is refused as one that is not full: it is what a
//!   lossy conversion leaves for bytes that are not UTF-8, so it can name another file than the
//!   one it was made from. A file whose name really holds that character is refused with it.
//! - A path that would lie in a tier 3 folder, a git directory or the snapshot if an 8.3 short
//!   name in it (`SSH~1`) stood for that folder's own name is `Unknown`, unless tier 3 holds it
//!   already. A FAT or a Windows drive opens a file by its short name on Linux too, and the
//!   kernel keeps that name in the final path, where Windows expands it. A name of that shape in
//!   the scope's folder counts the same way, and a folder no deeper than the job folder that
//!   holds the path is left out, so a job folder with such a name still works. A name in the path
//!   that nothing has is no short one, since that is the second name of something that is there:
//!   the `HEAD~1` of `git diff HEAD~1 a` names a commit. One in the scope's folder is one either
//!   way, since the drive may give it to what the path is about to make.
//!
//! [`place`] makes the two strings from a path argument as a tool call writes it, through
//! `PathProbe`, and turns a built-in tool's call into its `PathFact`s. Three private modules do the
//! same for a shell line: `shell` places the paths that the line names, `trail` follows its folders
//! and every `..`, and `repository` finds the repository of each of its git commands. [`wide`]
//! reads the run-wide lists (toolchains, credentials, browser profiles) once when a run starts.
//! All take the same form. Not here yet: the `Notes` class, which waits for WP7's amendment of
//! D77's shapes, `runs_code` and `opens_web`.

use eileen_contracts::core_io::PathClass;
/// The grammar [`classify`] and [`PathScope::problem`] take, and what reads a path's final path,
/// named here so the composition root reaches them through the crate that places its paths.
pub use eileen_platform::{PathForm, PathProbe};

pub mod place;
mod program_settings;
pub(crate) mod repository;
pub(crate) mod shell;
mod trail;
pub mod wide;

/// The folders of one session's job that the classes test, each a full path of the form the
/// scope is read in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathScope {
    /// The job's repository or worktree and its scratch folder (`run\<session>\cwd`).
    pub job_folders: Vec<String>,
    /// The job's temporary folders.
    pub job_temp: Vec<String>,
    /// The job repository's git directory and common directory, wherever they live, and the folder
    /// of hooks that its `core.hooksPath` names when the job starts.
    pub git_dirs: Vec<String>,
    /// The session's own learned-skill snapshot (`run\<session>\plugin`).
    pub snapshot: Option<String>,
    /// Eileen's data folders, at least one: Windows keeps all of its data in one folder, and
    /// Linux its sockets and its machine-wide files in folders of their own (docs/LINUX.md
    /// section 5).
    pub data_dirs: Vec<String>,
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
    /// The path as its OS reads it: `full_path`'s answer (on Linux with its `..` kept), or the
    /// path as written for a `\\?\` or `\??\` path, which Windows does not normalise.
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
    /// A name in it stands for settings from which a program may start by itself: the class
    /// `ProgramSettings`, or a path `Elsewhere`, where a write is HUD only for it.
    pub program_settings: bool,
}

/// The class of `path` in `scope`, both written in `form`, decided on its final path.
#[must_use]
pub fn classify(path: Located<'_>, scope: &PathScope, form: PathForm) -> Classified {
    classify_new(path, 0, scope, form)
}

/// As [`classify`], for a path whose last `new` components nothing has yet.
pub(crate) fn classify_new(
    path: Located<'_>,
    new: usize,
    scope: &PathScope,
    form: PathForm,
) -> Classified {
    let git_component =
        path.under_git_dir || has_dotgit(path.written) || has_dotgit(path.final_path);
    let at = Parsed::new(path.final_path, form);
    let unclear = at.dotted
        || at.root == Root::Other
        || linux_refuses(path, form)
        || scope.problem(form).is_some();
    let written = Parsed::new(path.written, form);
    let there = at.parts.len().saturating_sub(new);
    let class = if names_a_process(path, form) {
        PathClass::Credential
    } else {
        match tier_three(&at, scope, form, unclear) {
            Some(class) => class,
            None if unclear => PathClass::Unknown,
            None => {
                let class = class_in(&at, there, &written, git_component, scope, form);
                if !short_name_hides(&at, there, scope, form) {
                    class
                } else if matches!(class, PathClass::SkillSnapshot | PathClass::EileenData) {
                    PathClass::EileenData
                } else {
                    PathClass::Unknown
                }
            }
        }
    };
    // A write to what git keeps for itself is as strict already.
    let program_settings = class == PathClass::ProgramSettings
        || class == PathClass::Elsewhere
            && !git_component
            && settings_outside(&at, there, &written, scope, form);
    Classified { class, git_component, program_settings }
}

/// Whether Linux's form refuses `path`: either string is off its allow-list, or lossy.
fn linux_refuses(path: Located<'_>, form: PathForm) -> bool {
    form == PathForm::Linux
        && [path.written, path.final_path]
            .into_iter()
            .any(|text| form.allow_listed(text).is_err() || Parsed::new(text, form).lossy)
}

/// Whether either string of `path`, with its dot components applied or up to the first of
/// them, lies in a process's folder of `/proc`, the one part of it on Linux's allow-list.
fn names_a_process(path: Located<'_>, form: PathForm) -> bool {
    let process = |at: &Parsed| {
        at.root == Root::Unix
            && at.parts.first().is_some_and(|first| first == "proc")
            && form.allow_listed(&format!("/{}", at.parts.join("/"))).is_ok()
    };
    [path.written, path.final_path]
        .into_iter()
        .flat_map(|text| Parsed::new(text, form).forms())
        .any(|at| process(&at))
}

/// The tier 3 class `at` takes in any of its forms, tried before anything that could answer
/// lower: credentials and browser profiles always, and Eileen's data when the path or the scope
/// is unclear (otherwise the job's folders, which come before it in the order, are tried first).
fn tier_three(
    at: &Parsed,
    scope: &PathScope,
    form: PathForm,
    with_data: bool,
) -> Option<PathClass> {
    let forms = at.forms();
    let lists: [(&[String], PathClass); 3] = [
        (&scope.credentials, PathClass::Credential),
        (&scope.browser_profiles, PathClass::BrowserProfile),
        (scope.data(), PathClass::EileenData),
    ];
    let take = if with_data { 3 } else { 2 };
    lists
        .into_iter()
        .take(take)
        .find(|(folders, _)| {
            folders.iter().map(|folder| Parsed::new(folder, form)).any(|folder| {
                folder.malformed() || forms.iter().any(|at| at.within(&folder, Match::Broad))
            })
        })
        .map(|(_, class)| class)
}

/// The rest of the class order, for a clear final path that is no credential or browser
/// profile, of which the first `there` components exist, and the path as `written`.
fn class_in(
    at: &Parsed,
    there: usize,
    written: &Parsed,
    git_component: bool,
    scope: &PathScope,
    form: PathForm,
) -> PathClass {
    let matched = |folders: &[String], how: Match| {
        folders.iter().any(|folder| at.within(&Parsed::new(folder, form), how))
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
        job_class(at, there, written, scope, form)
    } else if matched(scope.data(), Match::Broad) {
        PathClass::EileenData
    } else if strict(&scope.toolchains) {
        PathClass::Toolchain
    } else {
        PathClass::Elsewhere
    }
}

/// Whether an 8.3 short name, a folder's or one among the first `there` components of the path,
/// those that exist, keeps a clear path from matching a folder that makes it stricter: in Linux's
/// form alone, since Windows' final path has the long names (see the module doc).
fn short_name_hides(at: &Parsed, there: usize, scope: &PathScope, form: PathForm) -> bool {
    if form == PathForm::Windows {
        return false;
    }
    let held = depth(at, &scope.job_folders, form).max(depth(at, &scope.job_temp, form));
    [&scope.credentials, &scope.browser_profiles, &scope.git_dirs]
        .into_iter()
        .flatten()
        .chain(&scope.snapshot)
        .chain(scope.data())
        .map(|folder| Parsed::new(folder, form))
        .filter(|folder| held.is_none_or(|held| folder.parts.len() > held))
        .any(|folder| at.within(&folder, Match::Short(there)) && !at.within(&folder, Match::Broad))
}

/// The data folders of a scope that names none: one entry that is no path.
const NO_DATA: &[String] = &[String::new()];

impl PathScope {
    /// Eileen's data folders. A scope that names none has an entry that is no path in their
    /// place, so a forgotten folder is as strict as a broken one.
    const fn data(&self) -> &[String] {
        if self.data_dirs.is_empty() { NO_DATA } else { self.data_dirs.as_slice() }
    }

    /// The first entry that is not a full path of `form` (a drive or share path, or on Linux an
    /// absolute one with no NUL and no U+FFFD), or that holds a `.` or `..` component; an empty
    /// one when there is no data folder. While there is one, `classify` answers `Unknown` for
    /// every path outside a credential, browser-profile or data folder, and the class of the
    /// list for every path when the entry is in one of those three.
    #[must_use]
    pub fn problem(&self, form: PathForm) -> Option<&str> {
        let lists = [
            &self.job_folders,
            &self.job_temp,
            &self.git_dirs,
            &self.toolchains,
            &self.credentials,
            &self.browser_profiles,
        ];
        let entries = lists.into_iter().flatten().chain(&self.snapshot).chain(self.data());
        entries.map(String::as_str).find(|entry| Parsed::new(entry, form).malformed())
    }
}

/// The class of a path inside the job's folders: `ProgramSettings` for one with a name from which
/// programs start by themselves, else `JobFolder` or `JobTemp`. The folder that holds it most
/// closely decides, so a temporary folder inside the worktree is `JobTemp`.
fn job_class(
    at: &Parsed,
    there: usize,
    written: &Parsed,
    scope: &PathScope,
    form: PathForm,
) -> PathClass {
    let folder = depth(at, &scope.job_folders, form);
    let temp = depth(at, &scope.job_temp, form);
    let root = folder.max(temp).unwrap_or_default();
    if program_settings::has_one(&written.parts, &at.parts, root..there, form) {
        return PathClass::ProgramSettings;
    }
    match (folder, temp) {
        (Some(folder), Some(temp)) if folder > temp => PathClass::JobFolder,
        (_, Some(_)) => PathClass::JobTemp,
        _ => PathClass::JobFolder,
    }
}

/// Whether a path outside the job's folders has a name from which programs start by themselves.
/// Where the path as `written` goes through a link in one of the job's folders, that folder's own
/// path counts for nothing, since it only says where the user has put the job. A path with dot
/// components counts as it stands and with them applied: from a job in `~/.config/sway`,
/// `../nvim/init.lua` is Neovim's file, wherever `~/.config/nvim` leads.
fn settings_outside(
    at: &Parsed,
    there: usize,
    written: &Parsed,
    scope: &PathScope,
    form: PathForm,
) -> bool {
    // Only Linux's form asks which parts exist, and there no path is on a share.
    let last = at.with_share();
    let has_one = |spelled: &Parsed, starts: &Parsed| {
        // No path on a share is one in a job's folder, so nothing is counted from the share's name.
        let job = depth(starts, &scope.job_folders, form).max(depth(starts, &scope.job_temp, form));
        let from = job.unwrap_or_default();
        program_settings::has_one_outside(&spelled.with_share(), from, &last, there, form)
    };
    // The first form has the dot components applied, and the last one ends before them.
    let forms = written.forms();
    forms.first().is_some_and(|applied| has_one(applied, applied))
        || forms.last().is_some_and(|start| has_one(written, start))
}

/// The components of the deepest of `folders` that holds `at` by a strict match.
fn depth(at: &Parsed, folders: &[String], form: PathForm) -> Option<usize> {
    folders
        .iter()
        .map(|folder| Parsed::new(folder, form))
        .filter(|folder| at.within(folder, Match::Strict))
        .map(|folder| folder.parts.len())
        .max()
}

/// Whether any component of `path` is `.git` by [`is_dotgit`], split at both separators in
/// either form (see the module doc).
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

/// Whether `name` has the shape of an 8.3 short name: at most eight characters that end in `~`
/// and digits, then at most one extension of up to three, with the tail [`broad_key`] cuts.
fn is_short_name(name: &str) -> bool {
    let name = name.split(':').next().unwrap_or(name).trim_end_matches(['.', ' ']);
    let (stem, extension) = name.split_once('.').unwrap_or((name, ""));
    let numbered = stem.rsplit_once('~').is_some_and(|(_, number)| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    });
    numbered
        && stem.chars().count() <= 8
        && extension.chars().count() <= 3
        && !extension.contains('.')
}

/// How a path matches a folder (see the module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Match {
    /// A drive path, its components equal ignoring ASCII case, or a Unix path, its components
    /// equal exactly.
    Strict,
    /// A drive, share or Unix path, its components equal by [`broad_key`].
    Broad,
    /// As [`Self::Broad`], with a component that [`is_short_name`] equal to any: each of the
    /// folder's, and of the path's the first so many.
    Short(usize),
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
    /// `/`, the one root of Linux's form.
    Unix,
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
    /// A Linux path that can name another file than the one it was made from: it holds a NUL,
    /// where the kernel stops reading, or U+FFFD, which a lossy conversion leaves for bytes
    /// that are not UTF-8.
    lossy: bool,
}

impl Parsed {
    fn new(path: &str, form: PathForm) -> Self {
        match form {
            PathForm::Windows => Self::windows(path),
            PathForm::Linux => Self::linux(path),
        }
    }

    /// `path` split at `/` alone, with the one root an absolute path has.
    fn linux(path: &str) -> Self {
        let root = if path.starts_with('/') { Root::Unix } else { Root::Other };
        let lossy = path.contains(['\0', char::REPLACEMENT_CHARACTER]);
        Self { lossy, ..Self::split(root, path, '/') }
    }

    fn windows(path: &str) -> Self {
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
        Self::split(root, rest, '\\')
    }

    /// The components of `rest`, below `root`, an empty one left out.
    fn split(root: Root, rest: &str, separator: char) -> Self {
        let parts: Vec<String> =
            rest.split(separator).filter(|part| !part.is_empty()).map(str::to_owned).collect();
        let dotted = parts.iter().any(|part| is_dot(part));
        Self { root, parts, dotted, lossy: false }
    }

    /// Not a full drive, share or Unix path, or holding a `.` or `..` component, or lossy.
    const fn malformed(&self) -> bool {
        self.dotted
            || self.lossy
            || !matches!(self.root, Root::Drive(_) | Root::Share { .. } | Root::Unix)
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
            .map(|parts| Self { root: self.root.clone(), parts, dotted: false, lossy: self.lossy })
            .collect()
    }

    /// The components, and before them the name of the share that they are on, which is a folder's
    /// like any other: `\\nas\etc` is somebody's `/etc`.
    fn with_share(&self) -> Vec<String> {
        let share = match &self.root {
            Root::Share { share, .. } => Some(share),
            Root::Drive(_) | Root::Volume | Root::Unix | Root::Other => None,
        };
        share.into_iter().chain(&self.parts).cloned().collect()
    }

    /// Whether this path is `folder` or lies below it, matched `how`.
    fn within(&self, folder: &Self, how: Match) -> bool {
        let roots = match (&self.root, &folder.root, how) {
            (Root::Drive(ours), Root::Drive(theirs), _) => ours == theirs,
            (Root::Unix, Root::Unix, _) => true,
            (
                Root::Share { host, share },
                Root::Share { host: their_host, share: their_share },
                Match::Broad | Match::Short(_),
            ) => {
                broad_key(host) == broad_key(their_host)
                    && broad_key(share) == broad_key(their_share)
            }
            _ => false,
        };
        let same = |(at, (ours, theirs)): (usize, (&String, &String))| match how {
            Match::Strict if self.root == Root::Unix => ours == theirs,
            Match::Strict => ours.eq_ignore_ascii_case(theirs),
            Match::Broad => broad_key(ours) == broad_key(theirs),
            Match::Short(there) => {
                at < there && is_short_name(ours)
                    || is_short_name(theirs)
                    || broad_key(ours) == broad_key(theirs)
            }
        };
        roots
            && !self.dotted
            && !folder.dotted
            && self.parts.len() >= folder.parts.len()
            && self.parts.iter().zip(&folder.parts).enumerate().all(same)
    }
}

fn is_dot(part: &str) -> bool {
    part == "." || part == ".."
}

/// What a path of `form` is joined with.
pub(crate) const fn separator(form: PathForm) -> char {
    match form {
        PathForm::Windows => '\\',
        PathForm::Linux => '/',
    }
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
