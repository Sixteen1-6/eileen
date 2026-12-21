//! The characters of a clause made plain: Markdown's marks, emoji, control and invisible
//! characters go, accents are folded, and symbols that are words are written as words. What is
//! left is ASCII, plus the few marks and symbols the rest of the front end reads.

/// The most text read from one clause, in bytes: the most the core's clause cutter holds
/// (`eileen-core`'s `clauses`). What is over is not spoken.
pub(super) const MAX_TEXT: usize = 4_096;

/// Marks that already end or break a line, so a line's end adds none.
const PAUSES: [char; 8] = ['.', ',', ';', ':', '!', '?', '\u{2026}', '\u{2014}'];

/// `text` as plain characters on one line.
pub(super) fn clean(text: &str) -> String {
    let text = unlink(clip(text));
    let mut plain = String::with_capacity(text.len());
    for line in text.lines().map(body).filter(|line| !line.is_empty()) {
        let said = plain.trim_end();
        if !said.is_empty() {
            let ended = said.ends_with(PAUSES);
            plain.push_str(if ended { " " } else { ". " });
        }
        flatten(line, &mut plain);
    }
    plain
}

/// The first [`MAX_TEXT`] bytes, cut at a character.
fn clip(text: &str) -> &str {
    let end = (0..=MAX_TEXT.min(text.len())).rev().find(|&end| text.is_char_boundary(end));
    end.and_then(|end| text.get(..end)).unwrap_or_default()
}

/// Markdown links and images as their labels: `[docs](https://...)` is "docs".
fn unlink(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('[') {
        // The nearest bracket ends the label and the nearest one ends the target, so a run of
        // brackets is read once and not again from each of them.
        let label = after.split_once(['[', ']']).filter(|(_, tail)| tail.starts_with('('));
        let link = label.and_then(|(label, tail)| {
            let (_, tail) = tail.strip_prefix('(')?.split_once(['(', ')', '\n'])?;
            Some((label, tail))
        });
        if let Some((label, tail)) = link {
            out.push_str(before.strip_suffix('!').unwrap_or(before));
            out.push_str(label);
            rest = tail;
        } else {
            out.push_str(before);
            out.push('[');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// A line without the Markdown that opens it: quote marks, heading marks, bullets and check
/// boxes. A rule, a code fence or a table's divider is nothing.
fn body(line: &str) -> &str {
    let mut rest = line.trim();
    if rest.chars().all(|c| "-=*_`|:#~+ ".contains(c)) {
        return "";
    }
    loop {
        let before = rest.len();
        for mark in ["> ", "- ", "* ", "+ ", "\u{2022}", "[ ] ", "[x] "] {
            rest = rest.strip_prefix(mark).unwrap_or(rest).trim_start();
        }
        let heading = rest.trim_start_matches('#');
        if heading.starts_with(' ') {
            rest = heading.trim_start();
        }
        if rest.len() == before {
            return rest;
        }
    }
}

/// Writes one line's characters to `out`, each kept, dropped or replaced.
fn flatten(line: &str, out: &mut String) {
    let mut previous = ' ';
    let mut chars = line.chars();
    while let Some(c) = chars.next().map(narrow) {
        let next = chars.clone().next().unwrap_or(' ');
        let word = previous.is_ascii_alphanumeric();
        let digits = previous.is_ascii_digit() && next.is_ascii_digit();
        match c {
            '.' if next == '.' => {
                chars = skip(chars.as_str(), '.');
                out.push_str("\u{2026} ");
            }
            '-' if next == '-' && word => {
                chars = skip(chars.as_str(), '-');
                out.push_str(" \u{2014} ");
            }
            '-' | '=' if next == '>' => {
                chars.next();
                out.push_str(" to ");
            }
            '(' if word && chars.as_str().starts_with("s)") => {
                chars = skip(skip(chars.as_str(), 's').as_str(), ')');
                out.push('s');
            }
            '*' if !digits => {}
            '_' if !(word && next.is_ascii_alphanumeric()) => {}
            '~' if next == '~' || previous == '~' => {}
            '`' => {}
            '|' => out.push_str(", "),
            '<' if next.is_ascii_alphabetic() || next == '/' => out.push(' '),
            '>' if (word || "/\"".contains(previous)) && !next.is_ascii_digit() => out.push(' '),
            '\u{2013}' | '\u{2012}' if joins_numbers(out, chars.as_str()) => out.push_str(" to "),
            '\u{2012}'..='\u{2015}' => out.push_str(" \u{2014} "),
            '\u{d7}' if digits => out.push('x'),
            '\u{bd}' | '\u{bc}' | '\u{be}' => {
                out.push_str(if previous.is_ascii_digit() { " and " } else { " " });
                out.push_str(fraction(c));
            }
            _ if c.is_ascii_graphic() => out.push(c),
            _ if c.is_whitespace() => out.push(' '),
            _ => match symbol(c).or_else(|| folded(c)) {
                Some(said) => out.push_str(said),
                None if invisible(c) => {}
                None => out.push(' '),
            },
        }
        previous = c;
    }
}

/// A full-width character as the ASCII one it widens, and a digit below the line as a digit.
fn narrow(c: char) -> char {
    if let Some(digit) = u32::from(c).checked_sub(0x2080).filter(|digit| *digit < 10) {
        return char::from_digit(digit, 10).unwrap_or(c);
    }
    let ascii = u32::from(c).checked_sub(0xfee0).filter(|code| (0x21..=0x7e).contains(code));
    ascii.and_then(char::from_u32).unwrap_or(c)
}

/// `chars` after a run of `c`.
fn skip(chars: &str, c: char) -> std::str::Chars<'_> {
    chars.trim_start_matches(c).chars()
}

/// Whether a dash stands between two numbers, with or without spaces around it: a range.
fn joins_numbers(before: &str, after: &str) -> bool {
    before.trim_end().ends_with(|c: char| c.is_ascii_digit())
        && after.trim_start().starts_with(|c: char| c.is_ascii_digit())
}

/// A written fraction in digits, for the number rules.
const fn fraction(c: char) -> &'static str {
    match c {
        '\u{bc}' => "1/4 ",
        '\u{be}' => "3/4 ",
        _ => "1/2 ",
    }
}

/// Characters that take no space and make no sound: controls, joiners, direction marks,
/// variation selectors and accents written on their own.
const fn invisible(c: char) -> bool {
    matches!(c,
        '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{ad}' | '\u{300}'..='\u{36f}'
        | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{2122}' | '\u{a9}' | '\u{ae}')
}

/// A symbol as the words it is read as, or as the character the number rules know.
fn symbol(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{2018}' | '\u{2019}' | '\u{2bc}' | '\u{b4}' | '\u{2032}' => "'",
        '\u{201c}'..='\u{201e}' | '\u{ab}' | '\u{bb}' | '\u{2033}' => "\"",
        '\u{2010}' | '\u{2011}' | '\u{2212}' => "-",
        '\u{2026}' => "\u{2026} ",
        '\u{2022}' => ", ",
        '\u{b0}' => "\u{b0}",
        '\u{b5}' | '\u{3bc}' => "\u{b5}",
        '\u{20ac}' => "\u{20ac}",
        '\u{a3}' => "\u{a3}",
        '\u{a5}' => "\u{a5}",
        '\u{20b9}' => "\u{20b9}",
        '\u{a2}' => " cents ",
        '\u{d7}' => " times ",
        '\u{f7}' => " divided by ",
        '\u{b1}' => " plus or minus ",
        '\u{2264}' => " less than or equal to ",
        '\u{2265}' => " greater than or equal to ",
        '\u{2260}' => " not equal to ",
        '\u{2248}' => " about ",
        '\u{2192}' | '\u{21d2}' => " to ",
        '\u{221e}' => " infinity ",
        '\u{a7}' => " section ",
        '\u{2116}' => " number ",
        '\u{b2}' => " squared ",
        '\u{b3}' => " cubed ",
        _ => return greek(c),
    })
}

