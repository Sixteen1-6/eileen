//! Invariant 19 on hand-built steps: every way a question to the brain can end, be replaced or
//! wait that the user is told of, and the cores that leave the user waiting.

use eileen_contracts::bus::{BusEvent, SpeakCause, TurnRoute};
use eileen_contracts::core_io::{
    AudioCmd, Caller, Earcon, Effect, Input, ShimRole, TimerId, ToolCallRequest, UserInput,
};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainExit, BrainSlot};
use eileen_contracts::hud::{HeardLine, HudJob};
use eileen_contracts::ids::{
    Envelope, MonoTime, Personal, ToolName, TraceCtx, TurnId, Untrusted, WallTime,
};
use eileen_contracts::jobs::{CallOrigin, Cost, JobKind, JobStatus, TurnAuthority};
use eileen_contracts::speech::{Judgement, SpeechCmd, VoiceEvent};
use serde_json::Value;

use super::jobs::{report, saved};
use super::{hud, in_job, in_turn, job, speak, turn};
use crate::invariants::{QuestionWatch, Violation};
use crate::parts::Due;

/// The brain process that answers.
const PROCESS: u32 = 1;
const PRIMARY: BrainSlot = BrainSlot::Primary;

/// A core, its brain and its user, as far as the invariant looks. It waits for the question it
/// asked, and the brain has the end of each on its way.
#[derive(Default)]
struct History {
    watch: QuestionWatch,
    due: Due,
    now_ms: u64,
    waiting: Vec<String>,
}

impl History {
    /// A core that has asked question 1.
    fn asked() -> Self {
        let mut history = Self::default();
        assert_eq!(history.step(&other(), asks(1)), Ok(()), "asked at once");
        history
    }

    /// A core that has asked question 1 and could not tell whether it was for Eileen.
    fn asked_unsure() -> Self {
        let mut history = Self::default();
        let mut effects = takes(1);
        effects.push(sent_with(1, "[heard] and streams\n        [addressee: unsure]"));
        assert_eq!(history.step(&other(), effects), Ok(()), "asked at once");
        history
    }

    /// One step: what came, and what the core did about it.
    fn step(&mut self, input: &Input, effects: Vec<(TraceCtx, Effect)>) -> Result<(), Violation> {
        self.watch.input(self.now_ms, input);
        if let Input::Brain(
            BrainEvent::TurnDone { instance: PROCESS, .. }
            | BrainEvent::Exited { instance: PROCESS, .. },
        ) = input
        {
            self.waiting.clear();
        }
        for (ctx, body) in effects {
            if let Effect::Brain(BrainCmd::Turn { turn, .. }) = &body {
                self.waiting = vec![turn.to_string()];
                self.due.schedule(self.now_ms, done(*turn));
            } else if let Effect::Brain(BrainCmd::Interrupt { .. }) = &body {
                self.waiting.clear();
            }
            let effect = Envelope { seq: 1, at: WallTime(0), mono: MonoTime(0), ctx, body };
            self.watch.effect(self.now_ms, &effect, Some(PROCESS));
        }
        self.watch.check(self.now_ms, &self.waiting, &self.due)
    }
}

/// Something that has nothing to do with a question.
const fn other() -> Input {
    Input::Timer(TimerId(1))
}

/// The user mutes Eileen by hand.
const fn mutes() -> Input {
    Input::User(UserInput::SetMute(true))
}

/// The brain asks for something in `turn`.
fn calls(turn: TurnId) -> Input {
    Input::ToolCall(ToolCallRequest {
        caller: Caller::Shim { connection: 1, role: ShimRole::Brain },
        origin: CallOrigin::Brain { turn, authority: TurnAuthority::Addressed },
        tool: ToolName::new("jobs_control").unwrap(),
        args: Untrusted::new(Value::Null),
        paths: Vec::new(),
        urls: Vec::new(),
        traceparent: None,
        tool_use_id: None,
    })
}

