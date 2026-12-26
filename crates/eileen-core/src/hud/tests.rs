//! The HUD's line and the answer panel.

use eileen_contracts::ids::{JobId, TurnId};

use super::{ANSWER_MAX_BYTES, CUT, Hud, LINE_MAX_BYTES, ScreenPart};
use crate::speech::Owner;

const TURN: TurnId = TurnId::from_parts(1, 1);

fn reply() -> Owner {
    Owner::turn(TURN)
}

#[test]
fn the_panel_fits_even_after_json_escaping() {
    let mut hud = Hud::default();
    let text = format!("Start{}", "\0\"é".repeat(ANSWER_MAX_BYTES));
    hud.show_answer("the sky", &text);
    let panel = hud.answer.as_ref().expect("a panel").get();
    let kept = panel.strip_suffix(CUT).expect("a visible cut");
    assert!(text.starts_with(kept), "a complete prefix");
    assert!(kept.ends_with('"'), "the cut falls inside a two-byte character");
    let wire = serde_json::to_string(panel).unwrap();
    assert!(wire.len() <= ANSWER_MAX_BYTES + 2, "{} bytes with quotes", wire.len());
}

/// The HUD gets both as one text.
#[test]
fn a_deep_answer_under_a_reply_is_text_of_its_own_and_both_fit() {
    for (reply, closed) in [
        ("| Nile |", ""),
        ("```\nlet a = 1;", "\n```"),
        ("```\nlet a = 1;\n```", ""),
        ("Code:\n  ~~~ rust\nlet a = 1;", "\n~~~"),
        ("~~~\nlet a = 1;\n~~~\n```\nlet b = 2;", "\n```"),
    ] {
        let mut hud = Hud::default();
        hud.show_answer("the sky", "Blue.");
        assert!(hud.show_reply_part(TURN, reply, ScreenPart::Whole), "it is new");
        assert_eq!(hud.panel(false).unwrap().get(), reply);
        let both = format!("{reply}{closed}\n\n# The sky\nBlue.");
        assert_eq!(hud.panel(true).unwrap().into_inner(), both);
    }
    let long = "\"".repeat(ANSWER_MAX_BYTES);
    for (answer, reply, starts) in [
        (long.as_str(), "| Nile |", "\"| Nile |\\n\\n# The sky\\n\\\""),
        ("Blue.", &long, "\"\\\"\\\""),
    ] {
        let mut hud = Hud::default();
        hud.show_answer("the sky", answer);
        hud.show_reply_part(TURN, reply, ScreenPart::Whole);
        let wire = serde_json::to_string(&hud.panel(true).unwrap()).unwrap();
        assert!(wire.len() <= ANSWER_MAX_BYTES + 2, "{} bytes with quotes", wire.len());
        assert!(wire.starts_with(starts) && wire.contains(CUT), "cut at its end");
    }
}

/// What was on the panel before decides: a deep answer, or as much of another reply.
#[test]
fn a_reply_that_broke_off_is_whole_only_in_the_words_of_a_whole_one() {
    let next = TurnId::from_parts(1, 2);
    for (before, text, whole) in [
        (None, "| Nile |", true),
        (None, "| Rhine |", false),
        (Some(ScreenPart::Whole), "| Nile |", true),
        (Some(ScreenPart::Whole), "| Rhine |", false),
        (Some(ScreenPart::CutShort), "| Nile |", false),
    ] {
        let mut hud = Hud::default();
        match before {
            Some(part) => assert!(hud.show_reply_part(TURN, "| Nile |", part)),
            None => hud.show_answer("the rivers", "| Nile |"),
        }
        hud.show_reply_part(next, text, ScreenPart::CutShort);
        assert!(hud.shows_reply_of(next));
        assert_eq!(hud.shows_all_of(next), whole, "{before:?}, then {text}");
    }
}

#[test]
fn a_line_is_cut_at_its_limit_on_a_character_boundary_and_takes_no_more() {
    let mut hud = Hud::default();
    hud.show(reply(), "Rivers carry water");
    // Two-byte characters from an odd offset, so the limit falls inside one.
    let clause = "\u{e9}".repeat(1_001);
    for _ in 0..4 {
        hud.append(reply(), &clause);
    }
    let line = hud.line().unwrap_or_default().to_owned();
    assert!(line.len() <= LINE_MAX_BYTES, "{} bytes", line.len());
    assert!(line.starts_with("Rivers carry water \u{e9}"), "the start is kept");
    assert!(line.ends_with(CUT), "a cut line says so");
    hud.append(reply(), "And they feed lakes.");
    assert_eq!(hud.line(), Some(line.as_str()), "a full line takes no more");
    hud.show(reply(), "A new line.");
    assert_eq!(hud.line(), Some("A new line."), "a new line starts empty again");
}

