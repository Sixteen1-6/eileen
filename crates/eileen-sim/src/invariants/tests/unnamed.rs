//! Invariant 20 on hand-built steps: words said without the name that reach the brain as they may,
//! and the ones that nobody should have judged, that wait too long, or that were never for her.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::connectors::{SidecarEvent, SidecarId};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, TimerId};
use eileen_contracts::hud::{HeardLine, HudState};
use eileen_contracts::ids::{Envelope, MonoTime, Personal, TraceCtx, TurnId, WallTime};
use eileen_contracts::speech::{
    JUDGE_CHARS, JUDGE_LINES, JudgeState, Judgement, SaidBefore, SaidBy, SpeechCmd, TurnEndReason,
    VoiceEvent,
};

use super::{hud_state, in_turn, turn};
use crate::invariants::{UnnamedWatch, Violation};

/// A core and a room, as far as the invariant looks.
#[derive(Default)]
struct History {
    watch: UnnamedWatch,
    now_ms: u64,
}

impl History {
    /// The speech process has loaded the judge.
    fn new() -> Self {
        let mut history = Self::default();
        history.keeps(&judge(JudgeState::Ready), Vec::new());
        history
    }

    /// Turn `n` was said in quiet, and the judge is asked about it.
    fn asked(n: u64) -> Self {
        let mut history = Self::new();
        history.keeps(&starts(n, false), Vec::new());
        history.after(400);
        history.keeps(&ends(n), vec![asks(n)]);
        history
    }

    fn step(&mut self, input: &Input, effects: Vec<(TraceCtx, Effect)>) -> Result<(), Violation> {
        self.watch.input(input);
        for (ctx, body) in effects {
            let effect = Envelope { seq: 1, at: WallTime(0), mono: MonoTime(0), ctx, body };
            self.watch.effect(self.now_ms, &effect);
        }
        self.watch.check(self.now_ms)
    }

    #[track_caller]
    fn keeps(&mut self, input: &Input, effects: Vec<(TraceCtx, Effect)>) {
        assert_eq!(self.step(input, effects), Ok(()));
    }

    /// Why the step breaks the invariant.
    #[track_caller]
    fn breaks(&mut self, input: &Input, effects: Vec<(TraceCtx, Effect)>) -> String {
        self.step(input, effects).expect_err("the step breaks it").detail
    }

    const fn after(&mut self, ms: u64) {
        self.now_ms += ms;
    }
}

const fn judge(state: JudgeState) -> Input {
    Input::Voice(VoiceEvent::Judge(state))
}

const fn starts(n: u64, replayed: bool) -> Input {
    Input::Voice(VoiceEvent::SpeechStarted {
        turn: TurnId::from_parts(n, n as u128),
        source: 0,
        replayed,
        frame: 0,
    })
}

fn ends(n: u64) -> Input {
    ends_with(n, "move it to the left")
}

fn ends_with(n: u64, text: &str) -> Input {
    Input::Voice(VoiceEvent::EndOfTurn {
        turn: turn(n),
        text: Personal::new(text.to_owned()),
        smart_turn_pct: 90,
        silence_ms: 300,
        asr_confidence_pct: 95,
        reason: TurnEndReason::SmartTurn,
        source: 0,
        level_db: -30,
        frame: 0,
    })
}

fn judged(n: u64, verdict: Judgement) -> Input {
    Input::Voice(VoiceEvent::Judged { turn: turn(n), verdict })
}

const fn plays(playing: bool) -> Input {
    Input::Activity(ActivityEvent::OtherAudio { playing })
}

const fn timer() -> Input {
    Input::Timer(TimerId(1))
}

const fn other() -> Input {
    Input::Playback(PlaybackEvent::DeviceChanged)
}

fn asks(n: u64) -> (TraceCtx, Effect) {
    asks_with(n, "move it to the left", 1)
}

fn asks_with(n: u64, said: &str, lines: usize) -> (TraceCtx, Effect) {
    let line = SaidBefore {
        by: SaidBy::Someone,
        text: Personal::new("so there".to_owned()),
        ms_ago: 3_000,
    };
    let before = vec![line; lines];
    let said = Personal::new(said.to_owned());
    (in_turn(turn(n)), Effect::Speech(SpeechCmd::Judge { turn: turn(n), said, before }))
}

fn routed(n: u64) -> (TraceCtx, Effect) {
    let event = BusEvent::TurnRouted { route: TurnRoute::Brain, reason: "brain".to_owned() };
    (in_turn(turn(n)), Effect::Emit(event))
}