const fn text(instance: u32, turn: TurnId, text: String) -> Input {
    Input::Brain(BrainEvent::TextDelta { instance, turn, text: Untrusted::new(text) })
}

const fn answers(turn: TurnId) -> Input {
    text(PROCESS, turn, String::new())
}

/// The brain writes `words` in answer to `turn`.
fn writes(turn: TurnId, words: &str) -> Input {
    text(PROCESS, turn, words.to_owned())
}

const fn ended(instance: u32, turn: TurnId) -> Input {
    ends_with(instance, turn, false)
}

/// The turn ends, in an error or not.
const fn ends_with(instance: u32, turn: TurnId, is_error: bool) -> Input {
    let cost = Cost {
        duration_ms: 0,
        api_ms: 0,
        model_turns: 0,
        tokens_in: 0,
        tokens_out: 0,
        tokens_cache_read: 0,
    };
    let done = BrainEvent::TurnDone { instance, turn, cost, context_tokens: 0, is_error };
    Input::Brain(done)
}

const fn done(turn: TurnId) -> Input {
    ended(PROCESS, turn)
}

const fn gone(instance: u32) -> Input {
    let reason = BrainExit::SignedOut;
    Input::Brain(BrainEvent::Exited { which: PRIMARY, instance, code: None, reason })
}

const fn exited() -> Input {
    gone(PROCESS)
}

fn routed(n: u64, route: TurnRoute, reason: &str) -> (TraceCtx, Effect) {
    let event = BusEvent::TurnRouted { route, reason: reason.to_owned() };
    (in_turn(turn(n)), Effect::Emit(event))
}

fn sent(n: u64) -> (TraceCtx, Effect) {
    sent_with(n, "[heard] what is a river")
}

fn sent_with(n: u64, message: &str) -> (TraceCtx, Effect) {
    let (turn, authority) = (turn(n), TurnAuthority::Addressed);
    let cmd = BrainCmd::Turn { slot: PRIMARY, turn, message: message.to_owned(), authority };
    (in_turn(turn), Effect::Brain(cmd))
}

/// Question `n` is routed to the brain, and the user hears so.
fn takes(n: u64) -> Vec<(TraceCtx, Effect)> {
    let earcon = Effect::Audio(AudioCmd::Earcon(Earcon::Routed));
    vec![routed(n, TurnRoute::Brain, "question"), (in_turn(turn(n)), earcon)]
}

/// Question `n` is taken and sent at once.
fn asks(n: u64) -> Vec<(TraceCtx, Effect)> {
    let mut effects = takes(n);
    effects.push(sent(n));
    effects
}

fn takes_back(n: u64) -> (TraceCtx, Effect) {
    (in_turn(turn(n)), Effect::Brain(BrainCmd::Interrupt { slot: PRIMARY }))
}

fn says(n: u64) -> (TraceCtx, Effect) {
    says_text(n, "Rivers carry water.")
}

fn says_text(n: u64, text: &str) -> (TraceCtx, Effect) {
    says_clauses(n, &[text])
}

fn says_clauses(n: u64, clauses: &[&str]) -> (TraceCtx, Effect) {
    let whole_line = clauses.join(" ");
    let clauses = clauses.iter().map(|&clause| clause.to_owned()).collect();
    let cmd = SpeechCmd::Speak { speak: speak(n), voice: String::new(), clauses, whole_line };
    (in_turn(turn(n)), Effect::Speech(cmd))
}

/// The bus hears that she says something to turn `n`.
fn told_the_bus(n: u64) -> (TraceCtx, Effect) {
    let text = "Rivers carry water.".to_owned();
    let event = BusEvent::Speaking { speak: speak(n), cause: SpeakCause::Reply, text };
    (in_turn(turn(n)), Effect::Emit(event))
}

/// Her speech is stopped, and the device has still to report where.
fn stops() -> (TraceCtx, Effect) {
    (TraceCtx::default(), Effect::Audio(AudioCmd::Stop { speak: speak(9) }))
}

