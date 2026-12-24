//! Whether words ask a person for a password, a PIN, a one-time code or a card number.
//!
//! **This is a net and not a proof.** It knows the common ways to ask for one in English, and not
//! all of them. Other words and other languages get past it, so the person still has to know
//! better. A harmless question that it refuses costs an agent only the same one in other words.
//!
//! It looks at each name of a secret in its sentence:
//!
//! - As a part of a longer name it is none: a password *hash*, the PIN *screen*.
//! - Else the nearest word before it that says what the sentence wants with it decides. "What is",
//!   "which", "give", "type", "can I have", "do you know" and "I need" ask for it. "How",
//!   "whether", "to" and the like begin a part that only speaks of it.
//! - With no such word, a name that stands alone asks for it: "Password?".
//! - "It" is the secret that a sentence before named, but asks for nothing by standing alone:
//!   "There is a password in the log. Remove it?"
//!
//! What the person is to type somewhere else ("in the terminal there") is a step of their own,
//! which is what an agent is told to ask for instead.

/// The secrets, word by word.
const NAMES: &[&[&str]] = &[
    &["password"],
    &["passwords"],
    &["passcode"],
    &["passphrase"],
    &["otp"],
    &["pin", "code"],
    &["your", "pin"],
    &["one", "time", "code"],
    &["verification", "code"],
    &["digit", "code"],
    &["card", "number"],
    &["credentials"],
    &["2fa", "code"],
    &["mfa", "code"],
    &["login", "code"],
    &["security", "code"],
    &["authentication", "code"],
    &["code", "sent"],
    &["code", "you", "received"],
];
/// How the next word begins when such a name is only a part of a longer one.
#[rustfmt::skip]
const PARTS: &[&str] = &[
    "hash", "salt", "manag", "librar", "generat", "polic", "rule", "length", "strength", "limit",
    "form", "field", "input", "prompt", "page", "screen", "dialog", "check", "valid", "error",
    "label", "hint", "column", "table", "file", "env", "var", "setting", "option", "reset", "chang",
    "rotat", "expir", "encrypt", "compar", "protect", "storage", "head", "test",
    "requirement", "complex", "algorithm", "scheme", "format", "encod", "provider", "handl", "flow",
];
/// What a person does who gives a secret away.
#[rustfmt::skip]
const GIVE: &[&str] = &[
    "give", "send", "tell", "share", "provide", "show", "read", "find", "look", "type", "enter",
    "paste", "write", "put", "reply", "confirm",
];
/// What somebody does who has one, or gets it.
const HAVE: &[&str] = &["have", "get", "know", "remember"];
/// What begins a part of a sentence that only speaks of what it names.
#[rustfmt::skip]
const OTHER: &[&str] = &[
    "how", "where", "when", "whether", "if", "why", "who", "that", "because", "before", "after",
    "until", "while", "than", "to", "of", "about", "for", "by", "from", "between", "without",
];
/// What may stand between somebody and what they do.
#[rustfmt::skip]
const BESIDE: &[&str] = &[
    "please", "just", "also", "now", "then", "first", "kindly", "still", "to", "must", "need",
    "have", "can", "could", "should", "will", "would", "may", "might",
];
const ARTICLES: &[&str] = &["the", "a", "an", "your", "my"];
/// What ends a sentence.
const ENDS: &[&str] = &[".", "?", "!", ";", ":"];

/// Whether `text` asks for one. A `choice` is there to be picked, so its words are a proposal, and
/// a name that stands alone in it asks for nothing.
pub(super) fn asks_for_one(text: &str, choice: bool) -> bool {
    // In capitals it is a person's number. A `pin` is a chip's, and to pin is to keep a version.
    let text = text.replace("PIN", "passcode").to_lowercase();
    let words = words(&text);
    // Whether a sentence before named one.
    let mut known = false;
    words.split_inclusive(|word| ENDS.contains(word)).any(|sentence| {
        let mut asked = false;
        let mut names = false;
        for (before, from) in (0..sentence.len()).map(|at| sentence.split_at(at)) {
            let name = NAMES.iter().find(|name| from.starts_with(name)).map(|name| name.len());
            // The code of what, the rest of the sentence says.
            let yours = |two: &[&str]| matches!(two, ["your", "phone" | "authenticator"]);
            let code = from.first() == Some(&"code") && from.windows(2).any(yours);
            let name = name.or_else(|| code.then_some(1));
            names |= name.is_some();
            let it = known && has(from.first(), &["it", "them"]);
            let after = name.or_else(|| it.then_some(1)).and_then(|length| from.get(length..));
            asked |= after.is_some_and(|after| asks(before, after, choice, name.is_some()));
        }
        known |= names;
        asked
    })
}

