//! What holds no quantity: words, abbreviations, names in capitals and mixed case, file names,
//! paths, links, addresses and symbols.

use super::numbers::{all_digits, digits};
use super::{Place, Speaker, Spoken, Stop, split_while, tables};

/// The most letters of one word that are read. The longest English word in use has 28.
pub(crate) const MAX_WORD: usize = 40;

/// The characters said of a commit or another random ID.
const ID_SHOWN: usize = 4;

const fn is_letter(c: char) -> bool {
    c.is_ascii_alphabetic()
}

fn is_capitals(word: &str) -> bool {
    word.len() > 1 && word.bytes().all(|b| b.is_ascii_uppercase())
}

const fn is_capital(c: char) -> bool {
    c.is_ascii_uppercase()
}

impl Speaker<'_> {
    /// Months and days written short, initials with stops, and the abbreviations in `tables`.
    /// Returns how many pieces after this one were read with it.
    pub(super) fn abbreviation(&mut self, at: Place<'_>) -> Option<usize> {
        if let Some(extra) = self.month_day(at) {
            return Some(extra);
        }
        if let Some(words) = tables::written(at.core) {
            self.say(words);
            return Some(0);
        }
        let capital = at.beyond.starts_with(is_capital);
        let numbered =
            tables::numbered(at.core).filter(|_| at.beyond.starts_with(char::is_numeric));
        let street = (at.core == "St" && at.stopped).then(|| {
            let name = capital && !at.before.starts_with(is_capital);
            if name { "saint" } else { "street" }
        });
        let latin = match at.core {
            "n" if at.lead == "'" => Some("and"),
            "e.g" => Some("for example"),
            "i.e" => Some("that is"),
            _ => None,
        };
        // "J. Smith", but not "plan A. Then".
        let named = at.before.is_empty() || at.before.starts_with(is_capital);
        let initial = at.stopped && capital && named && at.core.len() == 1 && at.core != "I";
        let initials = at.core.contains('.') || initial;
        self.stop = Stop::Word;
        if let Some(words) = numbered.or(street).or(latin) {
            self.say(words);
        } else if let Some(words) = tables::title(at.core, at.stopped) {
            self.say(words);
        } else if let Some(words) = tables::expansion(at.core, at.stopped) {
            self.say(words);
            self.stop = Stop::Either;
        } else if initials
            && at.core.split('.').all(|part| part.len() == 1 && part.starts_with(is_letter))
        {
            self.letters(at.core, false);
        } else {
            self.stop = Stop::Sentence;
            return None;
        }
        Some(0)
    }

    /// "Dec 21", "December 21st", "Mar. 3": a month and the day after it.
    fn month_day(&mut self, at: Place<'_>) -> Option<usize> {
        let month = at.core.starts_with(is_capital).then(|| tables::month(at.core)).flatten()?;
        let (date, rest) = digits(at.beyond);
        if date.is_empty() {
            return None;
        }
        self.say(month);
        self.stop = Stop::Word;
        let day = super::numbers::within(date, 1..=31);
        let day =
            day.filter(|_| at.after.is_some() && matches!(rest, "" | "st" | "nd" | "rd" | "th"));
        if let Some(day) = day {
            self.ordinal(day);
        }
        Some(usize::from(day.is_some()))
    }

    /// Links as their host, addresses as they are said, and paths as their last part.
    pub(super) fn link(&mut self, core: &str) -> bool {
        if let Some((_, after)) = core.split_once("://") {
            self.host(after);
            return true;
        }
        if let Some((name, host)) = core.split_once('@').filter(|(_, host)| host.contains('.')) {
            self.symbols(name.strip_prefix("mailto:").unwrap_or(name));
            self.say("at");
            self.host(host);
            return true;
        }
        let (first, rest) = split_while(core, |_, c| !matches!(c, '/' | ':' | '\\'));
        let named = first.rsplit_once('.').is_some_and(|(name, ending)| {
            !name.is_empty() && !all_digits(name) && tables::is_domain(ending)
        });
        let port = first == "localhost" && rest.starts_with(':');
        if core.starts_with("www.") || port || (named && rest.starts_with(['/', ':'])) {
            self.host(core);
            return true;
        }
        if let Some(line) = rest.strip_prefix(':').filter(|line| line.starts_with(char::is_numeric))
            && self.file(first)
        {
            self.say("line");
            self.digit_string(digits(line).0);
            return true;
        }
        self.path(core)
    }

    /// A host without "www.", its path and what else a link carries.
    fn host(&mut self, link: &str) {
        /// The parts of a long host that are said: its last ones name its owner.
        const SHOWN: usize = 4;
        let (host, _) = split_while(link, |_, c| !matches!(c, '/' | '?' | '#' | '\\'));
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        let host = host.strip_prefix("www.").unwrap_or(host);
        let (host, port) = split_while(host, |_, c| c != ':');
        if !self.release(host) {
            let labels: Vec<&str> = host.split('.').filter(|label| !label.is_empty()).collect();
            let shown = labels.get(labels.len().saturating_sub(SHOWN)..).unwrap_or_default();
            for (index, label) in shown.iter().enumerate() {
                if index == 0 {
                    self.symbols(label);
                } else {
                    self.ending(label);
                }
            }
        }
        if let Some(port) = port.strip_prefix(':').filter(|port| all_digits(port)) {
            self.port(port);
        }
    }

    /// The last part of a path. One slash between plain words is no path.
    fn path(&mut self, core: &str) -> bool {
        let rooted = ["/", "~/", "./", "../", "\\\\"].iter().any(|root| core.starts_with(root));
        let drive = core.strip_prefix(is_letter).is_some_and(|rest| rest.starts_with(":\\"));
        let parts: Vec<&str> = core.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
        let Some(last) = parts.last() else { return false };
        let marked = parts.len() > 2
            && core.starts_with(is_letter)
            && parts.iter().any(|part| part.contains(['-', '_', '.']));
        let file = parts.len() > 1
            && last.rsplit_once('.').is_some_and(|(_, ending)| tables::is_ending(ending));
        let back = core.contains('\\') && parts.len() > 1;
        if !(rooted || drive || marked || file || back) {
            return false;
        }
        // "/help" is a command and is said with its slash.
        if core.starts_with('/') && parts.len() == 1 {
            self.say("slash");
        }
        if !self.file(last) {
            self.symbols(last);
        }
        true
    }

    /// "main.rs", ".env", "example.com": a name and an ending people know.
    pub(super) fn file(&mut self, core: &str) -> bool {
        let Some((name, ending)) = core.rsplit_once('.') else { return false };
        // "done.App" is two sentences without their space.
        let known = tables::is_ending(ending)
            || (is_capitals(ending) && tables::is_ending(&ending.to_ascii_lowercase()));
        if !known || name.contains(['/', '\\', ':']) {
            return false;
        }
        self.symbols(name);
        self.ending(ending);
        true
    }

    fn ending(&mut self, ending: &str) {
        self.say("dot");
        let ending = ending.to_ascii_lowercase();
        match tables::said_ending(&ending) {
            Some(said) => self.say(said),
            None if ending.len() <= 3 && ending.chars().all(is_letter) => {
                self.letters(&ending, false);
            }
            None => self.symbols(&ending),
        }
    }

    /// Anything else: a word, a name, or characters no rule above knows.
    pub(super) fn name(&mut self, at: Place<'_>) {
        let core = at.core;
        let plain = core.trim_start_matches(['-', '$', '#', '@', '.']);
        // At the start of a sentence, and before a word, a capital A is the article.
        if core == "A" && at.before.is_empty() && at.after.is_some() {
            return self.say("a");
        }
        if core.starts_with("--") && plain.starts_with(is_letter) {
            self.say("dash dash");
        } else if core.starts_with('-') && plain.starts_with(is_letter) {
            self.say("dash");
        } else if core.starts_with('#') && plain.starts_with(is_letter) {
            self.say("hashtag");
        } else if core.starts_with('#') && plain.starts_with(char::is_numeric) {
            self.say("number");
        } else if core.starts_with('@') && plain.starts_with(is_letter) {
            self.say("at");
        } else if core.starts_with('.') && plain.starts_with(is_letter) {
            self.say("dot");
        } else if matches!(core, "x" | "-")
            && at.before.ends_with(char::is_numeric)
            && at.after.is_some_and(|after| after.starts_with(char::is_numeric))
        {
            return self.say(if core == "x" { "by" } else { "minus" });
        } else if core == "-" {
            return self.pause('\u{2014}');
        } else if core == "/" {
            return self.say("slash");
        } else if core.starts_with('v') && self.release(core) {
            return;
        }
        self.symbols(if plain.is_empty() { core } else { plain });
    }

    /// Runs of letters and digits, and the symbols between them.
    pub(super) fn symbols(&mut self, text: &str) {
        const SAID: [(&str, &str); 24] = [
            ("==", "equals"),
            ("!=", "not equal to"),
            ("<=", "less than or equal to"),
            (">=", "greater than or equal to"),
            ("&&", "and"),
            ("++", "plus plus"),
            ("+=", "plus equals"),
            ("=", "equals"),
            ("<", "less than"),
            (">", "greater than"),
            ("&", "and"),
            ("+", "plus"),
            ("@", "at"),
            ("%", "percent"),
            ("*", "times"),
            ("#", "number"),
            ("\u{b0}C", "degrees celsius"),
            ("\u{b0}F", "degrees fahrenheit"),
            ("\u{b0}", "degrees"),
            ("\u{b5}", "micro"),
            ("$", "dollars"),
            ("\u{20ac}", "euros"),
            ("\u{a3}", "pounds"),
            ("\u{a5}", "yen"),
        ];
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let (run, after) =
                split_while(rest, |_, c| c.is_ascii_alphanumeric() || "'_-.".contains(c));
            if !run.is_empty() {
                self.dotted(run);
                rest = after;
            } else if let Some((words, after)) =
                SAID.iter().find_map(|(symbol, words)| Some((*words, rest.strip_prefix(symbol)?)))
            {
                // A lone sign inside a name, as in "${HOME}", is not money.
                if c != '$' || text.len() == 1 {
                    self.say(words);
                }
                rest = after;
            } else {
                rest = rest.strip_prefix(c).unwrap_or_default();
            }
        }
    }

    /// "node.js", or two sentences whose space is missing.
    fn dotted(&mut self, run: &str) {
        let mut before = "";
        for part in run.split('.').filter(|part| !part.is_empty()) {
            let sentence = before.ends_with(|c: char| c.is_ascii_lowercase())
                && part.starts_with(is_capital)
                && before.len() > 1;
            if sentence {
                self.pause('.');
            } else if !before.is_empty() {
                self.say("dot");
            }
            self.identifier(part);
            before = part;
        }
    }

    /// A name's parts between underscores and hyphens. Plain words that hyphens join stay one.
    fn identifier(&mut self, name: &str) {
        if is_random(name) {
            for c in name.chars().take(ID_SHOWN) {
                self.character(c);
            }
            return;
        }
        for part in name.split('_') {
            let parts: Vec<&str> = part.split('-').filter(|part| !part.is_empty()).collect();
            let plain = |part: &&str| {
                part.len() > 1
                    && part.chars().skip(1).all(|c| c.is_ascii_lowercase() || c == '\'')
                    && part.starts_with(is_letter)
                    && !tables::is_spelled(part)
            };
            if (2..=4).contains(&parts.len()) && parts.iter().all(plain) {
                let joined = parts.join("-").to_ascii_lowercase();
                self.push(Spoken::Word(clipped(&joined).into()));
                continue;
            }
            for part in parts {
                self.mixed(part);
            }
        }
    }

    fn character(&mut self, c: char) {
        if c.is_ascii_digit() {
            self.each_digit(c.encode_utf8(&mut [0; 4]));
        } else {
            self.letters(c.encode_utf8(&mut [0; 4]), false);
        }
    }

    /// Letters and digits in one: "mp3", "x86", "H264".
    fn mixed(&mut self, part: &str) {
        let one = part.chars().all(|c| !c.is_ascii_digit());
        let mut rest = part;
        while !rest.is_empty() {
            let (letters, after) = split_while(rest, |_, c| !c.is_ascii_digit());
            let (number, after) = digits(after);
            if letters == "s" && rest.len() < part.len() {
                self.more_of_last();
            } else if matches!(letters, "st" | "nd" | "rd" | "th") && rest.len() < part.len() {
                self.make_ordinal();
            } else if one || letters.len() > 2 {
                self.word(letters);
            } else {
                self.letters(letters, false);
            }
            if !number.is_empty() {
                self.digit_string(number);
            }
            rest = after;
        }
    }

    /// Letters and apostrophes.
    fn word(&mut self, word: &str) {
        let word = word.trim_matches('\'');
        let lower = word.to_ascii_lowercase();
        if let Some(words) = tables::in_full(&lower) {
            return self.say(words);
        }
        let owner = word.strip_suffix("'s");
        let base = owner.or_else(|| word.strip_suffix('s')).unwrap_or(word);
        if is_capitals(base) || (owner.is_some() && base.len() == 1) {
            return self.capitals(base, base.len() < word.len());
        }
        let inner = word.chars().skip(1).any(is_capital);
        let known =
            |word: &str| (self.known)(word) || word.strip_suffix("'s").is_some_and(self.known);
        if word.len() == 1 && !matches!(word, "a" | "i" | "I") {
            self.letters(word, false);
        } else if tables::is_spelled(&lower) {
            let more = lower.strip_suffix('s').filter(|one| tables::is_spelled(one));
            self.letters(more.unwrap_or(&lower), more.is_some());
        } else if inner && !word.contains('\'') && !known(&lower) {
            self.camel(word);
        } else if !lower.contains(['a', 'e', 'i', 'o', 'u', 'y']) && !known(&lower) {
            match squeezed(&lower) {
                Some(short) if (self.known)(&short) => self.push(Spoken::Word(short.into())),
                Some(_) | None => self.letters(&lower, false),
            }
        } else if !lower.is_empty() {
            let word = squeezed(&lower).unwrap_or(lower);
            self.push(Spoken::Word(clipped(&word).into()));
        }
    }

    /// A name in capitals: spelled, unless people say it as a word.
    fn capitals(&mut self, name: &str, plural: bool) {
        let lower = name.to_ascii_lowercase();
        let vowel = name.contains(['A', 'E', 'I', 'O', 'U', 'Y']);
        let word = tables::is_said(name)
            || (name.len() > 3 && (self.known)(&lower))
            || (name.len() > 5 && vowel);
        if word {
            let word = format!("{}{}", clipped(&lower), if plural { "s" } else { "" });
            self.push(Spoken::Word(word.into()));
        } else {
            self.letters(name, plural);
        }
    }

    /// "PowerShell" and "macOS": parts that are words are said as one word, others apart.
    fn camel(&mut self, name: &str) {
        let mut parts = Vec::new();
        let mut rest = name;
        while !rest.is_empty() {
            let (upper, _) = split_while(rest, |_, c| is_capital(c));
            let lower_follows = rest.len() > upper.len();
            // The last capital before small letters starts the next part.
            let end = if upper.len() > 1 && lower_follows {
                upper.len() - 1
            } else {
                upper.len()
                    + split_while(rest.trim_start_matches(is_capital), |_, c| !is_capital(c))
                        .0
                        .len()
            };
            let (part, after) = rest.split_at_checked(end).unwrap_or((rest, ""));
            parts.push(part);
            rest = after;
        }
        let plain = |part: &&str| {
            part.len() > 1 && !is_capitals(part) && !tables::is_spelled(&part.to_ascii_lowercase())
        };
        if parts.len() < 5 && parts.iter().all(plain) {
            let joined = parts.join("-").to_ascii_lowercase();
            return self.push(Spoken::Word(clipped(&joined).into()));
        }
        for part in parts {
            self.word(part);
        }
    }
}