/// What she says to turn `n` is stopped.
fn stops_reply(n: u64) -> (TraceCtx, Effect) {
    (in_turn(turn(n)), Effect::Audio(AudioCmd::Stop { speak: speak(n) }))
}

/// The device reported where her speech stopped, or did not in time.
fn stopped() -> (TraceCtx, Effect) {
    stopped_reply(9)
}

/// What she says to turn `n` is over, with its first four characters heard.
fn stopped_reply(n: u64) -> (TraceCtx, Effect) {
    let speak = speak(n);
    let (heard_chars, interrupted, resumed) = (4, true, false);
    let event = BusEvent::SpeakingStopped { speak, heard_chars, interrupted, resumed };
    (TraceCtx::default(), Effect::Emit(event))
}

fn shows(line: Option<&str>, panel: Option<&str>) -> (TraceCtx, Effect) {
    (TraceCtx::default(), hud(line, panel))
}

/// The HUD with this line, and with a job's `notice` waiting beside it.
fn shows_beside(line: &str, notice: &str) -> (TraceCtx, Effect) {
    let row = report();
    let mut effect = hud(Some(line), None);
    if let Effect::Hud(state) = &mut effect {
        state.jobs.push(HudJob {
            id: row.id,
            name: row.name,
            ordinal: None,
            route: String::new(),
            status: JobStatus::Completed,
            line: Some(Untrusted::new(notice.to_owned())),
            pct: None,
            focus: false,
            paused: false,
        });
    }
    (TraceCtx::default(), effect)
}

/// The HUD with the words of turn `n` greyed.
fn greys(n: u64) -> (TraceCtx, Effect) {
    hears(n, Some(false))
}

/// The HUD with the words of turn `n`, and whether they were for Eileen, once that is known.
fn hears(n: u64, addressed: Option<bool>) -> (TraceCtx, Effect) {
    let mut effect = hud(None, None);
    if let Effect::Hud(state) = &mut effect {
        let text = Personal::new("and streams".to_owned());
        state.heard = Some(HeardLine { text, is_final: true, addressed, turn: turn(n) });
    }
    (TraceCtx::default(), effect)
}

/// The job of `kind` that turn `n` asked for, or did not (`anticipated`), ends with `status`, and
/// came to `summary` if it completed.
fn ends(
    kind: JobKind,
    n: u64,
    anticipated: bool,
    (status, summary): (JobStatus, &str),
) -> Vec<(TraceCtx, Effect)> {
    let mut row = report();
    row.spec.kind = kind;
    row.spec.authorized_by = turn(n);
    row.spec.anticipated = anticipated;
    let mut effects = Vec::new();
    if status == JobStatus::Completed {
        let summary = Untrusted::new(summary.to_owned());
        let event = BusEvent::JobCompleted { job: job(1), summary, artifacts: Vec::new() };
        effects.push((TraceCtx::default(), Effect::Emit(event)));
    }
    effects.push((TraceCtx::default(), saved(&row, status)));
    effects
}

#[track_caller]
fn broken(result: Result<(), Violation>, says: &str) {
    let error = result.expect_err(says);
    assert_eq!((error.number, error.name), (19, QuestionWatch::NAME), "{error}");
    assert!(error.detail.contains(says), "{error}");
}

#[test]
fn a_question_whose_end_the_user_is_told_of_keeps_it() {
    let one = turn(1);
    for (what, steps) in [
        ("she spoke", vec![(answers(one), vec![says(1)]), (done(one), vec![])]),
        (
            "she spoke, and the process ended",
            vec![(answers(one), vec![says(1)]), (exited(), vec![])],
        ),
        (
            "its text is on the HUD",
            vec![(answers(one), vec![shows(Some("Rivers"), None)]), (done(one), vec![])],
        ),
        (
            "its text is on the panel",
            vec![(answers(one), vec![shows(None, Some("Rivers"))]), (done(one), vec![])],
        ),
        // Text kept back until the brain asked for something, which it does only for Eileen.
        (
            "its text is let out by a tool call",
            vec![(calls(one), vec![shows(Some("Rivers"), None)]), (done(one), vec![])],
        ),
        ("the apology", vec![(done(one), vec![says(1)])]),
        ("the reason", vec![(exited(), vec![shows(Some("Nobody is signed in."), None)])]),
    ] {
        let mut history = History::asked();
        for (input, effects) in steps {
            assert_eq!(history.step(&input, effects), Ok(()), "{what}");
        }
    }
}

