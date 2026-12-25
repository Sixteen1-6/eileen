//! The part of a reply after its `---hud---` line, through `Core::step`: shown on the HUD's
//! panel a whole line at a time and never spoken (BUILD.md section 2.3, "Turn output").

use eileen_contracts::core_io::{ActivityEvent, Input, UserInput};
use eileen_contracts::harness::{BrainEvent, BrainExit, BrainSlot, WorkerEvent};
use eileen_contracts::hud::{HudInput, HudPanel};
use eileen_contracts::ids::{MonoTime, Untrusted, WorkerSessionId};
use eileen_contracts::jobs::Cost;

use super::jobs::worker_ready;
use super::steering::{announcements, start};
use super::{Harness, ask_brain, brain_turn, delta, done, spoken, timer_set, typed};

/// The Markdown on the HUD's panel, if any.
fn panel(h: &Harness) -> Option<String> {
    if let HudPanel::Markdown(text) = h.hud.as_ref()?.panel.as_ref()? {
        Some(text.get().clone())
    } else {
        None
    }
}

/// The user closes the panel.
fn close() -> Input {
    Input::User(UserInput::Hud { input: HudInput::DismissPanel, physical: true })
}

/// The worker `session` found out more about the sky.
fn deep_answer(session: WorkerSessionId) -> Input {
    let summary = Untrusted::new("Deep result about the sky.".to_owned());
    let found = WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary };
    Input::Worker(session, found)
}

/// The hints beside the panel.
fn hints(h: &Harness) -> &[String] {
    h.hud.as_ref().map_or(&[], |hud| &hud.suggestions)
}

/// The brain's process ends, and it is known why.
fn signed_out() -> Input {
    let reason = BrainExit::SignedOut;
    Input::Brain(BrainEvent::Exited { which: BrainSlot::Primary, instance: 1, code: None, reason })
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

/// Lines that the panel has already leave it as it is while they stream in, so nobody could tell that
/// the second question was answered if all of them are the same.
#[test]
fn a_reply_that_the_panel_shows_already_is_said_to_be_there() {
    let shown = "# Rivers\n- Nile\n- Amazon";
    let there = "The answer is still on the HUD.";
    for (part, told) in [
        (shown, vec![there]),
        ("# Rivers\n- Nile\n- Amazon\n", vec![there]),
        ("# Rivers\n- Nile\n", vec![]),
        ("# Rivers\n- Nile\n- Rhine\n", vec![]),
        ("# Rivers\n- Nile\n- Amazon\n- Rhine", vec![]),
    ] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, &format!("---hud---\n{shown}")));
        assert!(said(&h.step(done(turn))).is_empty(), "it was seen to come");
        let mut panels = vec![panel(&h).unwrap()];
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        for line in std::iter::once("---hud---\n").chain(part.split_inclusive('\n')) {
            h.wait(150);
            let effects = h.step(delta(turn, line));
            assert!(said(&effects).is_empty(), "nothing before the turn ends: {effects:?}");
            panels.push(panel(&h).unwrap());
        }
        assert_eq!(said(&h.step(done(turn))), told, "{part:?}");
        panels.push(panel(&h).unwrap());
        panels.dedup();
        let mut expected = vec![shown, part.trim()];
        expected.dedup();
        assert_eq!(panels, expected, "{part:?}: it changes once at most");
    }
}

/// The panel had the first lines already, so nobody saw the answer come. What takes the panel away
/// then, the user or an older question's deep answer, does not take the answer with it.
#[test]
fn a_reply_whose_panel_went_before_it_was_seen_to_come_shows_at_its_end() {
    for closed in [true, false] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        for asked_before in [false, true] {
            let turn = ask_brain(&mut h, "Eileen, show me the rivers");
            h.step(delta(turn, "---hud---\n# Rivers\n"));
            if asked_before {
                h.step(if closed { close() } else { deep_answer(deep) });
                assert_ne!(panel(&h).as_deref(), Some("# Rivers"), "closed: {closed}");
            }
            assert!(said(&h.step(done(turn))).is_empty(), "closed: {closed}");
            assert_eq!(panel(&h).as_deref(), Some("# Rivers"), "closed: {closed}");
        }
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

/// The user has an answer in the reply's words, spoken or on the HUD's line.
#[test]
fn a_deep_answer_that_lands_before_the_screen_part_keeps_the_panel() {
    for muted in [false, true] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        h.step(Input::User(UserInput::SetMute(muted)));
        let turn = brain_turn(&h.step(typed("why is the sky blue?"))).unwrap().0;
        h.step(delta(turn, "Rayleigh scattering. "));
        h.step(deep_answer(deep));
        assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "it lands");
        h.step(delta(turn, "\n---hud---\n| a |\n"));
        h.step(done(turn));
        assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "muted: {muted}");
    }
}

