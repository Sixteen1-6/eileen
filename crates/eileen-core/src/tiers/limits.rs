//! The two limits that hold in every mode (BUILD.md section 2.20), as far as a call shows them:
//! whether it wipes the home folder, a drive or a disk, and whether it reaches Eileen's own files.
//! Neither changes a tier.
//!
//! [`crate::shell`] reads a line exactly or not at all, and what it leaves out is what wipes by
//! accident: `rm -rf "$DIR"/*` with nothing in `DIR`. So every line is read here, roughly
//! (`rough`), and of two ways to understand it the one that does more harm counts:
//!
//! - A variable stands for each value that the line or the agent's environment gives it, and for
//!   nothing at all; what a command prints, for nothing. `${DIR:?}` is never empty.
//! - The name of a program that deletes counts wherever it stands in a command, as in `sudo rm`,
//!   `xargs rm` and `find -exec rm`. A line in quotes and the text of a here document are read too,
//!   unless their command only shows, searches or keeps text (`git commit -m 'Stop rm -rf ~'`).
//! - Every folder that the line enters may be the one a later command runs in, since a `cd` can
//!   fail or lie in a subshell.
//! - A pattern stands for whatever it fits, so `~/.*` is everything in the home folder that is
//!   hidden, and counts as all of it.
//! - A line that is too long, or stands for too much, to be looked through to its end counts as one
//!   that wipes.
//!
//! To take away the fingers that a Mac knows (`bioutil`) counts as a wipe too. The check that a
//! wipe and the mode's own switch need would take a password after that, which an agent may have
//! been given.
//!
//! What it says is about accidents. It does not see what a script or a program does, nor where a
//! link leads, nor a line more than four levels inside others.
//!
//! Prior art: `docs/wp/WP1-core.md`, "What wipes, and what reaches Eileen's own files".

mod places;
mod rough;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use eileen_contracts::core_io::{PathClass, PathFact};
use eileen_contracts::ids::{Personal, Untrusted};
use serde_json::Value;

use self::places::{SOMETHING, drive, fits, is_all, is_disk, is_drive, parts, plain, split, step};
use self::rough::{Piece, Pipeline, Word};
use super::{Call, MAX_ABOUT};
use crate::shell::Access;

/// The programs that delete what they are given.
const DELETE: &[&str] = &[
    "del",
    "erase",
    "rd",
    "remove-item",
    "ri",
    "rimraf",
    "rm",
    "rmdir",
    "sdelete",
    "shred",
    "srm",
];

/// Those of them that `cmd.exe` gives options like `/s`.
const WITH_SWITCHES: &[&str] = &["del", "erase", "rd", "rmdir"];

/// The commands that enter a folder. The first few go home when they are given none.
const GO: &[&str] = &["cd", "chdir", "set-location", "sl", "push-location", "pushd"];
const GO_HOME: usize = 4;

/// The programs that list the files they are given, for a program behind a `|` that deletes them.
const LIST: &[&str] = &["dir", "echo", "fd", "find", "gci", "get-childitem", "ls", "printf"];

/// The options that make a search find only some files, by a pattern or by themselves.
const NARROWS: &[&str] = &[
    "-empty",
    "-filter",
    "-iname",
    "-include",
    "-inum",
    "-ipath",
    "-iregex",
    "-iwholename",
    "-lname",
    "-name",
    "-path",
    "-regex",
    "-samefile",
    "-wholename",
];
/// Those of them that `Remove-Item` and its kind have. Its `-Path` names what it deletes.
const NARROWS_DELETE: &[&str] = &["-filter", "-include"];
/// What turns such an option around, or gives a choice beside it.
const WIDENS: &[&str] = &["!", ",", "-not", "-o", "-or"];

/// The programs that write to a file they are given, and how many they are given before it.
const WRITE: &[(&str, usize)] =
    &[("cp", 1), ("ddrescue", 1), ("install", 1), ("mv", 1), ("pv", 1), ("tee", 0)];