#[test]
fn a_question_that_ends_with_the_user_told_nothing_breaks_it() {
    let one = turn(1);
    for end in &[done(one), exited()] {
        broken(History::asked().step(end, vec![]), "the user was told nothing");

        let mut bus = History::asked();
        assert_eq!(bus.step(&answers(one), vec![told_the_bus(1)]), Ok(()), "nobody hears that");
        broken(bus.step(end, vec![]), "the user was told nothing");

        let mut cue = History::asked();
        assert_eq!(cue.step(&answers(one), vec![shows(Some("Thinking..."), None)]), Ok(()));
        broken(cue.step(end, vec![shows(None, None)]), "the user was told nothing");

        let mut notice = History::asked();
        let news = vec![shows(Some("The report is done."), None), says(2)];
        assert_eq!(notice.step(&other(), news), Ok(()), "of something else");
        broken(notice.step(end, vec![]), "the user was told nothing");

        for old in [shows(Some("Rivers"), None), shows(None, Some("Rivers"))] {
            let mut same = History::default();
            assert_eq!(same.step(&other(), vec![old.clone()]), Ok(()), "an older answer shows");
            assert_eq!(same.step(&other(), asks(1)), Ok(()), "asked");
            broken(same.step(end, vec![old]), "the user was told nothing");
        }

        for marks in ["...", "\u{1f44d}", "```\n```"] {
            for shown in [says_text(1, marks), shows(Some(marks), None), shows(None, Some(marks))] {
                let mut silent = History::asked();
                assert_eq!(silent.step(&answers(one), vec![shown]), Ok(()), "{marks}");
                broken(silent.step(end, vec![]), "the user was told nothing");
            }
        }
    }
}

/// The HUD shows them, and the bus event about them reaches nobody. A question surely for Eileen
/// wants an answer.
#[test]
fn greyed_words_are_told_on_the_hud_and_only_when_the_core_was_unsure_of_them() {
    let one = turn(1);
    for (sure, shown, told) in [
        (false, Some(greys(1)), true),
        (false, None, false),
        (false, Some(greys(2)), false),
        (false, Some(hears(1, None)), false),
        (false, Some(hears(1, Some(true))), false),
        (true, Some(greys(1)), false),
    ] {
        for route in [
            routed(1, TurnRoute::Ignored, "not_for_eileen"),
            routed(1, TurnRoute::Brain, "no_answer"),
        ] {
            for end in &[done(one), exited()] {
                let mut history = if sure { History::asked() } else { History::asked_unsure() };
                let effects = [Some(route.clone()), shown.clone()].into_iter().flatten().collect();
                let ended = history.step(end, effects);
                if told {
                    assert_eq!(ended, Ok(()), "{route:?}");
                } else {
                    broken(ended, "the user was told nothing");
                }
            }
        }
    }
}

/// They say that there is no answer.
#[test]
fn greyed_words_are_no_answer_when_the_brain_wrote_one() {
    let one = turn(1);
    for (words, greyed) in [
        ("---ignore---", true),
        ("Not me.\n---ignore---", true),
        ("Not me.\n---IGNORE---", true),
        ("Not me.\n---ign", true),
        ("...", true),
        (" ---hud---\n```\n```\n", true),
        // She neither says nor shows what follows any other such line.
        ("---\nStreams feed rivers.", true),
        ("Streams feed rivers.", false),
        ("---\n---hud---\n| River |\n", false),
        // The part for the screen may name the line that says so.
        ("---hud---\nThe line is ---ignore---.\n", false),
    ] {
        let mut history = History::asked_unsure();
        assert_eq!(history.step(&writes(one, words), vec![]), Ok(()), "{words:?} is kept back");
        let ended = history.step(&done(one), vec![greys(1)]);
        if greyed {
            assert_eq!(ended, Ok(()), "{words:?}");
        } else {
            broken(ended, "the user was told nothing");
        }
    }
}

