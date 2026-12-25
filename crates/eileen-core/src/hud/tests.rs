//! The HUD's line and the answer panel.

use eileen_contracts::ids::{JobId, TurnId};

use super::{ANSWER_MAX_BYTES, CUT, Hud, LINE_MAX_BYTES};
use crate::speech::Owner;

fn reply() -> Owner {
    Owner::turn(TurnId::from_parts(1, 1))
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
