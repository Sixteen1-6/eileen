//! The part of a reply after its `---hud---` line, through `Core::step`: shown on the HUD's
//! panel a whole line at a time and never spoken (BUILD.md section 2.3, "Turn output").

use eileen_contracts::connectors::SidecarEvent;
use eileen_contracts::core_io::{ActivityEvent, Input, UserInput};
use eileen_contracts::harness::{BrainEvent, BrainExit, BrainSlot, WorkerEvent};
use eileen_contracts::hud::{HudInput, HudPanel};
use eileen_contracts::ids::{MonoTime, TurnId, Untrusted, WorkerSessionId};
use eileen_contracts::jobs::Cost;
use eileen_contracts::speech::VoiceEvent;

use super::jobs::worker_ready;
use super::steering::{announcements, start};
use super::{
    Harness, ask_brain, brain_turn, delta, done, end_of_turn, speech, spoken, timer_set, typed,
};

/// The Markdown on the HUD's panel, if any.
fn panel(h: &Harness) -> Option<String> {
    if let HudPanel::Markdown(text) = h.hud.as_ref()?.panel.as_ref()? {
        Some(text.get().clone())
    } else {
        None
    }
}

/// The user closes the panel. Nothing says that it was their own hand, as on a Mac or on Linux, and
/// nothing has to: it agrees to nothing.
pub(super) fn close() -> Input {
    Input::User(UserInput::Hud { input: HudInput::DismissPanel, physical: false })
}

/// The worker `session` is done, and this is what it found.
fn found(session: WorkerSessionId, summary: &str) -> Input {
    let summary = Untrusted::new(summary.to_owned());
    let ended = WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary };
    Input::Worker(session, ended)
}

/// The worker `session` found out more about the sky.
pub(super) fn deep_answer(session: WorkerSessionId) -> Input {
    found(session, "Deep result about the sky.")
}

/// That answer below the name of its job, as it stands under a reply and once that is closed.
const THE_SKY: &str = "# The sky\nDeep result about the sky.";

/// The panel with `reply` on it and that answer under it.
fn over_the_sky(reply: &str) -> String {
    format!("{reply}\n\n{THE_SKY}")
}

/// The short note beside the panel. Nothing is offered as something to say.
pub(super) fn hint(h: &Harness) -> Option<&str> {
    let hud = h.hud.as_ref()?;
    assert!(hud.suggestions.is_empty(), "{:?}", hud.suggestions);
    hud.hint.as_deref()
}

/// The brain's process ends, and it is known why.
fn signed_out() -> Input {
    let reason = BrainExit::SignedOut;
    Input::Brain(BrainEvent::Exited { which: BrainSlot::Primary, instance: 1, code: None, reason })
}

/// What she says at the next pause, heard to its end.
pub(super) fn at_a_pause(h: &mut Harness) -> Vec<String> {
    h.wait(1_000);
    let paused = h.step(Input::Activity(ActivityEvent::PhysicalInput));
    h.hear(&paused)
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

/// Lines that the panel has already leave it as it is while they stream in, so nobody could tell
/// that the second question was answered if all of them are the same.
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
            let under = asked_before && !closed;
            let whole = if under { over_the_sky("# Rivers") } else { "# Rivers".to_owned() };
            assert_eq!(panel(&h), Some(whole), "closed: {closed}");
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
/// with its first line. The deep answer lands before the reply or in the middle of it, and stays
/// under it, since the user asked for that one too.
#[test]
fn a_reply_with_nothing_but_a_screen_part_goes_above_an_older_deep_answer() {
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
        assert_eq!(panel(&h), Some(over_the_sky(whole)));
        let told: &[&str] = if muted { &[] } else { &["The answer is on the HUD."] };
        assert_eq!(announcements(&mut h), told, "it is still there");
    }
}