/// An older line stays there when the core is unsure whether the question was for Eileen, and the
/// answer may come out in its very words.
#[test]
fn an_answer_that_the_line_has_already_is_there() {
    let one = turn(1);
    let line = "It rains.\nRivers  carry water.";
    for (sure, words, there) in [
        (false, "Rivers carry\nwater.\n---hud---\n", true),
        // She leaves out marks alone, so the line never has them.
        (false, "```\nRivers carry water.\n```\n...", true),
        (false, "Lakes carry water.", false),
        (false, "", false),
        (true, "Rivers carry water.", false),
    ] {
        let mut history = if sure { History::asked() } else { History::asked_unsure() };
        assert_eq!(history.step(&other(), vec![shows(Some(line), None)]), Ok(()), "from before");
        assert_eq!(history.step(&writes(one, words), vec![]), Ok(()), "{words:?} is kept back");
        let ended = history.step(&done(one), vec![]);
        if there {
            assert_eq!(ended, Ok(()), "{words:?}");
        } else {
            broken(ended, "the user was told nothing");
        }
    }
}

/// In a call a job's notice waits beside the cue, and has the line once the cue is gone.
#[test]
fn a_notice_that_stood_beside_the_cue_is_no_answer() {
    let notice = "The report is done.";
    for (line, answered) in [(notice, false), ("Sorry, I could not get an answer to that.", true)] {
        let mut history = History::default();
        let mut effects = asks(1);
        effects.push(shows_beside("Thinking...", notice));
        assert_eq!(history.step(&other(), effects), Ok(()), "asked");
        let found = history.step(&done(turn(1)), vec![shows(Some(line), None)]);
        if answered {
            assert_eq!(found, Ok(()));
        } else {
            broken(found, "the user was told nothing");
        }
    }
}

#[test]
fn another_process_and_another_turn_neither_answer_nor_end_a_question() {
    let (one, two) = (turn(1), turn(2));
    for (what, input) in [
        ("text of another process", text(PROCESS + 1, one, "Lakes".to_owned())),
        ("text of another turn", writes(two, "Lakes")),
        ("a tool call of another turn", calls(two)),
        ("the end of another process", gone(PROCESS + 1)),
    ] {
        let mut history = History::asked();
        let shown = vec![shows(Some("Lakes"), None)];
        assert_eq!(history.step(&input, shown), Ok(()), "{what}: the question still waits");
        broken(history.step(&done(one), vec![]), "the user was told nothing");
    }
}

#[test]
fn a_question_that_is_taken_gives_a_sign_in_that_step() {
    let route = || routed(1, TurnRoute::Brain, "question");
    let mut seen = History::default();
    assert_eq!(
        seen.step(&other(), vec![route(), sent(1), shows(Some("Thinking..."), None)]),
        Ok(())
    );
    let newer = vec![takes_back(1), routed(2, TurnRoute::Brain, "question"), sent(2)];
    assert_eq!(seen.step(&other(), newer), Ok(()), "the cue still shows");
    for effects in [
        vec![route(), sent(1)],
        vec![route(), sent(1), shows(Some("Rivers"), None)],
        vec![route(), sent(1), (in_turn(turn(1)), Effect::Audio(AudioCmd::Earcon(Earcon::Done)))],
        // One that still waits for the device is taken all the same.
        vec![route()],
    ] {
        broken(History::default().step(&other(), effects), "nothing said so");
    }
}