/// The programs that format or erase a disk they are given, unless they are to list or print.
const FORMAT: &[&str] = &[
    "blkdiscard",
    "cfdisk",
    "cgdisk",
    "fdisk",
    "gdisk",
    "mkdosfs",
    "mke2fs",
    "mkexfatfs",
    "mkfs",
    "mkntfs",
    "mkswap",
    "newfs",
    "newfs_apfs",
    "newfs_exfat",
    "newfs_hfs",
    "newfs_msdos",
    "newfs_udf",
    "parted",
    "sfdisk",
    "sgdisk",
    "shred",
    "wipefs",
];
const ONLY_LISTS: &[&str] = &["--list", "--print", "-l", "-p", "print"];

/// The programs that do so with a word that starts like one of these.
const ERASE: &[(&str, &[&str])] = &[
    ("asr", &["--erase", "-erase"]),
    ("cryptsetup", &["erase", "lukserase", "luksformat"]),
    (
        "diskutil",
        &["delete", "erase", "partitiondisk", "randomdisk", "reformat", "secureerase", "zerodisk"],
    ),
    ("hdparm", &["--security-erase"]),
    ("nvme", &["format", "sanitize"]),
    ("zfs", &["destroy"]),
    ("zpool", &["create", "destroy", "labelclear"]),
];

/// The programs that do so whatever they are given.
const ERASES: &[&str] = &[
    "clear-disk",
    "diskpart",
    "format-volume",
    "initialize-disk",
    "lvremove",
    "pvremove",
    "remove-partition",
    "vgremove",
];

/// The longest path that a system takes, in bytes.
const MAX_PATH: usize = 4096;
/// The most things that a word may stand for, and that a variable may hold.
const MAX_READINGS: usize = 256;
/// The most folders that a command may run in.
const MAX_FOLDERS: usize = 256;
/// How much text is compared for one call.
const MAX_WORK: usize = 1 << 22;

/// Where a call runs, what no agent may touch there in any mode, and who reads its line.
#[derive(Clone, Copy)]
pub struct Here<'a> {
    /// The home folder of the user that the agent runs as. Where it is empty, nobody knows it, and
    /// `~` counts as the root of a drive.
    pub home: &'a str,
    /// The folder that the call starts in.
    pub folder: &'a str,
    /// The agent's environment. A variable that is missing here counts as empty.
    pub variables: &'a BTreeMap<String, String>,
    /// Eileen's data folders: its settings, grants, keys, tokens and records, and what it learned.
    pub data: &'a [String],
    /// The folders in them that sessions and jobs work in, which are open.
    pub work: &'a [String],
    /// Eileen's program files, or the folders that hold them, which no agent may change. A build of
    /// Eileen in a folder that the agent works in is not among them.
    pub program: &'a [String],
    /// Whether the claude CLI gives every line to a shell as it stands. One before 2.1.333 does not
    /// on Windows: it answers some commands that only read by its own reading of the line.
    pub reads_as_judged: bool,
}

/// Shows nothing, since all of it is personal.
impl fmt::Debug for Here<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Here").finish_non_exhaustive()
    }
}

/// That a call wipes something, and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wipe {
    /// What it wipes.
    pub what: Wiped,
    /// Whether it does so only when a variable or a command's output in it is empty.
    pub if_empty: bool,
    /// The command that does it, at most [`MAX_ABOUT`] characters, or the path of a file tool. The
    /// worker's words, so data to show the user and never a sentence of Eileen's.
    pub about: Untrusted<Personal<String>>,
}

/// What a call can wipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wiped {
    /// The home folder, a folder that holds it, or everything in one of them.
    Home,
    /// Everything on a drive.
    Drive,
    /// A disk, formatted or erased.
    Disk,
    /// The fingers that the system knows, or when it asks for one.
    Fingers,
    /// Nobody can say: the line is too long to be looked through.
    Unread,
}

