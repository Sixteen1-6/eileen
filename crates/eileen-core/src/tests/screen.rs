//! The part of a reply after its `---hud---` line, through `Core::step`: shown on the HUD's
//! panel a whole line at a time and never spoken (BUILD.md section 2.3, "Turn output").

use eileen_contracts::core_io::{Input, UserInput};
use eileen_contracts::harness::{BrainEvent, WorkerEvent};
use eileen_contracts::hud::{HudInput, HudPanel};
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::jobs::Cost;

use super::jobs::worker_ready;
use super::steering::start;
use super::{Harness, ask_brain, brain_turn, delta, done, spoken, timer_set};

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

/// The panel does not change then, so nobody could tell that the second question was answered.
#[test]
fn a_reply_that_the_panel_shows_already_is_said_to_be_there() {
    for (part, told) in
        [("# Rivers\n", vec!["The answer is still on the HUD."]), ("# Rivers\n- Nile\n", vec![])]
    {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, "---hud---\n# Rivers\n"));
        assert!(said(&h.step(done(turn))).is_empty(), "it was seen to come");
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        let effects = h.step(delta(turn, &format!("---hud---\n{part}")));
        assert!(said(&effects).is_empty(), "nothing before the turn ends: {effects:?}");
        assert_eq!(said(&h.step(done(turn))), told, "{part:?}");
    }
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

#[test]
fn a_run_of_lines_changes_the_panel_at_most_ten_times_a_second() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, list the rivers");
    h.step(delta(turn, "Here.\n---hud---\n- Nile\n"));
    let shown = h.hud_sent;
    let effects = h.step(delta(turn, "- Amazon\n"));
    assert_eq!(panel(&h).as_deref(), Some("- Nile"), "the next line waits");
    assert_eq!(h.hud_sent, shown, "and nothing is resent for it");
    let (timer, at) = timer_set(&effects).expect("a timer for the line held back");
    assert_eq!(at, MonoTime(h.now_ms * 1_000_000 + 100_000_000), "a tenth of a second on");
    h.wait(100);
    // The brain stalls (a tool call mid-reply): the timer alone shows the held line.
    h.step(Input::Timer(timer));
    assert_eq!(panel(&h).as_deref(), Some("- Nile\n- Amazon"), "shown without another delta");
    h.wait(100);
    h.step(delta(turn, "- Yangtze\n"));
    assert_eq!(panel(&h).as_deref(), Some("- Nile\n- Amazon\n- Yangtze"), "and the next at once");
}

#[test]
fn a_deep_answer_that_lands_before_the_screen_part_keeps_the_panel() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let turn = ask_brain(&mut h, "Eileen, why is the sky blue?");
    h.step(delta(turn, "Rayleigh scattering. "));
    let summary = Untrusted::new("Deep result about the sky.".to_owned());
    h.step(Input::Worker(
        deep,
        WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary },
    ));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "the deep answer lands");
    h.step(delta(turn, "\n---hud---\n| a |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "and keeps the panel");
}

/// The user asked for it last, and she would have to say that she has no answer.
#[test]
fn a_reply_with_nothing_but_a_screen_part_takes_the_panel_from_an_older_deep_answer() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let turn = ask_brain(&mut h, "Eileen, show me the rivers");
    let summary = Untrusted::new("Deep result about the sky.".to_owned());
    h.step(Input::Worker(
        deep,
        WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary },
    ));
    h.step(delta(turn, "---hud---\n| Nile |\n"));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "more may come");
    assert!(said(&h.step(done(turn))).is_empty(), "no apology for an answer on screen");
    assert_eq!(panel(&h).as_deref(), Some("| Nile |"));
}

#[test]
fn a_deep_answer_or_a_close_takes_the_panel_from_a_streaming_reply() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let turn = ask_brain(&mut h, "Eileen, why is the sky blue?");
    h.step(delta(turn, "Rayleigh scattering.\n---hud---\n| a |\n"));
    assert_eq!(panel(&h).as_deref(), Some("| a |"));
    let summary = Untrusted::new("Deep result about the sky.".to_owned());
    h.step(Input::Worker(
        deep,
        WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary },
    ));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "the deep answer lands");
    h.wait(200);
    h.step(delta(turn, "| b |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "and keeps the panel");
    let turn = ask_brain(&mut h, "Eileen, which rivers are longest?");
    h.step(delta(turn, "The Nile.\n---hud---\n| Nile |\n"));
    assert_eq!(panel(&h).as_deref(), Some("| Nile |"), "a newer reply takes it");
    let close = UserInput::Hud { input: HudInput::DismissPanel, physical: true };
    h.step(Input::User(close));
    assert_eq!(panel(&h), None, "closed");
    h.wait(200);
    h.step(delta(turn, "| Amazon |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h), None, "and stays closed");
}

#[test]
fn a_reply_answered_only_on_the_panel_is_not_asked_again() {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, show me the rivers");
    h.step(delta(turn, "---hud---\n| Nile |\n"));
    let (_, message) = brain_turn(&h.say("Eileen, and lakes")).expect("a new brain turn");
    assert!(message.contains("[heard] Eileen, and lakes"), "{message}");
    assert!(!message.contains("rivers"), "the answered request is not sent again: {message}");
}
