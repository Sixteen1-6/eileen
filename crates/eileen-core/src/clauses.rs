//! Cutting the brain's streamed text into clauses to speak (BUILD.md section 2.8, the TTS row,
//! and section 2.3, "Turn output"): a first clause of three to six words, so speech starts
//! early, then whole clauses. A line starting with `---` ends the spoken part. What follows
//! `---hud---` is for the screen, kept up to [`SCREEN_MAX`] and given out a whole line at a
//! time, so a half-written table row is never shown. `---ignore---` before that part, in capitals
//! too, is never spoken, wherever it stands: it is taken out and noted, for `brain::unsure` to
//! honour.

/// Words after which the first clause is cut even with no punctuation.
const FIRST_MAX_WORDS: usize = 6;
/// Words a first clause needs before a comma may end it.
const FIRST_MIN_WORDS: usize = 3;
/// Words a later clause needs before a comma may end it.
const LATER_COMMA_WORDS: usize = 6;
/// Words after which a later clause is cut even with no punctuation.
const LATER_MAX_WORDS: usize = 30;
/// The most text held back waiting for a boundary, in bytes; past it the text is cut anyway.
const MAX_BUFFER: usize = 4_096;
/// The marker line that starts the part for the screen.
const HUD_MARKER: &str = "---hud---";
/// The answer that says the utterance was not for Eileen. It is never spoken itself.
const IGNORE_MARKER: &str = "---ignore---";
/// What the brain may put around the ignore marker, and is not spoken once that is taken out.
const AROUND: [char; 10] =
    ['`', '*', '_', '.', '"', '\'', '\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}'];
/// The most of the marker and the screen part kept, in bytes: more than the HUD's panel takes
/// once escaped, so the panel's own cut marks a longer one.
const SCREEN_MAX: usize = 64 * 1024;

/// Streamed text in, clauses out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Cutter {
    buffer: String,
    /// A clause has been cut already.
    started: bool,
    /// `---ignore---` came before the screen part.
    ignored: bool,
    /// From the `---` line on, once one ended the spoken part: the marker and what follows it.
    tail: String,
    /// How much of the screen part was given out already, in bytes.
    shown: usize,
    /// The reply ended: text pushed after it is dropped.
    finished: bool,
}

impl Cutter {
    /// Adds streamed text and returns the clauses it completed.
    pub(crate) fn push(&mut self, text: &str) -> Vec<String> {
        if self.finished {
            return Vec::new();
        }
        if !self.tail.is_empty() {
            self.keep(text);
            self.ignored |= ignore_marker(&self.tail).is_some();
            return Vec::new();
        }
        self.buffer.push_str(text);
        while let Some(at) = ignore_marker(&self.buffer) {
            self.ignored = true;
            self.buffer.replace_range(at..at + IGNORE_MARKER.len(), "");
        }
        if let Some(at) = line_with(&self.buffer, "---").filter(|at| *at < self.pending().len()) {
            let tail = self.buffer.split_off(at);
            self.keep(&tail);
        }
        let mut clauses = Vec::new();
        while let Some(at) = self.next_cut() {
            let Some((head, rest)) = self.buffer.split_at_checked(at) else { break };
            let clause = self.clause(head);
            let keep_from = self.buffer.len() - rest.trim_start().len();
            self.buffer.replace_range(..keep_from, "");
            self.started |= clause.is_some();
            clauses.extend(clause);
        }
        clauses
    }

    /// `text` as a clause, if it says something: what stood around an ignore marker, such as
    /// quotes or brackets, does not.
    fn clause(&self, text: &str) -> Option<String> {
        let spoken = |word: &&str| !self.ignored || word.contains(|c| !AROUND.contains(&c));
        let clause = text.split_whitespace().filter(spoken).collect::<Vec<_>>().join(" ");
        clause.contains(|c: char| !self.ignored || c.is_alphanumeric()).then_some(clause)
    }

    /// The text left at the end of the turn, as a last clause. A reply cut off inside
    /// `---ignore---`, past the dashes every marker starts with, was being ignored.
    pub(crate) fn finish(&mut self) -> Option<String> {
        self.ignored |= self.held_back() > "---".len();
        let rest = self.clause(self.pending());
        self.buffer.clear();
        self.finished = true;
        rest
    }