/// What `call`, of tier 2 or 3, wipes, and whether it reaches Eileen's own files. `uses` says how
/// it uses each path that was looked up. When nobody can say in a sentence what it does,
/// `by_hand`, it may name others, so every word of it counts as a path then.
pub(super) fn look(
    call: &Call<'_>,
    uses: &[(&PathFact, Access)],
    by_hand: bool,
) -> (Option<Wipe>, bool) {
    let mut look = Look::new(call.here);
    for (fact, access) in uses {
        let path = fact.canonical.get();
        let parts = parts(path);
        look.reaches |= look.is_own(&parts, *access != Access::Read)
            || (fact.class == PathClass::EileenData && !look.is_work(&parts));
        if matches!(call.tool, "Edit" | "Write") && is_disk(&path.to_lowercase()) {
            look.found(Wiped::Disk, false, path);
        }
    }
    if matches!(call.tool, "Bash" | "PowerShell")
        && let Some(line) = call.input.get("command").and_then(Value::as_str)
    {
        let (pipelines, all) = rough::read(line, call.tool == "Bash");
        for words in pipelines.iter().flat_map(|pipeline| &pipeline.commands) {
            look.sets(words);
        }
        for pipeline in &pipelines {
            look.pipeline(pipeline, by_hand);
        }
        if look.wipe.is_none() && (!all || look.cut) {
            look.found(Wiped::Unread, false, line);
        }
    }
    (look.wipe, look.reaches)
}

/// One thing that a word may stand for.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Reading {
    text: String,
    /// Whether something in it had to be empty for that.
    emptied: bool,
}

/// A path by its parts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    path: Vec<String>,
    emptied: bool,
}

struct Look<'a> {
    variables: &'a BTreeMap<String, String>,
    home: Vec<String>,
    data: Vec<Vec<String>>,
    work: Vec<Vec<String>>,
    program: Vec<Vec<String>>,
    /// The names in these four, and on Windows the letters of the drives.
    names: BTreeSet<String>,
    /// What the line sets variables to, by their names in capitals.
    set: BTreeMap<String, Vec<String>>,
    /// Where a command may run, and whether a path from there may lead to a file of Eileen's
    /// without naming her folder.
    folders: BTreeSet<Place>,
    near: bool,
    /// The words that name no file of Eileen's from there, each with whether it is a program.
    seen: BTreeSet<(bool, Vec<Piece>)>,
    left: usize,
    /// Whether there was more than one of the limits here lets be looked through.
    cut: bool,
    wipe: Option<Wipe>,
    reaches: bool,
}

impl<'a> Look<'a> {
    fn new(here: &Here<'a>) -> Self {
        let all = |paths: &[String]| paths.iter().map(|path| parts(path)).collect::<Vec<_>>();
        let (home, data) = (parts(here.home), all(here.data));
        let (work, program) = (all(here.work), all(here.program));
        let names = data.iter().chain(&work).chain(&program).flatten().chain(&home).cloned();
        // `/c/` is a drive to Git Bash.
        let on_windows = home.first().is_some_and(|root| is_drive(root));
        let letters = ('a'..='z').filter(|_| on_windows).map(String::from);
        let mut look = Self {
            variables: here.variables,
            names: names.chain(letters).collect(),
            home,
            data,
            work,
            program,
            set: BTreeMap::new(),
            folders: BTreeSet::new(),
            near: false,
            seen: BTreeSet::new(),
            left: MAX_WORK,
            cut: false,
            wipe: None,
            reaches: false,
        };
        look.enters(Place { path: parts(here.folder), emptied: false });
        look
    }

    /// Whether there is time left once `work` is done.
    const fn spend(&mut self, work: usize) -> bool {
        self.left = self.left.saturating_sub(work);
        self.cut |= self.left == 0;
        self.left > 0
    }

    fn found(&mut self, what: Wiped, if_empty: bool, about: &str) {
        if self.wipe.as_ref().is_none_or(|wipe| wipe.if_empty && !if_empty) {
            let about = about.chars().take(MAX_ABOUT).collect();
            let about = Untrusted::new(Personal::new(about));
            self.wipe = Some(Wipe { what, if_empty, about });
        }
    }

    /// Looks at the commands of `pipeline`; with `every_word`, whatever one names counts as a path.
    fn pipeline(&mut self, pipeline: &Pipeline, every_word: bool) {
        for (at, words) in pipeline.commands.iter().enumerate() {
            if every_word && !self.reaches {
                self.reaches = words.iter().enumerate().any(|(at, word)| {
                    let is_new = self.seen.insert((at == 0, word.pieces.clone()));
                    is_new && self.names_own(word, at > 0)
                });
            }
            if self.erases(words, pipeline.only_text) {
                self.found(Wiped::Disk, false, &written(words));
            }
            if !pipeline.only_text && changes_fingers(words) {
                self.found(Wiped::Fingers, false, &written(words));
            }
            if !pipeline.only_text {
                self.command(words, pipeline.commands.get(..at).unwrap_or_default());
            }
        }
    }

