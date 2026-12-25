//! From the text of a line to its commands. One pass over the characters, no backtracking: what a
//! character may be is decided where it stands, and the first one that has no place here ends the
//! reading with its reason.

use super::{
    Command, Joined, Line, MAX_BYTES, MAX_COMMANDS, MAX_MARKS, MAX_WORDS, Redirect, Target,
    Unclear, Word, marks,
};

/// The words of a shell's own grammar, which mean something else where a command begins: bash's
/// (`compgen -k`) and zsh's (`reswords`), with zsh's `noglob`, which is no reserved word there but
/// changes how the rest of the command is read. `!`, `{`, `}` and `[[` are out already.
pub(super) const KEYWORDS: &[&str] = &[
    "case",
    "coproc",
    "declare",
    "do",
    "done",
    "elif",
    "else",
    "end",
    "esac",
    "export",
    "fi",
    "float",
    "for",
    "foreach",
    "function",
    "if",
    "in",
    "integer",
    "local",
    "nocorrect",
    "noglob",
    "readonly",
    "repeat",
    "select",
    "then",
    "time",
    "typeset",
    "until",
    "while",
];

/// The variables that name no program, file or folder, so setting one for a command changes
/// nothing the rule looks at (section 2.12, "Git runs code too").
const HARMLESS: &[&str] = &["RUST_BACKTRACE", "RUST_LOG", "CARGO_TERM_COLOR", "NO_COLOR", "CI"];

/// The one here document that is read: how Claude Code tells its model to write a commit message.
const MESSAGE_OPENS: &str = "\"$(cat <<'EOF'";

/// Reads `text`, the command line of a `Bash` tool call, or says why nobody but a shell can.
pub fn bash(text: &str) -> Result<Line, Unclear> {
    if text.len() > MAX_BYTES {
        return Err(Unclear::TooMuch);
    }
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
        return Err(Unclear::Control);
    }
    let mut reader = Reader { rest: text, words: 0 };
    let mut line = Line { commands: Vec::new() };
    let mut joined = Joined::First;
    loop {
        reader.skip(&[' ', '\t', '\n']);
        if reader.peek().is_none() && matches!(joined, Joined::First | Joined::Then) {
            break;
        }
        if line.commands.len() == MAX_COMMANDS {
            return Err(Unclear::TooMuch);
        }
        line.commands.push(reader.command(joined)?);
        match reader.operator()? {
            Some(next) => joined = next,
            None => break,
        }
    }
    if line.commands.is_empty() {
        return Err(Unclear::NoCommand);
    }
    marks::follow(&mut line.commands)?;
    if line.marks().len() > MAX_MARKS {
        return Err(Unclear::TooMuch);
    }
    Ok(line)
}

