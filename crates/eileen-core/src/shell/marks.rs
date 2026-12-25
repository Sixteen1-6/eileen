//! Where each command of a line runs, and the paths it names: what the runtime has to look up on
//! the disk before anybody can judge the line.

use std::iter;

use super::git::Git;
use super::known::{self, Usage};
use super::{Command, Joined, Line, MAX_FOLDERS, Redirect, Target, Unclear, Word};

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
                    let paths = paths.iter().filter(|(_, path)| path.home || path.text != NOWHERE);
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
}

impl Command {
    /// The folder it works in, then every file its words name; when it is not known, every one
    /// they may name.
    fn uses(&self) -> Vec<(Access, Word)> {
        let here = Word { text: ".".to_owned(), home: false };
        if let Some(Usage { does, paths }) = known::usage(self) {
            return iter::once((does.access(), here)).chain(paths).collect();
        }
        let named = iter::once(here).chain(self.args.iter().flat_map(may_name));
        named.map(|path| (Access::Either, path)).collect()
    }

    /// What the shell itself opens for it: the program, when it is named by a path, and the files
    /// its streams go to or come from.
    fn opens(&self) -> Vec<(Access, Word)> {
        let by_path = self.program.home || self.program.text.contains(['/', '\\']);
        let program = by_path.then_some((Access::Read, &self.program));
        let files = self.redirects.iter().filter_map(Redirect::file);
        program.into_iter().chain(files).map(|(access, path)| (access, path.clone())).collect()
    }

    /// The program's own name, however it is written: `git` for `/usr/bin/git` and `GIT.EXE`.
    pub(crate) fn name(&self) -> String {
        program(&self.program)
    }
}

impl Redirect {
    /// The file it opens, if any, and how.
    #[must_use]
    pub const fn file(&self) -> Option<(Access, &Word)> {
        match &self.to {
            Target::Read(file) => Some((Access::Read, file)),
            Target::Write(file) | Target::Append(file) => Some((Access::Write, file)),
            Target::Stream(_) => None,
        }
    }
}

/// The paths that `word` may name when nobody knows what its command does with it: the word, unless
/// it is an option; what follows its first `=` (`--out=x`, `of=x`), or the letter of a short option
/// that holds a separator (`-f../x`); and any of them without an `@` in front (`-d @x`).
pub(super) fn may_name(word: &Word) -> Vec<Word> {
    if word.home {
        return vec![word.clone()];
    }
    let text = word.text.as_str();
    let option = text.starts_with('-');
    let value = match text.split_once('=') {
        Some((_, value)) => Some(value),
        None if option && !text.starts_with("--") => {
            let mut joined = text.chars();
            joined.nth(1);
            Some(joined.as_str()).filter(|value| value.contains(['/', '\\']))
        }
        None => None,
    };
    let whole = (!option).then_some(text);
    whole
        .into_iter()
        .chain(value)
        .flat_map(|path| [Some(path), path.strip_prefix('@')])
        .flatten()
        .filter(|path| !path.is_empty())
        .map(|path| Word { text: path.to_owned(), home: false })
        .collect()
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

/// Fills in the folders each command may run in, following every `cd`.
pub(super) fn follow(commands: &mut [Command]) -> Result<(), Unclear> {
    // The folders the shell may be in now, when the last command ended well and when it failed.
    let (mut well, mut failed) = (vec![Vec::new()], Vec::new());
    for pipeline in commands.chunk_by_mut(|_, next| next.joined == Joined::Pipe) {
        // Where it runs, and the folders the shell stays in when it is passed over.
        let (here, well_past, failed_past) = match pipeline.first().map(|first| first.joined) {
            Some(Joined::And) => (well, Vec::new(), failed),
            Some(Joined::Or) => (failed, well, Vec::new()),
            _ => (either(well, failed)?, Vec::new(), Vec::new()),
        };
        let there = match moves_to(pipeline)? {
            Some(target) => here.iter().map(|folder| moved(folder, &target)).collect(),
            None => here.clone(),
        };
        for command in pipeline {
            command.folders.clone_from(&here);
        }
        well = either(well_past, there)?;
        failed = either(failed_past, here)?;
    }
    Ok(())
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
