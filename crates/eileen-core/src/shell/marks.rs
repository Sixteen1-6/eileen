//! Where each command of a line runs, and the paths it names: what the runtime has to look up on
//! the disk before anybody can judge the line.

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
    /// Where a relative path is looked up: these `cd` words, one after the other, from the folder
    /// the line starts in, which is the hook payload's `cwd`. A word that is a full path itself
    /// starts again from there.
    pub folder: Vec<Word>,
}

/// How a command uses a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
            let paths = command.paths();
            for folder in &command.folders {
                for (access, path) in &paths {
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
        marks
    }
}

impl Command {
    /// Its folder, then every path it names or may name.
    fn paths(&self) -> Vec<(Access, Word)> {
        let here = Word { text: ".".to_owned(), home: false };
        let mut paths = vec![(Access::Either, here)];
        let program = &self.words[0];
        if program.home || program.text.contains(['/', '\\']) {
            paths.push((Access::Read, program.clone()));
        }
        paths.extend(self.words[1..].iter().flat_map(may_name).map(|path| (Access::Either, path)));
        let files = self.redirects.iter().filter_map(Redirect::file);
        paths.extend(files.map(|(access, file)| (access, file.clone())));
        paths.retain(|(_, path)| path.home || path.text != NOWHERE);
        paths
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
fn may_name(word: &Word) -> Vec<Word> {
    if word.home {
        return vec![word.clone()];
    }
    let text = word.text.as_str();
    let option = text.starts_with('-');
    let short = || text.char_indices().nth(2).map(|(at, _)| &text[at..]);
    let value = match text.split_once('=') {
        Some((_, value)) => Some(value),
        None if option && !text.starts_with("--") => {
            short().filter(|value| value.contains(['/', '\\']))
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

/// Fills in the folders each command may run in, following every `cd`.
pub(super) fn follow(commands: &mut [Command]) -> Result<(), Unclear> {
    // The folders the shell may be in now, when the last command ended well and when it failed.
    let (mut well, mut failed) = (vec![Vec::new()], Vec::new());
    let mut start = 0;
    while start < commands.len() {
        let pipe = commands[start + 1..].iter().take_while(|next| next.joined == Joined::Pipe);
        let end = start + 1 + pipe.count();
        let pipeline = &mut commands[start..end];
        // Where it runs, and the folders the shell stays in when it is passed over.
        let (here, well_past, failed_past) = match pipeline[0].joined {
            Joined::And => (well, Vec::new(), failed),
            Joined::Or => (failed, well, Vec::new()),
            Joined::First | Joined::Then | Joined::Pipe => {
                (either(well, failed)?, Vec::new(), Vec::new())
            }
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
        start = end;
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
fn moved(folder: &[Word], target: &Word) -> Vec<Word> {
    let full = target.home || target.text.starts_with('/');
    let from = if full { &[] } else { folder };
    from.iter().chain([target]).cloned().collect()
}

/// The folder that `pipeline` moves to, when it is a `cd`: one word, alone, with a folder that
/// neither shell reads as an option or as a place it remembers.
fn moves_to(pipeline: &[Command]) -> Result<Option<Word>, Unclear> {
    let is_cd = |command: &Command| !command.words[0].home && command.words[0].text == "cd";
    if !pipeline.iter().any(is_cd) {
        return Ok(None);
    }
    match pipeline {
        [only] => match &only.words[1..] {
            [folder] if folder.home => Ok(Some(folder.clone())),
            [folder] if !folder.text.is_empty() && !folder.text.starts_with(['-', '+']) => {
                Ok(Some(folder.clone()))
            }
            _ => Err(Unclear::Folder),
        },
        _ => Err(Unclear::Folder),
    }
}