fn greyed(n: u64) -> (TraceCtx, Effect) {
    let heard = HeardLine {
        turn: turn(n),
        text: Personal::new("move it to the left".to_owned()),
        is_final: true,
        addressed: Some(false),
    };
    let state = HudState { heard: Some(heard), ..hud_state(None, None) };
    (TraceCtx::default(), Effect::Hud(Box::new(state)))
}

#[test]
fn a_yes_and_a_not_sure_go_on_and_a_no_is_greyed() {
    for verdict in [Judgement::Yes, Judgement::Unsure] {
        let mut history = History::asked(1);
        history.keeps(&judged(1, verdict), vec![routed(1)]);
    }
    let mut history = History::asked(1);
    history.keeps(&judged(1, Judgement::No), vec![greyed(1)]);
}

#[test]
fn a_no_never_goes_on() {
    let mut history = History::asked(1);
    assert!(history.breaks(&judged(1, Judgement::No), vec![routed(1)]).contains("goes on before"));
    let mut history = History::asked(1);
    history.keeps(&judged(1, Judgement::No), vec![greyed(1)]);
    assert!(history.breaks(&timer(), vec![routed(1)]).contains("not for Eileen"));
    // Not in the core's next life either.
    history.watch.core_restarted(false);
    assert!(history.breaks(&timer(), vec![routed(1)]).contains("not for Eileen"));
}

#[test]
fn words_wait_600_ms_and_then_go_on() {
    let mut history = History::asked(1);
    history.after(599);
    assert!(history.breaks(&timer(), vec![routed(1)]).contains("goes on before"));
    let mut history = History::asked(1);
    history.after(600);
    history.keeps(&timer(), vec![routed(1)]);
    let mut history = History::asked(1);
    history.after(601);
    assert!(history.breaks(&timer(), Vec::new()).contains("has waited"));
}

#[test]
fn an_answer_that_nothing_follows_is_found() {
    let mut history = History::asked(1);
    assert!(history.breaks(&judged(1, Judgement::Yes), Vec::new()).contains("nothing became"));
}

#[test]
fn only_a_turn_heard_live_and_in_quiet_is_judged() {
    let mut late = History::new();
    late.keeps(&starts(1, true), Vec::new());
    assert!(late.breaks(&ends(1), vec![asks(1)]).contains("not heard in quiet"));

    // The video played for the middle of the turn alone.
    let mut beside = History::new();
    beside.keeps(&starts(1, false), Vec::new());
    beside.keeps(&plays(true), Vec::new());
    beside.keeps(&plays(false), Vec::new());
    assert!(beside.breaks(&ends(1), vec![asks(1)]).contains("not heard in quiet"));

    let mut in_a_call = History::new();
    in_a_call.keeps(&Input::Activity(ActivityEvent::MicInUseElsewhere(true)), Vec::new());
    in_a_call.keeps(&starts(1, false), Vec::new());
    assert!(in_a_call.breaks(&ends(1), vec![asks(1)]).contains("not heard in quiet"));

    let mut muted = History::new();
    let mute = (TraceCtx::default(), Effect::Emit(BusEvent::MuteChanged { muted: true }));
    muted.keeps(&starts(1, false), vec![mute]);
    assert!(muted.breaks(&ends(1), vec![asks(1)]).contains("not heard in quiet"));

    let mut another = History::new();
    another.keeps(&starts(1, false), Vec::new());
    assert!(another.breaks(&timer(), vec![asks(1)]).contains("not heard in quiet"));
}

#[test]
fn a_video_or_a_call_ends_the_wait() {
    let mut history = History::asked(1);
    assert!(history.breaks(&plays(true), Vec::new()).contains("not quiet"));
    let mut history = History::asked(1);
    history.keeps(&plays(true), vec![greyed(1)]);
    // Nothing of a call is ever shown.
    let mut history = History::asked(1);
    history.keeps(&Input::Activity(ActivityEvent::MicInUseElsewhere(true)), Vec::new());
    assert!(history.breaks(&judged(1, Judgement::Yes), vec![routed(1)]).contains("not for Eileen"));
}

/// Three turns wait, and a fourth is about to end.
fn three_wait() -> History {
    let mut history = History::asked(1);
    for n in [2, 3] {
        history.keeps(&starts(n, false), Vec::new());
        history.after(400);
        history.keeps(&ends(n), vec![asks(n)]);
    }
    history.keeps(&starts(4, false), Vec::new());
    history.after(400);
    history
}