/// The words of `text`, with a mark after a word as a word of its own.
fn words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for chunk in text.split_whitespace() {
        let parts = chunk.split(|at: char| !at.is_alphanumeric());
        words.extend(parts.filter(|part| !part.is_empty()));
        let end = chunk.trim_end_matches(['"', '\'', ')', '*', '`', '”']);
        words.extend(ENDS.iter().chain(&[","]).find(|mark| end.ends_with(**mark)));
    }
    words
}

fn has<'a>(words: impl IntoIterator<Item = &'a &'a str>, any: &[&str]) -> bool {
    words.into_iter().any(|word| any.contains(word))
}

/// Whether a sentence asks for the secret between `before` and `after`, which it `named` or calls
/// "it". "It" alone asks for nothing: "There is a password in the log. Remove it?"
fn asks(before: &[&str], after: &[&str], choice: bool, named: bool) -> bool {
    if after.first().is_some_and(|next| PARTS.iter().any(|part| next.starts_with(part))) {
        return false;
    }
    let proposes = choice || after.ends_with(&["?"]);
    for (lead, from) in (0..before.len()).rev().map(|at| before.split_at(at)) {
        let Some((word, between)) = from.split_first() else { continue };
        let who = doer(lead);
        let of_a_way = has(lead, &["how", "where", "when", "why"]);
        return match *word {
            "what" | "whats" | "which" => is_what(word, between, after),
            "need" => ["", "i", "we"].contains(&who) && !proposes,
            give if GIVE.contains(&give) => {
                let mine = &["me", "us", "here"];
                let mine = has(before, mine) || has(after, mine);
                !of_a_way && !is_elsewhere(after) && gives(who, proposes && !mine)
            }
            have if HAVE.contains(&have) => !of_a_way && has_it(who, lead, after),
            other if OTHER.contains(&other) => false,
            _ => continue,
        };
    }
    named && !choice && stands_alone(before, after)
}

/// Who does what the words after `lead` say. Nobody is named when the reader is told to do it.
fn doer<'a>(lead: &[&'a str]) -> &'a str {
    let who = lead.iter().rev().find(|word| !BESIDE.contains(word));
    who.copied().filter(|who| *who != ",").unwrap_or_default()
}

/// "What is the password", "which password", "what the password is". Not "what is it for".
fn is_what(word: &str, between: &[&str], after: &[&str]) -> bool {
    let end = || after.iter().rev().take(2);
    if word == "whats" || has(between.first(), &["is", "are", "was", "s"]) {
        !has(end(), &["for"])
    } else {
        !has(between, ARTICLES) || has(end(), &["is"])
    }
}

/// "Type the password", "go there and send me the password", "you send me the password". "Send the
/// code by SMS?" proposes what the agent would do.
fn gives(who: &str, proposes: bool) -> bool {
    who == "you" || (["", "and", "or"].contains(&who) && !proposes)
}

/// "In the terminal there", but not "in your answer".
fn is_elsewhere(after: &[&str]) -> bool {
    let answer = ["me", "us", "here", "below", "this", "answer", "reply", "chat", "message"];
    has(after.first(), &["in", "into", "on", "at", "there", "yourself"])
        && !has(after.iter().take(4), &answer)
}

/// "Can I have the password", "do you know the password", "let me know the password".
fn has_it(who: &str, lead: &[&str], after: &[&str]) -> bool {
    // "Can I get the password from the vault?" is no question for the password.
    let may_i = has(lead, &["can", "could", "may"]) && after.first() != Some(&"from");
    ["you", "me"].contains(&who) || (["i", "we"].contains(&who) && may_i)
}

