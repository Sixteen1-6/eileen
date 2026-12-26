//! Where each command of a line runs, and the paths it names: what the runtime has to look up on
//! the disk before anybody can judge the line.

use std::iter;

use super::git::Git;
use super::known::{self, Usage};
use super::{Command, Joined, Line, MAX_FOLDERS, MAX_MARKS, Unclear, Word};

/// A file to which writing, and from which reading, does nothing: no path to look up.
const NOWHERE: &str = "/dev/null";

/// One path to look up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    /// What the runtime puts in `PathFact.arg` when it answers: `command#0`, `command#1` and so on
    /// in the line's order, the same for the same line.
    pub name: String,
    /// The command it belongs to, by its place in [`Line::commands`].
    pub command: usize,
    /// How the command uses it.
    pub access: Access,
    /// The path, as the program gets it; `.` for the folder the command runs in.
    pub path: Word,
    /// Where a relative path is looked up: these words of `cd` and `git -C`, one after the other,
    /// from the folder the line starts in, which is the hook payload's `cwd`. A word that is a full
    /// path itself starts again from there.
    ///
    /// These words and the path are one way, to be walked from its start. After a link a `..` in it
    /// can mean two folders, by the text or by the disk. A shell goes by the text, but by the disk
    /// with zsh's `chase_links` or `chase_dots` and bash's `physical`. A program goes by the disk on
    /// Linux and macOS, and by the text on Windows, which takes a `..` off before it looks. Whoever
    /// places the mark follows a `..` only where both lead to the same folder, and says `Unknown`
    /// where they do not.
    pub folder: Vec<Word>,
}

/// How a command uses a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    /// It reads it.
    Read,
    /// It writes it.
    Write,
    /// Nobody can say: the command is not known.
    Either,
}

impl Line {
    /// Every path of the line that the runtime has to look up, once for each folder its command
    /// may run in: that folder itself, the words that may be paths, and the files its streams go
    /// to or come from.
    #[must_use]
    pub fn marks(&self) -> Vec<Mark> {
        let mut marks = Vec::new();
        for (index, command) in self.commands.iter().enumerate() {
            let (uses, opens) = (command.uses(), command.opens());
            let git = Git::of(command);
            for folder in &command.folders {
                let there = git.as_ref().map_or_else(|| folder.clone(), |git| git.folder(folder));
                for (paths, folder) in [(&uses, &there), (&opens, folder)] {
                    for (access, path) in paths {
                        marks.push(Mark {
                            name: format!("command#{}", marks.len()),
                            command: index,
                            access: *access,
                            path: path.clone(),
                            folder: folder.clone(),
                        });
                    }
                }
            }
        }
        marks
    }

    /// Whether it has more marks than [`MAX_MARKS`], found out without writing them all down.
    pub(super) fn has_too_many_marks(&self) -> bool {
        let count = |command: &Command| {
            command.folders.len() * (command.uses().len() + command.opens().len())
        };
        self.commands.iter().map(count).sum::<usize>() > MAX_MARKS
    }
}

impl Command {
    /// The folder it works in, then every file its words name; when it is not known, every one
    /// they may name.
    pub(super) fn uses(&self) -> Vec<(Access, Word)> {
        let here = Word { text: ".".to_owned(), home: false };
        let usage = known::usage(self);
        let (access, paths) = usage.map_or_else(
            || (Access::Either, any_of(&self.args)),
            |Usage { does, paths, .. }| (does.access(), paths),
        );
        let paths = paths.into_iter().filter(|(_, path)| is_somewhere(path));
        iter::once((access, here)).chain(paths).collect()
    }

    /// What the shell itself opens for it: the program, when it is named by a path, and the files
    /// its streams go to or come from.
    fn opens(&self) -> Vec<(Access, Word)> {
        let by_path = self.program.home || self.program.text.contains(['/', '\\']);
        let program = by_path.then(|| (Access::Read, self.program.clone()));
        let files = self.files.iter().filter(|(_, file)| is_somewhere(file)).cloned();
        program.into_iter().chain(files).collect()
    }

    /// The program's own name, however it is written: `git` for `/usr/bin/git` and `GIT.EXE`.
    pub(crate) fn name(&self) -> String {
        program(&self.program)
    }
}

/// Whether `path` is one to look up.
fn is_somewhere(path: &Word) -> bool {
    path.home || path.text != NOWHERE
}

/// Every path that one of `words` may name when nobody knows what their command does with them, but
/// no more than are too many.
pub(super) fn any_of(words: &[Word]) -> Vec<(Access, Word)> {
    let named = words.iter().flat_map(may_name).filter(is_somewhere).take(MAX_MARKS);
    named.map(|path| (Access::Either, path)).collect()
}

/// The paths that `word` may name when nobody knows what its command does with it: all of it, an
/// option too (`cat -- --x`); what follows each `=`, `:` and `,` in it (`--out=x`, `--out:x`,
/// `type=bind,source=x`); and after a single dash what follows each of the letters it begins with,
/// any of which may take the rest for its value (`-nfx`). Each of them also up to its next `:` and
/// up to its next `,` (`x:ro`), and without an `@` in front (`-d @x`).
fn may_name(word: &Word) -> impl Iterator<Item = Word> {
    let text = word.text.as_str();
    let dash = text.strip_prefix('-').unwrap_or_default();
    let letters = dash.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let ends = move |at: usize, c: char| c == ',' || c == ':' && !is_in_a_path(text, at);
    let after = move |(at, c): (usize, char)| {
        let begins = (1..=letters).contains(&at) || c == '=' || ends(at, c);
        begins.then(|| at + c.len_utf8())
    };
    let starts = iter::once(0).chain(text.char_indices().filter_map(after));
    starts.flat_map(move |start| {
        let home = word.home && start == 0;
        let rest = text.get(start..).unwrap_or_default();
        let up_to = move |end: char| {
            let mut there = rest.char_indices().filter(|&(at, c)| c == end && ends(start + at, c));
            there.next().and_then(|(at, _)| rest.get(..at))
        };
        let paths = iter::once(rest).chain(up_to(':')).chain(up_to(','));
        paths
            .flat_map(|path| iter::once(path).chain(path.strip_prefix('@')))
            .filter(move |path| home || !path.is_empty())
            .map(move |path| Word { text: path.to_owned(), home })
    })
}

