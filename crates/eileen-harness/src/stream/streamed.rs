//! The whole text of a brain's turn, out of the two forms in which the CLI writes it (BUILD.md
//! section 2.3, "Turn output"): word by word in partial messages, so that Eileen can speak at once,
//! and each block again in an `assistant` line as soon as the model has finished it ("Stream
//! responses in real time" in the Agent SDK's documentation, read 2026-12-25).
//!
//! The words alone do not say where a text ends. "Let me check that." would wait for what the model
//! says after its tool call and then run into it, and a marker for the screen there would not stand
//! at the start of its line, so she would read a table aloud. And an answer that comes without
//! streaming, as it can when the CLI asks again after a damaged stream, has no such words. So
//! [`Streamed`] compares the two forms and adds what the first leaves out.
//!
//! A `content_block_stop` could not say that a text is complete: the CLI writes one for a block
//! that was cut off too. The comparison is by content, since the lines of one message need not
//! share an id behind a gateway. The CLI can also change a block after it streamed, by a
//! `MessageDisplay` hook or to take its memory tags out. A brain's session has neither, and such a
//! block would be told twice. So would one that takes the place of an earlier message, which the
//! Agent SDK's types allow for (`supersedes`).

use eileen_contracts::ids::Untrusted;

use super::{Block, Line, MAX_LINE_BYTES};

/// What comes after a text: an empty line. No sentence goes on past it, a marker after it stands at
/// the start of a line, and what follows a table is no row of it.
const END: &str = "\n\n";

/// The words that came one by one of a text whose whole form has yet to come.
#[derive(Debug, Default)]
pub(crate) struct Streamed(String);

impl Streamed {
    /// What `line` adds to the turn's text besides words of its own ([`Line::TextDelta`]): the end
    /// of a text, after what is missing of it, or after another one when the CLI had to ask again
    /// and the model gave another answer.
    pub(crate) fn completed_by(&mut self, line: &Line) -> Option<Untrusted<String>> {
        let added = match line {
            Line::TextDelta(words) => {
                self.keep(words.get());
                return None;
            }
            // The one before it broke off. This one starts the answer over or goes on with it, and
            // nothing says which, so no word of the two is joined.
            Line::MessageStart => {
                let broke_off = std::mem::take(&mut self.0);
                if broke_off.trim().is_empty() { String::new() } else { END.to_owned() }
            }
            Line::Assistant(blocks) => blocks.iter().map(|block| self.whole(block)).collect(),
            Line::Init(_)
            | Line::CallFailed(_)
            | Line::ToolResults(_)
            | Line::Partial
            | Line::PartialEnd
            | Line::RateLimit(_)
            | Line::HookStarted(_)
            | Line::HookResponse(..)
            | Line::PermissionDenied(_)
            | Line::ApiRetry(_)
            | Line::Compacted(_)
            | Line::Result(_)
            | Line::Control(_)
            | Line::Unknown { .. }
            | Line::Malformed { .. } => return None,
        };
        (!added.is_empty()).then(|| Untrusted::new(added))
    }

    /// Keeps `words` to compare. No line has room for the whole form of a text that is longer than
    /// one, so there is nothing to compare such a text with.
    fn keep(&mut self, words: &str) {
        if self.0.len().saturating_add(words.len()) <= MAX_LINE_BYTES {
            self.0.push_str(words);
        }
    }