/// What is left of the text, and how many words it had so far.
struct Reader<'a> {
    rest: &'a str,
    words: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let mut rest = self.rest.chars();
        let c = rest.next()?;
        self.rest = rest.as_str();
        Some(c)
    }

    /// Whether `next` comes next; it is then read.
    fn eat(&mut self, next: &str) -> bool {
        let left = self.rest.strip_prefix(next);
        self.rest = left.unwrap_or(self.rest);
        left.is_some()
    }

    /// Skips `these`; whether there were any.
    fn skip(&mut self, these: &[char]) -> bool {
        let left = self.rest.trim_start_matches(these);
        let any = left.len() < self.rest.len();
        self.rest = left;
        any
    }

    /// What stands between two commands; none at the end of the line.
    fn operator(&mut self) -> Result<Option<Joined>, Unclear> {
        if self.peek().is_none() {
            return Ok(None);
        }
        for (operator, joined) in [
            ("&&", Ok(Joined::And)),
            ("&", Err(Unclear::Background)),
            ("||", Ok(Joined::Or)),
            ("|&", Err(Unclear::PipeBoth)),
            ("|", Ok(Joined::Pipe)),
            (";;", Err(Unclear::CaseEnd)),
        ] {
            if self.eat(operator) {
                return joined.map(Some);
            }
        }
        // A `;` or a line break: nothing else ends a command.
        self.bump();
        Ok(Some(Joined::Then))
    }

    /// One command, up to the operator after it.
    fn command(&mut self, joined: Joined) -> Result<Command, Unclear> {
        let (mut settings, mut redirects) = (Vec::new(), Vec::new());
        let (mut program, mut args) = (None, Vec::new());
        loop {
            let blank = self.skip(&[' ', '\t']);
            if self.ends_command() {
                break;
            }
            if self.redirects() {
                if !blank || program.is_none() {
                    return Err(Unclear::Redirection);
                }
                redirects.push(self.redirect()?);
                continue;
            }
            let (word, bare) = self.word()?;
            if program.is_some() {
                args.push(word);
            } else if bare && is_harmless(&word.text) {
                settings.push(word.text);
            } else {
                check_name(&word)?;
                program = Some(word);
            }
        }
        let nothing = if settings.is_empty() { Unclear::NoCommand } else { Unclear::Assignment };
        let program = program.ok_or(nothing)?;
        Ok(Command { joined, settings, program, args, redirects, folders: Vec::new() })
    }

    /// Whether the command ends here: at the line's end or before an operator.
    fn ends_command(&self) -> bool {
        match self.peek() {
            None | Some('\n' | ';' | '|') => true,
            Some('&') => !self.rest.starts_with("&>"),
            Some(_) => false,
        }
    }

    /// Whether a redirection comes next.
    fn redirects(&self) -> bool {
        let operator = self.rest.strip_prefix(['0', '1', '2']).unwrap_or(self.rest);
        operator.starts_with(['<', '>']) || self.rest.starts_with("&>")
    }

    /// The redirection that comes next.
    fn redirect(&mut self) -> Result<Redirect, Unclear> {
        let digit = self.peek().and_then(|c| c.to_digit(10));
        let number = digit.and_then(|digit| u8::try_from(digit).ok());
        if number.is_some() {
            self.bump();
        }
        for (operator, reason) in [
            ("<<", Unclear::HereDocument),
            ("<(", Unclear::ProcessSubstitution),
            (">(", Unclear::ProcessSubstitution),
            ("&>>", Unclear::Redirection),
            (">>&", Unclear::Redirection),
        ] {
            if self.rest.starts_with(operator) {
                return Err(reason);
            }
        }
        for (operator, to) in [(">&1", 1), (">&2", 2)] {
            if self.eat(operator) {
                let ended = self.ends_command() || matches!(self.peek(), Some(' ' | '\t'));
                let redirect = Redirect { stream: number.or(Some(1)), to: Target::Stream(to) };
                return if ended { Ok(redirect) } else { Err(Unclear::Redirection) };
            }
        }
        let (stream, target): (_, fn(Word) -> Target) = if self.eat("&>") {
            (None, Target::Write)
        } else if self.eat(">>") {
            (number.or(Some(1)), Target::Append)
        } else if self.eat(">") {
            (number.or(Some(1)), Target::Write)
        } else {
            self.bump();
            (number.or(Some(0)), Target::Read)
        };
        self.skip(&[' ', '\t']);
        // `>|`, `<>`, `<&` and an operator with nothing after it have no word here.
        if self.ends_command() || matches!(self.peek(), Some('<' | '>' | '&')) {
            return Err(Unclear::Redirection);
        }
        let (file, _) = self.word()?;
        // There bash opens a connection to a host, and zsh a file.
        if ["/dev/tcp/", "/dev/udp/"].iter().any(|net| file.text.starts_with(net)) {
            return Err(Unclear::Redirection);
        }
        Ok(Redirect { stream, to: target(file) })
    }

    /// One word, and whether it is written without quotes.
    fn word(&mut self) -> Result<(Word, bool), Unclear> {
        self.words += 1;
        if self.words > MAX_WORDS {
            return Err(Unclear::TooMuch);
        }
        let mut word = Word::default();
        if self.eat("~") {
            let alone = self.ends_command() || matches!(self.peek(), Some(' ' | '\t' | '/'));
            if !alone {
                return Err(Unclear::Expansion);
            }
            word.home = true;
        }
        // The character before, when it is written without quotes.
        let (mut last, mut bare) = (None, true);
        while let Some(c) = self.peek() {
            last = match c {
                ' ' | '\t' | '\n' | ';' | '|' | '&' => break,
                '<' | '>' => return Err(Unclear::Redirection),
                '\'' => {
                    word.text.push_str(self.single()?);
                    None
                }
                '"' => {
                    self.double(&mut word.text)?;
                    None
                }
                _ if is_bare(c, last) => {
                    self.bump();
                    word.text.push(c);
                    Some(c)
                }
                _ => return Err(reason(c)),
            };
            bare &= last.is_some();
        }
        Ok((word, bare))
    }

    /// A piece in single quotes: every character is itself.
    fn single(&mut self) -> Result<&'a str, Unclear> {
        self.bump();
        let (inside, rest) = self.rest.split_once('\'').ok_or(Unclear::Unfinished)?;
        self.rest = rest;
        if self.peek() == Some('\'') { Err(Unclear::QuotedTwice) } else { Ok(inside) }
    }

    /// A piece in double quotes, added to `text`.
    fn double(&mut self, text: &mut String) -> Result<(), Unclear> {
        if let Some(message) = self.message() {
            text.push_str(message);
            return Ok(());
        }
        self.bump();
        loop {
            match self.bump().ok_or(Unclear::Unfinished)? {
                '"' => return Ok(()),
                '$' => return Err(Unclear::Dollar),
                '`' => return Err(Unclear::Backquote),
                '\\' => match self.peek() {
                    // The shell takes the backslash away before these, and keeps it before the rest.
                    Some(c @ ('"' | '\\' | '$' | '`')) => {
                        self.bump();
                        text.push(c);
                    }
                    Some('\n') => return Err(Unclear::Backslash),
                    _ => text.push('\\'),
                },
                c => text.push(c),
            }
        }
    }

    /// The text of the one here document that is read, when it comes next in just that shape.
    ///
    /// bash 3.2 looks for the end of a `$(...)` by counting parentheses and quotes, without
    /// knowing about here documents, so a `)` in the text ends it early and what follows is no
    /// longer text: `$(...)` there runs. So the text may hold no parenthesis, quote, backquote,
    /// `$` or backslash (`shells::bash_3_2_ends_a_message_early`).
    fn message(&mut self) -> Option<&'a str> {
        let text = self.rest.strip_prefix(MESSAGE_OPENS)?;
        // It ends at the first line that is `EOF`, which has to be the last one too.
        let (message, rest) = text.split_once("\nEOF\n")?;
        let rest = rest.strip_prefix(")\"")?;
        let plain = !message.contains(['(', ')', '\'', '"', '`', '$', '\\']);
        let message = message.strip_prefix('\n').filter(|_| plain)?;
        self.rest = rest;
        // The shell drops the line breaks at the end of what a command prints.
        Some(message.trim_end_matches('\n'))
    }
}

