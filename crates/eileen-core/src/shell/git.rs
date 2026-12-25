//! What stands between `git` and its command. An option there says which folder, repository,
//! configuration or program git uses, so it decides what the command after it does.

use super::marks::moved;
use super::{Command, Line, Word};

/// The options there that change nothing but how git prints and waits.
const HARMLESS: &[&str] = &["--no-pager", "-P", "--no-optional-locks"];

/// A folder in which a git command of a line looks for its repository. The runtime walks up from
/// each to the first `.git` and gives one `GitFact` for each, under the same `command`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitFolder {
    /// Which command it is, by its place in [`Line::commands`].
    pub command: u16,
    /// Which of the folders that command may run in, by its place in [`Command::folders`].
    pub number: u16,
    /// The `cd` words from the shell's own folder to it, as in [`Command::folders`], and those of
    /// `git -C`. They are followed as those of a [`Mark`](super::Mark) are, and no fact is given
    /// for a folder that nobody can be sure of.
    pub folder: Vec<Word>,
}

impl Line {
    /// Every folder in which a git command of the line may look for its repository.
    #[must_use]
    pub fn git_folders(&self) -> Vec<GitFolder> {
        let mut folders = Vec::new();
        for (command, index) in self.commands.iter().zip(0..) {
            if let Some(git) = Git::of(command) {
                let there = command.folders.iter().map(|folder| git.folder(folder)).zip(0..);
                folders.extend(there.map(|(folder, number)| GitFolder {
                    command: index,
                    number,
                    folder,
                }));
            }
        }
        folders
    }
}

/// A git command, taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Git<'a> {
    /// The folders of its `-C`, each looked up in the one before it.
    folders: Vec<&'a Word>,
    /// The first option that sets a repository, a configuration or a program, or that is not known.
    pub(crate) sets: Option<&'a str>,
    /// Its command and the words after it.
    pub(crate) words: &'a [Word],
}

impl<'a> Git<'a> {
    /// The parts of `command`, when its program is git, by whatever path.
    pub(crate) fn of(command: &'a Command) -> Option<Self> {
        if command.name() != "git" {
            return None;
        }
        let mut git = Self { folders: Vec::new(), sets: None, words: &command.args };
        loop {
            match git.words {
                [word, rest @ ..] if HARMLESS.contains(&word.text.as_str()) => git.words = rest,
                [word, folder, rest @ ..] if word.text == "-C" && *folder != Word::default() => {
                    git.folders.push(folder);
                    git.words = rest;
                }
                [word, ..] if word.text.starts_with('-') => {
                    git.sets = Some(&word.text);
                    return Some(git);
                }
                _ => return Some(git),
            }
        }
    }

    /// The folder it works in, when the shell is in `folder`.
    pub(super) fn folder(&self, folder: &[Word]) -> Vec<Word> {
        self.folders.iter().fold(folder.to_vec(), |folder, next| moved(&folder, next))
    }
}