/// The user asked for it last, and she would have to say that she has no answer, or leave the user
/// with its first line. The deep answer lands before the reply or in the middle of it.
#[test]
fn a_reply_with_nothing_but_a_screen_part_takes_the_panel_from_an_older_deep_answer() {
    // Muted, she would never tell of the older one.
    for (begun, muted) in [(false, false), (true, false), (true, true)] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        h.step(Input::User(UserInput::SetMute(muted)));
        let turn = brain_turn(&h.step(typed("show me the rivers"))).unwrap().0;
        let (before, after) =
            if begun { ("---hud---\n| River |\n", "") } else { ("", "---hud---\n") };
        h.step(delta(turn, before));
        h.step(deep_answer(deep));
        h.wait(200);
        h.step(delta(turn, &format!("{after}| Nile |\n")));
        assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "more may come");
        assert!(said(&h.step(done(turn))).is_empty(), "no apology for an answer on screen");
        let whole = if begun { "| River |\n| Nile |" } else { "| Nile |" };
        assert_eq!(panel(&h).as_deref(), Some(whole));
        assert!(announcements(&mut h).is_empty(), "nothing about the panel that went");
        assert_eq!(hints(&h), ["Also looked up the sky."], "the user asked for that one too");
    }
}

/// "The answer is on the HUD." waits for a pause, and is not true any more once the next reply has
/// the panel.
#[test]
fn a_deep_answer_that_leaves_the_panel_before_she_told_of_it_leaves_a_hint() {
    for (told, closed) in [(false, false), (true, false), (false, true)] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        let time = h.say("Eileen, what time is it?");
        h.step(deep_answer(deep));
        h.hear(&time);
        if told {
            h.wait(1_000);
            let paused = h.step(Input::Activity(ActivityEvent::PhysicalInput));
            assert_eq!(said(&paused), ["The answer is on the HUD."]);
        }
        if closed {
            h.step(close());
        }
        let turn = ask_brain(&mut h, "Eileen, which rivers are longest?");
        h.step(delta(turn, "The Nile.\n---hud---\n| Nile |\n"));
        assert_eq!(panel(&h).as_deref(), Some("| Nile |"));
        let hinted: &[&str] = if told || closed { &[] } else { &["Also looked up the sky."] };
        assert_eq!(hints(&h), hinted, "told: {told}, closed: {closed}");
    }
}

/// The part of an answer that came would shrink the panel that has it whole, take one that is whole
/// from the user, and pass for the answer.
#[test]
fn a_reply_that_breaks_off_leaves_a_better_panel_alone_and_she_says_why() {
    let why = "Claude Code is not signed in, so I can't answer: sign in to it, then ask me again.";
    let whole = "| River |\n| Nile |";
    for (part, told) in [
        ("| River |\n", why),
        ("| Riv", why),
        // All of it came, as far as anyone can see.
        ("| River |\n| Nile |", "The answer is still on the HUD."),
    ] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, &format!("---hud---\n{whole}")));
        h.step(done(turn));
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, &format!("---hud---\n{part}")));
        assert_eq!(said(&h.step(signed_out())), [told], "{part:?}");
        assert_eq!(panel(&h).as_deref(), Some(whole), "{part:?}");
    }
    for begun in [false, true] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        let (before, after) =
            if begun { ("---hud---\n| River |\n", "") } else { ("", "---hud---\n") };
        h.step(delta(turn, before));
        h.step(deep_answer(deep));
        h.wait(200);
        h.step(delta(turn, &format!("{after}| Nile |\n")));
        assert_eq!(said(&h.step(signed_out())), [why], "begun: {begun}");
        assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "begun: {begun}");
    }
}

/// The user saw the answer come and closed it, so it does not come back, even over a deep answer
/// that has the panel since, nor once the user has closed that one too.
#[test]
fn a_reply_that_the_user_closed_does_not_come_back() {
    for (deep_answer_since, closed_too) in [(false, false), (true, false), (true, true)] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, "---hud---\n| River |\n"));
        h.step(close());
        if deep_answer_since {
            h.step(deep_answer(deep));
        }
        if closed_too {
            h.step(close());
        }
        let left = panel(&h);
        h.wait(200);
        h.step(delta(turn, "| Nile |\n"));
        assert!(said(&h.step(done(turn))).is_empty(), "it was seen to come");
        assert_eq!(panel(&h), left, "a deep answer: {deep_answer_since}, closed: {closed_too}");
    }
}

#[test]
fn a_deep_answer_or_a_close_takes_the_panel_from_a_streaming_reply() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let turn = ask_brain(&mut h, "Eileen, why is the sky blue?");
    h.step(delta(turn, "Rayleigh scattering.\n---hud---\n| a |\n"));
    assert_eq!(panel(&h).as_deref(), Some("| a |"));
    h.step(deep_answer(deep));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "the deep answer lands");
    h.wait(200);
    h.step(delta(turn, "| b |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "and keeps the panel");
    let turn = ask_brain(&mut h, "Eileen, which rivers are longest?");
    h.step(delta(turn, "The Nile.\n---hud---\n| Nile |\n"));
    assert_eq!(panel(&h).as_deref(), Some("| Nile |"), "a newer reply takes it");
    h.step(close());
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