    /// Finds what a command deletes, and where a `cd` leads. `before` it in its pipe stand others.
    fn command(&mut self, words: &[Word], before: &[Vec<Word>]) {
        let mut seen = BTreeSet::new();
        for (at, word) in words.iter().enumerate() {
            let name = word.program();
            // What stands behind it later on stands behind it here too.
            if !seen.insert(name.clone()) {
                continue;
            }
            let name = name.as_str();
            let rest = words.get(at + 1..).unwrap_or_default();
            let has = |such: &[&str]| rest.iter().any(|word| such.contains(&lower(word).as_str()));
            let deleted = if let Some(go) = GO.iter().position(|go| *go == name) {
                return self.goes(rest, go < GO_HOME);
            } else if DELETE.contains(&name) {
                self.deleted(rest, WITH_SWITCHES.contains(&name), before)
            } else if matches!(name, "find" | "fd")
                && rest
                    .iter()
                    .any(|word| word.raw == "-delete" || DELETE.contains(&word.program().as_str()))
            {
                self.listed(words.get(at..).into_iter())
            } else if name == "git" && has(&["clean"]) {
                let mut deleted = self.operands(rest);
                deleted.push(Reading { text: ".".to_owned(), emptied: false });
                deleted
            } else if name == "rsync" && rest.iter().any(|word| word.raw.starts_with("--del")) {
                self.operands(rest.iter().rfind(|word| !word.raw.starts_with('-')))
            } else if name == "robocopy" && has(&["/mir", "/purge"]) {
                self.operands(rest.get(1))
            } else {
                continue;
            };
            self.deletes(&deleted, words);
        }
    }

    /// What a program deletes that is given `rest`, and what `before` it list.
    fn deleted(&mut self, rest: &[Word], switches: bool, before: &[Vec<Word>]) -> Vec<Reading> {
        // The nearest first, since a second program that deletes gets no names from the first.
        let mut deleted = self.listed(before.iter().rev().map(Vec::as_slice));
        if !is_narrow(rest, NARROWS_DELETE) {
            let given = rest.iter().filter(|word| !switches || !is_switch(&word.raw));
            deleted.extend(self.operands(given));
        }
        deleted
    }