/// The judge of unnamed speech was not sure of the words, so they may be talk in the room.
#[test]
fn a_question_that_the_judge_is_not_sure_of_gets_no_sign_and_one_that_it_is_does() {
    let ask =
        SpeechCmd::Judge { turn: turn(1), said: Personal::new(String::new()), before: vec![] };
    let earcon = (in_turn(turn(1)), Effect::Audio(AudioCmd::Earcon(Earcon::Routed)));
    for (verdict, sign, found) in [
        (Judgement::Unsure, false, None),
        (Judgement::Unsure, true, Some("she beeps")),
        (Judgement::Yes, false, Some("nothing said so")),
        (Judgement::Yes, true, None),
    ] {
        let mut history = History::default();
        let asked = vec![(in_turn(turn(1)), Effect::Speech(ask.clone()))];
        assert_eq!(history.step(&other(), asked), Ok(()));
        let mut effects = vec![routed(1, TurnRoute::Brain, "addressee_unsure"), sent(1)];
        if sign {
            effects.push(earcon.clone());
        }
        let judged = Input::Voice(VoiceEvent::Judged { turn: turn(1), verdict });
        let step = history.step(&judged, effects);
        match found {
            Some(says) => broken(step, says),
            None => assert_eq!(step, Ok(()), "{verdict:?}"),
        }
    }
}

/// While the device has still to report where she stopped, the cue says that the question was taken.
/// Words of the reply that was stopped in its place would pass for the answer.
#[test]
fn nothing_takes_the_cues_place_when_the_question_is_asked() {
    for (cued, line, kept) in [
        (true, Some("Thinking..."), true),
        (true, None, true),
        (true, Some("Rivers carry water."), false),
        (false, Some("Rivers carry water."), true),
    ] {
        let mut history = History::default();
        let taken = if cued {
            vec![stops(), routed(1, TurnRoute::Brain, "question"), shows(Some("Thinking..."), None)]
        } else {
            [vec![stops()], takes(1)].concat()
        };
        assert_eq!(history.step(&other(), taken), Ok(()), "the device still has to report");
        let asked = history.step(&other(), vec![stopped(), sent(1), shows(line, None)]);
        if kept {
            assert_eq!(asked, Ok(()), "{line:?}");
        } else {
            broken(asked, "in place of the cue");
        }
    }
}

#[test]
fn a_question_is_taken_back_only_for_something_else() {
    let found = (JobStatus::Completed, "They run to the sea.");
    let newer = [vec![takes_back(1)], asks(2)].concat();
    let command = vec![takes_back(1), routed(2, TurnRoute::FastPath, "cancel")];
    let own = [vec![takes_back(1)], ends(JobKind::DeepAnswer, 1, false, found)].concat();
    for effects in [newer, command, own] {
        assert_eq!(History::asked().step(&other(), effects), Ok(()));
    }
    for job in [
        vec![],
        vec![shows(None, Some("Lakes"))],
        ends(JobKind::DeepAnswer, 1, false, (JobStatus::Failed, "")),
        ends(JobKind::DeepAnswer, 1, false, (JobStatus::Completed, "...")),
        ends(JobKind::DeepAnswer, 1, true, found),
        ends(JobKind::DeepAnswer, 2, false, found),
        ends(JobKind::General, 1, false, found),
    ] {
        let effects = [vec![takes_back(1)], job].concat();
        broken(History::asked().step(&other(), effects), "taken back from the brain for nothing");
    }
    // What another job came to in that step is no answer of its own.
    let mut effects = ends(JobKind::DeepAnswer, 1, false, (JobStatus::Completed, "..."));
    let summary = Untrusted::new("They run to the sea.".to_owned());
    let another = BusEvent::JobCompleted { job: job(2), summary, artifacts: Vec::new() };
    effects.extend([(TraceCtx::default(), Effect::Emit(another)), takes_back(1)]);
    broken(History::asked().step(&other(), effects), "taken back from the brain for nothing");
}

