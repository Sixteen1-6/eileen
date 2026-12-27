//! Reads any line roughly: its commands and their words, and the lines inside it, whether bash,
//! `PowerShell` or `cmd.exe` is to run it. It refuses nothing. Where a line can be read in two ways,
//! the one with more commands in it counts.

use std::mem;

use crate::shell::Access;

/// How many levels of quotes and parentheses inside each other are read.
const DEPTH: usize = 4;

/// The most characters that are read of a line, the lines inside it included. Here documents that
/// nothing runs are left out.
const MAX_READ: usize = 1 << 20;

/// The programs that only show, search or keep the text they are given.
const TEXT: &[&str] = &[
    "cat", "cut", "echo", "gh", "git", "grep", "head", "printf", "rg", "sed", "sort", "tail",
    "tee", "uniq", "wc",
];

/// The words that may stand before a command.
const BEFORE: &[&str] =
    &["!", "{", "do", "elif", "else", "if", "sudo", "then", "time", "until", "while"];

/// What `PowerShell` may write before a variable's name.
const SCOPES: &[&str] = &["env:", "global:", "local:", "private:", "script:", "using:"];

/// Commands with a `|` between them.
#[derive(Debug)]
pub(super) struct Pipeline {
    pub(super) commands: Vec<Vec<Word>>,
    /// Whether they only show, search or keep the text they are given, so that none of it runs.
    pub(super) only_text: bool,
}

#[derive(Debug, Default)]
pub(super) struct Word {
    pub(super) pieces: Vec<Piece>,
    /// Its text without its quotes, with what a shell fills in as it is written.
    pub(super) raw: String,
    /// Whether any of it stands in quotes.
    pub(super) quoted: bool,
    /// Whether it is the file that a `<` reads or a `>` writes.
    pub(super) file: Option<Access>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Piece {
    Text(String),
    /// What a variable holds, or, with no name, what a command prints.
    Value {
        name: String,
        /// What stands there when that is empty; nothing when it cannot be, as in `${DIR:?}`.
        empty: Option<Vec<Self>>,
    },
}

impl Piece {
    const fn value(name: String) -> Self {
        Self::Value { name, empty: Some(Vec::new()) }
    }
}

impl Word {
    fn push(&mut self, char: char) {
        self.raw.push(char);
        if let Some(Piece::Text(text)) = self.pieces.last_mut() {
            text.push(char);
        } else {
            self.pieces.push(Piece::Text(char.into()));
        }
    }

    /// The program it names, if it is a command: `rm` for `/bin/rm` and `RM.EXE`.
    pub(super) fn program(&self) -> String {
        let file = self.raw.rsplit(['/', '\\']).next().unwrap_or_default();
        file.split('.').next().unwrap_or_default().to_ascii_lowercase()
    }

    /// The variable it sets, if it does: `X` for `X=1`.
    pub(super) fn sets(&self) -> Option<&str> {
        self.raw.split_once('=').map(|(name, _)| name).filter(|name| is_name(name))
    }

    /// Whether it may be a line of its own, as in `bash -c 'rm x'`, or a program's text that holds
    /// words of its own.
    fn is_line(&self) -> bool {
        self.quoted && self.raw.contains([' ', '\t', '\n', ';', '|', '&', '(', '"', '\''])
    }
}

/// The pipelines of `text`, each behind those that stand inside it, and whether that is all of it.
pub(super) fn read(text: &str, bash: bool) -> (Vec<Pipeline>, bool) {
    let (mut left, mut found) = (MAX_READ, Vec::new());
    Reader { rest: text, bash, left: &mut left, found: &mut found }.level(None, DEPTH);
    (found, left > 0)
}

struct Reader<'t, 'o> {
    rest: &'t str,
    /// Whether bash is to run it, to which a `\` is an escape and no separator.
    bash: bool,
    /// How many characters may still be read.
    left: &'o mut usize,
    found: &'o mut Vec<Pipeline>,
}

/// What is open at one level.
#[derive(Default)]
struct Open {
    commands: Vec<Vec<Word>>,
    command: Vec<Word>,
    word: Option<Word>,
    /// Inside double quotes.
    double: bool,
    /// What a `<` or a `>` does with the next word.
    file: Option<Access>,
    documents: Vec<Document>,
}

/// A here document whose text is still to come.
struct Document {
    end: String,
    /// Whether the pipeline it is for may run it, once that has ended.
    runs: Option<bool>,
}

impl Open {
    fn word(&mut self) -> &mut Word {
        let file = self.file.take();
        self.word.get_or_insert_with(|| Word { file, ..Word::default() })
    }