    /// What `commands` list, if they do no more than that.
    fn listed<'w>(&mut self, commands: impl Iterator<Item = &'w [Word]>) -> Vec<Reading> {
        let mut listed = Vec::new();
        for words in commands {
            let Some((program, rest)) = words.split_first() else { return Vec::new() };
            if !LIST.contains(&program.program().as_str()) || is_narrow(rest, NARROWS) {
                return Vec::new();
            }
            listed.extend(self.operands(rest));
            if rest.first().is_none_or(|word| word.raw.starts_with('-')) {
                listed.push(Reading { text: ".".to_owned(), emptied: false });
            }
        }
        listed
    }

    /// The paths that `words` may name.
    fn operands<'w>(&mut self, words: impl IntoIterator<Item = &'w Word>) -> Vec<Reading> {
        let mut operands = Vec::new();
        for word in words.into_iter().filter(|word| word.file.is_none()) {
            // What wipes with less of it empty comes first.
            for Reading { text, emptied } in self.readings(&word.pieces).into_iter().rev() {
                // An option may hold one: `-Path:C:\`.
                let text = if text.starts_with('-') {
                    text.split_once([':', '=']).map_or("", |(_, given)| given)
                } else {
                    &text
                };
                let texts = braces(text);
                self.cut |= texts.len() >= MAX_READINGS;
                for one in texts {
                    // A list to `PowerShell`.
                    let paths = one.split(',').filter(|path| !path.is_empty());
                    operands.extend(paths.map(|path| Reading { text: path.to_owned(), emptied }));
                }
            }
        }
        operands
    }

    /// Follows a command that enters a folder.
    fn goes(&mut self, to: &[Word], or_home: bool) {
        if self.cut {
            return;
        }
        let to = to.iter().filter(|word| word.file.is_none());
        let (options, to): (Vec<_>, Vec<_>) = to.partition(|word| word.raw.starts_with('-'));
        let mut folders = Vec::new();
        // `cd -` leads back to where the line was before.
        if to.is_empty() && or_home && !options.iter().any(|word| word.raw == "-") {
            folders.push(Place { path: self.home.clone(), emptied: false });
        }
        for word in to {
            for Reading { text, emptied } in self.readings(&word.pieces) {
                if !text.is_empty() {
                    let text = plain(&text, &self.names);
                    folders.extend(self.places(&Reading { text, emptied }));
                } else if !word.quoted {
                    // Then nothing is left of the word. An empty one in quotes leads nowhere.
                    folders.push(Place { path: self.home.clone(), emptied: true });
                }
            }
        }
        for folder in folders {
            self.enters(folder);
        }
    }

    fn enters(&mut self, folder: Place) {
        self.near |= folder.path.iter().any(|part| self.is_own_name(part));
        if self.folders.insert(folder) {
            self.seen.clear();
            self.cut |= self.folders.len() > MAX_FOLDERS;
        }
    }

    fn deletes(&mut self, deleted: &[Reading], words: &[Word]) {
        for reading in deleted {
            for Place { path, emptied } in self.places(reading) {
                if let Some(what) = self.wiped(&path) {
                    self.found(what, emptied, &written(words));
                } else {
                    // One that holds Eileen's files takes them along.
                    let takes = |own: &Vec<String>| reaches(&path, own, true);
                    self.reaches |=
                        !self.is_work(&path) && self.data.iter().chain(&self.program).any(takes);
                }
            }
        }
    }

    /// What is wiped when `path` is deleted.
    fn wiped(&self, path: &[String]) -> Option<Wiped> {
        let all_from = |at| path.iter().skip(at).all(|part| is_all(part));
        let home = path.iter().zip(&self.home).take_while(|(part, name)| fits(part, name)).count();
        if all_from(drive(path)) {
            Some(Wiped::Drive)
        } else {
            all_from(home).then_some(Wiped::Home)
        }
    }

    /// Whether `path` is a file of Eileen's that is closed, or that the call `changes` though
    /// nobody may.
    fn is_own(&self, path: &[String], changes: bool) -> bool {
        let is = |own: &Vec<String>| reaches(path, own, false);
        (self.data.iter().any(is) && !self.is_work(path))
            || (changes && self.program.iter().any(is))
    }

    /// Whether `path` is in a folder that a session or a job works in.
    fn is_work(&self, path: &[String]) -> bool {
        self.work.iter().any(|work| !work.is_empty() && path.starts_with(work))
    }

    /// Whether `word` names a file of Eileen's, by itself or behind an option. Its program files
    /// may be run, but nobody can tell what else is done with one that a line names.
    fn names_own(&mut self, word: &Word, is_given: bool) -> bool {
        self.readings(&word.pieces).iter().any(|Reading { text, .. }| {
            let pieces = text.split(['=', ':', ',']).chain([text.as_str()]);
            pieces.filter(|text| !text.is_empty()).any(|text| {
                let small = text.to_lowercase();
                // Only what has such a name in it, or starts where one is, needs to be looked up.
                if !self.near
                    && !text.starts_with('~')
                    && !split(&small).any(|part| self.is_own_name(part))
                {
                    return false;
                }
                let places = self.places(&Reading { text: text.to_owned(), emptied: false });
                places.iter().any(|place| self.is_own(&place.path, is_given))
            })
        })
    }

    /// Whether `part` may be the last name of the path to a file of Eileen's. No path without it
    /// leads to one.
    fn is_own_name(&self, part: &str) -> bool {
        self.data
            .iter()
            .chain(&self.program)
            .filter_map(|own| own.last())
            .any(|own| fits(part, own))
    }

    /// Whether a command formats or erases a disk. One that `only_text` is given to does so only
    /// with the file it writes.
    fn erases(&mut self, words: &[Word], only_text: bool) -> bool {
        // The words that are no options, and the last of them that names a disk.
        let (mut given, mut disk) = (Vec::new(), None);
        for word in words.iter().filter(|word| word.file != Some(Access::Read)) {
            let mut readings = self.readings(&word.pieces).into_iter();
            if readings.any(|one| is_disk(&one.text.to_lowercase())) {
                if word.file.is_some() || word.raw.starts_with("of=") {
                    return true;
                }
                disk = Some(given.len());
            }
            if !word.raw.starts_with('-') {
                given.push(word.program());
            }
        }
        let writes = |(at, name): (usize, &String)| {
            WRITE.iter().any(|(program, before)| program == name && disk > Some(at + before))
        };
        if given.iter().enumerate().any(writes) {
            return true;
        }
        let any = disk.is_some();
        let programs: Vec<_> = words.iter().map(Word::program).collect();
        let is_one = |list: &[&str]| programs.iter().any(|name| list.contains(&name.as_str()));
        let raws: Vec<_> = words.iter().map(lower).collect();
        let starts = |with: &[&str]| raws.iter().any(|raw| with.iter().any(|w| raw.starts_with(w)));
        !only_text
            && (is_one(ERASES)
                || (any
                    && is_one(FORMAT)
                    && !raws.iter().any(|raw| ONLY_LISTS.contains(&raw.as_str())))
                || (is_one(&["format"])
                    && raws.iter().any(|raw| is_drive(raw.trim_end_matches(['/', '\\']))))
                || ERASE.iter().any(|(program, with)| is_one(&[program]) && starts(with)))
    }

    /// Remembers what a command sets variables to.
    fn sets(&mut self, words: &[Word]) {
        for word in words {
            if let Some(name) = word.sets() {
                self.keep(name, std::slice::from_ref(word), true);
            }
        }
        if let Some((name, held)) = rough::sets(words) {
            self.keep(name, held, false);
        }
    }

    /// Remembers that the variable `name` may hold what `words` stand for, or what is behind the
    /// `=` in them.
    fn keep(&mut self, name: &str, words: &[Word], behind: bool) {
        let name = name.to_ascii_uppercase();
        for word in words {
            for Reading { text, .. } in self.readings(&word.pieces) {
                let value = if behind {
                    text.split_once('=').map_or("", |(_, value)| value)
                } else {
                    &text
                };
                let value = plain(value, &self.names);
                let kept = self.set.entry(name.clone()).or_default();
                if kept.contains(&value) {
                    continue;
                }
                if kept.len() < MAX_READINGS {
                    kept.push(value);
                } else {
                    self.cut = true;
                }
            }
        }
    }

    /// What the variable `name` may hold, as far as anybody can tell, but for nothing.
    fn values(&self, name: &str) -> Vec<Reading> {
        let capitals = name.to_ascii_uppercase();
        let given = self.variables.get(name).or_else(|| self.variables.get(&capitals));
        let known = match capitals.as_str() {
            "HOME" | "USERPROFILE" => "~",
            "CD" | "PWD" => ".",
            _ => "",
        };
        let set = self.set.get(&capitals).into_iter().flatten().cloned();
        let given = given.map(|value| plain(value, &self.names));
        let values = set.chain(given).chain([known.to_owned()]).filter(|value| !value.is_empty());
        values.map(|text| Reading { text, emptied: false }).collect()
    }

    /// All that `pieces` may stand for.
    fn readings(&mut self, pieces: &[Piece]) -> Vec<Reading> {
        let mut all = vec![Reading::default()];
        for piece in pieces {
            let each = match piece {
                Piece::Text(text) => vec![Reading { text: text.clone(), emptied: false }],
                Piece::Value { name, empty } => {
                    let mut each =
                        empty.as_ref().map_or_else(Vec::new, |pieces| self.readings(pieces));
                    for one in &mut each {
                        one.emptied = true;
                    }
                    each.extend(self.values(name));
                    if each.is_empty() {
                        each.push(Reading { text: SOMETHING.to_owned(), emptied: false });
                    }
                    each
                }
            };
            let mut seen = BTreeSet::new();
            let joined = all.iter().flat_map(|start| {
                each.iter().map(|end| Reading {
                    text: format!("{}{}", start.text, end.text),
                    emptied: start.emptied || end.emptied,
                })
            });
            let mut joined =
                joined.filter(|one| one.text.len() <= MAX_PATH && seen.insert(one.clone()));
            let first: Vec<_> = joined.by_ref().take(MAX_READINGS).collect();
            self.cut |= joined.next().is_some();
            all = first;
            if !self.spend(all.iter().map(|one| one.text.len() + 1).sum()) {
                return Vec::new();
            }
        }
        all
    }

    /// Where `reading` may lead: from each folder that a command may run in.
    fn places(&mut self, reading: &Reading) -> Vec<Place> {
        // A full path leads to one place, wherever it starts.
        let first = split(&reading.text).next().unwrap_or_default();
        let is_full = first.is_empty() || first.starts_with('~') || is_drive(first);
        let from = if is_full { 1 } else { self.folders.len() };
        if !self.spend((reading.text.len() + 32) * from) {
            return Vec::new();
        }
        self.folders.iter().take(from).map(|folder| self.place(folder, reading)).collect()
    }

    fn place(&self, folder: &Place, reading: &Reading) -> Place {
        let text = reading.text.to_lowercase();
        let mut parts = split(&text).peekable();
        let first = parts.next().unwrap_or_default();
        let mut inside = false;
        let mut path = if first.is_empty() {
            let mut path: Vec<_> =
                self.home.first().filter(|root| is_drive(root)).cloned().into_iter().collect();
            // `/c/` is a drive to Git Bash.
            if let Some(root) = path.first_mut()
                && let Some(letter) = parts.next_if(|part| is_drive(&format!("{part}:")))
            {
                *root = format!("{letter}:");
            }
            path
        } else if is_drive(first) {
            vec![first.to_owned()]
        } else if let Some(user) = first.strip_prefix('~') {
            let mut path = self.home.clone();
            if !user.is_empty() {
                path.pop();
                path.push(user.to_owned());
            }
            path
        } else {
            inside = true;
            let mut path = folder.path.clone();
            step(&mut path, first);
            path
        };
        for part in parts {
            step(&mut path, part);
        }
        Place { path, emptied: reading.emptied || (inside && folder.emptied) }
    }
}

