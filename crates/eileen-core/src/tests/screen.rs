//! The part of a reply after its `---hud---` line, through `Core::step`: shown on the HUD's
//! panel a whole line at a time and never spoken (BUILD.md section 2.3, "Turn output").

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::BrainEvent;
use eileen_contracts::hud::HudPanel;
use eileen_contracts::jobs::Cost;

use super::{Harness, ask_brain, delta, done, spoken};

/// The Markdown on the HUD's panel, if any.
fn panel(h: &Harness) -> Option<String> {
    if let HudPanel::Markdown(text) = h.hud.as_ref()?.panel.as_ref()? {
        Some(text.get().clone())
    } else {
        None
    }
}

/// Every clause spoken in `effects`.
fn said(effects: &[eileen_contracts::core_io::Effect]) -> Vec<String> {
    spoken(effects).into_iter().flat_map(|(_, clauses)| clauses).collect()
}

#[test]
fn the_screen_part_goes_to_the_panel_a_line_at_a_time_and_is_never_spoken() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, which rivers are longest?");
    let effects =
        h.step(delta(turn, "The Nile, then the Amazon.\n---hud---\n| River | Km |\n| Ni"));
    assert_eq!(said(&effects), ["The Nile, then the Amazon."], "only the spoken part");
    assert_eq!(panel(&h).as_deref(), Some("| River | Km |"), "the first whole line");
    let effects = h.step(delta(turn, "le | 6,650 |"));
    assert!(said(&effects).is_empty(), "nothing of the table is spoken");
    assert_eq!(panel(&h).as_deref(), Some("| River | Km |"), "a half row waits");
    let effects = h.step(done(turn));
    assert!(said(&effects).is_empty(), "nor at the end");
    assert_eq!(
        panel(&h).as_deref(),
        Some("| River | Km |\n| Nile | 6,650 |"),
        "the whole table at the end"
    );
}

#[test]
fn a_reply_shown_only_on_the_panel_is_an_answer() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, show me the rivers");
    assert!(said(&h.step(delta(turn, "---hud---\n# Rivers\n"))).is_empty(), "nothing to say");
    let failed = Input::Brain(BrainEvent::TurnDone {
        instance: 1,
        turn,
        cost: Cost::default(),
        context_tokens: 0,
        is_error: true,
    });
    let effects = h.step(failed);
    assert!(said(&effects).is_empty(), "no apology for an answer on screen: {effects:?}");
    assert_eq!(panel(&h).as_deref(), Some("# Rivers"));
}

#[test]
fn a_stopped_reply_adds_nothing_more_to_the_panel() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, which rivers are longest?");
    h.step(delta(turn, "The Nile.\n---hud---\n| Nile |\n"));
    assert_eq!(panel(&h).as_deref(), Some("| Nile |"));
    h.say("stop");
    h.step(delta(turn, "| Amazon |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h).as_deref(), Some("| Nile |"), "what was shown stays, and no more");
}
