//! Invariant 11 on hand-built steps: a deep answer missing from the panel, a fast reply that
//! starts after the deep answer replaced it, an answer said in full or twice, and one said
//! although it landed while the user talked; and the steps that keep it.

use eileen_contracts::bus::{BusEvent, SpeakCause};
use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::core_io::{Effect, Input};
use eileen_contracts::hud::{Corner, HudLayout, HudPanel, HudState, Indicators, MicState};
use eileen_contracts::ids::{Envelope, JobId, MonoTime, TraceCtx, TurnId, Untrusted, WallTime};
use eileen_contracts::jobs::{Job, JobKind, JobStatus};
use eileen_contracts::speech::VoiceEvent;

use super::jobs::{report, saved};
use super::{in_job, in_turn, job, speak, turn};
use crate::invariants::{SpeedsWatch, Violation};

const ANSWER: &str = "The noodle bar is open. It is five minutes away. The cafe is closed.";
const BRIEF: &str = "Better answer: The noodle bar is open. It is five minutes away.";
const FAST: &str = "I'm checking the hours.";

/// A deep answer turn 1 dispatched, as its first row saves it.
fn lookup() -> Job {
    let mut row = report();
    row.spec.kind = JobKind::DeepAnswer;
    row
}

fn at(ctx: TraceCtx, body: Effect) -> Envelope<Effect> {
    Envelope { seq: 1, at: WallTime(0), mono: MonoTime(0), ctx, body }
}

fn accepted(row: &Job) -> Envelope<Effect> {
    at(in_job(row.id), saved(row, JobStatus::Queued))
}

fn landed(id: JobId, text: &str) -> Envelope<Effect> {
    let summary = Untrusted::new(text.to_owned());
    at(in_job(id), Effect::Emit(BusEvent::JobCompleted { job: id, summary, artifacts: vec![] }))
}

fn panel(text: Option<&str>) -> Envelope<Effect> {
    let state = HudState {
        v: 1,
        layout: HudLayout {
            corner: Corner::TopRight,
            scale_pct: 100,
            opacity_pct: 90,
            show_transcript: true,
            high_contrast: false,
        },
        mic: MicState::Muted,
        conversation: None,
        heard: None,
        speaking: None,
        jobs: Vec::new(),
        approvals: Vec::new(),
        intent: None,
        input_lock: None,
        lease: None,
        watch: None,
        panel: text.map(|text| HudPanel::Markdown(Untrusted::new(text.to_owned()))),
        suggestions: Vec::new(),
        first_run: None,
        indicators: Indicators::default(),
    };
    at(TraceCtx::default(), Effect::Hud(Box::new(state)))
}

/// What a deep answer's arrival does when the core keeps the invariant: the panel shows it.
fn arrives(id: JobId, text: &str) -> Vec<Envelope<Effect>> {
    vec![landed(id, text), panel(Some(text))]
}

fn says(ctx: TraceCtx, cause: SpeakCause, text: &str) -> Envelope<Effect> {
    let started = BusEvent::Speaking { speak: speak(1), cause, text: text.to_owned() };
    at(ctx, Effect::Emit(started))
}

fn fast_reply(t: TurnId) -> Envelope<Effect> {
    says(in_turn(t), SpeakCause::Reply, FAST)
}

fn brief(j: JobId) -> Envelope<Effect> {
    says(in_job(j), SpeakCause::Reply, BRIEF)
}

fn user_starts(watch: &mut SpeedsWatch) {
    let started = VoiceEvent::SpeechStarted { turn: turn(2), source: 0, replayed: false };
    watch.input(&Input::Voice(started));
}

/// Steps the watch through each step's effects; the first violation.
fn run(watch: &mut SpeedsWatch, steps: Vec<Vec<Envelope<Effect>>>) -> Result<(), Violation> {
    steps.into_iter().try_for_each(|effects| watch.step(&effects))
}

fn broken(result: Result<(), Violation>, says: &str) {
    let error = result.unwrap_err();
    assert_eq!((error.number, error.name), (11, SpeedsWatch::NAME), "{error}");
    assert!(error.detail.contains(says), "{error}");
}

