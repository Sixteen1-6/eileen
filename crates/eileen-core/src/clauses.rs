//! Cutting the brain's streamed text into clauses to speak (BUILD.md section 2.8, the TTS row,
//! and section 2.3, "Turn output"): a first clause that ends where a person first pauses, after
//! sixteen words or so at the latest, so speech starts early, then whole sentences; `pause` finds
//! where each ends. A line starting with `---` ends the
//! spoken part; inside a line, after a clause or not, `---` is spoken text. What follows a line
//! `---hud---` is for the screen, kept up to [`SCREEN_MAX`] and given out a whole line at
//! a time, so a half-written table row is never shown. `---ignore---` before that part, in
//! capitals too, is never spoken, wherever it stands: it is taken out and noted, for
//! `brain::unsure` to honour.
//!
//! The clauses, the markers and the screen part are the same however the reply is split into
//! deltas. Only a screen part past [`SCREEN_MAX`] may end a few bytes apart.

mod pause;

/// The marker that starts the part for the screen.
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
#[expect(clippy::struct_excessive_bools, reason = "independent facts about one reply")]
pub(crate) struct Cutter {
    /// Text not cut yet. It never starts with white space.
    buffer: String,
    /// `buffer` starts inside a line, after a clause cut there.
    mid_line: bool,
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
    /// Adds streamed text and returns the clauses it completed. What stands before a marker is cut
    /// first, as it is when the marker comes in a later delta.
    pub(crate) fn push(&mut self, text: &str) -> Vec<String> {
        let mut clauses = Vec::new();
        if self.finished {
            return clauses;
        }
        if !self.tail.is_empty() {
            self.keep(text);
            self.ignored |= ignore_marker(&self.tail, false).is_some();
            return clauses;
        }
        self.buffer.push_str(text);
        self.trim();
        loop {
            let spoken = self.pending().len();
            let end = spoken_end(&self.buffer, self.mid_line).filter(|at| *at < spoken);
            let marker = ignore_marker(&self.buffer, self.mid_line)
                .filter(|at| end.is_none_or(|end| *at <= end));
            if let Some(at) = marker {
                let at = self.cut(at, &mut clauses);
                self.buffer.replace_range(at..at + IGNORE_MARKER.len(), "");
                self.trim();
                self.ignored = true;
            } else if let Some(at) = end {
                let at = self.cut(at, &mut clauses);
                let tail = self.buffer.split_off(at);
                self.keep(&tail);
                self.ignored |= ignore_marker(&self.tail, false).is_some();
                return clauses;
            } else {
                self.cut(spoken, &mut clauses);
                return clauses;
            }
        }
    }

    /// Moves the clauses complete in the first `end` bytes of the buffer to `clauses`, and
    /// returns where those bytes end now.
    fn cut(&mut self, mut end: usize, clauses: &mut Vec<String>) -> usize {
        while let Some(at) =
            self.buffer.get(..end).and_then(|text| pause::next_cut(text, !self.started))
        {
            let head: String = self.buffer.drain(..at).collect();
            self.mid_line = !head.ends_with('\n');
            let clause = self.clause(&head);
            self.started |= clause.is_some();
            clauses.extend(clause);
            end -= at + self.trim();
        }
        end
    }

    /// Takes the white space off the start of the buffer and returns how much there was.
    fn trim(&mut self) -> usize {
        let space = self.buffer.len() - self.buffer.trim_start().len();
        self.mid_line &= !self.buffer.drain(..space).any(|c| c == '\n');
        space
    }

