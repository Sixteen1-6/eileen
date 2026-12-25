//! The entry point of the `shell_command` fuzz target (BUILD.md section 4.7): a worker's shell
//! command line into the reader of [`crate::shell`] and the rule of [`crate::tiers`]. It returns
//! `Err` naming the invariant an input broke, and its seed corpus replays as a test
//! (`tests/it/fuzz_corpus.rs`).

use eileen_contracts::jobs::{JobKind, Taint, Tier};
use serde_json::Value;

use crate::shell::{
    Command, Joined, Line, MAX_BYTES, MAX_COMMANDS, MAX_FOLDERS, MAX_MARKS, MAX_WORDS, Mark,
    Redirect, Target, Word, bash,
};
use crate::tiers::{Call, claude_tool_tier};

/// A worker's shell command line. No line passes while the runtime has looked nothing up. One that
/// is read keeps to the limits, names the files of its redirections among its marks, and is read as
/// the same line again when each of its words is put in quotes.
pub fn shell_command(data: &[u8]) -> Result<(), &'static str> {
    let Ok(text) = std::str::from_utf8(data) else { return Ok(()) };
    if tier(text) < Tier::Consequential {
        return Err("a line passes without a fact");
    }
    let Ok(line) = bash(text) else { return Ok(()) };
    limits(&line)?;
    let marks = line.marks();
    if marks != line.marks() || bash(text).as_ref() != Ok(&line) {
        return Err("a line read twice is not the same line");
    }
    let numbered = |(number, name): (usize, &str)| name == format!("command#{number}");
    if !marks.iter().map(|mark| mark.name.as_str()).enumerate().all(numbered) {
        return Err("the marks are not numbered in order");
    }
    for (index, command) in line.commands.iter().enumerate() {
        for (access, file) in command.redirects.iter().filter_map(Redirect::file) {
            let same =
                |mark: &&Mark| (mark.command, mark.access, &mark.path) == (index, access, file);
            let marked = marks.iter().filter(same).count();
            if marked < command.folders.len() && file.text != "/dev/null" {
                return Err("the file of a redirection has no mark");
            }
        }
    }
    let quoted = quoted(&line);
    if quoted.len() <= MAX_BYTES && bash(&quoted) != Ok(line) {
        return Err("a line with its words in quotes is another line");
    }
    Ok(())
}

/// The tier of `text` when nobody has looked anything up for it.
fn tier(text: &str) -> Tier {
    let input = Value::from_iter([("command", text)]);
    let call = Call {
        kind: JobKind::Coding,
        tool: "Bash",
        input: &input,
        paths: &[],
        repositories: &[],
        free: &[],
        taint: &Taint::default(),
    };
    claude_tool_tier(&call).tier
}

/// Whether `line` keeps to the limits of its module.
fn limits(line: &Line) -> Result<(), &'static str> {
    let words = |command: &Command| {
        let files = command.redirects.iter().filter_map(Redirect::file).count();
        command.settings.len() + command.words().count() + files
    };
    if line.commands.is_empty() || line.commands.len() > MAX_COMMANDS {
        return Err("a line with no command or too many");
    }
    if line.commands.iter().map(words).sum::<usize>() > MAX_WORDS {
        return Err("a line with too many words");
    }
    let in_bounds = |command: &Command| (1..=MAX_FOLDERS).contains(&command.folders.len());
    if !line.commands.iter().all(in_bounds) {
        return Err("a command with no folder or too many");
    }
    if line.marks().len() > MAX_MARKS {
        return Err("a line with too many marks");
    }
    Ok(())
}

/// `line` written with every word in quotes.
fn quoted(line: &Line) -> String {
    let mut text = String::new();
    for command in &line.commands {
        text += match command.joined {
            Joined::First => "",
            Joined::And => "&&",
            Joined::Or => "||",
            Joined::Then => ";",
            Joined::Pipe => "|",
        };
        for setting in &command.settings {
            text = text + setting + " ";
        }
        for word in command.words() {
            text = text + &quote(word) + " ";
        }
        for redirect in &command.redirects {
            let stream = redirect.stream.map(|stream| stream.to_string());
            let stream = stream.unwrap_or_else(|| "&".to_owned());
            text =
                text + &match &redirect.to {
                    Target::Read(file) => format!(" {stream}<{}", quote(file)),
                    Target::Write(file) => format!(" {stream}>{}", quote(file)),
                    Target::Append(file) => format!(" {stream}>>{}", quote(file)),
                    Target::Stream(other) => format!(" {stream}>&{other}"),
                } + " ";
        }
    }
    text
}

/// `word` in single quotes, and the single quotes in it in double ones.
fn quote(word: &Word) -> String {
    let mut quoted = String::new();
    let mut rest = word.text.as_str();
    if word.home {
        // What follows the `~` begins with a slash, which has to stand outside the quotes.
        quoted.push('~');
        if let Some(path) = rest.strip_prefix('/') {
            quoted.push('/');
            rest = path;
        }
    } else if rest.is_empty() {
        quoted.push_str("''");
    }
    while !rest.is_empty() {
        let is_quote = rest.starts_with('\'');
        let end = rest.find(|c: char| (c == '\'') != is_quote).unwrap_or(rest.len());
        let (piece, left) = rest.split_at(end);
        let mark = if is_quote { '"' } else { '\'' };
        quoted.push(mark);
        quoted.push_str(piece);
        quoted.push(mark);
        rest = left;
    }
    quoted
}