/// The next reply may take the panel as soon as the answer came, above all when the user was asking
/// for it just then. Nothing she said tells of the one before it, so it stays for the user to find.
#[test]
fn a_deep_answer_that_she_has_not_told_of_stays_under_the_next_reply() {
    let ask = "Eileen, which rivers are longest?";
    for (case, stays) in [
        ("its first sentence was said", false),
        ("she said that it is there", false),
        ("the user closed it", false),
        ("she has yet to say that it is there", true),
        ("she told of another job first", true),
        ("other news took the place of that", true),
        ("the user was asking", true),
        ("muted", true),
        ("muted since", true),
        ("in a call", true),
        ("speech is down", true),
    ] {
        let mut h = Harness::new();
        let (job, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        let turn = match case {
            "its first sentence was said" => {
                h.wait(20_000);
                let brief = h.step(deep_answer(deep));
                assert_eq!(h.hear(&brief).join(" "), "Better answer: Deep result about the sky.");
                ask_brain(&mut h, ask)
            }
            "the user was asking" => {
                let turn = TurnId::from_parts(9, 99);
                let begins =
                    VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 };
                h.step(Input::Voice(begins));
                h.wait(400);
                h.step(deep_answer(deep));
                brain_turn(&h.step(Input::Voice(end_of_turn(turn, ask)))).unwrap().0
            }
            "muted" | "in a call" | "speech is down" => {
                h.step(match case {
                    "muted" => Input::User(UserInput::SetMute(true)),
                    "in a call" => Input::Activity(ActivityEvent::MicInUseElsewhere(true)),
                    _ => speech(SidecarEvent::Exited { code: Some(1) }),
                });
                h.step(deep_answer(deep));
                brain_turn(&h.step(typed(ask))).unwrap().0
            }
            _ => {
                let time = h.say("Eileen, what time is it?");
                if case == "she told of another job first" {
                    h.core.queue_test_announcement(job, "Another job is done.");
                }
                h.step(deep_answer(deep));
                h.hear(&time);
                match case {
                    "she said that it is there" => {
                        assert_eq!(at_a_pause(&mut h), ["The answer is on the HUD."]);
                    }
                    "she told of another job first" => {
                        assert_eq!(at_a_pause(&mut h), ["Another job is done."]);
                    }
                    "the user closed it" => drop(h.step(close())),
                    "other news took the place of that" => {
                        for n in 0..4 {
                            h.core.queue_test_announcement(job, &format!("Job {n} is done."));
                        }
                    }
                    "muted since" => drop(h.step(Input::User(UserInput::SetMute(true)))),
                    _ => {}
                }
                brain_turn(&h.step(typed(ask))).unwrap().0
            }
        };
        h.step(delta(turn, "The Nile.\n---hud---\n| Nile |\n"));
        assert_eq!(panel(&h).as_deref(), Some("| Nile |"), "{case}: alone while it comes in");
        h.wait(200);
        h.step(delta(turn, "| Amazon |\n"));
        assert_eq!(panel(&h).as_deref(), Some("| Nile |\n| Amazon |"), "{case}: so it only grows");
        h.step(done(turn));
        let reply = "| Nile |\n| Amazon |";
        let whole = if stays { over_the_sky(reply) } else { reply.to_owned() };
        assert_eq!(panel(&h), Some(whole), "{case}");
    }
}

/// It would be told to whoever has read it already, or belong to nothing on the panel.
#[test]
fn what_stays_under_a_reply_goes_with_it() {
    for next in ["closed", "another reply", "another deep answer", "the same reply again"] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        let (_, other) = start(&mut h, "deep_answer", "the sea");
        h.step(Input::Worker(other, worker_ready()));
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(deep_answer(deep));
        h.step(delta(turn, "---hud---\n| Nile |\n"));
        h.step(done(turn));
        assert_eq!(panel(&h), Some(over_the_sky("| Nile |")), "{next}");
        let left = match next {
            "closed" => {
                h.step(close());
                assert_eq!(
                    panel(&h).as_deref(),
                    Some(THE_SKY),
                    "it had no room under a long reply"
                );
                h.step(close());
                None
            }
            "another deep answer" => {
                h.step(found(other, "Deep result about the sea."));
                Some("Deep result about the sea.".to_owned())
            }
            "another reply" => {
                let turn = ask_brain(&mut h, "Eileen, show me the lakes");
                assert_eq!(panel(&h), Some(over_the_sky("| Nile |")), "not with the question");
                h.step(delta(turn, "---hud---\n| Baikal |\n"));
                h.step(done(turn));
                Some("| Baikal |".to_owned())
            }
            _ => {
                let turn = ask_brain(&mut h, "Eileen, show me the rivers");
                h.step(delta(turn, "---hud---\n| Nile |\n"));
                assert_eq!(said(&h.step(done(turn))), ["The answer is still on the HUD."]);
                Some(over_the_sky("| Nile |"))
            }
        };
        assert_eq!(panel(&h), left, "{next}");
        let there = matches!(next, "another deep answer" | "the same reply again");
        let told: &[&str] = if there { &["The answer is on the HUD."] } else { &[] };
        assert_eq!(announcements(&mut h), told, "{next}: only of one that is there");
    }
}

