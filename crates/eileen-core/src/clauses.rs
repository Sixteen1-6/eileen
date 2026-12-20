//! Cutting the brain's streamed text into clauses to speak (BUILD.md section 2.8, the TTS row,
//! and section 2.3, "Turn output"): a first clause of three to six words, so speech starts
//! early, then whole clauses. A line starting with `---` (`---hud---`, `---ignore---`) ends the
//! spoken part. What follows `---hud---` is for the screen, kept up to [`SCREEN_MAX`] and given
//! out a whole line at a time, so a half-written table row is never shown.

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
/// The answer that says the utterance was not for Eileen: nothing of it is shown.
const IGNORE_MARKER: &str = "---ignore---";
/// The most of the marker and the screen part kept, in bytes: more than the HUD's panel takes
/// once escaped, so the panel's own cut marks a longer one.
const SCREEN_MAX: usize = 64 * 1024;

/// Streamed text in, clauses out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Cutter {
    buffer: String,
    /// A clause has been cut already.
    started: bool,
    /// A `---` line ended the spoken part.
    ended: bool,
    /// From the `---` line on: the marker and what follows it.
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
        if self.ended {
            self.keep(text);
            return Vec::new();
        }
        self.buffer.push_str(text);
        if let Some(at) = marker(&self.buffer) {
            let tail = self.buffer.split_off(at);
            self.ended = true;
            self.keep(&tail);
        }
        let mut clauses = Vec::new();
        while let Some(at) = self.next_cut() {
            let Some((head, rest)) = self.buffer.split_at_checked(at) else { break };
            let clause = head.trim().to_owned();
            let keep_from = self.buffer.len() - rest.trim_start().len();
            self.buffer.replace_range(..keep_from, "");
            if !clause.is_empty() {
                self.started = true;
                clauses.push(clause);
            }
        }
        clauses
    }

    /// The text left at the end of the turn, as a last clause.
    pub(crate) fn finish(&mut self) -> Option<String> {
        let held = self.held_marker().unwrap_or(self.buffer.len());
        let rest = self.buffer.get(..held).unwrap_or_default().trim().to_owned();
        self.buffer.clear();
        self.ended = true;
        self.finished = true;
        (!rest.is_empty()).then_some(rest)
    }

    /// The screen part when it changed since it was last given out: its complete lines while
    /// the reply streams, and all of it at the end (`all`). `None` for a reply with no
    /// `---hud---` line or one that answered `---ignore---`. Another `---` line before the
    /// marker, a Markdown rule, ends the speech but not the screen part after it.
    pub(crate) fn screen(&mut self, all: bool) -> Option<&str> {
        if self.tail.starts_with(IGNORE_MARKER) {
            return None;
        }
        let at = if self.tail.starts_with(HUD_MARKER) {
            0
        } else {
            self.tail.find(&format!("\n{HUD_MARKER}"))?.saturating_add(1)
        };
        let part = self.tail.get(at..)?.strip_prefix(HUD_MARKER)?;
        let end = if all { part.len() } else { part.rfind('\n').map_or(0, |at| at + 1) };
        if end <= self.shown {
            return None;
        }
        self.shown = end;
        let text = part.get(..end)?.trim();
        (!text.is_empty()).then_some(text)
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

    /// Where the next clause ends, if one is complete.
    fn next_cut(&self) -> Option<usize> {
        let limit = self.held_marker().unwrap_or(self.buffer.len());
        let text = self.buffer.get(..limit)?;
        let (comma_words, max_words) = if self.started {
            (LATER_COMMA_WORDS, LATER_MAX_WORDS)
        } else {
            (FIRST_MIN_WORDS, FIRST_MAX_WORDS)
        };
        let mut words = 0_usize;
        let mut in_word = false;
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
                if c == '\n' {
                    return Some(at + 1);
                }
                continue;
            }
            in_word = true;
            let followed_by_space = following.is_some_and(char::is_whitespace);
            let end = at + c.len_utf8();
            if followed_by_space && matches!(c, '.' | '!' | '?' | ';' | ':') {
                return Some(end);
            }
            if followed_by_space && c == ',' && words + 1 >= comma_words {
                return Some(end);
            }
        }
        (text.len() > MAX_BUFFER).then_some(limit)
    }

    /// Where a possible `---` marker starts in the held text: a line that begins with `-`
    /// waits until it is clearly not a marker.
    fn held_marker(&self) -> Option<usize> {
        let line_start = self.buffer.rfind('\n').map_or(0, |at| at + 1);
        let line = self.buffer.get(line_start..)?;
        (line.starts_with('-') && line.len() < 3).then_some(line_start)
    }
}

/// Where a line starting with `---` begins.
fn marker(text: &str) -> Option<usize> {
    if text.starts_with("---") {
        return Some(0);
    }
    text.find("\n---").map(|at| at + 1)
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
        let mut other = Cutter::default();
        assert_eq!(
            other.push("---ignore---\nNot for me.\n---hud---\nNor this.\n"),
            Vec::<String>::new()
        );
        assert_eq!(other.screen(true), None, "an answer not for Eileen shows nothing");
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
