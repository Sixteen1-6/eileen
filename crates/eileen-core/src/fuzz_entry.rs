//! The entry point of the `shell_command` fuzz target (BUILD.md section 4.7): a worker's shell
//! command line into the reader of [`crate::shell`] and the rule of [`crate::tiers`]. It returns
//! `Err` naming the invariant an input broke, and its seed corpus replays as a test
//! (`tests/it/fuzz_corpus.rs`).

use std::collections::BTreeMap;

use eileen_contracts::jobs::{JobKind, Taint, Tier};
use serde_json::Value;

use crate::shell::{
    Access, Command, Joined, Line, MAX_BYTES, MAX_COMMANDS, MAX_FOLDERS, MAX_MARKS, MAX_WORDS,
    Mark, Unclear, Word, bash, bash_as_meant,
};
use crate::tiers::{Call, Decision, Here, Verdict, claude_tool_tier, decide, takes};

/// A worker's shell command line. No line passes while the runtime has looked nothing up, and one
/// that wipes or that reaches Eileen's files does not run by itself in any mode. One that is read
/// keeps to the limits, names the files of its redirections among its marks, and is read as the
/// same line again when each of its words is put in quotes, also by the rough reader. One that is
/// only read as it is meant does so too, and is no line that is read.
pub fn shell_command(data: &[u8]) -> Result<(), &'static str> {
    let Ok(text) = std::str::from_utf8(data) else { return Ok(()) };
    let verdict = verdict("Bash", text);
    for verdict in [&verdict, &self::verdict("PowerShell", text)] {
        if verdict.tier < Tier::Consequential {
            return Err("a line passes without a fact");
        }
        let limited = verdict.wipes.is_some() || verdict.reaches_eileen;
        if limited && decide(takes(verdict), true) == Decision::Run {
            return Err("a line runs past one of the two limits");
        }
        sentences(verdict)?;
    }
    let read = bash_as_meant(text);
    let certain = read
        .clone()
        .and_then(|(line, doubts)| doubts.first().map_or(Ok(line), |doubt| Err(*doubt)));
    if bash(text) != certain || read != bash_as_meant(text) {
        return Err("a line read twice is not the same line");
    }
    let Ok((line, mut doubts)) = read else { return Ok(()) };
    limits(&line)?;
    let marks = line.marks();
    let numbered = |(number, name): (usize, &str)| name == format!("command#{number}");
    if !marks.iter().map(|mark| mark.name.as_str()).enumerate().all(numbered) {
        return Err("the marks are not numbered in order");
    }
    for (index, command) in line.commands.iter().enumerate() {
        for (access, file) in &command.files {
            let same =
                |mark: &&Mark| (mark.command, mark.access, &mark.path) == (index, *access, file);
            let marked = marks.iter().filter(same).count();
            if marked < command.folders.len() && file.text != "/dev/null" {
                return Err("the file of a redirection has no mark");
            }
        }
    }
    let quoted = quoted(&line);
    // In quotes a word sets no variable.
    doubts.retain(|doubt| *doubt != Unclear::BareAssignment);
    if quoted.len() <= MAX_BYTES && bash_as_meant(&quoted) != Ok((line, doubts)) {
        return Err("a line with its words in quotes is another line");
    }
    let again = self::verdict("Bash", &quoted);
    let limits = |verdict: &Verdict| (verdict.wipes.clone(), verdict.reaches_eileen);
    // The rough reader takes the text of a commit message for what a command prints.
    let message = text.contains("\"$(cat <<'EOF'\n");
    if !message && limits(&verdict) != limits(&again) {
        return Err("a line with its words in quotes meets another limit");
    }
    Ok(())
}

/// What `text` is as a line for `tool`, when nobody has looked anything up for it.
fn verdict(tool: &str, text: &str) -> Verdict {
    let folders = ["/home/u/.eileen", "/home/u/.eileen/run", "/opt/eileen"];
    let [data, work, program] = folders.map(|path| [path.to_owned()]);
    let here = Here {
        home: "/home/u",
        folder: "/job",
        variables: &BTreeMap::from([("MINE".to_owned(), "/home/u".to_owned())]),
        data: &data,
        work: &work,
        program: &program,
        reads_as_judged: true,
    };
    claude_tool_tier(&Call {
        kind: JobKind::Coding,
        tool,
        input: &Value::from_iter([("command", text)]),
        paths: &[],
        repositories: &[],
        free: &[],
        taint: &Taint::default(),
        here: &here,
    })
}

/// Whether each sentence about a call stays on one line, with no quotes but the two around what the
/// worker wrote.
fn sentences(verdict: &Verdict) -> Result<(), &'static str> {
    let reasons = verdict.reasons.iter().map(|reason| (reason.why.words(), reason.sentence()));
    let wipes = verdict.wipes.iter().map(|wipe| (wipe.words(), wipe.sentence()));
    for (words, sentence) in reasons.chain(wipes) {
        let sentence = sentence.into_inner();
        let about = sentence.strip_prefix(words.trim_end_matches('.')).unwrap_or(&sentence);
        let about = about.strip_prefix(": \"").and_then(|about| about.strip_suffix("\"."));
        if about.unwrap_or_default().contains(|char: char| char == '"' || char.is_control()) {
            return Err("what a worker wrote ends its quotes or its line");
        }
        if about.is_none() && sentence != words {
            return Err("a sentence that is not Eileen's words and a piece of the call");
        }
    }
    Ok(())
}

/// Whether `line` keeps to the limits of its module.
fn limits(line: &Line) -> Result<(), &'static str> {
    let words =
        |command: &Command| command.settings.len() + command.words().count() + command.files.len();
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
        for (access, file) in &command.files {
            let operator = if *access == Access::Read { "<" } else { ">" };
            text = text + " " + operator + &quote(file) + " ";
        }
    }
    text
}

/// `word` in single quotes, and the single quotes and backslashes in it in double ones.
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
        let is_special = |c: char| matches!(c, '\'' | '\\');
        let special = rest.starts_with(is_special);
        let end = rest.find(|c| is_special(c) != special).unwrap_or(rest.len());
        let (piece, left) = rest.split_at(end);
        let mark = if special { '"' } else { '\'' };
        quoted.push(mark);
        quoted += &piece.replace('\\', "\\\\");
        quoted.push(mark);
        rest = left;
    }
    quoted
}