/// The user asked to see it again before she could say that it is there.
#[test]
fn a_deep_answer_that_the_reply_repeats_is_shown_once_and_told_of_once() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let time = h.say("Eileen, what time is it?");
    h.step(deep_answer(deep));
    h.hear(&time);
    let turn = brain_turn(&h.step(typed("show me that again"))).unwrap().0;
    h.step(delta(turn, "---hud---\nDeep result about the sky.\n"));
    let there = h.step(done(turn));
    assert_eq!(h.hear(&there), ["The answer is still on the HUD."]);
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."));
    assert_eq!(at_a_pause(&mut h), Vec::<String>::new(), "she has said so");
}

/// What she says for the question after it is about something else.
#[test]
fn a_question_that_gets_no_answer_leaves_the_news_of_a_deep_one() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let time = h.say("Eileen, what time is it?");
    h.step(deep_answer(deep));
    h.hear(&time);
    let turn = brain_turn(&h.step(typed("show me the rivers"))).unwrap().0;
    let sorry = h.step(done(turn));
    assert_eq!(h.hear(&sorry), ["Sorry, I could not get an answer to that."]);
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."));
    assert_eq!(at_a_pause(&mut h), ["The answer is on the HUD."]);
}

/// It is left out while the reply comes in, and may have no room under one that is whole, so what
/// the user closes is the reply alone.
#[test]
fn a_deep_answer_comes_back_when_the_reply_above_it_is_closed() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let time = h.say("Eileen, what time is it?");
    h.step(deep_answer(deep));
    h.hear(&time);
    let turn = brain_turn(&h.step(typed("show me the rivers"))).unwrap().0;
    h.step(delta(turn, "---hud---\n| Nile |\n"));
    assert_eq!(panel(&h).as_deref(), Some("| Nile |"));
    h.step(close());
    assert_eq!(panel(&h).as_deref(), Some(THE_SKY), "by its name: this is not about rivers");
    h.wait(200);
    h.step(delta(turn, "| Amazon |\n"));
    assert!(said(&h.step(done(turn))).is_empty(), "the user closed it");
    assert_eq!(panel(&h).as_deref(), Some(THE_SKY), "no more of the reply");
    let turn = brain_turn(&h.step(typed("show me the lakes"))).unwrap().0;
    h.step(delta(turn, "---hud---\n| Baikal |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h), Some(over_the_sky("| Baikal |")), "she has yet to tell of it");
    h.step(close());
    assert_eq!(panel(&h).as_deref(), Some(THE_SKY));
    assert_eq!(announcements(&mut h), ["The answer is on the HUD."]);
    h.step(close());
    assert_eq!(panel(&h), None);
}

/// Its name above it says whose words they are, so the same words from another answer are news.
#[test]
fn the_same_words_from_another_answer_lose_the_name_above_them() {
    for by_a_job in [false, true] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        let time = h.say("Eileen, what time is it?");
        h.step(deep_answer(deep));
        h.hear(&time);
        let turn = brain_turn(&h.step(typed("show me the rivers"))).unwrap().0;
        h.step(delta(turn, "---hud---\n| Nile |\n"));
        h.step(done(turn));
        h.step(close());
        assert_eq!(panel(&h).as_deref(), Some(THE_SKY));
        assert_eq!(at_a_pause(&mut h), ["The answer is on the HUD."]);
        if by_a_job {
            let (_, deep) = start(&mut h, "deep_answer", "the weather");
            h.step(Input::Worker(deep, worker_ready()));
            h.step(deep_answer(deep));
        } else {
            let turn = brain_turn(&h.step(typed("show me that again"))).unwrap().0;
            h.step(delta(turn, "---hud---\nDeep result about the sky."));
            assert_eq!(said(&h.step(done(turn))), ["The answer is still on the HUD."]);
        }
        assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "{by_a_job}");
    }
}