#[test]
fn a_line_has_a_text_or_as_much_of_it_as_it_holds() {
    let mut hud = Hud::default();
    assert!(!hud.line_has("Rivers carry water."), "there is no line");
    hud.show(reply(), "Rivers carry water.");
    hud.append(reply(), "They shape valleys.");
    for (text, there) in [
        (" Rivers carry water. ", true),
        ("Rivers carry water. They shape valleys.", true),
        ("Rivers carry water. They shape valleys. They feed lakes.", false),
        ("They shape valleys.", true),
        ("They feed lakes.", false),
    ] {
        assert_eq!(hud.line_has(text), there, "{text}");
    }
    hud.show(reply(), "Rivers ...");
    assert!(!hud.line_has("Rivers carry water."), "a line that was never cut");
    let long = "Rivers carry water. ".repeat(LINE_MAX_BYTES);
    hud.show(reply(), &long);
    assert!(hud.line_has(&long), "as much as fits");
    assert!(!hud.line_has(&long.replace("water", "rain")), "another text");
    assert!(hud.line_with(&long).is_none(), "not all of it");
    let words = hud.line_with("Rivers carry water.").unwrap_or_default();
    assert!(long.starts_with(words) && !words.is_empty(), "to be said, so without the mark");
}

#[test]
fn text_is_added_only_to_a_line_of_the_same_owner() {
    let mut hud = Hud::default();
    hud.show(reply(), "Rivers carry water to the sea.");
    hud.append(reply(), "They shape valleys.");
    assert_eq!(hud.line(), Some("Rivers carry water to the sea. They shape valleys."));
    let announcement = Owner::job(JobId::from_parts(2, 2));
    hud.show(announcement, "The build finished.");
    hud.append(reply(), "And they feed lakes.");
    assert_eq!(
        hud.line(),
        Some("And they feed lakes."),
        "a reply's text never follows another message"
    );
}

#[test]
fn the_last_texts_of_a_line_can_be_taken_back() {
    let line = |texts: &[&str]| {
        let mut hud = Hud::default();
        for text in texts {
            hud.append(reply(), text);
        }
        hud
    };
    let bytes = |texts: &[&str]| texts.iter().map(|text| text.len() + 1).sum::<usize>();
    let (one, two, three) = ("Rivers carry water.", "Sie flie\u{df}en.", "They feed lakes.");
    for (taken, left, had_all) in [
        (&[][..], Some("Rivers carry water. Sie flie\u{df}en. They feed lakes."), true),
        (&[three], Some("Rivers carry water. Sie flie\u{df}en."), true),
        (&[two, three], Some(one), true),
        (&[one, two, three], None, true),
        (&[one, one, two, three], None, false),
    ] {
        let mut hud = line(&[one, two, three]);
        assert_eq!(hud.take_back_last(reply(), bytes(taken)), had_all, "{taken:?}");
        assert_eq!(hud.line(), left, "{taken:?}");
    }

    // What a full line had no room for goes first, and then it takes more again.
    let long = "Rivers carry water. ".repeat(LINE_MAX_BYTES / 40);
    let long = long.trim();
    let mut hud = line(&[one, long, long, long]);
    let full = hud.line().unwrap_or_default().to_owned();
    assert!(full.ends_with(CUT));
    assert!(hud.take_back_last(reply(), bytes(&[long])));
    assert_eq!(hud.line(), Some(full.as_str()), "the last had no room at all");
    assert!(hud.take_back_last(reply(), bytes(&[long])));
    assert_eq!(hud.line(), Some(format!("{one} {long}").as_str()));
    hud.append(reply(), two);
    assert_eq!(hud.line(), Some(format!("{one} {long} {two}").as_str()));

    let mut hud = line(&[one]);
    let other = Owner::turn(TurnId::from_parts(1, 2));
    assert!(!hud.take_back_last(other, 5), "it is another's");
    assert_eq!(hud.line(), Some(one));
}
