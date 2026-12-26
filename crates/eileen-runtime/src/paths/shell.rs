//! The facts of a worker's shell line (BUILD.md section 2.12, "Shell commands"): where every path
//! that it names leads, and which repository each of its git commands uses (`super::repository`).
//! `eileen_core::shell` reads the line and lists what has to be looked up, this module looks it up,
//! and the core judges the line by the answer. The user is asked about whatever has no fact, and
//! about a path of the class `Unknown`, so nothing here guesses.
//!
//! **Where the line starts.** In the folder that the hook names, which has to be the session's own;
//! otherwise there are no facts. Two calls can be judged before either has run, so a folder that an
//! earlier call went to is no place to look from. The harness sets
//! `CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR=1`, with which every line starts in the session's own.
//!
//! **Its folders.** The line's `cd`s and git's `-C` are followed one after the other (`Trail`), a
//! `..` only where every reading of it agrees. `cd src` is followed as `cd ./src`, which is what it
//! means to whoever writes it. It may lead elsewhere, so the core lets no such line pass; it tells
//! the agent to write `cd ./src` when these facts show nothing else to ask about. A path in a
//! folder that cannot be followed is `Unknown`.
//!
//! **Its words** are taken as the shell hands them to a program:
//!
//! - In Linux's form a word is the path itself, and `~` is `HOME`.
//! - In Windows' form the shell is Git Bash. A full path is a drive, spelled as Windows or as Git
//!   Bash does (`/c/x` is `C:\x`), or a share (`//host/share/x`). Git Bash rewrites `/c/x` for a
//!   program of Windows', but leaves alone a word with a bracket, a quote or `@@` in it and a few
//!   more (`from_git_bash`), and every word where the environment says so. A `:` that is no
//!   drive's, as in `HEAD:src/a`, is read two ways, and both have a fact (`readings`). A pattern
//!   (`*.rs`) is `Unknown`, since a program of Windows may take it for all the names that it fits,
//!   but git opens nothing for one. A name that nothing has may stand for the one with `.exe` or
//!   `.lnk` after it, and at a link that is found so this begins again (`all_places`). A word with
//!   a character outside ASCII is `Unknown`: a program that takes its words in the computer's code
//!   page may get another character for it, a dot for U+FF0E. `~` is what Git Bash takes for the
//!   home.
//!
//! **Bounds.** A line has at most `eileen_core::shell::MAX_MARKS` paths, and looking all of them up
//! takes at most [`MAX_CALLS`] probe calls; what is left over then is `Unknown`. A path that
//! several of them share is asked for once.
//!
//! **What it does not see.** Git Bash's own mounts (`/tmp`, `/usr`, `/`) are `Unknown` until Git's
//! mount table is read, and those that the user added to it are not known. A link that only Git
//! Bash's own programs follow (a system file, or a `.lnk` that may not be written) is a plain file
//! to Windows and so to the probe. The disk may change while it is read. A path is judged
//! by where it leads, so of a command that removes a link the facts say where the link leads; the
//! core knows no such command and asks. What the user's own shell files do, such as an alias, is
//! not seen either. `runs_code` and `opens_web` are never set: no rule for a line reads them. In
//! Windows' form a name that ends in a dot is `Unknown`, and so is a range of commits that does
//! (`git diff main... -- src`), which the core cannot tell from a path: the user is asked about it.
//!
//! Prior art: Gemini CLI (google-gemini/gemini-cli at 65067659da4d, `resolveToRealPath` in
//! `packages/core/src/utils/paths.ts`) takes `..` off by name before it follows links, which is one
//! of its two readings, and asks only whether a path leaves the workspace. Codex (openai/codex at
//! f8cc658d4616, `codex-rs/shell-command/src/parse_command.rs`) follows a line's `cd`s by name as
//! well, to show what a command reads and not to judge it. How Git Bash reads a word is from its
//! runtime (git-for-windows/msys2-runtime at a8ad84a61eae, `winsup/cygwin`: `mount.cc`, `path.cc`,
//! `strfuncs.cc`, `uinfo.cc` and `msys2_path_conv.cc`).

use std::collections::BTreeMap;

use eileen_contracts::core_io::{GitFact, PathAccess, PathFact};
use eileen_core::shell::{self, Access, Word};
use eileen_platform::{Deadline, FinalPath, PathProbe};