    fn end_word(&mut self) {
        self.command.extend(self.word.take());
    }

    fn end_command(&mut self) {
        self.end_word();
        // The files stand behind the words of the command, wherever they were written.
        self.command.sort_by_key(|word| word.file.is_some());
        self.commands.push(mem::take(&mut self.command));
    }
}

impl<'t> Reader<'t, '_> {
    fn next(&mut self) -> Option<char> {
        *self.left = self.left.checked_sub(1)?;
        let mut rest = self.rest.chars();
        let char = rest.next()?;
        self.rest = rest.as_str();
        Some(char)
    }

    /// Whether `next` comes next; it is then read.
    fn eat(&mut self, next: &str) -> bool {
        let left = self.rest.strip_prefix(next);
        self.rest = left.unwrap_or(self.rest);
        left.is_some()
    }

    /// Reads up to the first character that `ends` it, and leaves that.
    fn until(&mut self, ends: impl FnMut(char) -> bool) -> &'t str {
        let (text, rest) = self
            .rest
            .find(ends)
            .and_then(|at| self.rest.split_at_checked(at))
            .unwrap_or((self.rest, ""));
        self.rest = rest;
        text
    }

    /// Reads on until `end` closes the level.
    fn level(&mut self, end: Option<char>, depth: usize) {
        let mut open = Open::default();
        let escape = if self.bash { '\\' } else { '`' };
        while let Some(char) = self.next() {
            match char {
                _ if Some(char) == end && !open.double => break,
                _ if char == escape => self.escaped(&mut open),
                '"' => {
                    open.double = !open.double;
                    open.word().quoted = true;
                }
                '\'' if !open.double => {
                    open.word().quoted = true;
                    while let Some(char) = self.next().filter(|char| *char != '\'') {
                        self.literal(&mut open, char);
                    }
                }
                '$' | '`' => self.filled_in(char, &mut open, depth),
                '%' if !self.bash => self.filled_in(char, &mut open, depth),
                _ if open.double => self.literal(&mut open, char),
                ' ' | '\t' | '\r' => open.end_word(),
                '#' if open.word.is_none() => {
                    self.until(|char| char == '\n');
                }
                '(' if depth > 0 => {
                    let list = self.output(')', depth);
                    open.word().pieces.push(list);
                }
                '<' | '>' => self.redirection(char, &mut open),
                '&' if self.rest.starts_with('>') => open.end_word(),
                '|' if !self.eat("|") => {
                    self.eat("&");
                    open.end_command();
                }
                '|' | '&' | ';' | '(' | ')' | '\n' => {
                    self.ends(&mut open, depth);
                    if char == '\n' {
                        self.documents(&mut open, depth);
                    }
                }
                _ => open.word().push(char),
            }
        }
        self.ends(&mut open, depth);
    }

    /// The character behind an escape.
    fn escaped(&mut self, open: &mut Open) {
        match self.next() {
            None | Some('\n' | '\r') => {
                if !open.double {
                    open.end_word();
                }
            }
            Some(char) => {
                if self.bash && open.double && !matches!(char, '$' | '`' | '"' | '\\') {
                    open.word().push('\\');
                }
                self.literal(open, char);
            }
        }
    }

    /// A character in quotes, or behind an escape.
    fn literal(&self, open: &mut Open, char: char) {
        let word = open.word();
        if self.bash && char == '~' && word.pieces.is_empty() {
            // It is a name there, and not the home folder.
            word.pieces.push(Piece::Text("./".to_owned()));
        }
        word.push(char);
    }

    fn redirection(&mut self, sign: char, open: &mut Open) {
        // The number of a stream is no word: `2>x`, `2>&1`.
        let number = |raw: &str| raw.chars().all(|char| char.is_ascii_digit());
        open.word = open.word.take().filter(|word| word.quoted || !number(&word.raw));
        open.end_word();
        if sign == '>' {
            while self.eat(">") || self.eat("|") {}
            if self.eat("&") && self.rest.starts_with(|char: char| char.is_ascii_digit()) {
                self.until(|char| !char.is_ascii_digit());
            } else {
                open.file = Some(Access::Write);
            }
        } else if self.eat("<<") {
            // The word behind it is text for the command, and read like any other.
        } else if self.eat("<") {
            self.eat("-");
            self.until(|char| !matches!(char, ' ' | '\t'));
            let end =
                self.until(|char| " \t\n;|&><)".contains(char)).replace(['\'', '"', '\\'], "");
            open.documents.push(Document { end, runs: None });
        } else {
            open.file = Some(Access::Read);
        }
    }

    /// The text of the here documents that a line opened. One that does not end takes all the rest,
    /// as in bash.
    fn documents(&mut self, open: &mut Open, depth: usize) {
        for Document { end, runs } in mem::take(&mut open.documents) {
            let lines = self.rest.split_inclusive('\n');
            let its = lines.take_while(|line| line.trim_matches(['\t', '\r', '\n']) != end);
            let length = its.map(str::len).sum();
            let (text, rest) = self.rest.split_at_checked(length).unwrap_or((self.rest, ""));
            self.rest = rest.split_once('\n').map_or("", |(_, rest)| rest);
            if runs == Some(true) {
                self.inside(text, depth);
            }
        }
    }

    /// Ends a pipeline.
    fn ends(&mut self, open: &mut Open, depth: usize) {
        open.end_command();
        open.file = None;
        let commands = mem::take(&mut open.commands);
        let only_text = commands.iter().all(|words| only_text(words));
        for document in &mut open.documents {
            document.runs.get_or_insert(!only_text);
        }
        if commands.iter().all(Vec::is_empty) {
            return;
        }
        if !only_text {
            for word in commands.iter().flatten().filter(|word| word.is_line()) {
                self.inside(&word.raw, depth);
            }
        }
        self.found.push(Pipeline { commands, only_text });
    }

    /// Reads `text`, a line inside this one, for each shell that may be the one to run it.
    fn inside(&mut self, text: &str, depth: usize) {
        let Some(depth) = depth.checked_sub(1) else { return };
        let shells: &[bool] = if self.bash { &[true, false] } else { &[false] };
        for bash in shells {
            let mut reader =
                Reader { rest: text, bash: *bash, left: &mut *self.left, found: &mut *self.found };
            reader.level(None, depth);
        }
    }

    /// What a command prints that stands here until `end`.
    fn output(&mut self, end: char, depth: usize) -> Piece {
        if let Some(depth) = depth.checked_sub(1) {
            self.level(Some(end), depth);
        }
        Piece::value(String::new())
    }

    /// What a shell fills in behind `sign`.
    fn filled_in(&mut self, sign: char, open: &mut Open, depth: usize) {
        let from = self.rest;
        let piece = match (sign, self.rest.chars().next()) {
            ('`', _) => self.output('`', depth),
            ('%', _) => {
                let name = self.name();
                if !name.is_empty() && self.eat("%") {
                    Piece::value(name)
                } else {
                    self.rest = from;
                    Piece::Text(sign.into())
                }
            }
            (_, Some('(')) => {
                self.next();
                self.output(')', depth)
            }
            (_, Some('{')) => {
                self.next();
                self.braced(depth)
            }
            (_, Some(char)) if char.is_ascii_alphabetic() || char == '_' => {
                Piece::value(self.name())
            }
            (_, Some(char)) if char.is_ascii_digit() || "@*#?$!-".contains(char) => {
                self.next();
                Piece::value(String::new())
            }
            (_, Some('"' | '\'')) => Piece::Text(String::new()),
            _ => Piece::Text(sign.into()),
        };
        let read = from.len().saturating_sub(self.rest.len());
        let word = open.word();
        word.raw.push(sign);
        word.raw.push_str(from.get(..read).unwrap_or_default());
        word.pieces.push(piece);
    }

    /// The name of a variable.
    fn name(&mut self) -> String {
        let scope = SCOPES.iter().find(|scope| {
            self.rest.get(..scope.len()).is_some_and(|start| start.eq_ignore_ascii_case(scope))
        });
        self.rest = scope.and_then(|scope| self.rest.get(scope.len()..)).unwrap_or(self.rest);
        self.until(|char| !char.is_ascii_alphanumeric() && char != '_').to_owned()
    }

    /// The rest of a `${...}`.
    fn braced(&mut self, depth: usize) -> Piece {
        let name = self.name();
        let never_empty = self.eat(":?");
        self.eat(":");
        let other = self.eat("-") || self.eat("=") || self.eat("+");
        let mut open = 1_usize;
        let inside = self.until(|char| {
            open = match char {
                '{' => open.saturating_add(1),
                '}' => open.saturating_sub(1),
                _ => open,
            };
            open == 0
        });
        self.eat("}");
        if never_empty {
            return Piece::Value { name, empty: None };
        }
        let mut instead = Open::default();
        if let Some(depth) = depth.checked_sub(1).filter(|_| other) {
            let mut inside = Reader {
                rest: inside,
                bash: self.bash,
                left: &mut *self.left,
                found: &mut *self.found,
            };
            while let Some(char) = inside.next() {
                match char {
                    '$' | '`' | '%' => inside.filled_in(char, &mut instead, depth),
                    '"' | '\'' | '\\' => {}
                    _ => instead.word().push(char),
                }
            }
        }
        Piece::Value { name, empty: Some(mem::take(&mut instead.word().pieces)) }
    }
}