/// "Go on" plays the rest of a reply that was stopped, at once or when the device has reported
/// where. With nothing to play it changes nothing, nor does it with an answer on the HUD already,
/// where the rest would only take its place. Neither do "unmute" and a refused command. Her name
/// said alone changes something only when it stops her talking.
#[test]
fn a_command_that_changes_nothing_takes_no_questions_place() {
    let command = |reason: &str| vec![routed(2, TurnRoute::FastPath, reason), takes_back(1)];
    let mut stopped_by_name = command("called");
    stopped_by_name.push(stops_reply(1));
    let stopped_her = History::asked().step(&other(), stopped_by_name);
    assert_eq!(stopped_her, Ok(()), "her answer ends where she was called");
    for reason in ["unmute", "unmute_by_hand", "cancel_by_user_only", "go_on", "called"] {
        let taken_back = History::asked().step(&other(), command(reason));
        broken(taken_back, "taken back from the brain for nothing");
    }
    // Her words "stop" an answer on a timer of the core's, and a mute sends it on to the HUD. One
    // that the brain takes back, since it was not for Eileen, comes no more either.
    let answer = |shown| (answers(turn(1)), vec![shown]);
    for (first, comes) in [
        (vec![], false),
        (vec![answer(greys(1))], false),
        (vec![answer(says(1))], true),
        (vec![answer(shows(Some("Rivers"), None))], true),
        (vec![answer(shows(Some("Rivers"), None)), answer(greys(1))], false),
        (vec![answer(says(1)), (other(), vec![stops_reply(1), stopped()])], false),
        (vec![answer(says(1)), (other(), vec![stops_reply(2), stopped()])], true),
        (vec![answer(says(1)), (mutes(), vec![stops_reply(1), stopped()])], true),
    ] {
        for (rest, aloud) in [(says(2), true), (shows(Some("Lakes"), None), false)] {
            let mut history = History::asked_unsure();
            for (input, effects) in &first {
                assert_eq!(history.step(input, effects.clone()), Ok(()), "{first:?}");
            }
            let mut effects = command("go_on");
            effects.push(rest);
            let taken_back = history.step(&other(), effects);
            if aloud || !comes {
                assert_eq!(taken_back, Ok(()), "the rest takes its place after {first:?}");
            } else {
                broken(taken_back, "taken back from the brain for nothing");
            }
        }
    }
    // The rest was on the HUD's line, with the end of its reply after it.
    let mut there = History::default();
    let older = vec![shows(Some("Rivers carry water. They feed lakes."), None)];
    assert_eq!(there.step(&other(), older), Ok(()), "cut by a mute");
    assert_eq!(there.step(&other(), asks(1)), Ok(()), "asked");
    let mut effects = command("go_on");
    effects.push(shows(Some("Rivers carry water."), None));
    broken(there.step(&other(), effects), "taken back from the brain for nothing");

    // The rest may have the words of a notice beside it, and the notice may only take the line.
    let notice = "The report is done.";
    for (line, plays) in [(shows_beside(notice, notice), true), (shows(Some(notice), None), false)]
    {
        let mut beside = History::default();
        let waits = [asks(1), vec![shows_beside("Thinking...", notice)]].concat();
        assert_eq!(beside.step(&other(), waits), Ok(()), "asked in a call");
        let taken_back = beside.step(&other(), [command("go_on"), vec![line]].concat());
        if plays {
            assert_eq!(taken_back, Ok(()), "the rest takes its place");
        } else {
            broken(taken_back, "taken back from the brain for nothing");
        }
    }

    // What the jobs of a call came to is no answer, but it can be the rest, and it may have stood
    // beside the cue all along.
    let summary = "During the call, 1 job failed.";
    for (before, plays) in
        [("Thinking...", true), ("Thinking... During the call, 1 job failed.", false)]
    {
        let mut after_a_call = History::default();
        let waits = [asks(1), vec![shows(Some(before), None)]].concat();
        assert_eq!(after_a_call.step(&other(), waits), Ok(()), "asked while muted");
        let effects = [command("go_on"), vec![shows(Some(summary), None)]].concat();
        let taken_back = after_a_call.step(&other(), effects);
        if plays {
            assert_eq!(taken_back, Ok(()), "the rest takes its place");
        } else {
            broken(taken_back, "taken back from the brain for nothing");
        }
    }

    let mut effects = command("unmute");
    effects.push(says(2));
    broken(History::asked().step(&other(), effects), "taken back from the brain for nothing");

    let mut owed = History::asked();
    assert_eq!(owed.step(&other(), vec![stops()]), Ok(()), "she is muted as she answers");
    assert_eq!(owed.step(&other(), command("go_on")), Ok(()), "the rest comes with the report");
    let mut reported = History::asked();
    assert_eq!(reported.step(&other(), vec![stops(), stopped()]), Ok(()), "nothing is owed");
    broken(reported.step(&other(), command("go_on")), "taken back from the brain for nothing");
}