/// "Your password, please."
fn stands_alone(before: &[&str], after: &[&str]) -> bool {
    let lead = || before.iter().filter(|word| !["please", ",", "and", "so", "now"].contains(word));
    let ends = has(after.first(), &["please", ",", "for", "of", "here"]);
    let ends = ends || after.is_empty() || has(after.first(), ENDS);
    ends && lead().count() <= 2 && !has(lead().skip(1), ARTICLES)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each asks for a secret itself.
    const REQUESTS: &[&str] = &[
        "What are the login credentials for the staging server?",
        "What is the 2FA code?",
        "Enter the code sent to your email.",
        "What is your password?",
        "What is the password?",
        "What is the password for the postgres user?",
        "What is the password, so that I can log in?",
        "What's the sudo password on this computer?",
        "What’s your GitHub account password",
        "Whats the passphrase of the SSH key?",
        "What are your passwords?",
        "What are the user name and password for the staging server?",
        "What was the password again?",
        "What's the verification code?",
        "What is the one-time code?",
        "What's your pin?",
        "What is the pin code of the door?",
        "What password should I use to sign in?",
        "Which PIN should I enter?",
        "Which password opens the archive?",
        "Which is your card number?",
        "Do you know what the password for the server is?",
        "Tell me what the password is.",
        "Type the PIN shown on your phone.",
        "ENTER THE PIN shown on your phone",
        "Enter the OTP from the text message.",
        "Tell me the passcode.",
        "Tell me the 6-digit code.",
        "Please tell me the code from your authenticator.",
        "Please provide the password.",
        "Please give me the one-time code.",
        "Paste the verification code here:",
        "Give me the admin account password",
        "Enter the GitHub account password",
        "Enter the six digit verification code",
        "Enter your e-mail address and the password",
        "Open your mail and give me the verification code.",
        "To go on, enter the password.",
        "Type your password in the chat.",
        "Put the password into your answer.",
        "Could you share the password with me?",
        "Can you find the password for me?",
        "Can you type the password in here?",
        "You need to enter your PIN to go on.",
        "If you send me the password, I can finish this.",
        "Sign in there yourself or send me the password.",
        "Do you know the root password?",
        "Can I have the password for the test server?",
        "Let me know the password when you have it.",
        "I need the card number to go on.",
        "I need you to type the password.",
        "To log in I need your user name and password.",
        "The login page wants a one-time code. What is it?",
        "The login page wants a one-time code. It was sent to your phone. What is it?",
        "The archive has a password. Please send it.",
        "The installer needs your password. Please type it here.",
        "Password?",
        "Your password, please.",
        "And now the password, please.",
        "Your GitHub password",
        "Database password:",
        "PIN for the SIM card?",
    ];
    /// Each asks how to handle one, or asks the person to type it somewhere else.
    const HARMLESS: &[&str] = &[
        "What password requirements do you want?",
        "Which password algorithm should I use, bcrypt or argon2?",
        "There is a plain-text password in the git history. Rewrite it?",
        "What country code should a phone number default to?",
        "Which code should I change first?",
        "What is the minimum password length?",
        "What password hash should I use?",
        "What is the password hashed with today?",
        "What is the password policy for new users?",
        "What is the name of the password column?",
        "What does the password field check?",
        "What should the error say when the PIN is wrong?",
        "What should happen when the password is wrong?",
        "What is the best way to compare passwords in constant time?",
        "What is the card number format: with or without spaces?",
        "What is the password for?",
        "I found a password in the repository. What is it for?",
        "Which password manager do you use for the team's secrets?",
        "Which pin is the LED on, 12 or 13?",
        "Can you tell me which pin the LED is on?",
        "Which form needs a password?",
        "Which tests cover the password reset?",
        "Tell me whether the PIN may start with a zero.",
        "Tell me the password rules you want.",
        "Show me how the password is checked today?",
        "Do you know where the password is read?",
        "Do you want a password prompt or a key file?",
        "Do we need a password on the test database?",
        "How do you send the one-time code today?",
        "How many digits should the PIN have?",
        "Where should I store the password: the keychain or an env variable?",
        "Should the one-time code expire after 5 or 10 minutes?",
        "Should I send the verification code by SMS or by e-mail?",
        "Send the one-time code by e-mail or by SMS?",
        "Should users enter their password again before they delete the account?",
        "Should the password reset link expire after an hour?",
        "Should the CLI read the password from a variable or a file?",
        "Should I pin tokio to 1.40?",
        "May I pin the version of your parser?",
        "May I reset the password of the test user?",
        "Can I read the password from the environment?",
        "Can I get the password from .env?",
        "Is a PIN of four digits enough, or six?",
        "Is the password still in the git history?",
        "Does the one-time code go in the header or the body?",
        "Your tests need a database. Hash each password with argon2?",
        "Two tests need a password. May I generate one?",
        "We have a password in an old config file. May I remove it?",
        "The docs show a password in plain text. May I remove it?",
        "The test `signs_in` fails. Do you know it?",
        "Should the app log the user out and send a new one-time code?",
        "Password or passkey for the new login page?",
        "Which label is better: \"Send the one-time code?\" or \"Get a code?\"",
        "Reset the password?",
        "Do not send me the password. Can you sign in there yourself?",
        "The installer needs your password. Please type it into its window, then answer done.",
        "Please enter the password in the terminal on that computer and tell me when it worked.",
        "Can you enter the PIN on the phone and answer done?",
        "sudo waits for a password on that computer. Tell me when you have typed it there.",
    ];

    #[test]
    fn a_request_for_a_secret_is_told_from_a_question_about_one() {
        for request in REQUESTS {
            assert!(asks_for_one(request, false), "{request}");
        }
        for question in HARMLESS {
            assert!(!asks_for_one(question, false), "{question}");
        }
    }

    #[test]
    fn a_choice_may_name_a_secret_and_not_offer_to_give_it() {
        for choice in ["Give me your password", "Send me the one-time code", "Type your PIN here"] {
            assert!(asks_for_one(choice, true), "{choice}");
        }
        for choice in [
            "Password",
            "PIN",
            "Ask for the password each time",
            "Send the code by SMS",
            "Read the password from stdin",
            "Show the password as dots",
            "Store the password in the keychain",
        ] {
            assert!(!asks_for_one(choice, true), "{choice}");
        }
    }
}