/// A Greek letter's name, as formulas use them one at a time.
fn greek(c: char) -> Option<&'static str> {
    const NAMES: [&str; 25] = [
        " alpha ",
        " beta ",
        " gamma ",
        " delta ",
        " epsilon ",
        " zeta ",
        " eta ",
        " theta ",
        " iota ",
        " kappa ",
        " lambda ",
        " mu ",
        " nu ",
        " xi ",
        " omicron ",
        " pi ",
        " rho ",
        " sigma ",
        " sigma ",
        " tau ",
        " upsilon ",
        " phi ",
        " chi ",
        " psi ",
        " omega ",
    ];
    let first = if c >= '\u{3b1}' { '\u{3b1}' } else { '\u{391}' };
    let index = u32::from(c).checked_sub(u32::from(first))?;
    NAMES.get(usize::try_from(index).ok()?).copied()
}

/// A Latin letter without its accent.
const fn folded(c: char) -> Option<&'static str> {
    Some(match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' => "a",
        'À'..='Å' | 'Ā' | 'Ă' | 'Ą' => "A",
        'æ' => "ae",
        'Æ' => "Ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => "C",
        'ď' | 'đ' | 'ð' => "d",
        'Ď' | 'Đ' | 'Ð' => "D",
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'È'..='Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => "E",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => "G",
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'Ì'..='Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => "I",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' | 'Ł' => "L",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'Ñ' | 'Ń' | 'Ņ' | 'Ň' => "N",
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'Ò'..='Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => "O",
        'œ' => "oe",
        'Œ' => "Oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'Ŕ' | 'Ŗ' | 'Ř' => "R",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'Ś' | 'Ŝ' | 'Ş' | 'Š' | 'Ș' => "S",
        'ß' => "ss",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'Ţ' | 'Ť' | 'Ŧ' | 'Ț' => "T",
        'þ' => "th",
        'Þ' => "Th",
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'Ù'..='Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => "U",
        'ý' | 'ÿ' => "y",
        'Ý' | 'Ÿ' => "Y",
        'ź' | 'ż' | 'ž' => "z",
        'Ź' | 'Ż' | 'Ž' => "Z",
        _ => return None,
    })
}