use super::PathForm;
use super::place::{Ask, Counted, Place, Unclear, joined, place_one, unknown};
use super::repository::{GitFiles, Look, used_in};
use super::trail::{Trail, drive};

/// The most probe calls that one line makes.
const MAX_CALLS: usize = 4096;

/// The most paths that one word is looked up as. Git Bash goes through ten links at most, one after
/// the other.
const MAX_PLACES: usize = 16;

/// What is known of a line's paths and repositories.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// For each of the line's marks one for every name that it reaches, under the mark's name.
    pub(crate) paths: Vec<PathFact>,
    /// For each folder in which a git command of the line looks for a repository at most one.
    pub(crate) git: Vec<GitFact>,
}

/// The facts of `line`, which the shell runs in the folder `cwd`: none when only a shell could read
/// the line, or when `cwd` is not the session's own folder.
pub(crate) fn line_facts(
    line: &str,
    cwd: &str,
    at: Place<'_>,
    (probe, files): (&dyn PathProbe, &dyn GitFiles),
    deadline: Deadline,
) -> Facts {
    let mut facts = Facts::default();
    // Whatever is in doubt about the line, the core finds out and judges for itself.
    let Ok((line, _)) = shell::bash_as_meant(line) else { return facts };
    let counted = Counted::new(probe, MAX_CALLS);
    let ask = Ask { at, probe: &counted, deadline };
    let Ok(start) = start(cwd, ask) else { return facts };
    let (git_folders, mut written) = (line.git_folders(), Vec::new());
    for mark in line.marks() {
        let by_git = git_folders.iter().any(|there| usize::from(there.command) == mark.command);
        let access = match mark.access {
            Access::Read => PathAccess::Read,
            // The core reads from the mark that nobody can say which of the two it is.
            Access::Write | Access::Either => PathAccess::Write,
        };
        let mut names = Vec::new();
        let there = follow(&start, &mark.folder, ask);
        if let Ok(paths) = there.and_then(|there| all_of(&there, &mark.path, by_git, ask)) {
            for path in paths {
                place_one(&path, "", ask, true, &mut names);
            }
        } else {
            let home = if mark.path.home { "~" } else { "" };
            names.push(unknown(&format!("{home}{}", mark.path.text)));
        }
        names.sort();
        names.dedup();
        if mark.access == Access::Write {
            written.extend(names.iter().map(|name| name.canonical.clone()));
        }
        facts.paths.extend(names.into_iter().map(|name| name.fact(&mark.name, access)));
    }
    let look = Look { ask, files, written: &written };
    let mut known = BTreeMap::new();
    for there in git_folders {
        let folder = follow(&start, &there.folder, ask).and_then(|folder| folder.found(ask));
        // A folder that is not there yet may bring a repository of its own.
        let Some(folder) = folder.ok().filter(|folder| folder.missing.is_empty()) else { continue };
        let folder = joined(&folder, at.form);
        let fact = known.entry(folder).or_insert_with_key(|folder| used_in(folder, look));
        let (command, folder) = (there.command, there.number);
        facts.git.extend(fact.clone().map(|fact| GitFact { command, folder, ..fact }));
    }
    facts
}

/// The folder `cwd`, when it is there and is the session's own.
fn start(cwd: &str, ask: Ask<'_>) -> Result<Trail, Unclear> {
    let mut start = Trail::of(cwd, ask)?;
    let found = start.found(ask)?;
    let leads = joined(&found, ask.at.form);
    if !found.missing.is_empty() || Trail::of(ask.at.cwd, ask)?.leads(ask)? != leads {
        return Err(Unclear);
    }
    // The shell may know the folder by another of its names, and `cd ..` goes up from that one. A
    // name that cannot be read may be one; that of some other folder no shell takes over.
    let written = start.path(ask.at.form);
    let another = |name: &str| -> Result<bool, Unclear> {
        let name = full(name, ask)?;
        Ok(name.path(ask.at.form) != written && name.leads(ask)? == leads)
    };
    let names = [Some(ask.at.cwd), ask.at.env.get("PWD").map(String::as_str)];
    if names.into_iter().flatten().any(|name| another(name).unwrap_or(true)) {
        start.fix();
    }
    Ok(start)
}