#[test]
fn a_deep_answer_that_lands_reaches_the_panel_in_that_step() {
    let row = lookup();
    let mut watch = SpeedsWatch::default();
    let shown = run(&mut watch, vec![vec![accepted(&row)], arrives(row.id, ANSWER)]);
    assert_eq!(shown, Ok(()), "the panel shows the answer");
    let mut watch = SpeedsWatch::default();
    let unseen = vec![landed(row.id, ANSWER), panel(Some("an older answer"))];
    broken(run(&mut watch, vec![vec![accepted(&row)], unseen]), "not its text");
    let mut watch = SpeedsWatch::default();
    broken(run(&mut watch, vec![vec![accepted(&row)], vec![landed(row.id, ANSWER)]]), "None");
}

#[test]
fn the_answer_replaces_a_fast_reply_that_had_not_started() {
    let row = lookup();
    let mut watch = SpeedsWatch::default();
    let late = vec![vec![accepted(&row)], arrives(row.id, ANSWER), vec![fast_reply(turn(1))]];
    broken(run(&mut watch, late), "started after deep answer");
    let mut watch = SpeedsWatch::default();
    let playing = vec![
        vec![accepted(&row), fast_reply(turn(1))],
        arrives(row.id, ANSWER),
        vec![fast_reply(turn(1))],
    ];
    assert_eq!(run(&mut watch, playing), Ok(()), "a reply already playing goes on");
    let mut watch = SpeedsWatch::default();
    let before = vec![vec![fast_reply(turn(1))], vec![accepted(&row)], arrives(row.id, ANSWER)];
    let again = vec![fast_reply(turn(1))];
    assert_eq!(run(&mut watch, before), Ok(()), "the reply began before the dispatch");
    assert_eq!(watch.step(&again), Ok(()), "and goes on after the answer");
    let mut watch = SpeedsWatch::default();
    let other = vec![vec![accepted(&row)], arrives(row.id, ANSWER), vec![fast_reply(turn(2))]];
    assert_eq!(run(&mut watch, other), Ok(()), "a later turn's reply is its own");
}

#[test]
fn the_user_never_hears_the_whole_answer() {
    let row = lookup();
    let mut watch = SpeedsWatch::default();
    let whole = says(in_job(row.id), SpeakCause::Reply, &format!("Better answer: {ANSWER}"));
    let steps = vec![vec![accepted(&row)], arrives(row.id, ANSWER), vec![whole]];
    broken(run(&mut watch, steps), "3 sentences");
    let mut watch = SpeedsWatch::default();
    let read = says(in_job(row.id), SpeakCause::Announcement, ANSWER);
    let steps = vec![vec![accepted(&row)], arrives(row.id, ANSWER), vec![read]];
    broken(run(&mut watch, steps), "more than its two-sentence brief");
    let mut watch = SpeedsWatch::default();
    let short = "It is open. It closes at nine.";
    let steps = vec![vec![accepted(&row)], arrives(row.id, short), vec![brief(row.id)]];
    assert_eq!(run(&mut watch, steps), Ok(()), "two sentences are their own brief");
}

#[test]
fn the_answer_is_said_at_most_once() {
    let row = lookup();
    let mut watch = SpeedsWatch::default();
    let once = vec![vec![accepted(&row)], arrives(row.id, ANSWER), vec![brief(row.id)]];
    assert_eq!(run(&mut watch, once), Ok(()), "the brief once");
    broken(watch.step(&[brief(row.id)]), "said 2 times");
}

#[test]
fn an_answer_that_lands_while_the_user_talks_is_never_said() {
    let row = lookup();
    let mut watch = SpeedsWatch::default();
    user_starts(&mut watch);
    let steps = vec![vec![accepted(&row)], arrives(row.id, ANSWER)];
    assert_eq!(run(&mut watch, steps), Ok(()), "it waits on the panel");
    watch.input(&Input::Voice(VoiceEvent::SpeechEnded { turn: turn(2) }));
    broken(watch.step(&[brief(row.id)]), "while the user was talking");
}

