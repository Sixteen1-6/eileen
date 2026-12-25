//! The command line that a worker's `Bash` tool is about to run (BUILD.md section 2.12, "Shell
//! commands"), read without running anything: its commands and their words, where their input and
//! output go, the folder each one runs in, and the paths the runtime has to place.
//!
//! **A small language that every shell reads alike.** The tool hands the line to the user's own
//! shell: zsh or bash 3.2 on a Mac, bash 5 on Linux, Git Bash on Windows. So the question is not
//! what bash makes of a line but whether each of them makes the same of it, and [`bash`] answers
//! only where they do. It never guesses and never evaluates. Everything else is [`Unclear`],
//! which names what it met; such a line is not refused, the user is asked. What may be in the
//! language is decided by a comparison with the shells themselves
//! (`crates/eileen-runtime/tests/it/shells.rs`), which runs thousands of accepted lines in each
//! of them and expects the words, the order, the folders and the files that this module says.
//!
//! What it reads: words of plain characters, `'...'` and `"..."` with no `$` or backquote to work
//! out; `&&`, `||`, `;`, `|` and new lines; `>`, `>>`, `<`, `&>`, `2>&1` and the like with a blank
//! before them; `~` and `~/x`; the five variables that name nothing (`CI=1 cargo test`); and the
//! one here document that Claude Code tells its model to write a commit message with. In double
//! quotes every shell takes a backslash away before `"`, `\`, `$` and a backquote and keeps it
//! before anything else, so `grep "a\|b"` is read too. These are left out because the shells
//! differ, each found by the comparison or in the shells' manuals:
//!
//! - `~` after `=` or `:`, which bash expands in an argument and zsh does not, and `=` at the start
//!   of a word or after `=` or `:`, which zsh expands to a program's path.
//! - `'a''b'`, one word with a quote in it under zsh's `rc_quotes`.
//! - `<1-9>`, a pattern in zsh, so a redirection has a blank before it; `&>>`, which bash 3.2 reads
//!   as `&` and `>>`; one to `/dev/tcp/`, where bash opens a connection to a host; and one with no
//!   command, which runs `cat` or `more` in zsh.
//! - A name such as `-` or `%1` where a command begins, and the reserved words of either shell.
//!
//! **What the runtime does with it.** The core cannot look at the disk, so [`Line::marks`] lists
//! what has to be looked up there: every path the line names, with the folder it is looked up in,
//! by the table of known commands (`known`), or every word that may be a path where the command is
//! not known. The runtime places each and answers with `PathFact`s whose `arg` is the mark's name.
//! [`Line::git_folders`] lists where it looks for a repository, for its `GitFact`s. Whoever judges
//! the line reads it again, gets the same lists, and lets nothing pass that has no fact.
//!
//! What it cannot see, and nobody should read into it: a function, an alias or a program that the
//! user made under a known name (their own shell's set-up counts as theirs), and what a program
//! does with the words it gets.
//!
//! Prior art: Codex (openai/codex at 1c48bf80c587, `codex-rs/shell-command/src/bash.rs`) parses
//! with tree-sitter's bash grammar and then allows only a few kinds of node, which is where the
//! idea of refusing everything else is from; Gemini CLI (google-gemini/gemini-cli at 65067659da4d,
//! `packages/core/src/sandbox/utils/commandSafety.ts`) and Zed (zed-industries/zed at 51241d4560e9,
//! `crates/shell_command_parser`) each ask one shell's grammar as well; opencode
//! (anomalyco/opencode at bc69180b7006, `packages/core/src/shell`) keeps a scanner per dialect and
//! says that what it cannot read is a limit of its parsing, not a decision. Here one narrow grammar
//! holds for all the shells at once and is checked against them, there is no parser to trust
//! beside it, and a line's folders and paths come out of the same reading.

mod git;
pub(crate) mod known;
mod marks;
mod read;
#[cfg(test)]
mod tests;

use std::iter;

pub(crate) use git::Git;
pub use git::GitFolder;
pub use marks::{Access, Mark};
pub(crate) use marks::{leaves, program};
pub use read::bash;

/// The longest line read, in bytes.
pub const MAX_BYTES: usize = 16 * 1024;

/// The most commands of one line.
pub const MAX_COMMANDS: usize = 64;