    /// The screen part when it changed since it was last given out: its complete lines while
    /// the reply streams, and all of it at the end (`all`). `None` for a reply with no
    /// `---hud---` line. Another `---` line before the marker, a Markdown rule, ends the speech
    /// but not the screen part after it.
    pub(crate) fn screen(&mut self, all: bool) -> Option<&str> {
        let part = screen_part(&self.tail)?;
        let end = if all { part.len() } else { part.rfind('\n').map_or(0, |at| at + 1) };
        if end <= self.shown {
            return None;
        }
        self.shown = end;
        let text = part.get(..end)?.trim();
        (!text.is_empty()).then_some(text)
    }

    /// Whether `---ignore---` came before the screen part.
    pub(crate) const fn ignored(&self) -> bool {
        self.ignored
    }

    /// Whether the text so far ends in what may still become `---ignore---`.
    pub(crate) fn may_be_ignored(&self) -> bool {
        self.held_back() > 0
    }

    /// How much of the end of the reply may be the start of `---ignore---`, in bytes: none in
    /// the screen part. After a Markdown rule the reply goes on in the tail.
    fn held_back(&self) -> usize {
        let text = if self.tail.is_empty() { &self.buffer } else { &self.tail };
        if screen_part(text).is_some() { 0 } else { held(text) }
    }

    /// Whether the reply has a screen part that says something.
    pub(crate) fn has_screen(&self) -> bool {
        screen_part(&self.tail).is_some_and(|part| part.contains(char::is_alphanumeric))
    }

    /// The text not cut into a clause yet, without what may become a marker.
    pub(crate) fn pending(&self) -> &str {
        self.buffer.get(..self.buffer.len() - held(&self.buffer)).unwrap_or_default()
    }

    /// The words not given out: the pending text, and what follows a Markdown rule.
    pub(crate) fn pending_words(&self) -> usize {
        self.pending().split_whitespace().count() + self.tail.split_whitespace().count()
    }

    /// Adds text after the marker, up to [`SCREEN_MAX`] and on a character boundary.
    fn keep(&mut self, text: &str) {
        let room = SCREEN_MAX.saturating_sub(self.tail.len());
        let mut end = text.len().min(room);
        while !text.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        self.tail.push_str(text.get(..end).unwrap_or_default());
    }

    /// Where the next clause ends, if one is complete. The first one needs a letter or digit, or
    /// its most words: punctuation alone, such as a quote or code fence, may open the ignore
    /// marker, and is no answer then.
    fn next_cut(&self) -> Option<usize> {
        let text = self.pending();
        let (comma_words, max_words) = if self.started {
            (LATER_COMMA_WORDS, LATER_MAX_WORDS)
        } else {
            (FIRST_MIN_WORDS, FIRST_MAX_WORDS)
        };
        let mut words = 0_usize;
        let mut in_word = false;
        let mut says = self.started;
        let mut chars = text.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let following = chars.peek().map(|(_, n)| *n);
            if c.is_whitespace() {
                if in_word {
                    words += 1;
                    in_word = false;
                    if words >= max_words {
                        return Some(at);
                    }
                }
                if c == '\n' && says {
                    return Some(at + 1);
                }
                continue;
            }
            in_word = true;
            says |= c.is_alphanumeric();
            let may_end = says && following.is_some_and(char::is_whitespace);
            let end = at + c.len_utf8();
            if may_end && matches!(c, '.' | '!' | '?' | ';' | ':') {
                return Some(end);
            }
            if may_end && c == ',' && words + 1 >= comma_words {
                return Some(end);
            }
        }
        (text.len() > MAX_BUFFER).then_some(text.len())
    }
}

/// Where the first line that starts with `marker`, after any indent, has it.
fn line_with(text: &str, marker: &str) -> Option<usize> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let from = line.trim_start();
        if from.starts_with(marker) {
            return Some(at + line.len() - from.len());
        }
        at += line.len();
    }
    None
}

/// What follows the first line that starts with `---hud---`.
fn screen_part(text: &str) -> Option<&str> {
    text.get(line_with(text, HUD_MARKER)? + HUD_MARKER.len()..)
}

/// Where the first `---ignore---` is; none from the screen part, which may name it.
fn ignore_marker(text: &str) -> Option<usize> {
    let spoken = text.get(..line_with(text, HUD_MARKER).unwrap_or(text.len()))?;
    spoken.to_ascii_lowercase().find(IGNORE_MARKER)
}

