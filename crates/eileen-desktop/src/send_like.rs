//! Send-like control names (BUILD.md section 2.6): invoking or clicking a control whose name or
//! automation id reads Send, Delete, Buy, Pay, Submit, Publish, Install, Place order, Checkout,
//! Confirm, Transfer, Post, Share, Allow, Authorize, Accept or Uninstall, or one of their forms
//! in another language, is tier 2. The words are data in `send-like-words.toml`, compiled into
//! this crate.
//!
//! A name is read as words. Accelerator marks (`Se&nd`), soft hyphens and zero-width characters
//! are dropped first; then the name is folded to lower case and split at every character that is
//! not a letter or a digit, between a lower-case letter and a capital (`sendButton`,
//! `PlaceOrder`), before the last capital of a run that starts a word (`BTNSend`), and between
//! letters and digits, so an ellipsis (`Send…`) and an automation id (`btn-submit`,
//! `place_order`) read like the label. A listed word matches a whole word of the name, never part
//! of one, so `Deleted Items`, `Sender` and `Shared` do not match, nor does an id run together in
//! lower case (`sendbtn`). A phrase matches its words in order with at most [`MAX_GAP`] other
//! words between each pair, so "Place your order" reads "place order". A word in Chinese,
//! Japanese or Korean script matches anywhere in the folded name, since such names need not
//! separate words. A name can read a word without the control doing what it says, which only
//! makes a click stricter.

use std::collections::BTreeMap;

use eileen_contracts::desktop::ElementInfo;

/// The data file, as compiled in.
const BUILTIN: &str = include_str!("../send-like-words.toml");

/// The most other words a name may hold between two words of a phrase.
pub const MAX_GAP: usize = 2;

/// Why the word file is not usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WordsError {
    /// It is not TOML of the expected shape.
    #[error("send-like-words.toml does not parse: {0}")]
    Parse(String),
    /// A language key or a word breaks a rule of the format.
    #[error("send-like-words.toml, {language:?}: {reason}")]
    Invalid {
        /// The language key.
        language: String,
        /// The rule it breaks.
        reason: &'static str,
    },
}

/// The send-like words of every language, ready to match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendLikeWords {
    /// Words and phrases matched word by word, each as its words.
    phrases: Vec<Vec<String>>,
    /// Words in Chinese, Japanese or Korean script, matched anywhere.
    anywhere: Vec<String>,
}

impl SendLikeWords {
    /// The words compiled into this crate.
    pub fn builtin() -> Result<Self, WordsError> {
        Self::from_toml(BUILTIN)
    }

    /// Words from the text of a word file.
    pub fn from_toml(text: &str) -> Result<Self, WordsError> {
        let file: BTreeMap<String, Vec<String>> =
            toml::from_str(text).map_err(|error| WordsError::Parse(error.to_string()))?;
        let mut words = Self { phrases: Vec::new(), anywhere: Vec::new() };
        for (language, list) in file {
            let invalid = |reason| WordsError::Invalid { language: language.clone(), reason };
            let tag_ok = !language.is_empty()
                && language.chars().all(|c| c.is_ascii_lowercase() || c == '-');
            if !tag_ok {
                return Err(invalid("a language is a BCP 47 tag in lower case"));
            }
            if list.is_empty() {
                return Err(invalid("a language lists no word"));
            }
            for word in list {
                if word.chars().any(is_cjk) {
                    let folded = word.trim().to_lowercase();
                    if !words.anywhere.contains(&folded) {
                        words.anywhere.push(folded);
                    }
                } else {
                    let phrase = tokens(&word);
                    if phrase.is_empty() {
                        return Err(invalid("a word has no letter or digit"));
                    }
                    if !words.phrases.contains(&phrase) {
                        words.phrases.push(phrase);
                    }
                }
            }
        }
        Ok(words)
    }