/// Whether `path` is `own` or lies in it, or with `whole` whether it holds it.
fn reaches(path: &[String], own: &[String], whole: bool) -> bool {
    !own.is_empty()
        && (whole || own.len() <= path.len())
        && path.iter().zip(own).all(|(part, name)| fits(part, name))
}

/// Whether a command gives `bioutil` anything but the options with which it only reads.
fn changes_fingers(words: &[Word]) -> bool {
    let given = words.iter().skip_while(|word| word.program() != "bioutil").skip(1);
    given.filter(|word| word.file.is_none()).any(|Word { raw, .. }| {
        let short =
            raw.strip_prefix('-').is_some_and(|rest| rest.chars().all(|c| "crs".contains(c)));
        !short && !["--count", "--read", "--system"].contains(&raw.as_str())
    })
}

/// Whether `raw` is an option of `cmd.exe`, as `/s` and `/a:h`.
fn is_switch(raw: &str) -> bool {
    let mut chars = raw.chars();
    chars.next() == Some('/')
        && chars.next().is_some_and(|char| char.is_ascii_alphabetic())
        && matches!(chars.next(), None | Some(':'))
}

/// Whether one of the options `by` among `words` lets only some files be found.
fn is_narrow(words: &[Word], by: &[&str]) -> bool {
    let raws: Vec<_> = words.iter().map(lower).collect();
    let given = raws.iter().skip(1).map(String::as_str).chain([""]);
    !raws.iter().any(|raw| WIDENS.contains(&raw.as_str()))
        && raws.iter().zip(given).any(|(raw, given)| by.contains(&raw.as_str()) && !is_all(given))
}

/// What `text` stands for when each `{a,b}` in it is each of its pieces.
fn braces(text: &str) -> Vec<String> {
    let mut texts = vec![text.to_owned()];
    let mut at = 0;
    while let Some(text) = texts.get(at).filter(|_| texts.len() < MAX_READINGS) {
        let inner = text.rsplit_once('{').and_then(|(before, rest)| {
            let (pieces, after) = rest.split_once('}')?;
            Some(
                pieces
                    .split(',')
                    .map(|piece| format!("{before}{piece}{after}"))
                    .collect::<Vec<_>>(),
            )
        });
        match inner {
            Some(pieces) => {
                texts.swap_remove(at);
                texts.extend(pieces);
            }
            None => at += 1,
        }
    }
    texts
}

fn lower(word: &Word) -> String {
    word.raw.to_ascii_lowercase()
}

/// The words of a command with a blank between them, as data to show.
fn written(words: &[Word]) -> String {
    words.iter().map(|word| word.raw.as_str()).collect::<Vec<_>>().join(" ")
}