/// Whether `c` may stand in a word without quotes after `last`, the character before it that is
/// written without quotes too.
const fn is_bare(c: char, last: Option<char>) -> bool {
    match c {
        '_' | '.' | '/' | ':' | ',' | '@' | '%' | '+' | '-' => true,
        // `HEAD~1`, `HEAD^2`: bash expands a `~` after `=` or `:`, and zsh reads both as part of a
        // pattern where a word begins.
        '~' | '^' => matches!(last, Some('a'..='z' | 'A'..='Z' | '0'..='9' | '~' | '^')),
        // zsh puts a program's path for `=ls`, in an assignment's value after `=` and `:` too.
        '=' => !matches!(last, None | Some('=' | ':')),
        _ => c.is_ascii_alphanumeric(),
    }
}

/// Why `c` has no place in a word without quotes.
const fn reason(c: char) -> Unclear {
    match c {
        '$' => Unclear::Dollar,
        '`' => Unclear::Backquote,
        '(' | ')' => Unclear::Parenthesis,
        '{' | '}' => Unclear::Brace,
        '*' | '?' | '[' | ']' => Unclear::Pattern,
        '!' => Unclear::Exclamation,
        '#' => Unclear::Hash,
        '\\' => Unclear::Backslash,
        _ if c.is_ascii() => Unclear::Expansion,
        _ => Unclear::NotAscii,
    }
}

/// Whether `text` sets one of the harmless variables to one plain word.
fn is_harmless(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, value)| {
        HARMLESS.contains(&name) && !value.is_empty() && !value.contains(['/', '~', '^'])
    })
}

/// Refuses a first word that a shell may take for something else than a command's name.
fn check_name(word: &Word) -> Result<(), Unclear> {
    if word.home {
        return Ok(());
    }
    let text = word.text.as_str();
    if text.contains('=') {
        return Err(Unclear::Assignment);
    }
    if KEYWORDS.contains(&text) {
        return Err(Unclear::Keyword);
    }
    let first = text.chars().next().is_some_and(|c| c.is_alphanumeric() || "_./".contains(c));
    if first { Ok(()) } else { Err(Unclear::Name) }
}