    /// Whether `name` reads one of the words; the module's doc gives the rules.
    #[must_use]
    pub fn reads(&self, name: &str) -> bool {
        let folded = name.to_lowercase();
        if self.anywhere.iter().any(|word| folded.contains(word.as_str())) {
            return true;
        }
        let words = tokens(name);
        self.phrases.iter().any(|phrase| match phrase.split_first() {
            Some((first, rest)) => words.iter().enumerate().any(|(at, word)| {
                word == first && follows(words.get(at + 1..).unwrap_or_default(), rest)
            }),
            None => false,
        })
    }

    /// Whether an element's name or automation id reads one of the words.
    #[must_use]
    pub fn element_reads(&self, element: &ElementInfo) -> bool {
        self.reads(element.name.get())
            || element.automation_id.as_ref().is_some_and(|id| self.reads(id.get()))
    }
}

/// Whether `phrase` follows at the start of `words`, its first word within [`MAX_GAP`] words and
/// each later word within [`MAX_GAP`] words of the one before.
fn follows(words: &[String], phrase: &[String]) -> bool {
    let Some((first, rest)) = phrase.split_first() else { return true };
    words
        .iter()
        .take(MAX_GAP + 1)
        .enumerate()
        .any(|(at, word)| word == first && follows(words.get(at + 1..).unwrap_or_default(), rest))
}

/// The words of a name, folded to lower case, by the module doc's rules.
pub(crate) fn tokens(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().filter(|c| !is_ignored(*c)).collect();
    let mut words = Vec::new();
    let mut word = String::new();
    for (at, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            push_word(&mut words, &mut word);
            continue;
        }
        let before = at.checked_sub(1).and_then(|before| chars.get(before)).copied();
        let after = chars.get(at + 1).copied();
        if let Some(before) = before.filter(|before| before.is_alphanumeric()) {
            let case_turn = before.is_lowercase() && c.is_uppercase();
            let run_end =
                before.is_uppercase() && c.is_uppercase() && after.is_some_and(char::is_lowercase);
            let kind_turn = before.is_numeric() != c.is_numeric();
            if case_turn || run_end || kind_turn {
                push_word(&mut words, &mut word);
            }
        }
        word.extend(c.to_lowercase());
    }
    push_word(&mut words, &mut word);
    words
}

/// Characters a name may hold inside a word without ending it: the accelerator mark, the soft
/// hyphen and the zero-width characters.
pub(crate) const fn is_ignored(c: char) -> bool {
    matches!(c, '&' | '\u{AD}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
}

/// Moves a finished word, if any, into `words`.
fn push_word(words: &mut Vec<String>, word: &mut String) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}

