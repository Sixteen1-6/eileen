//! The words of a transcript, as the cleanup steps read them: split at whitespace, each with its
//! punctuation before and after kept apart from its core, and with byte offsets into the text so
//! a step can delete exactly the words it means.

/// Currency signs, kept with the digits they come before ("$5", "€20").
pub(crate) const CURRENCY: [char; 5] = ['$', '\u{20ac}', '\u{a3}', '\u{a5}', '\u{20b9}'];

/// Abbreviations whose dot does not end a sentence, or may not.
pub(crate) const ABBREVIATIONS: [&str; 25] = [
    "e.g.", "i.e.", "mr.", "mrs.", "ms.", "dr.", "prof.", "st.", "vs.", "cf.", "jr.", "sr.", "lt.",
    "mt.", "gen.", "col.", "capt.", "sgt.", "rev.", "inc.", "co.", "ltd.", "ave.", "fig.", "vol.",
];

/// One word of the text: the byte it starts at, whether a line break comes before it, its
/// punctuation before, its core, and its punctuation after.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Word<'a> {
    pub(crate) start: usize,
    pub(crate) after_break: bool,
    pub(crate) lead: &'a str,
    pub(crate) core: &'a str,
    pub(crate) trail: &'a str,
}

impl Word<'_> {
    /// The byte just after the word's trailing punctuation.
    pub(crate) const fn end(&self) -> usize {
        self.start + self.lead.len() + self.core.len() + self.trail.len()
    }
}

/// The words of `text`, split at whitespace.
pub(crate) fn words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut offset = 0;
    while let Some(skip) = rest.find(|c: char| !c.is_whitespace()) {
        let after = rest.get(skip..).unwrap_or_default();
        let len = after.find(char::is_whitespace).unwrap_or(after.len());
        let token = after.get(..len).unwrap_or_default();
        let after_break = rest.get(..skip).is_some_and(|gap| gap.contains('\n'));
        out.push(split(offset + skip, after_break, token));
        offset += skip + len;
        rest = after.get(len..).unwrap_or_default();
    }
    out
}

/// A token's punctuation before, core and punctuation after. The core runs from the first to
/// the last letter, digit, currency sign or `%`, and keeps the closing dot of "a.m." and "p.m.".
fn split(start: usize, after_break: bool, token: &str) -> Word<'_> {
    let inner = |c: char| c.is_alphanumeric() || CURRENCY.contains(&c) || c == '%';
    let core_from = token.find(inner).unwrap_or(token.len());
    let core_to = token.rfind(inner).map_or(core_from, |i| {
        i + token.get(i..).and_then(|s| s.chars().next()).map_or(0, char::len_utf8)
    });
    let mut core_to = core_to.max(core_from);
    let core = token.get(core_from..core_to).unwrap_or_default();
    if ["a.m", "p.m"].iter().any(|abbr| core.eq_ignore_ascii_case(abbr))
        && token.get(core_to..).is_some_and(|rest| rest.starts_with('.'))
    {
        core_to += 1;
    }
    Word {
        start,
        after_break,
        lead: token.get(..core_from).unwrap_or_default(),
        core: token.get(core_from..core_to).unwrap_or_default(),
        trail: token.get(core_to..).unwrap_or_default(),
    }
}