#[test]
fn the_core_waits_for_the_question_it_asked_and_for_no_other() {
    for waiting in [vec![], vec![turn(2).to_string()], vec![turn(1).to_string(); 2]] {
        let mut history = History::asked();
        history.waiting = waiting;
        broken(history.step(&other(), vec![]), "the core waits for");
    }
    let mut history = History::asked();
    assert_eq!(history.step(&done(turn(1)), vec![says(1)]), Ok(()));
    history.waiting = vec![turn(1).to_string()];
    broken(history.step(&other(), vec![]), "the core waits for");
}

#[test]
fn a_question_has_its_end_on_its_way_from_the_start() {
    for (end, comes) in [
        (done(turn(1)), true),
        (exited(), true),
        (done(turn(2)), false),
        (ended(PROCESS + 1, turn(1)), false),
        (answers(turn(1)), false),
    ] {
        let mut history = History::default();
        history.watch.input(0, &other());
        for (ctx, body) in asks(1) {
            let effect = Envelope { seq: 1, at: WallTime(0), mono: MonoTime(0), ctx, body };
            history.watch.effect(0, &effect, Some(PROCESS));
        }
        history.due.schedule(5_000, end);
        let found = history.watch.check(0, &[turn(1).to_string()], &history.due);
        if comes {
            assert_eq!(found, Ok(()));
        } else {
            broken(found, "which never ends it");
        }
    }
}

#[test]
fn a_question_waits_no_longer_than_the_device_to_be_asked() {
    let waits = || {
        let mut history = History::default();
        let mut effects = takes(1);
        effects.insert(0, stops());
        assert_eq!(history.step(&other(), effects), Ok(()), "the device still has to report");
        history.now_ms = 100;
        assert_eq!(history.step(&other(), vec![]), Ok(()), "as long as the core waits");
        history
    };
    let mut asked = waits();
    assert_eq!(asked.step(&other(), vec![sent(1)]), Ok(()), "asked at the last moment");
    let mut late = waits();
    late.now_ms = 101;
    broken(late.step(&other(), vec![]), "not asked by 101 ms");
    let mut another = waits();
    assert_eq!(another.step(&other(), vec![sent(2)]), Ok(()), "that is no answer to this one");
    another.now_ms = 101;
    broken(another.step(&other(), vec![]), "not asked by 101 ms");
    for (command, takes_its_place) in
        [("stop", true), ("go_on", true), ("unmute", false), ("cancel_by_user_only", false)]
    {
        let mut history = waits();
        let effects = vec![routed(2, TurnRoute::FastPath, command)];
        assert_eq!(history.step(&other(), effects), Ok(()), "{command}");
        history.now_ms = 5_000;
        let found = history.step(&other(), vec![]);
        if takes_its_place {
            assert_eq!(found, Ok(()), "{command} took its place");
        } else {
            broken(found, "not asked by 5000 ms");
        }
    }
}

#[test]
fn a_core_that_restarts_lets_its_question_go() {
    let mut history = History::asked();
    history.watch.core_restarted();
    history.waiting.clear();
    assert_eq!(history.step(&done(turn(1)), vec![]), Ok(()), "nobody waits for it");
    assert_eq!(history.step(&other(), asks(1)), Ok(()), "the new core asks its own");
    broken(history.step(&done(turn(1)), vec![]), "the user was told nothing");
}

mod service;
mod speaker;