/// How the user stops talking: its name, the input, and the effects of the step after.
type Stop = (&'static str, Option<Input>, Vec<Envelope<Effect>>);

#[test]
fn the_user_stops_talking_at_the_end_of_speech_a_mute_or_the_speech_process_going_down() {
    let row = lookup();
    let mute = |muted| at(TraceCtx::default(), Effect::Emit(BusEvent::MuteChanged { muted }));
    let kill =
        at(TraceCtx::default(), Effect::Sidecar(SidecarId::Speech, SidecarCmd::HangDumpThenKill));
    let exited = Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { code: Some(1) });
    let ended = Input::Voice(VoiceEvent::EndOfTurn {
        turn: turn(2),
        text: eileen_contracts::ids::Personal::new("yes".to_owned()),
        smart_turn_pct: 90,
        silence_ms: 250,
        asr_confidence_pct: 95,
        reason: eileen_contracts::speech::TurnEndReason::SmartTurn,
        source: 0,
        level_db: -30,
    });
    let stops: [Stop; 4] = [
        ("the end of the turn", Some(ended), vec![]),
        ("a mute", None, vec![mute(true), mute(false)]),
        ("a hang", None, vec![kill]),
        ("an exit", Some(exited), vec![]),
    ];
    for (why, input, effects) in stops {
        let mut watch = SpeedsWatch::default();
        user_starts(&mut watch);
        if let Some(input) = &input {
            watch.input(input);
        }
        let after =
            vec![effects, vec![accepted(&row)], arrives(row.id, ANSWER), vec![brief(row.id)]];
        assert_eq!(run(&mut watch, after), Ok(()), "after {why}");
    }
    let mut watch = SpeedsWatch::default();
    assert_eq!(watch.step(&[mute(true)]), Ok(()));
    user_starts(&mut watch);
    let unmuted =
        vec![vec![mute(false), accepted(&row)], arrives(row.id, ANSWER), vec![brief(row.id)]];
    assert_eq!(
        run(&mut watch, unmuted),
        Ok(()),
        "speech heard while muted is not the user talking"
    );
}

#[test]
fn a_late_start_for_a_closed_turn_is_not_the_user_talking() {
    let row = lookup();
    let mute = |muted| at(TraceCtx::default(), Effect::Emit(BusEvent::MuteChanged { muted }));
    let ended = Input::Voice(VoiceEvent::SpeechEnded { turn: turn(2) });
    let mut watch = SpeedsWatch::default();
    assert_eq!(watch.step(&[mute(true)]), Ok(()));
    user_starts(&mut watch);
    assert_eq!(watch.step(&[mute(false)]), Ok(()));
    watch.input(&ended);
    user_starts(&mut watch);
    let steps = vec![vec![accepted(&row)], arrives(row.id, ANSWER), vec![brief(row.id)]];
    assert_eq!(run(&mut watch, steps), Ok(()), "its events came while capture was off");
    let mut watch = SpeedsWatch::default();
    user_starts(&mut watch);
    let newer = VoiceEvent::SpeechStarted { turn: turn(3), source: 0, replayed: false };
    watch.input(&Input::Voice(newer));
    watch.input(&Input::Voice(VoiceEvent::SpeechEnded { turn: turn(3) }));
    user_starts(&mut watch);
    let steps = vec![vec![accepted(&row)], arrives(row.id, ANSWER), vec![brief(row.id)]];
    assert_eq!(run(&mut watch, steps), Ok(()), "a newer turn cut it off");
    let mut watch = SpeedsWatch::default();
    user_starts(&mut watch);
    watch.input(&ended);
    user_starts(&mut watch);
    let steps = vec![vec![accepted(&row)], arrives(row.id, ANSWER), vec![brief(row.id)]];
    broken(run(&mut watch, steps), "while the user was talking");
}

#[test]
fn only_an_answer_the_user_asked_for_is_followed() {
    let blank = lookup();
    let mut anticipated = lookup();
    anticipated.spec.anticipated = true;
    let mut child = lookup();
    child.spec.parent = Some(job(9));
    let mut general = lookup();
    general.spec.kind = JobKind::General;
    let cases = [(blank, " \n"), (anticipated, ANSWER), (child, ANSWER), (general, ANSWER)];
    for (row, text) in cases {
        let mut watch = SpeedsWatch::default();
        let steps =
            vec![vec![accepted(&row)], vec![landed(row.id, text)], vec![fast_reply(turn(1))]];
        assert_eq!(run(&mut watch, steps), Ok(()), "{:?} {text:?}", row.spec);
    }
}

#[test]
fn a_core_restart_forgets_the_old_cores_answers() {
    let row = lookup();
    let mut watch = SpeedsWatch::default();
    user_starts(&mut watch);
    let steps = vec![vec![accepted(&row)], arrives(row.id, ANSWER)];
    assert_eq!(run(&mut watch, steps), Ok(()));
    watch.core_restarted(false);
    assert_eq!(watch.step(&[fast_reply(turn(1)), brief(row.id)]), Ok(()), "a new core's own");
}