/// The variable that the command of `words` sets for a loop, or as `PowerShell` does it, and the
/// words with what it may hold: `for x in a b`, `$x = a`, and in `foreach ($x in a, b)` what stands
/// in the parentheses.
pub(super) fn sets(words: &[Word]) -> Option<(&str, &[Word])> {
    let start = words.iter().position(|word| !BEFORE.contains(&word.raw.as_str()))?;
    // A loop of Python's ends with a `:`, and `C:` is a drive.
    let is_python = |word: &Word| word.raw.len() > 2 && word.raw.ends_with(':');
    let (name, held) = match words.get(start..)? {
        [first, name, is, held @ ..]
            if matches!(first.raw.as_str(), "for" | "foreach")
                && is.raw == "in"
                && !held.iter().any(is_python) =>
        {
            (name.raw.as_str(), held)
        }
        [name, is, held @ ..] if matches!(is.raw.as_str(), "=" | "in") => {
            (name.raw.strip_prefix('$')?.rsplit(':').next()?, held)
        }
        _ => return None,
    };
    is_name(name).then_some((name, held))
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|char| char.is_ascii_alphanumeric() || char == '_')
}

/// Whether the command of `words` only shows, searches or keeps the text it is given.
fn only_text(words: &[Word]) -> bool {
    let before = |word: &&Word| BEFORE.contains(&word.raw.as_str()) || word.sets().is_some();
    // `git clean` deletes.
    words.iter().find(|word| !before(word)).is_none_or(|word| {
        TEXT.contains(&word.program().as_str()) && !words.iter().any(|word| word.raw == "clean")
    })
}