/// She tells of it while it stands under a reply, so once it is back on the panel the next reply
/// takes its place, as it does with any older answer.
#[test]
fn a_deep_answer_that_she_told_of_under_a_reply_is_not_kept_under_the_next() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let time = h.say("Eileen, what time is it?");
    h.step(deep_answer(deep));
    h.hear(&time);
    let turn = brain_turn(&h.step(typed("show me the rivers"))).unwrap().0;
    h.step(delta(turn, "---hud---\n| Nile |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h), Some(over_the_sky("| Nile |")));
    assert_eq!(at_a_pause(&mut h), ["The answer is on the HUD."]);
    h.step(close());
    assert_eq!(panel(&h).as_deref(), Some(THE_SKY));
    let turn = brain_turn(&h.step(typed("show me the lakes"))).unwrap().0;
    h.step(delta(turn, "---hud---\n| Baikal |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h).as_deref(), Some("| Baikal |"));
}

/// Two questions in a row, so the panel had it for a moment only, and then under half a reply.
#[test]
fn a_deep_answer_stays_when_the_reply_above_it_is_cut_off_by_the_next_question() {
    for (told, stays) in [(false, true), (true, false)] {
        let mut h = Harness::new();
        let (_, deep) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(deep, worker_ready()));
        let time = h.say("Eileen, what time is it?");
        h.step(deep_answer(deep));
        h.hear(&time);
        let turn = brain_turn(&h.step(typed("show me the rivers"))).unwrap().0;
        h.step(delta(turn, "---hud---\n| Nile |\n"));
        let stop = h.step(typed("stop"));
        h.hear(&stop);
        assert_eq!(panel(&h), Some(over_the_sky("| Nile |")), "told: {told}");
        if told {
            assert_eq!(at_a_pause(&mut h), ["The answer is on the HUD."]);
        }
        let turn = brain_turn(&h.step(typed("show me the lakes"))).unwrap().0;
        h.step(delta(turn, "---hud---\n| Baikal |\n"));
        h.step(done(turn));
        let lakes = "| Baikal |";
        let whole = if stays { over_the_sky(lakes) } else { lakes.to_owned() };
        assert_eq!(panel(&h), Some(whole), "told: {told}");
    }
}

/// The deep answer kept the panel from the reply, whose words say that something is there.
#[test]
fn a_reply_shows_its_screen_part_once_the_deep_answer_in_its_place_is_closed() {
    let mut h = Harness::new();
    let (_, deep) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(deep, worker_ready()));
    let turn = ask_brain(&mut h, "Eileen, show me the rivers");
    h.step(deep_answer(deep));
    h.step(delta(turn, "Here they are.\n---hud---\n| Nile |\n"));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "it keeps the panel");
    h.step(close());
    assert_eq!(panel(&h), None);
    h.wait(200);
    h.step(delta(turn, "| Amazon |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h).as_deref(), Some("| Nile |\n| Amazon |"));
}

/// The brain writes the next answer, and one lookup that the user asked for finds something while
/// the other finds nothing. The hint is all that tells of the second.
#[test]
fn a_reply_above_a_deep_answer_leaves_the_hint_about_another_lookup() {
    let mut h = Harness::new();
    let (_, sky) = start(&mut h, "deep_answer", "the sky");
    h.step(Input::Worker(sky, worker_ready()));
    let (_, sea) = start(&mut h, "deep_answer", "the sea");
    h.step(Input::Worker(sea, worker_ready()));
    let turn = ask_brain(&mut h, "Eileen, show me the rivers");
    h.step(deep_answer(sky));
    h.step(found(sea, ""));
    h.step(delta(turn, "---hud---\n| Nile |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h), Some(over_the_sky("| Nile |")));
    assert_eq!(hint(&h), Some("I couldn't find an answer for the sea."));
}

/// The first line of an answer is all that ever came, so that it is on the HUD is no answer.
#[test]
fn a_reply_that_breaks_off_at_the_same_line_again_is_told_why() {
    let why = "Claude Code is not signed in, so I can't answer: sign in to it, then ask me again.";
    let mut h = Harness::new();
    for told in [&[][..], &[why], &[why]] {
        let turn = ask_brain(&mut h, "Eileen, show me the rivers");
        h.step(delta(turn, "---hud---\n| River | Length |\n"));
        let end = h.step(signed_out());
        assert_eq!(said(&end), told);
        h.hear(&end);
        assert_eq!(panel(&h).as_deref(), Some("| River | Length |"));
    }
    let turn = ask_brain(&mut h, "Eileen, show me the rivers");
    h.step(delta(turn, "---hud---\n| River | Length |\n"));
    let there = h.step(done(turn));
    assert_eq!(said(&there), ["The answer is still on the HUD."], "this time it is all of it");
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
    let why = h.step(delta(turn, "Rayleigh scattering.\n---hud---\n| a |\n"));
    assert_eq!(panel(&h).as_deref(), Some("| a |"));
    h.step(deep_answer(deep));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "the deep answer lands");
    h.wait(200);
    h.step(delta(turn, "| b |\n"));
    h.step(done(turn));
    assert_eq!(panel(&h).as_deref(), Some("Deep result about the sky."), "and keeps the panel");
    h.hear(&why);
    assert_eq!(at_a_pause(&mut h), ["The answer is on the HUD."]);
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
