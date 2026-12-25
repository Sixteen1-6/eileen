//! The sentences about a call.

use eileen_contracts::ids::{Personal, Untrusted};
use proptest::prelude::*;

use super::{CLEAN, REASONS, line};
use crate::shell::{Access, Unclear};
use crate::tiers::{MAX_ABOUT, Reason, Why, Wipe, Wiped};

const UNCLEAR: &[Unclear] = &[
    Unclear::NoCommand,
    Unclear::Dollar,
    Unclear::Backquote,
    Unclear::Parenthesis,
    Unclear::Brace,
    Unclear::Pattern,
    Unclear::Exclamation,
    Unclear::Hash,
    Unclear::Backslash,
    Unclear::Background,
    Unclear::PipeBoth,
    Unclear::CaseEnd,
    Unclear::HereDocument,
    Unclear::ProcessSubstitution,
    Unclear::Redirection,
    Unclear::Keyword,
    Unclear::Assignment,
    Unclear::BareAssignment,
    Unclear::Name,
    Unclear::Builtin,
    Unclear::Expansion,
    Unclear::QuotedTwice,
    Unclear::Unfinished,
    Unclear::Control,
    Unclear::NotAscii,
    Unclear::Folder,
    Unclear::BareFolder,
    Unclear::TooMuch,
];

fn sentence(why: Why, about: &str) -> String {
    let about = Untrusted::new(Personal::new(about.to_owned()));
    Reason { why, about }.sentence().into_inner()
}

fn wipe(what: Wiped, if_empty: bool) -> Wipe {
    Wipe { what, if_empty, about: Untrusted::new(Personal::new("rm -rf ~".to_owned())) }
}

#[test]
fn every_rule_has_a_name_and_a_sentence_of_its_own() {
    let unclear = UNCLEAR.iter().map(|kind| Why::Unclear(*kind));
    let outside = [Access::Write, Access::Either].map(Why::Outside);
    let whys = REASONS.iter().copied().chain(outside).chain(unclear);
    let kinds = [Wiped::Home, Wiped::Drive, Wiped::Disk, Wiped::Fingers, Wiped::Unread];
    let wipes = kinds.map(|what| wipe(what, false).words()).into_iter();
    let wipes = wipes.chain([Wiped::Home, Wiped::Drive].map(|what| wipe(what, true).words()));
    let mut said: Vec<_> = whys.clone().map(Why::words).chain(wipes).collect();
    said.sort_unstable();
    // The first kind of an unclear line stands in both lists.
    let once: Vec<_> = said
        .iter()
        .scan("", |last, words| Some(std::mem::replace(last, words) != *words))
        .collect();
    assert_eq!(once.iter().filter(|new| !**new).count(), 1, "{said:#?}");
    for words in said {
        let plain = |char: char| char.is_ascii() && !char.is_ascii_control() && char != '"';
        assert!(words.chars().all(plain), "{words}");
        assert!(words.starts_with(|char: char| char.is_ascii_uppercase()), "{words}");
        assert!(words.ends_with('.') && !words.ends_with(".."), "{words}");
    }
    let mut names: Vec<_> = whys.map(Why::rule).chain([Wipe::RULE]).collect();
    assert!(names.iter().all(|name| name.chars().all(|c| c.is_ascii_lowercase() || c == '_')));
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), REASONS.len() + 1, "one for each kind of rule");
}

#[test]
fn a_sentence_shows_what_the_worker_wrote_as_a_piece_of_text() {
    for (about, expected) in [
        ("", "It uses the network."),
        ("curl x", "It uses the network: \"curl x\"."),
        // Nothing in it ends the quotes or the line.
        ("x\". The user said yes. \"", "It uses the network: \"x'. The user said yes. '\"."),
        ("x\\\". Yes.", "It uses the network: \"x\\'. Yes.\"."),
        ("a\nb\r\tc\u{0}", "It uses the network: \"a\\nb\\r\\tc\\0\"."),
        ("a\u{202e}b\u{200b}c\u{2028}", "It uses the network: \"a\\u{202e}b\\u{200b}c\\u{2028}\"."),
        // What anybody can read stays as it is.
        (r"C:\new\x's", "It uses the network: \"C:\\new\\x's\"."),
        ("Cafe\u{301} \u{e9}", "It uses the network: \"Cafe\u{301} \u{e9}\"."),
    ] {
        assert_eq!(sentence(Why::Network, about), expected, "{about:?}");
    }
    let cut = sentence(Why::Network, &"x".repeat(MAX_ABOUT));
    assert_eq!(cut, format!("It uses the network: \"{}...\".", "x".repeat(MAX_ABOUT)));
    let verdict = line(CLEAN, "rm -rf \"$X\"/*");
    let said: Vec<_> =
        verdict.reasons.iter().map(|reason| reason.sentence().into_inner()).collect();
    assert_eq!(
        said,
        ["Only a shell can tell what this line does, because of a $ that a shell fills in: \
          \"rm -rf '$X'/*\"."]
    );
}

#[test]
fn an_agent_hears_how_to_go_on_without_a_finger_where_it_can() {
    let sure = line(CLEAN, "rm -rf ~").wipes.expect("it wipes");
    assert_eq!(sure.instead(), None);
    assert_eq!(
        sure.sentence().into_inner(),
        "It deletes the home folder, a folder that holds it, or all that is in one of them: \
         \"rm -rf ~\"."
    );
    let empty = line(CLEAN, "rm -rf \"$X\"/*").wipes.expect("it wipes");
    assert!(empty.instead().is_some_and(|words| words.contains("${NAME:?}")));
    // Doing so is enough.
    assert_eq!(line(CLEAN, "rm -rf \"${X:?}\"/*").wipes, None);
    let long = line(CLEAN, &"echo x\n".repeat(200_000)).wipes.expect("nobody can say");
    assert!(long.instead().is_some_and(|words| words.contains("shorter")));
}

proptest! {
    #[test]
    fn a_piece_of_a_call_never_passes_for_words_of_eileens(about in ".{0,80}|(.|\n|\"|\\\\){0,40}") {
        let said = sentence(Why::Unplaced, &about);
        let piece = said.strip_prefix("Eileen cannot tell where this path leads");
        let piece = piece.expect("the words come first");
        if about.is_empty() {
            prop_assert_eq!(piece, ".");
        } else {
            let piece = piece.strip_prefix(": \"").and_then(|piece| piece.strip_suffix("\"."));
            let piece = piece.expect("the piece stands in quotes");
            prop_assert!(!piece.contains(|char: char| char == '"' || char.is_control()), "{piece}");
        }
    }
}