/// The name of the program that `word` names, in lower case, without its folder and without the
/// ending that Windows lets one leave out.
pub(crate) fn program(word: &Word) -> String {
    let name = word.text.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    let ending = [".exe", ".cmd", ".bat", ".com"].iter().find_map(|end| name.strip_suffix(end));
    ending.map_or_else(|| name.clone(), str::to_owned)
}

/// Whether a path, or a pattern of paths, may lead out of the folder it is looked up in.
pub(crate) fn leaves(path: &str) -> bool {
    let drive = matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    let mut parts = path.split(['/', '{', '}', '(', ')', ',', '|']);
    drive || parts.any(|part| part == "..") || path.starts_with(['/', '~']) || path.contains('\\')
}

/// Whether the `:` at `at` is inside one path, that of a drive (`C:/x`) or an address
/// (`https://x`), and not in front of another.
fn is_in_a_path(text: &str, at: usize) -> bool {
    let in_a_name = |c: char| c.is_ascii_alphanumeric() || "+.-".contains(c);
    let before = text.get(..at).unwrap_or_default();
    let name = before.rsplit(|c| !in_a_name(c)).next().unwrap_or_default();
    let after = text.get(at + 1..).unwrap_or_default();
    let drive = name.len() == 1 && after.starts_with(['/', '\\']);
    let address = after.strip_prefix("//").is_some_and(|host| host.starts_with(in_a_name));
    name.starts_with(|c: char| c.is_ascii_alphabetic()) && (drive || address)
}

/// Fills in the folders each command may run in, following every `cd`. A bare name after one is
/// taken for one in the folder itself, which is then in doubt.
pub(super) fn follow(commands: &mut [Command]) -> Result<Option<Unclear>, Unclear> {
    // The folders the shell may be in now, when the last command ended well and when it failed.
    let (mut well, mut failed) = (vec![Vec::new()], Vec::new());
    let mut doubt = None;
    for pipeline in commands.chunk_by_mut(|_, next| next.joined == Joined::Pipe) {
        // Where it runs, and the folders the shell stays in when it is passed over.
        let (here, well_past, failed_past) = match pipeline.first().map(|first| first.joined) {
            Some(Joined::And) => (well, Vec::new(), failed),
            Some(Joined::Or) => (failed, well, Vec::new()),
            _ => (either(well, failed)?, Vec::new(), Vec::new()),
        };
        let there = match moves_to(pipeline)? {
            Some(mut target) => {
                if is_bare(&target) {
                    target.text.insert_str(0, "./");
                    doubt = Some(Unclear::BareFolder);
                }
                here.iter().map(|folder| moved(folder, &target)).collect()
            }
            None => here.clone(),
        };
        for command in pipeline {
            command.folders.clone_from(&here);
        }
        well = either(well_past, there)?;
        failed = either(failed_past, here)?;
    }
    Ok(doubt)
}

/// The folders of both lists, each once.
fn either(mut one: Vec<Vec<Word>>, other: Vec<Vec<Word>>) -> Result<Vec<Vec<Word>>, Unclear> {
    for folder in other {
        if !one.contains(&folder) {
            one.push(folder);
        }
    }
    if one.len() > MAX_FOLDERS { Err(Unclear::TooMuch) } else { Ok(one) }
}

/// The folder that `cd target` makes of `folder`.
pub(super) fn moved(folder: &[Word], target: &Word) -> Vec<Word> {
    let full = target.home || target.text.starts_with('/');
    let from = if full { &[] } else { folder };
    from.iter().chain([target]).cloned().collect()
}

/// The folder that `pipeline` moves to, when it is a `cd`: one word, alone, with a folder that
/// neither shell reads as an option or as a place it remembers.
fn moves_to(pipeline: &[Command]) -> Result<Option<Word>, Unclear> {
    if !pipeline.iter().any(|command| !command.program.home && command.program.text == "cd") {
        return Ok(None);
    }
    let [Command { args, .. }] = pipeline else { return Err(Unclear::Folder) };
    match args.as_slice() {
        [folder]
            if folder.home || !folder.text.is_empty() && !folder.text.starts_with(['-', '+']) =>
        {
            Ok(Some(folder.clone()))
        }
        _ => Err(Unclear::Folder),
    }
}

/// Whether `cd` may look for `folder` somewhere else first: in the folders of the user's `CDPATH`,
/// or, with `cdable_vars`, in a variable of that name. No shell does with a `~`, a `/`, `./` or
/// `../` in front, nor Git Bash with a drive, which is a name like any other on a Mac.
fn is_bare(folder: &Word) -> bool {
    let text = folder.text.as_bytes();
    let drive = matches!(text, [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    let first = folder.text.split('/').next();
    !drive && !matches!(first, Some("" | "." | ".."))
}
