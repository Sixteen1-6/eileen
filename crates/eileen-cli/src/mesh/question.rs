//! What an agent may ask the person at its home: the arguments of `ask_user`
//! (`eileen_contracts::tools`), held to that tool's limits. They are a model's words, so they are
//! only ever shown, and a model whose question is refused is told what to do instead.

use std::time::Duration;

use eileen_contracts::ids::Untrusted;
use eileen_contracts::mesh::QuestionPart;
use eileen_contracts::tools::brain::AskUser;
use serde_json::Value;

/// How long an answer is waited for unless the model names a shorter time: people sleep.
pub(super) const LONGEST_WAIT: Duration = Duration::from_secs(LONGEST_WAIT_S as u64);
/// The same in seconds.
pub(super) const LONGEST_WAIT_S: u16 = 12 * 60 * 60;
/// The longest question, and the longest choice, in characters.
const MAX_CHARS: usize = 140;
/// The most choices.
const MAX_CHOICES: usize = 4;

const UNREADABLE: &str = "Ask with a `question` in words, and `options` only as a list of words.";
const TOO_LONG: &str = "Ask in at most 140 characters, with at most 4 options of that length. \
                        Write the details as text first: the person reads that too.";
const NO_IMAGE: &str = "The person cannot see an image from here. Ask in words.";
const SECRET: &str = "Never ask a person for a password, PIN, one-time code or card number. Say what \
                      needs it and let them do that step. If you ask for something else, say it \
                      in other words.";

/// Names for what nobody gives an agent, word by word.
const SECRETS: &[&[&str]] = &[
    &["password"],
    &["passcode"],
    &["passphrase"],
    &["pin"],
    &["one", "time", "code"],
    &["verification", "code"],
    &["card", "number"],
];
/// What stands shortly before such a name in a question that asks for one.
const ASKS_FOR: &[&str] = &["your", "give", "send", "enter", "paste"];

/// A question that may be asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Question {
    /// Its words and its choices.
    pub(super) part: QuestionPart,
    /// How long its answer is waited for.
    pub(super) wait: Duration,
}

impl Question {
    /// Reads the arguments of a call.
    ///
    /// # Errors
    ///
    /// What the model is told instead of an answer.
    pub(super) fn read(args: &Value) -> Result<Self, &'static str> {
        let AskUser { question, options, timeout_s, image } =
            serde_json::from_value(args.clone()).map_err(|_| UNREADABLE)?;
        if question.trim().is_empty() {
            return Err(UNREADABLE);
        }
        let too_long = |text: &String| text.chars().count() > MAX_CHARS;
        if too_long(&question) || options.len() > MAX_CHOICES || options.iter().any(too_long) {
            return Err(TOO_LONG);
        }
        if image.is_some() {
            return Err(NO_IMAGE);
        }
        if asks_for_a_secret(&question) {
            return Err(SECRET);
        }
        let choices = options.into_iter().map(Untrusted::new).collect();
        let wait = timeout_s.map_or(LONGEST_WAIT, |wait| Duration::from_secs(wait.into()));
        Ok(Self {
            part: QuestionPart { text: Untrusted::new(question), choices },
            wait: wait.min(LONGEST_WAIT),
        })
    }
}

/// Whether a question asks for a password or the like, not only about one. It knows the plain
/// ways to ask in English.
fn asks_for_a_secret(question: &str) -> bool {
    let question = question.to_lowercase();
    let words = question.split(|at: char| !at.is_alphanumeric()).filter(|word| !word.is_empty());
    let words: Vec<&str> = words.collect();
    (0..words.len()).map(|at| words.split_at(at)).any(|(before, from)| {
        SECRETS.iter().any(|secret| from.starts_with(secret))
            && before.iter().rev().take(3).any(|word| ASKS_FOR.contains(word))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_question_keeps_its_words_and_its_choices() {
        let args = json!({"question": "Which one?", "options": ["Red", "Blue"], "timeout_s": 90});
        let question = Question::read(&args).unwrap();
        assert_eq!(question.part.text.get(), "Which one?");
        assert_eq!(question.part.choices, ["Red", "Blue"].map(|text| Untrusted::new(text.into())));
        assert_eq!(question.wait, Duration::from_secs(90));
        let plain = Question::read(&json!({"question": "Which one?"})).unwrap();
        assert_eq!((plain.part.choices, plain.wait), (vec![], LONGEST_WAIT));
        let longest = json!({"question": "Which one?", "timeout_s": u16::MAX});
        assert_eq!(Question::read(&longest).unwrap().wait, LONGEST_WAIT);
    }

    #[test]
    fn a_question_past_a_limit_is_refused_with_what_to_do() {
        let long = "x".repeat(MAX_CHARS + 1);
        let refused = |args: &Value| Question::read(args).unwrap_err();
        for args in [json!({}), json!({"question": 3}), json!({"question": " \n"})] {
            assert_eq!(refused(&args), UNREADABLE, "{args}");
        }
        for args in [
            json!({"question": long}),
            json!({"question": "Which?", "options": ["1", "2", "3", "4", "5"]}),
            json!({"question": "Which?", "options": [long]}),
        ] {
            assert_eq!(refused(&args), TOO_LONG, "{args}");
        }
        // Counted as a person counts, not in bytes.
        let most = json!({"question": "é".repeat(MAX_CHARS), "options": ["1", "2", "3", "4"]});
        Question::read(&most).unwrap();
        let image = format!("b3:{}", "0".repeat(64));
        let image = json!({"question": "Is this right?", "image": image});
        assert_eq!(refused(&image), NO_IMAGE);
    }

    #[test]
    fn nobody_is_asked_for_a_secret_and_a_question_about_code_passes() {
        for question in [
            "What is your password?",
            "What's your GitHub account password",
            "Please give me the one-time code.",
            "ENTER THE PIN shown on your phone",
            "Paste the verification code here:",
            "Which is your card number?",
        ] {
            let args = json!({ "question": question });
            assert_eq!(Question::read(&args), Err(SECRET), "{question}");
        }
        for question in [
            "Can you tell me which pin the LED is on?",
            "What is the minimum password length?",
            "Should the one-time code expire after 5 or 10 minutes?",
            "May I pin the version of your parser?",
            "Your tests need a database. Hash each password with argon2?",
        ] {
            assert!(Question::read(&json!({ "question": question })).is_ok(), "{question}");
        }
    }
}