/// How much of the end of `text` may be the start of `---ignore---`, or of another marker, in
/// bytes. It waits for what comes next, and is dropped if nothing does.
fn held(text: &str) -> usize {
    let text = text.to_ascii_lowercase();
    let starts = |len: &usize| IGNORE_MARKER.get(..*len).is_some_and(|start| text.ends_with(start));
    (1..IGNORE_MARKER.len()).rev().find(starts).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::Cutter;

    #[test]
    fn the_first_clause_is_three_to_six_words() {
        let mut cutter = Cutter::default();
        assert_eq!(
            cutter.push("It is a quarter past three in the afternoon"),
            ["It is a quarter past three"],
            "cut after six words with no punctuation"
        );
        let mut cutter = Cutter::default();
        assert_eq!(
            cutter.push("Yes, I can, "),
            ["Yes, I can,"],
            "a comma ends it from three words"
        );
        let mut cutter = Cutter::default();
        assert_eq!(cutter.push("Sure. And"), ["Sure."], "a full stop ends it at once");
    }

    #[test]
    fn later_clauses_end_at_punctuation_or_a_newline() {
        let mut cutter = Cutter::default();
        let mut clauses = cutter.push("Hello there. The ");
        clauses.extend(cutter.push("render is at half, and it should finish soon. Then"));
        clauses.extend(cutter.finish());
        assert_eq!(
            clauses,
            ["Hello there.", "The render is at half, and it should finish soon.", "Then"],
            "a short comma clause stays whole; the rest comes at the end"
        );
    }

    /// A marker may follow them, and then they are no answer. With no marker nothing is lost.
    #[test]
    fn punctuation_before_the_first_words_waits_for_them() {
        let mut cutter = Cutter::default();
        assert!(cutter.push("... \n```\n").is_empty(), "no words yet");
        assert_eq!(cutter.push("It is late. "), ["... ``` It is late."], "with them, on one line");
        assert_eq!(cutter.push("...\n"), ["..."], "between words nothing waits");
        for text in ["\u{1f44d}", "\u{1f44d}\n", "...\n"] {
            let mut cutter = Cutter::default();
            assert!(cutter.push(text).is_empty(), "{text:?}");
            assert_eq!(cutter.finish().as_deref(), Some(text.trim()), "given out at the end");
        }
        let mut cutter = Cutter::default();
        assert_eq!(cutter.push("- - - - - - - "), ["- - - - - -"], "six at most");
    }

    #[test]
    fn deltas_split_anywhere_give_the_same_clauses() {
        let text = "First of all, thanks. Second: the job is done.\nThird line here";
        let mut whole = Cutter::default();
        let mut expected = whole.push(text);
        expected.extend(whole.finish());
        let mut pieces = Cutter::default();
        let mut got = Vec::new();
        for c in text.chars() {
            got.extend(pieces.push(&c.to_string()));
        }
        got.extend(pieces.finish());
        assert_eq!(got, expected, "one character at a time");
    }

    #[test]
    fn a_marker_line_ends_the_spoken_part() {
        let mut cutter = Cutter::default();
        let mut clauses = cutter.push("Here it is.\n--");
        clauses.extend(cutter.push("-hud---\n# Table"));
        clauses.extend(cutter.push(" more"));
        clauses.extend(cutter.finish());
        assert_eq!(clauses, ["Here it is."], "nothing after the marker is spoken");
        let mut ignored = Cutter::default();
        assert!(ignored.push("---ignore---").is_empty(), "an ignore answer says nothing");
        assert_eq!(ignored.finish(), None, "nothing at the end either");
        assert_eq!(ignored.screen(true), None, "and nothing for the screen");
    }

    #[test]
    fn the_ignore_marker_is_taken_out_and_noted_wherever_it_stands() {
        for (text, ignored, spoken) in [
            ("---ignore---", true, ""),
            (" \n  ---ignore--- .\n", true, ""),
            ("Not for me.\n---ignore---\nYes.", true, "Not for me. Yes."),
            ("Not for me ---ignore---", true, "Not for me"),
            ("---ignore--- Not for me.", true, "Not for me."),
            ("Hmm\u{2026} ---ignore---", true, "Hmm\u{2026}"),
            ("I write ---ignore--- and no more.", true, "I write and no more."),
            ("I write ---ignore--- ---ignore--- twice.", true, "I write twice."),
            ("Hi there.\n---\n---ignore---", true, "Hi there."),
            ("Hi there.\n---\nMore, ---ignore--- too.\n---hud---\n", true, "Hi there."),
            // What is left around it.
            ("`---ignore---`", true, ""),
            ("**---ignore---**.\n", true, ""),
            ("\u{201c}---ignore---.\u{201d}", true, ""),
            ("Not for me `---ignore---`. Yes.", true, "Not for me Yes."),
            ("Not for me `---Ignore---`. Yes.", true, "Not for me Yes."),
            ("[---IGNORE---]\n!", true, ""),
            ("---ignore--- 2 + 2 = 4", true, "2 + 2 = 4"),
            // Not the marker, or on the screen.
            ("Well. - and -- too.", false, "Well. - and -- too."),
            ("Well ---ignored, `*` and ...", false, "Well ---ignored, `*` and ..."),
            ("---ign", false, ""),
            ("Hi.\n----\nMore.", false, "Hi."),
            ("---hud---\n---ignore---\n", false, ""),
            ("Hi.\n---\n ---hud---\n---ignore---\n", false, "Hi."),
        ] {
            for split in [false, true] {
                let mut cutter = Cutter::default();
                let mut clauses = Vec::new();
                if split {
                    for c in text.chars() {
                        clauses.extend(cutter.push(&c.to_string()));
                    }
                } else {
                    clauses.extend(cutter.push(text));
                }
                assert_eq!(cutter.ignored(), ignored, "{text:?} {split}: at once");
                clauses.extend(cutter.finish());
                assert_eq!(clauses.join(" "), spoken, "{text:?} {split}");
            }
        }
    }

    #[test]
    fn an_indented_marker_line_counts() {
        let mut cutter = Cutter::default();
        assert_eq!(
            cutter.push("They feed rivers.\n  ---hud---\n# Streams\n"),
            ["They feed rivers."]
        );
        assert!(cutter.has_screen());
        assert_eq!(cutter.screen(false), Some("# Streams"));
    }

    #[test]
    fn the_screen_part_comes_a_whole_line_at_a_time_and_the_rest_at_the_end() {
        let mut cutter = Cutter::default();
        assert_eq!(cutter.push("Here it is.\n---h"), ["Here it is."]);
        assert_eq!(cutter.screen(false), None, "the marker is not complete yet");
        assert!(cutter.push("ud---\n| River | Length |\n| Ni").is_empty(), "nothing to speak");
        assert_eq!(cutter.screen(false), Some("| River | Length |"), "the first whole line");
        assert_eq!(cutter.screen(false), None, "given out once");
        assert_eq!(cutter.push("le | 6,650 km |"), Vec::<String>::new());
        assert_eq!(cutter.screen(false), None, "a half row waits");
        assert_eq!(cutter.finish(), None, "the spoken part ended at the marker");
        assert_eq!(
            cutter.screen(true),
            Some("| River | Length |\n| Nile | 6,650 km |"),
            "all of it at the end"
        );
        assert_eq!(cutter.screen(true), None, "and only once");
        let mut ruled = Cutter::default();
        assert_eq!(ruled.push("Hi there.\n---\nMore.\n---hud---\n| a |\n"), ["Hi there."]);
        assert_eq!(ruled.screen(false), Some("| a |"), "a rule before the marker keeps it");
        assert_eq!(ruled.finish(), None);
        assert_eq!(ruled.push("---hud---\nlate\n"), Vec::<String>::new(), "after the end");
        assert_eq!(ruled.screen(true), None, "nothing comes after the end");
    }

    #[test]
    fn the_screen_part_is_kept_to_its_maximum_on_a_character_boundary() {
        let mut cutter = Cutter::default();
        assert_eq!(cutter.push("Done.\n---hud---\nx"), ["Done."]);
        // One byte is left over, too few for another two-byte character.
        for _ in 0..super::SCREEN_MAX {
            cutter.push("é");
        }
        let shown = cutter.screen(true).map(str::len);
        assert_eq!(
            shown,
            Some(super::SCREEN_MAX - super::HUD_MARKER.len() - 2),
            "the marker, its newline, the x and whole characters fill all but one byte"
        );
    }
}