    /// What the whole form of a block adds. Only a text of the model's has any.
    fn whole(&mut self, block: &Block) -> String {
        let text = match block {
            Block::Text(text) => text.get().trim(),
            Block::Own(_) | Block::ToolUse(_) | Block::SkillInvoked { .. } => "",
        };
        if text.is_empty() {
            return String::new();
        }
        let words = std::mem::take(&mut self.0);
        let words = words.trim_start();
        if let Some(next) = words.strip_prefix(text) {
            // The words of the next text too, when a message's texts come whole only at its end.
            self.0.push_str(next);
            return END.to_owned();
        }
        match text.strip_prefix(words) {
            Some(missing) => format!("{missing}{END}"),
            None => format!("{END}{text}{END}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::Untrusted;
    use serde_json::Value;

    use super::{END, MAX_LINE_BYTES, Streamed};
    use crate::stream::{Block, Line, ToolUse};

    fn words(text: &str) -> Line {
        Line::TextDelta(Untrusted::new(text.to_owned()))
    }

    fn whole(text: &str) -> Line {
        Line::Assistant(vec![Block::Text(Untrusted::new(text.to_owned()))])
    }

    fn call() -> Line {
        let (id, name) = ("toolu_1".to_owned(), "mcp__eileen__jobs_status".to_owned());
        Line::Assistant(vec![Block::ToolUse(ToolUse {
            id,
            name,
            input: Untrusted::new(Value::Null),
        })])
    }

    /// The text of a turn with these lines: their words as they come, and what is added to them.
    fn told(lines: &[Line]) -> String {
        let mut streamed = Streamed::default();
        let mut text = String::new();
        for line in lines {
            if let Line::TextDelta(words) = line {
                text.push_str(words.get());
            }
            if let Some(added) = streamed.completed_by(line) {
                assert!(!added.get().is_empty(), "nothing is no text: {line:?}");
                text.push_str(added.get());
            }
        }
        text
    }

    #[test]
    fn a_text_is_told_once_and_ends_however_it_comes() {
        let start = || Line::MessageStart;
        let own = || Block::Own(Untrusted::new("No response requested.".to_owned()));
        let both = vec![
            Block::Text(Untrusted::new("At four.".to_owned())),
            Block::Text(Untrusted::new("At five.".to_owned())),
        ];
        for (lines, text, what) in [
            (
                vec![
                    start(),
                    words("Let me "),
                    words("check."),
                    whole("Let me check."),
                    call(),
                    start(),
                    words("At four."),
                    whole("At four."),
                ],
                "Let me check.\n\nAt four.\n\n",
                "words before a tool call",
            ),
            (vec![whole("At four.")], "At four.\n\n", "without streaming"),
            (
                vec![whole("Let me check."), call(), whole("At four.")],
                "Let me check.\n\nAt four.\n\n",
                "every message without streaming",
            ),
            (vec![Line::Assistant(both)], "At four.\n\nAt five.\n\n", "two texts in one line"),
            (vec![start(), words("At f"), whole("At four.")], "At four.\n\n", "the stream broke"),
            (
                vec![start(), words("At f"), whole("It is four.")],
                "At f\n\nIt is four.\n\n",
                "it broke, and then another answer came",
            ),
            (
                vec![start(), words("At f"), start(), words("At four."), whole("At four.")],
                "At f\n\nAt four.\n\n",
                "it broke, and then the answer streamed",
            ),
            (
                vec![start(), words("One. "), words("Two."), whole("One."), whole("Two.")],
                "One. Two.\n\n\n\n",
                "both texts of a message come whole at its end",
            ),
            (vec![words("\n"), words("At four. "), whole("At four.")], "\nAt four. \n\n", "spaces"),
            (vec![whole("\nAt four.\n")], "At four.\n\n", "spaces around a whole text"),
            (vec![start(), whole(" \n"), start()], "", "an empty text"),
            (vec![start(), Line::Assistant(Vec::new()), call()], "", "thoughts and a call"),
            (vec![start(), words(" "), start()], " ", "a space"),
            (vec![Line::Assistant(vec![own()])], "", "the CLI's own words"),
            (
                vec![words("At f"), Line::Assistant(vec![own()]), Line::Partial, whole("At four.")],
                "At four.\n\n",
                "the CLI's own words after the stream broke",
            ),
        ] {
            assert_eq!(told(&lines), text, "{what}");
        }
    }

    #[test]
    fn a_text_that_broke_off_anywhere_goes_on_from_there() {
        let text = "> \u{c9}t\u{e9}.\n\nIt is  four.\n---hud---\n| a |\n| b |";
        for (at, _) in text.char_indices() {
            let (came, _) = text.split_at(at);
            assert_eq!(told(&[words(came), whole(text)]), format!("{text}{END}"), "after {came:?}");
        }
    }

    #[test]
    fn a_text_longer_than_a_line_is_not_kept() {
        let mut streamed = Streamed::default();
        let most = words(&"a".repeat(MAX_LINE_BYTES));
        for line in [&most, &words("b"), &most] {
            assert_eq!(streamed.completed_by(line), None);
            assert_eq!(streamed.0.len(), MAX_LINE_BYTES);
        }
    }
}