/// Whether `c` is a Han, kana or Hangul character.
const fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::{ElementInfo, Rect, WindowRef};
    use eileen_contracts::ids::Untrusted;
    use proptest::prelude::*;

    use super::{SendLikeWords, WordsError, tokens};

    fn words() -> SendLikeWords {
        SendLikeWords::builtin().unwrap()
    }

    #[test]
    fn reads_every_word_section_2_6_lists() {
        let words = words();
        for name in [
            "Send",
            "Delete",
            "Buy",
            "Pay",
            "Submit",
            "Publish",
            "Install",
            "Place order",
            "Checkout",
            "Confirm",
            "Transfer",
            "Post",
            "Share",
            "Allow",
            "Authorize",
            "Accept",
            "Uninstall",
        ] {
            assert!(words.reads(name), "{name}");
        }
    }

    #[test]
    fn reads_labels_accelerators_and_automation_ids_as_words() {
        let words = words();
        for name in [
            "Send message",
            "&Send",
            "Send\u{2026}",
            "SEND",
            "Buy now for $20",
            "sendButton",
            "btn-submit",
            "place_order",
            "PlaceOrder",
            "check out",
            "Pay2",
            "Don't send",
            "Se&nd",
            "Veröffent\u{AD}lichen",
            "BTNSend",
            "Place your order",
            "Place an order now",
        ] {
            assert!(words.reads(name), "{name:?}");
        }
    }

    #[test]
    fn never_matches_part_of_a_word() {
        let words = words();
        for name in [
            "Deleted Items",
            "Sender",
            "Shared with me",
            "Installed apps",
            "Postpone",
            "Paypal balance",
            "Place",
            "Order history",
            "Order and place",
            "Place the cursor at the end of the order",
            "sendbtn",
            "Reply",
            "",
            "\u{2026}",
        ] {
            assert!(!words.reads(name), "{name:?}");
        }
    }

    #[test]
    fn reads_the_forms_of_other_languages() {
        let words = words();
        for name in [
            "Senden",
            "Nachricht senden",
            "Zur Kasse",
            "Envoyer",
            "Passer la commande",
            "Enviar",
            "Invia",
            "Verzenden",
            "Wyślij",
            "Usuń",
            "Отправить",
            "Оформить заказ",
            "送信",
            "メールを送信",
            "发送",
            "傳送",
            "보내기",
            "결제하기",
            "Passer commande",
            "J'accepte",
            "Valider",
            "Freigeben",
            "Bestellung aufgeben",
            "Realizar el pedido",
            "Acepto",
            "Effettua l'ordine",
            "Accetto",
            "Postar",
            "Aceito",
            "Betaal nu",
            "Koop nu",
            "Akceptuję",
            "Kupuję i płacę",
            "Do kasy",
            "決済する",
            "お振り込み",
            "送出",
            "구입",
        ] {
            assert!(words.reads(name), "{name}");
        }
        assert!(!words.reads("Zur Startseite"), "half of a phrase");
        assert!(!words.reads("확인"), "the OK button of every Korean dialog");
    }

    #[test]
    fn reads_an_elements_name_or_automation_id() {
        let words = words();
        let element = |name: &str, id: Option<&str>| ElementInfo {
            control_type: "Button".to_owned(),
            name: Untrusted::new(name.to_owned()),
            automation_id: id.map(|id| Untrusted::new(id.to_owned())),
            rect: Rect::default(),
            patterns: vec!["Invoke".to_owned()],
            is_password: false,
            window: WindowRef { hwnd: 1, pid: 2 },
        };
        assert!(words.element_reads(&element("Send", None)), "by name");
        assert!(words.element_reads(&element("", Some("compose-send-button"))), "an icon by id");
        assert!(!words.element_reads(&element("Attach", Some("attach-button"))), "neither");
    }

    #[test]
    fn splits_names_into_folded_words() {
        assert_eq!(tokens("sendButton2Now"), ["send", "button", "2", "now"], "case and digits");
        assert_eq!(tokens("  &Send\u{2026} "), ["send"], "accelerator and ellipsis");
        assert_eq!(tokens("HTMLSend"), ["html", "send"], "a capital run ends before a word");
        assert_eq!(tokens("SEND"), ["send"], "capitals alone stay one word");
        assert_eq!(tokens("Se&nd It"), ["send", "it"], "an accelerator inside a word");
        assert_eq!(tokens("Löschen"), ["löschen"], "non-ASCII letters");
    }

    #[test]
    fn refuses_a_file_that_breaks_the_format() {
        let cases = [
            ("EN = [\"send\"]", "a language is a BCP 47 tag in lower case"),
            ("en = []", "a language lists no word"),
            ("en = [\"...\"]", "a word has no letter or digit"),
        ];
        for (text, reason) in cases {
            match SendLikeWords::from_toml(text) {
                Err(WordsError::Invalid { reason: got, .. }) => assert_eq!(got, reason, "{text}"),
                other => panic!("{text}: {other:?}"),
            }
        }
        let parsed = SendLikeWords::from_toml("en = \"send\"");
        assert!(matches!(parsed, Err(WordsError::Parse(_))), "{parsed:?}");
    }

    proptest! {
        #[test]
        fn no_name_panics_and_a_word_inside_a_label_still_counts(
            before in "[a-z ]{0,12}",
            after in "[a-z ]{0,12}",
            any in any::<String>(),
        ) {
            let words = words();
            let after_any = format!("{any} send");
            prop_assert!(words.reads(&after_any), "{:?}", after_any);
            let label = format!("{before} send {after}");
            prop_assert!(words.reads(&label), "{:?}", label);
        }
    }
}