    /// `text` as a clause, if it says something. What stood around an ignore marker, such as quotes
    /// or brackets, is left out. A clause complete before the marker comes is given out as it is,
    /// since a streamed reply has spoken it by then: in "Well. * Fine. ---ignore--- * No." the
    /// first `*` stays, and the voice's text step reads no mark aloud.
    fn clause(&self, text: &str) -> Option<String> {
        let spoken = |word: &&str| !self.ignored || word.contains(|c| !AROUND.contains(&c));
        let clause = text.split_whitespace().filter(spoken).collect::<Vec<_>>().join(" ");
        says_something(&clause).then_some(clause)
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

    /// The screen part: its complete lines while the reply streams, when there are more than were
    /// given out last, and all of it at the end (`all`). `None` for a reply with no `---hud---`,
    /// and while nothing after it says something. Another `---` line before the marker, a Markdown
    /// rule, ends the speech but not the screen part after it.
    pub(crate) fn screen(&mut self, all: bool) -> Option<&str> {
        let part = screen_part(&self.tail, false)?;
        let end = if all { part.len() } else { part.rfind('\n').map_or(0, |at| at + 1) };
        if end <= self.shown && !all {
            return None;
        }
        self.shown = end;
        part.get(..end).map(str::trim).filter(|text| says_something(text))
    }

    /// The same, with none of the screen part given out.
    pub(crate) fn unshown(&self) -> Self {
        Self { shown: 0, ..self.clone() }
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
        let (text, mid_line) =
            if self.tail.is_empty() { (&self.buffer, self.mid_line) } else { (&self.tail, false) };
        if screen_part(text, mid_line).is_some() { 0 } else { held(text, IGNORE_MARKER) }
    }

    /// Whether the reply has a screen part that says something.
    pub(crate) fn has_screen(&self) -> bool {
        screen_part(&self.tail, false).is_some_and(says_something)
    }

    /// The text not cut into a clause yet, without what may become a marker.
    pub(crate) fn pending(&self) -> &str {
        self.buffer.get(..self.buffer.len() - held(&self.buffer, IGNORE_MARKER)).unwrap_or_default()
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
}

/// Whether `text` has a letter or digit. The voice is silent on anything less, such as "...", an
/// emoji or an empty code fence, and on the screen it is no answer either.
pub(crate) fn says_something(text: &str) -> bool {
    text.contains(char::is_alphanumeric)
}

/// Where the first line that starts with `marker`, after any indent, has it. With `mid_line` the
/// text starts inside a line, so its first line does not count.
fn line_with(text: &str, marker: &str, mid_line: bool) -> Option<usize> {
    let mut at = 0;
    text.split_inclusive('\n').enumerate().find_map(|(number, line)| {
        let from = line.trim_start();
        let start = at + line.len() - from.len();
        at += line.len();
        (from.starts_with(marker) && !(mid_line && number == 0)).then_some(start)
    })
}

/// Where the spoken part ends: at the first line that starts with `---`.
fn spoken_end(text: &str, mid_line: bool) -> Option<usize> {
    line_with(text, "---", mid_line)
}

/// What follows the first line that starts with `---hud---`.
fn screen_part(text: &str, mid_line: bool) -> Option<&str> {
    text.get(line_with(text, HUD_MARKER, mid_line)? + HUD_MARKER.len()..)
}

/// Where the first `---ignore---` is; none from the screen part, which may name it.
fn ignore_marker(text: &str, mid_line: bool) -> Option<usize> {
    let spoken = text.get(..line_with(text, HUD_MARKER, mid_line).unwrap_or(text.len()))?;
    spoken.to_ascii_lowercase().find(IGNORE_MARKER)
}

/// How much of the end of `text` may be the start of `marker`, in bytes. It waits for what comes
/// next, and is dropped if nothing does.
fn held(text: &str, marker: &str) -> usize {
    let text = text.to_ascii_lowercase();
    let starts = |len: &usize| marker.get(..*len).is_some_and(|start| text.ends_with(start));
    (1..marker.len()).rev().find(starts).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::{Cutter, says_something};

    /// What came of a reply given as `deltas`: every clause, whether it was ignored, and its part
    /// for the screen.
    fn outcome<'t>(deltas: impl Iterator<Item = &'t str>) -> (Vec<String>, bool, Option<String>) {
        let mut cutter = Cutter::default();
        let mut clauses = Vec::new();
        for delta in deltas {
            clauses.extend(cutter.push(delta));
            // Nineteen words, or thirty-three later on, and those that tell where the last one ends.
            let most = if clauses.is_empty() { 21 } else { 35 };
            let waiting = cutter.pending().split_whitespace().count();
            assert!(waiting <= most, "{waiting} words wait: {:?}", cutter.pending());
        }
        clauses.extend(cutter.finish());
        (clauses, cutter.ignored(), cutter.screen(true).map(str::to_owned))
    }

    /// `text` in pieces of these numbers of characters, over and over.
    fn pieces<'t>(text: &'t str, sizes: &[usize]) -> Vec<&'t str> {
        let mut sizes = sizes.iter().cycle();
        let mut out = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let size = *sizes.next().unwrap();
            let at = rest.char_indices().nth(size).map_or(rest.len(), |(at, _)| at);
            let (piece, after) = rest.split_at(at);
            out.push(piece);
            rest = after;
        }
        out
    }

    /// What replies are made of, and what could be taken for something else, between `~`.
    const PARTS: &str = " ~ ~ ~ ~ ~ ~ ~  ~\n~\n~ \n ~.~.~.~. ~?~!~,~, ~:~...~\u{2026}~-~--~---~---~ - \
        ~---ignore---~---Ignore---~---ign~ore---~---hud---~---h~ud---~`~*~\"~\u{201d}~(~)~Dr~St~p.m\
        ~U.S~J~No~Dec~Anna~Smith~It~the~in~and~a~file~done~yesterday~3~12~$5~\u{1f389}\
        ~\u{e9}t\u{e9}~\u{5df2}\u{5b8c}";

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2_000))]
        #[test]
        fn a_reply_split_anywhere_gives_the_same_clauses_and_screen(
            parts in vec(prop::sample::select(PARTS.split('~').collect::<Vec<_>>()), 0..80),
            sizes in vec(1..12_usize, 1..6),
        ) {
            let text = parts.concat();
            let whole = outcome([text.as_str()].into_iter());
            for sizes in [&sizes[..], &[1]] {
                let split = outcome(pieces(&text, sizes).into_iter());
                prop_assert_eq!(&split, &whole, "{:?} in pieces of {:?}", text, sizes);
            }
        }
    }

    /// How much must come before a clause is given out: what it cannot be told without.
    #[test]
    fn only_a_doubtful_end_waits_and_never_long() {
        for (waits, then, clause) in [
            // The space tells, as a longer number or name might follow otherwise.
            ("It is late.", " ", "It is late."),
            ("Is it late?", " ", "Is it late?"),
            ("Yes, I can,", " ", "Yes, I can,"),
            ("See main.rs.", " ", "See main.rs."),
            // One letter.
            ("It is for Anna. ", "S", "It is for Anna."),
            ("\"It is late.\" ", "S", "\"It is late.\""),
            ("On Dec. 21, 2026, ", "w", "On Dec. 21, 2026,"),
            // One word.
            ("It is 3 p.m. You", " ", "It is 3 p.m."),
            // The line is over.
            ("It is for Dr.", "\n", "It is for Dr."),
            ("It is for Dr. ", "\n", "It is for Dr."),
            ("Two eggs ", "\n", "Two eggs"),
            // A marker may be on its way.
            ("It is for Anna. ---ig", "n?", "It is for Anna."),
        ] {
            let mut cutter = Cutter::default();
            assert!(cutter.push(waits).is_empty(), "{waits:?}");
            assert_eq!(cutter.push(then), [clause], "{waits:?}");
        }
        // The sixteenth word, the seventeenth and the nineteenth.
        let seven = "Anna Bella Clara Dora Emma Fiona Greta";
        for (clause, goes_on) in [
            ("Put the file", "in the shared folder before lunch"),
            ("Move your dentist appointment", "to Friday noon or later then"),
            ("Rivers carry cold fresh water toward salty seas", "somewhere past nine hills"),
        ] {
            let mut cutter = Cutter::default();
            assert!(cutter.push(&format!("{seven} {clause} {goes_on}")).is_empty(), "{clause:?}");
            assert_eq!(cutter.push(" "), [format!("{seven} {clause}")]);
        }
        let mut cutter = Cutter::default();
        assert!(cutter.push("It is at 3 p.m. ").is_empty(), "the brain pauses there");
        assert_eq!(cutter.finish().as_deref(), Some("It is at 3 p.m."), "the end gives it out");
    }

    #[test]
    fn the_first_clause_ends_where_a_person_first_pauses() {
        let mut cutter = Cutter::default();
        assert!(cutter.push("It is a quarter past three in the afternoon").is_empty(), "not yet");
        assert_eq!(cutter.push(". Anna"), ["It is a quarter past three in the afternoon."]);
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
            "a comma does not end a short one; the rest comes at the end"
        );
    }

    /// The voice makes no sound of them, and a reply of nothing else is no answer.
    #[test]
    fn marks_go_out_only_with_words() {
        let mut cutter = Cutter::default();
        assert!(cutter.push("... \n```\n").is_empty(), "no words yet");
        assert_eq!(cutter.push("It is late. "), ["... ``` It is late."], "with them, on one line");
        assert!(cutter.push("...\n").is_empty(), "a clause of their own says nothing");
        assert_eq!(cutter.push("Good night. "), ["Good night."]);
        for text in ["\u{1f44d}", "\u{1f44d}\n", "...\n", "- - - - - - - - ", "```\n```"] {
            let mut cutter = Cutter::default();
            assert!(cutter.push(text).is_empty(), "{text:?}");
            assert_eq!(cutter.finish(), None, "{text:?}: nor at the end");
            assert_eq!(cutter.push("---hud---\n"), Vec::<String>::new());
        }
        let mut cutter = Cutter::default();
        cutter.push("---hud---\n```\n");
        assert_eq!(cutter.screen(false), None, "a code fence shows nothing yet");
        cutter.push("let x = 1;\n");
        assert_eq!(cutter.screen(false), Some("```\nlet x = 1;"), "and goes with what it holds");
        for text in ["---hud---\n```\n```\n", "---hud---\n---\n"] {
            let mut cutter = Cutter::default();
            cutter.push(text);
            assert_eq!(cutter.screen(false), None, "{text:?}");
            assert_eq!(cutter.screen(true), None, "{text:?}: nor at the end");
        }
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

    /// The harness puts an empty line after each of a turn's texts. So what comes before a tool
    /// call does not wait for the words after it, and a marker there stands at a line's start.
    #[test]
    fn an_empty_line_ends_a_text_for_what_is_spoken_and_for_the_marker_after_it() {
        let mut cutter = Cutter::default();
        assert_eq!(cutter.push("Let me check that."), Vec::<String>::new(), "it may go on");
        assert_eq!(cutter.push("\n\n"), ["Let me check that."]);
        assert_eq!(cutter.push("---hud---\n| Four |\n"), Vec::<String>::new());
        assert_eq!(cutter.screen(false), Some("| Four |"));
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
            ("Not for Dr. ---ignore--- Smith.", true, "Not for Dr. Smith."),
            ("Well. * Fine. ---ignore--- * No.", true, "Well. * Fine. No."),
            ("Not for me `---Ignore---`. Yes.", true, "Not for me Yes."),
            ("[---IGNORE---]\n!", true, ""),
            ("---ignore--- 2 + 2 = 4", true, "2 + 2 = 4"),
            // Not the marker, or on the screen.
            ("Well. - and -- too.", false, "Well. - and -- too."),
            ("Well ---ignored, `*` and ...", false, "Well ---ignored, `*` and ..."),
            ("---ign", false, ""),
            ("Hi.\n----\nMore.", false, "Hi."),
            // A rule is one only where a line starts.
            ("Hi there. --- More.", false, "Hi there. --- More."),
            ("One, two, three, --- four.\n--- Five.", false, "One, two, three, --- four."),
            ("Hi there. ---ignore--- --- More.", true, "Hi there. --- More."),
            ("Hi there.\n---ignore--- --- More.", true, "Hi there."),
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

    /// BUILD.md section 2.3: the screen part starts after a line `---hud---`, so a reply may name
    /// the marker inside a line and have it read.
    #[test]
    fn a_screen_marker_counts_only_as_a_line() {
        let words = |text: &str| {
            let words = text.split_whitespace().filter(|word| says_something(word));
            words.map(str::to_owned).collect::<Vec<_>>()
        };
        for reply in [
            "Use `---hud---` to mark the screen part. Then more.",
            "Here it is:\n```\nfoo ---hud--- bar\n```\nDone.",
            "Here it is. ---hud---\n| a |\n",
        ] {
            for size in [1, 5, 100] {
                let (clauses, ignored, screen) = outcome(pieces(reply, &[size]).into_iter());
                assert_eq!(screen, None, "{reply:?} in pieces of {size}");
                assert!(!ignored);
                assert_eq!(words(&clauses.join(" ")), words(reply));
            }
        }
        let cut_off = |text: &[&str]| vec!["Hi.".to_owned(), text.join(" ")];
        for (reply, expected) in [
            // After a Markdown rule too.
            ("Hi.\n---\nUse ---hud--- here.\n", (vec!["Hi.".to_owned()], false, None)),
            // A reply cut off inside the ignore marker was being ignored.
            ("Hi. ---hud--- ---ign", (cut_off(&["---hud---"]), true, None)),
        ] {
            for size in [1, 5, 100] {
                assert_eq!(outcome(pieces(reply, &[size]).into_iter()), expected, "{reply:?}");
            }
        }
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
        assert_eq!(cutter.screen(false), None, "with nothing new to give out");
        let mut told = Cutter::default();
        assert!(told.push("---hud---\n# Rivers\n").is_empty(), "nothing to speak");
        assert_eq!(told.screen(false), Some("# Rivers"));
        assert_eq!(told.screen(true), Some("# Rivers"), "all of it, given out before or not");
        let mut ruled = Cutter::default();
        assert_eq!(ruled.push("Hi there.\n---\nMore.\n---hud---\n| a |\n"), ["Hi there."]);
        assert_eq!(ruled.screen(false), Some("| a |"), "a rule before the marker keeps it");
        assert_eq!(ruled.finish(), None);
        assert_eq!(ruled.push("---hud---\nlate\n"), Vec::<String>::new(), "after the end");
        assert_eq!(ruled.screen(true), Some("| a |"), "nothing comes after the end");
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
