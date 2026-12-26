//! The words of the controls that decide something, for which all that a window shows counts.

use eileen_contracts::desktop::ElementInfo;

use super::label::acts;
use super::look::{Element, FIELDS, Look};
use crate::refind::{DOCUMENT, ITEMS};
use crate::send_like::{SendLikeWords, WordsError};

/// The data file, as compiled in.
const BUILTIN: &str = include_str!("../../deciding-words.toml");

/// English names that read one of the words as something else.
const ASIDE: &str = r#"en = [
    "sign in", "sign on", "sign out", "sign up", "address book", "order by", "order history",
    "sort order",
]"#;

/// The words of a control that sends, deletes or decides: the send-like ones
/// ([`crate::send_like`]), and others that answer or act on what the window shows, as `Approve`,
/// `Yes` and `Restart` do. These raise no tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecidingWords {
    sends: SendLikeWords,
    decides: SendLikeWords,
    aside: SendLikeWords,
}

impl DecidingWords {
    /// The words compiled into this crate.
    ///
    /// # Errors
    ///
    /// [`WordsError`] when a word file does not parse.
    pub fn builtin() -> Result<Self, WordsError> {
        let [decides, aside] = [BUILTIN, ASIDE].map(SendLikeWords::from_toml);
        Ok(Self { sends: SendLikeWords::builtin()?, decides: decides?, aside: aside? })
    }

    /// Whether an element sends, deletes or decides, by what a press on it is judged by. What
    /// stands in a field is still to be sent, and an item that is only chosen is to be shown.
    pub(super) fn decide(&self, look: &Look<'_>, at: usize, judged: &[usize]) -> bool {
        let is_pressed = |own: &Element<'_>| {
            let is_chosen = ITEMS.contains(&own.kind) && own.kind != "MenuItem" && !acts(own.info);
            !is_chosen && !FIELDS.contains(&own.kind) && own.kind != DOCUMENT
        };
        let reads = |at: &usize| look.get(*at).is_some_and(|own| self.element_reads(own.info));
        look.get(at).is_some_and(is_pressed) && judged.iter().any(reads)
    }

    /// Whether an element's name or automation id reads one of the words.
    pub(super) fn element_reads(&self, element: &ElementInfo) -> bool {
        self.sends.element_reads(element)
            || (self.decides.element_reads(element) && !self.aside.element_reads(element))
    }
}