#[test]
fn three_turns_are_judged_together_and_go_on_as_the_last() {
    // A fourth does not join them: they go on, and it is asked about by itself.
    let mut go_on = three_wait();
    go_on.keeps(&ends(4), vec![routed(3), asks(4)]);
    go_on.keeps(&judged(4, Judgement::Yes), vec![routed(4)]);

    // Or only a yes would do for them, and the HUD says at the step's end that they were not for her.
    let mut end = three_wait();
    end.keeps(&ends(4), vec![asks(4), greyed(3)]);
    end.keeps(&judged(4, Judgement::Yes), vec![routed(4)]);
    assert!(end.breaks(&other(), vec![routed(2)]).contains("not for Eileen"));

    assert!(three_wait().breaks(&ends(4), vec![asks(4)]).contains("4 turns"));
}

#[test]
fn a_turn_with_the_name_ends_the_wait_of_the_words_before_it() {
    let wait = || {
        let mut history = History::asked(1);
        history.keeps(&starts(2, false), Vec::new());
        history
    };
    // The name said alone is for them, and any other turn greys them.
    for (text, effects) in
        [("Eileen?", vec![routed(2)]), ("Eileen, what time is it?", vec![routed(2), greyed(1)])]
    {
        let mut history = wait();
        history.keeps(&ends_with(2, text), effects);
        let late = judged(1, Judgement::Yes);
        assert!(history.breaks(&late, vec![routed(1)]).contains("not for Eileen"));
    }
    let named = ends_with(2, "Eileen, what time is it?");
    assert!(wait().breaks(&named, vec![routed(2)]).contains("what became of it"));
}

/// A command also ends the question before it, whose words then have the HUD's one greyed line.
#[test]
fn other_words_greyed_in_the_same_step_take_the_line_of_those_that_waited() {
    let mut history = History::asked(1);
    history.keeps(&judged(1, Judgement::Unsure), vec![routed(1)]);
    history.keeps(&starts(2, false), Vec::new());
    history.keeps(&ends(2), vec![asks(2)]);
    history.keeps(&starts(3, false), Vec::new());
    let named = ends_with(3, "Eileen, what time is it?");
    history.keeps(&named, vec![routed(3), greyed(1)]);
    assert!(history.breaks(&other(), vec![routed(2)]).contains("not for Eileen"));
    // A line that was there before says nothing about the words that wait.
    let mut history = History::new();
    history.keeps(&other(), vec![greyed(1)]);
    history.keeps(&starts(2, false), Vec::new());
    history.keeps(&ends(2), vec![asks(2)]);
    history.keeps(&starts(3, false), Vec::new());
    assert!(history.breaks(&named, vec![routed(3), greyed(1)]).contains("what became of it"));
}

/// They were heard by a process that is gone, and the next one starts without a judge.
#[test]
fn the_end_of_the_speech_process_ends_the_wait() {
    let ended = Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { code: None });
    assert!(History::asked(1).breaks(&ended, Vec::new()).contains("what became of it"));
    let mut history = History::asked(1);
    history.keeps(&ended, vec![greyed(1)]);
    history.keeps(&starts(2, false), Vec::new());
    assert!(history.breaks(&ends(2), vec![asks(2)]).contains("there is none"));
}

/// Without a judge nobody may say that it was not sure.
#[test]
fn a_judge_that_is_not_there_is_not_asked() {
    for state in [JudgeState::FilesMissing, JudgeState::NotLoaded] {
        let mut history = History::new();
        history.keeps(&judge(state), Vec::new());
        history.keeps(&starts(1, false), Vec::new());
        assert!(history.breaks(&ends(1), vec![asks(1)]).contains("there is none"));
    }
}

/// Whatever greyed it, a video or the brain.
#[test]
fn nothing_that_was_greyed_goes_on_later() {
    let mut history = History::new();
    history.keeps(&plays(true), Vec::new());
    history.keeps(&starts(1, false), Vec::new());
    history.keeps(&ends(1), vec![greyed(1)]);
    history.keeps(&plays(false), Vec::new());
    assert!(history.breaks(&other(), vec![routed(1)]).contains("not for Eileen"));
}

/// The brain says of an older turn that it was for her, and the words that wait go on waiting.
#[test]
fn what_the_brain_says_of_another_turn_does_not_end_the_wait() {
    let mut history = History::asked(2);
    history.keeps(&other(), vec![routed(1)]);
    history.keeps(&judged(2, Judgement::Yes), vec![routed(2)]);
}

#[test]
fn the_judge_reads_no_more_than_the_contract_allows() {
    let long = "a".repeat(JUDGE_CHARS + 1);
    for asks in [asks_with(1, &long, 1), asks_with(1, "so", JUDGE_LINES + 1)] {
        let mut history = History::new();
        history.keeps(&starts(1, false), Vec::new());
        assert!(history.breaks(&ends(1), vec![asks]).contains("more to read"));
    }
}