/// The most words of one line, the targets of its redirections among them.
pub const MAX_WORDS: usize = 512;

/// The most folders that one command may run in, when a `cd` before it may have failed.
pub const MAX_FOLDERS: usize = 8;

/// The most marks of one line.
pub const MAX_MARKS: usize = 256;

/// A command line, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Its commands, in order; at least one.
    pub commands: Vec<Command>,
}

/// One command of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// How it follows the one before.
    pub joined: Joined,
    /// The harmless variables set for it alone, as written: `CI=1`.
    pub settings: Vec<String>,
    /// Its first word: a program, or a command of the shell's own.
    pub program: Word,
    /// The words after it.
    pub args: Vec<Word>,
    /// Where its streams go, in the order written, which is the order the shell opens them in.
    pub redirects: Vec<Redirect>,
    /// Every folder it may run in, at least one: each the `cd` words to follow, one after the
    /// other, from the folder the line starts in. More than one when a `cd` before it may have
    /// failed, as in `cd x; ls`.
    pub folders: Vec<Vec<Word>>,
}

impl Command {
    /// All its words, the program first.
    pub fn words(&self) -> impl Iterator<Item = &Word> {
        iter::once(&self.program).chain(&self.args)
    }
}

/// How a command follows the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joined {
    /// It is the first.
    First,
    /// `&&`: only if that one ended well.
    And,
    /// `||`: only if that one failed.
    Or,
    /// `;` or a new line: in any case.
    Then,
    /// `|`: at the same time, reading what that one writes.
    Pipe,
}

/// One word, as the program gets it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Word {
    /// Its text; after a `~`, what follows that.
    pub text: String,
    /// It begins with a `~` that the shell turns into the user's home folder.
    pub home: bool,
}

/// Where one stream of a command goes, or comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    /// The stream: 0 what it reads, 1 what it writes, 2 its errors; none for 1 and 2 together.
    pub stream: Option<u8>,
    /// The other end.
    pub to: Target,
}

/// The other end of a redirection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `<`: the file is read.
    Read(Word),
    /// `>`: the file is emptied and written.
    Write(Word),
    /// `>>`: the file is written at its end.
    Append(Word),
    /// `>&1` or `>&2`: wherever that stream goes.
    Stream(u8),
}

/// What a line holds that only a shell can work out, or that the shells read differently. The
/// line is not refused for it: the user is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unclear {
    /// An operator with no command beside it, or no command at all.
    NoCommand,
    /// `$`: a variable, a substitution, arithmetic.
    Dollar,
    /// A backquote.
    Backquote,
    /// `(` or `)`: a subshell, a function, a list.
    Parenthesis,
    /// `{` or `}`: a group, or a word that becomes several.
    Brace,
    /// `*`, `?`, `[` or `]`: a pattern that becomes the names it finds.
    Pattern,
    /// `!`: a negation, or in some shells a word from the history.
    Exclamation,
    /// `#`: a comment, or in zsh part of a pattern.
    Hash,
    /// A backslash outside single quotes that a shell may take away.
    Backslash,
    /// `&` alone: the command goes on in the background.
    Background,
    /// `|&`.
    PipeBoth,
    /// `;;`.
    CaseEnd,
    /// `<<` or `<<<`: text for the command's input.
    HereDocument,
    /// `<(` or `>(`: another command in place of a file.
    ProcessSubstitution,
    /// Any other redirection than the few the shells share, or one with no blank before it.
    Redirection,
    /// A word of a shell's own grammar where a command begins: `if`, `for`, `time`, `export`.
    Keyword,
    /// A variable set before a command or on its own.
    Assignment,
    /// A command whose name begins with a character that some shell reads as more than a name.
    Name,
    /// `~`, `^` or `=` at a place where some shell expands it.
    Expansion,
    /// Two pieces in single quotes with nothing between them, which zsh may join with a quote.
    QuotedTwice,
    /// A quote that does not end.
    Unfinished,
    /// A control character other than a tab or a new line.
    Control,
    /// A character outside ASCII that is not in quotes.
    NotAscii,
    /// A `cd` that nobody can follow: in a pipe, to `-`, with an option or without a folder.
    Folder,
    /// More than the limits of this module.
    TooMuch,
}