/// The first [`MAX_WORD`] letters of a word.
fn clipped(word: &str) -> String {
    word.chars().take(MAX_WORD).collect()
}

/// A word whose letters were drawn out, with each such letter once: "sooo" is "so". `None` when
/// none was, or when it is one letter alone, as in "www".
fn squeezed(word: &str) -> Option<String> {
    let mut short = String::new();
    let mut rest = word;
    while let Some(c) = rest.chars().next() {
        let after = rest.trim_start_matches(c);
        let run = rest.len() - after.len();
        for _ in 0..if run > 2 { 1 } else { run } {
            short.push(c);
        }
        rest = after;
    }
    (short.len() < word.len() && short.len() > 1).then_some(short)
}

/// Whether a name is random characters: a commit, a digest, or a key.
fn is_random(name: &str) -> bool {
    let has = |test: fn(&u8) -> bool| name.as_bytes().iter().any(test);
    let digit = has(u8::is_ascii_digit);
    let bare = name.chars().filter(|c| *c != '-');
    let hex = bare.clone().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
    let mixed = digit && has(u8::is_ascii_lowercase) && has(u8::is_ascii_uppercase);
    let digits = name.bytes().filter(u8::is_ascii_digit).count() > 1;
    (hex && digits && has(u8::is_ascii_lowercase) && bare.count() >= 7)
        || (mixed && name.len() >= 20)
}
