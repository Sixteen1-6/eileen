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
//! out; `&&`, `||`, `;`, `|` and new lines; `cd ./x`, `cd ../x`, `cd ~/x` and `cd /x`; `>`, `>>`,
//! `<`, `&>`, `2>&1` and the like with a blank before them; `~` and `~/x`; the five variables that
//! name nothing (`CI=1 cargo test`); and the one here document that Claude Code tells its model to
//! write a commit message with. In double quotes every shell takes a backslash away before `"`,
//! `\`, `$` and a backquote and keeps it before anything else, so `grep "a\|b"` is read too. These
//! are left out because the shells differ, or because one does with some setting of its user's:
//!
//! - `~` after `=` or `:`, which bash expands in an argument and zsh does not, and `=` at the start
//!   of a word or after `=` or `:`, which zsh expands to a program's path.
//! - `'a''b'`, one word with a quote in it under zsh's `rc_quotes`; and a backslash before a line
//!   break, in quotes too, which zsh takes away in single ones under `csh_junkie_quotes`.
//! - In double quotes a backslash after a character outside ASCII. In GBK, Big5 and Shift JIS bash
//!   can take its last byte and the backslash for one character, and then runs the `$(x)` that the
//!   backslash should have made text.
//! - `<1-9>`, a pattern in zsh, so a redirection has a blank before it; `&>>`, which bash 3.2 reads
//!   as `&` and `>>`; one to `/dev/tcp/`, where bash opens a connection to a host; `1<x`, which zsh
//!   may refuse; and one with no command, which runs `cat` or `more` in zsh.
//! - A name such as `-` or `%1` where a command begins, and the reserved words of either shell.
//! - `a=b` after the command's name, a variable of the command's under bash's `keyword`.
//! - `...`, which Oh My Zsh makes `../..` of.
//! - `cd src`: with `CDPATH` set, or `cdable_vars`, it can go somewhere else than `cd ./src`.
//! - The shells' own commands, which can move the shell, run their words in it or change what comes
//!   after them (`pushd`, `eval`, `hash`), but for `cd`, `echo`, `false`, `printf`, `pwd`, `test`
//!   and `true`. Of these `printf` only prints words, and `test` asks one thing about a file or a
//!   text. zsh works a number out as a sum, so that `printf %d 'path[$(x)]'` runs `x` there and
//!   `printf %d 'PATH=1'` sets the variable, as `printf %n PATH` does in every shell.
//!
//! **What the runtime does with it.** The core cannot look at the disk, so [`Line::marks`] lists
//! what has to be looked up there: every path the line names, with the folder it is looked up in,
//! by the table of known commands (`known`), or every word that may be a path where the command is
//! not known. The runtime places each and answers with `PathFact`s whose `arg` is the mark's name.
//! [`Line::git_folders`] lists where it looks for a repository, for its `GitFact`s. Whoever judges
//! the line reads it again, gets the same lists, and lets nothing pass that has no fact.
//!
//! What it cannot see, and nobody should read into it: what a program does with the words it gets,
//! and what the user's own set-up makes of them, which counts as theirs: a function, an alias or a
//! program under a known name, and any word that is one of zsh's global aliases. Of the shells'
//! options one changes the words of a line that is read: zsh's `extended_glob`, for which `HEAD^` is
//! a pattern. The CLI turns it off before each line, so `HEAD^` and `HEAD~1`, which agents write all
//! day, are read. And the shell has to take the text for UTF-8, or byte by byte: in an encoding such
//! as `zh_CN.eucCN` a Mac's bash takes the quote after a character for a part of it. By section 2.12
//! a worker's shell gets no such encoding.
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
pub use read::{bash, bash_as_meant};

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

/// What an agent is told as it starts, so that it writes lines that can be read here and that
/// nobody has to be asked about.
pub const FOR_AGENTS: &str = "\
Eileen reads every shell line before it runs, and the user is asked about each one that only a \
shell can read. So write plain lines:\n\
- One command after another with `&&`. Enter a folder by `./`: `cd ./src && cargo test`.\n\
- Patterns in single quotes, and words such as `'a=b'`: `grep -rn 'fn .*main' src`, \
`make 'V=1'`.\n\
- A commit message in double quotes, with a `-m` for each paragraph: \
`git commit -m \"Fix the parser\" -m \"It read one word too many.\"`.\n\
- `git switch main` for a branch and `git restore a.rs` for a file, never `git checkout`. \
`rg`, not `git grep`.\n\
- No `$` outside single quotes, not even `$?`, no backquotes, loops or variables, and no here \
documents: write a file with the Write tool.\n\
- In the background only what takes long: the user is asked about that too.";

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
    /// The files that its redirections open and how, in the order written, which is the order in
    /// which the shell opens them.
    pub files: Vec<(Access, Word)>,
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
    /// A backslash that a shell may take away, or take for part of the character before it.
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
    /// A word such as `a=b` after a command's name with no quotes, which some shell takes for a
    /// variable.
    BareAssignment,
    /// A command whose name begins with a character that some shell reads as more than a name.
    Name,
    /// One of the shell's own commands that can move it, run its words in it or change what comes
    /// after it, such as `pushd`, `eval` and `printf %n x`.
    Builtin,
    /// `~`, `^` or `=` at a place where some shell expands it, or `...` alone.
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
    /// A `cd` to a name with nothing in front of it, which can lead elsewhere than `./` and the name.
    BareFolder,
    /// More than the limits of this module.
    TooMuch,
}