/// The folder that `words`, those of `cd` and `git -C`, lead to from `start`.
fn follow(start: &Trail, words: &[Word], ask: Ask<'_>) -> Result<Trail, Unclear> {
    words.iter().try_fold(start.clone(), |from, word| {
        // The core takes `C:/x` for a full path. Outside Windows `C:` is a name like any other, for
        // which `cd` may look in other folders first.
        if ask.at.form == PathForm::Linux && drive(&word.text).is_some() {
            return Err(Unclear);
        }
        let there = step(&from, word, ask)?;
        if in_its_place(&there, ask).is_empty() { Ok(there) } else { Err(Unclear) }
    })
}

/// Where else `path` may lead for the programs of Git Bash: when nothing has one of its names, they
/// look for a link that has it with `.lnk` after it, and for the last name also for `.exe`.
fn in_its_place(path: &Trail, ask: Ask<'_>) -> Vec<String> {
    let form = ask.at.form;
    if form == PathForm::Linux {
        return Vec::new();
    }
    let Ok(FinalPath { existing, missing }) = path.found(ask) else { return Vec::new() };
    let Some((first, rest)) = missing.split_first() else { return Vec::new() };
    let with = |ending: &str| {
        let missing = vec![format!("{first}{ending}")];
        let named = joined(&FinalPath { existing: existing.clone(), missing }, form);
        let there = ask.probe.final_path(&named, ask.deadline);
        let nothing =
            there.is_ok_and(|there| !there.missing.is_empty() && joined(&there, form) == named);
        let path = FinalPath { existing: named, missing: rest.to_vec() };
        (!nothing).then(|| joined(&path, form))
    };
    [".exe", ".lnk"].into_iter().filter_map(with).collect()
}

/// `path` and every other one that the programs of Git Bash may open for it. Where a link leads
/// they begin again, so each path that is found is looked up like the first.
fn all_places(path: &Trail, ask: Ask<'_>) -> Result<Vec<String>, Unclear> {
    let mut all = vec![path.path(ask.at.form)];
    let mut found = in_its_place(path, ask);
    while let Some(next) = found.pop() {
        if all.contains(&next) {
            continue;
        }
        if all.len() == MAX_PLACES {
            return Err(Unclear);
        }
        found.extend(in_its_place(&Trail::of(&next, ask)?, ask));
        all.push(next);
    }
    Ok(all)
}

/// Every path that `word`, one of a program's and `by_git` of git's, may name in the folder `from`.
fn all_of(from: &Trail, word: &Word, by_git: bool, ask: Ask<'_>) -> Result<Vec<String>, Unclear> {
    let Some(readings) = readings(&word.text, by_git, ask.at.form) else {
        return all_places(&step(from, word, ask)?, ask);
    };
    let there = |rest: String| {
        let mut path = from.clone();
        path.follow(&rest, ask).and_then(|()| all_places(&path, ask))
    };
    readings.into_iter().map(there).collect::<Result<Vec<_>, _>>().map(|all| all.concat())
}

/// The two paths that `text` leaves open in Windows' form when it is no full path and has a `:` in
/// it, or a pattern for git. For a program of Windows' what follows a `:` in a name is a stream of
/// the file before it. For one of Git Bash's, and in the name of a file that its shell opens, all
/// of them are characters like any other, which stand on the disk as U+F03A and the like. Git opens
/// nothing by a name with a `*` or a `?`, since no name on Windows has one and it looks for none
/// that fit. None for any other word, and for one that Git Bash may change before a program of
/// Windows' gets it, which it does to no pattern.
fn readings(text: &str, by_git: bool, form: PathForm) -> Option<[String; 2]> {
    let is_drive = text.find(':') == Some(1) && text.starts_with(|c: char| c.is_ascii_alphabetic());
    let is_full = is_drive || text.starts_with(['/', '\\']);
    let is_pattern = by_git && text.contains(['*', '?']);
    let is_open = is_pattern || text.contains(':') && !is_changed(text);
    if form == PathForm::Linux || !text.is_ascii() || is_full || !is_open {
        return None;
    }
    let files = text.split(['/', '\\']).map(|name| name.split(':').next().unwrap_or_default());
    let on_the_disk = |c| match c {
        ':' => '\u{f03a}',
        '*' if by_git => '\u{f02a}',
        '?' if by_git => '\u{f03f}',
        _ => c,
    };
    let both = [files.collect::<Vec<_>>().join("/"), text.to_owned()];
    Some(both.map(|path| path.chars().map(on_the_disk).collect()))
}

/// Whether Git Bash may hand a program of Windows' another word than `text`, which has a `:` in it.
/// It does so only with a separator in it, when it takes the word for a full path, for an option or
/// a setting with one after it, or for a list of them: `a/b:/c` becomes `a\b;C:\`.
fn is_changed(text: &str) -> bool {
    let separators = ['/', '\\'];
    // It steps over whatever else stands first.
    let path =
        text.trim_start_matches(|c: char| !c.is_ascii_alphanumeric() && !r"/\:-.".contains(c));
    let (before, after) = path.split_once(':').unwrap_or((path, ""));
    let is_list = after.starts_with(['/', '.'])
        && (before.contains(separators) || before.chars().all(|c| c == '.'));
    text.contains(separators)
        && (is_list || path.starts_with(['/', '\\', '-']) || text.contains(['=', '\'']))
}

/// The path that `word` names in the folder `from`.
fn step(from: &Trail, word: &Word, ask: Ask<'_>) -> Result<Trail, Unclear> {
    let text = if word.home {
        format!("{}{}", home(ask.at).ok_or(Unclear)?, word.text)
    } else {
        word.text.clone()
    };
    let is_full = match ask.at.form {
        PathForm::Linux => text.starts_with('/'),
        PathForm::Windows if !text.is_ascii() => return Err(Unclear),
        PathForm::Windows => text.starts_with(['/', '\\']) || text.contains(':'),
    };
    if text.is_empty() || word.home && !is_full {
        return Err(Unclear);
    }
    if is_full {
        return full(&text, ask);
    }
    let mut path = from.clone();
    path.follow(&text, ask)?;
    Ok(path)
}

/// The path that `text`, a full one as the shell spells it, names.
fn full(text: &str, ask: Ask<'_>) -> Result<Trail, Unclear> {
    match ask.at.form {
        PathForm::Linux => Trail::of(text, ask),
        PathForm::Windows => Trail::of(&from_git_bash(text, ask.at).ok_or(Unclear)?, ask),
    }
}

/// The home that the shell puts in the place of `~`, spelled as in Git Bash in Windows' form.
fn home(at: Place<'_>) -> Option<String> {
    let set = |name: &str| at.env.get(name).map(String::as_str);
    if at.form == PathForm::Linux {
        return set("HOME").map(str::to_owned);
    }
    // Git Bash makes one up when there is none, and its programs do not agree on which.
    let drive_and_path = || set("HOMEDRIVE").zip(set("HOMEPATH")).map(|(a, b)| format!("{a}{b}"));
    let home = match (set("HOME"), drive_and_path(), set("USERPROFILE")) {
        (Some(home), _, _) => home.to_owned(),
        (None, Some(one), Some(other)) if !one.eq_ignore_ascii_case(other) => return None,
        (None, one, other) => one.or_else(|| other.map(str::to_owned))?,
    };
    let Some(letter) = drive(&home) else { return (!home.contains(':')).then_some(home) };
    Some(format!("/{letter}{}", home.get(2..)?.replace('\\', "/")))
}

/// A full path in a word of Git Bash's, as Windows writes it; none for one that nobody can say this
/// of.
fn from_git_bash(text: &str, at: Place<'_>) -> Option<String> {
    if drive(text).is_some() || text.starts_with("//") {
        return Some(text.to_owned());
    }
    let (letter, rest) = text.strip_prefix('/')?.split_at_checked(1)?;
    let names_a_drive = letter.starts_with(|c: char| c.is_ascii_alphabetic())
        && (rest.is_empty() || rest.starts_with('/'));
    // It leaves a word alone for one of these, and takes one with a `:` or a `;` for a list.
    let odd = |c: char| !c.is_ascii() || c.is_ascii_control() || r#"\`'"*?[]:;<>|"#.contains(c);
    let left_alone = rest.contains(odd) || rest.contains("@@") || rest.contains("/~");
    let off = ["MSYS_NO_PATHCONV", "MSYS2_ARG_CONV_EXCL"];
    let rewritten = !left_alone && !off.iter().any(|name| at.env.contains_key(*name));
    (names_a_drive && rewritten).then(|| format!(r"{letter}:\{rest}"))
}

#[cfg(test)]
mod tests;
