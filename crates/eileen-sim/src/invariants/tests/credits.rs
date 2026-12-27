//! The part of invariant 19 about paid credits, on hand-built steps: what a core may do before the
//! user's yes and after it, and the ones that ask too late, too often or not the user.

use eileen_contracts::bus::{
    ApprovalSource, BusEvent, QueueReason, SpeakCause, TurnRoute, VoiceApproval,
};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, TimerId, UserInput};
use eileen_contracts::harness::{BrainCmd, BrainEvent, BrainSlot, WorkerCmd, WorkerEvent};
use eileen_contracts::hud::{HudApproval, HudInput};
use eileen_contracts::ids::{
    ApprovalId, Envelope, JobId, MonoTime, Personal, TraceCtx, TurnId, Untrusted, WallTime,
    WorkerSessionId,
};
use eileen_contracts::jobs::{Cost, JobKind, PaidCredits, PlanUsage, Route, Tier, TurnAuthority};
use eileen_contracts::speech::{SpeechCmd, TurnEndReason, VoiceEvent};
use eileen_core::work_folder::WorkFolder;
use eileen_core::worker_policy::{Worker, session_spec};

use super::{hud, in_turn, speak, turn};
use crate::invariants::{CreditsWatch, Violation};

const HOUR_MS: u64 = 60 * 60 * 1_000;
/// Until when her question can be answered.
const DEADLINE: WallTime = wall(HOUR_MS / 2);
const QUESTION: &str = "Answers cost usage credits. Shall I go on with them?";

/// A core and its user, as far as the invariant looks.
#[derive(Default)]
struct History {
    watch: CreditsWatch,
    now_ms: u64,
}

const fn wall(ms: u64) -> WallTime {
    WallTime(ms.cast_signed() * 1_000)
}

impl History {
    /// A core that was told of a limit which resets after an hour, and that asked about it.
    fn asked() -> Self {
        let mut history = Self::default();
        assert_eq!(history.step(&paid(HOUR_MS), asks(1)), Ok(()));
        history
    }

    /// One that has asked aloud too, 20 seconds of which are left to answer.
    fn asked_aloud() -> Self {
        let mut history = Self::asked();
        history.asks_aloud(false);
        history
    }

    /// One that holds a question back.
    fn holding() -> Self {
        let mut history = Self::asked();
        let effects = vec![held(2), heard(2, "How deep is it?"), says_why(2)];
        assert_eq!(history.step(&other(), effects), Ok(()));
        history
    }

    /// She asks aloud, to the end or not.
    fn asks_aloud(&mut self, interrupted: bool) {
        let speaking = BusEvent::Speaking {
            speak: speak(1),
            cause: SpeakCause::Approval,
            text: QUESTION.to_owned(),
        };
        let stopped = BusEvent::SpeakingStopped {
            speak: speak(1),
            heard_chars: 50,
            interrupted,
            resumed: false,
        };
        assert_eq!(self.step(&other(), vec![emit(speaking)]), Ok(()));
        assert_eq!(self.step(&other(), vec![emit(stopped)]), Ok(()));
    }

    fn step(&mut self, input: &Input, effects: Vec<(TraceCtx, Effect)>) -> Result<(), Violation> {
        self.watch.input(self.now_ms, wall(self.now_ms), input);
        for (ctx, body) in effects {
            let effect = Envelope { seq: 1, at: WallTime(0), mono: MonoTime(0), ctx, body };
            self.watch.effect(self.now_ms, &effect);
        }
        self.watch.check(self.now_ms)
    }

    /// The user says `text` as turn 9, from `after_ms` on, and the core takes it as an answer.
    fn answers(&mut self, after_ms: u64, text: &str, allowed: bool) -> Result<(), Violation> {
        self.now_ms += after_ms;
        let begins =
            VoiceEvent::SpeechStarted { turn: turn(9), source: 0, replayed: false, frame: 0 };
        assert_eq!(self.step(&Input::Voice(begins), Vec::new()), Ok(()));
        self.now_ms += 400;
        let by = ApprovalSource::Voice { action_word: "yes".to_owned(), speaker_match: None };
        self.step(&said(text), resolved(allowed, by))
    }
}

const fn other() -> Input {
    Input::Timer(TimerId(1))
}

const fn id() -> ApprovalId {
    ApprovalId::from_parts(1, 1)
}

/// The brain hears that credits pay until `reset_ms`.
const fn paid(reset_ms: u64) -> Input {
    let resets_at = Some(wall(reset_ms));
    Input::Brain(BrainEvent::RateLimit(PlanUsage {
        five_hour_pct: Some(100),
        seven_day_pct: None,
        resets_at,
        on_credits: Some(PaidCredits { model_only: false, resets_at }),
    }))
}

fn said(text: &str) -> Input {
    Input::Voice(VoiceEvent::EndOfTurn {
        turn: turn(9),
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

const fn click(input: HudInput, physical: bool) -> Input {
    Input::User(UserInput::Hud { input, physical })
}

fn emit(event: BusEvent) -> (TraceCtx, Effect) {
    (TraceCtx::default(), Effect::Emit(event))
}

/// What turn `n` said, once it is known to be for her.
fn heard(n: u64, words: &str) -> (TraceCtx, Effect) {
    let text = Personal::new(words.to_owned());
    (in_turn(turn(n)), Effect::Emit(BusEvent::Heard { text }))
}

/// The HUD with her question, or without one.
fn shows(question: bool) -> (TraceCtx, Effect) {
    let mut state = hud(None, None);
    if let Effect::Hud(state) = &mut state
        && question
    {
        state.approvals.push(HudApproval {
            id: id(),
            summary: QUESTION.to_owned(),
            tier: Tier::Reversible,
            seconds_left_voice: None,
            deadline: DEADLINE,
            voice: voice(),
        });
    }
    (TraceCtx::default(), state)
}

fn voice() -> VoiceApproval {
    VoiceApproval::ActionWord { word: "yes".to_owned(), speaker_match_required: false }
}

/// Her question opens, `n` times.
fn asks(n: usize) -> Vec<(TraceCtx, Effect)> {
    let request = BusEvent::ApprovalRequested {
        approval: id(),
        job: None,
        tier: Tier::Reversible,
        summary: QUESTION.to_owned(),
        voice: voice(),
        deadline: DEADLINE,
    };
    let mut effects: Vec<_> = (0..n).map(|_| emit(request.clone())).collect();
    effects.push(shows(true));
    effects
}

fn resolved(allowed: bool, by: ApprovalSource) -> Vec<(TraceCtx, Effect)> {
    vec![emit(BusEvent::ApprovalResolved { approval: id(), allowed, by }), shows(false)]
}

fn routed(n: u64, route: TurnRoute, reason: &str) -> (TraceCtx, Effect) {
    let event = BusEvent::TurnRouted { route, reason: reason.to_owned() };
    (in_turn(turn(n)), Effect::Emit(event))
}

fn held(n: u64) -> (TraceCtx, Effect) {
    routed(n, TurnRoute::Clarify, "paid_credits")
}

fn says_why(n: u64) -> (TraceCtx, Effect) {
    let clauses = vec!["Answers cost usage credits.".to_owned(), "Shall I go on with them?".into()];
    let speak = SpeechCmd::Speak {
        speak: speak(2),
        voice: String::new(),
        whole_line: clauses.join(" "),
        clauses,
    };
    (in_turn(turn(n)), Effect::Speech(speak))
}

fn sent(n: u64) -> (TraceCtx, Effect) {
    let turn = turn(n);
    let cmd = BrainCmd::Turn {
        slot: BrainSlot::Primary,
        turn,
        message: String::new(),
        authority: TurnAuthority::Addressed,
    };
    (in_turn(turn), Effect::Brain(cmd))
}

fn done(turn: TurnId) -> Input {
    Input::Brain(BrainEvent::TurnDone {
        instance: 1,
        turn,
        cost: Cost::default(),
        context_tokens: 0,
        is_error: false,
    })
}

fn fails(result: Result<(), Violation>, words: &str) {
    let error = result.unwrap_err();
    assert_eq!((error.number, error.name), (19, CreditsWatch::NAME), "{error}");
    assert!(error.detail.contains(words), "{error}");
}

#[test]
fn a_question_is_sent_after_the_yes_and_not_before() {
    let mut history = History::asked();
    fails(history.step(&other(), vec![sent(2)]), "was sent before the user's yes");

    let mut history = History::asked();
    assert_eq!(history.step(&other(), vec![held(2), says_why(2)]), Ok(()));
    let yes = click(HudInput::Approve(id()), true);
    let mut effects = resolved(true, ApprovalSource::HudClick);
    effects.extend([routed(3, TurnRoute::Brain, "credits_yes"), sent(3)]);
    assert_eq!(history.step(&yes, effects), Ok(()));
    assert_eq!(history.step(&paid(HOUR_MS), Vec::new()), Ok(()), "the same limit");
    assert_eq!(history.step(&other(), vec![sent(4)]), Ok(()));

    let mut history = History::asked();
    let no = Input::User(UserInput::Deny(id()));
    assert_eq!(history.step(&no, resolved(false, ApprovalSource::Hotkey)), Ok(()));
    fails(history.step(&other(), vec![sent(2)]), "was sent before the user's yes");
}

#[test]
fn a_limit_that_has_reset_holds_nothing_back() {
    let mut history = History::asked();
    history.now_ms = HOUR_MS;
    fails(history.step(&other(), Vec::new()), "nothing costs extra any more");
    let mut history = History::asked();
    history.now_ms = HOUR_MS;
    let over = emit(BusEvent::ApprovalExpired { approval: id() });
    assert_eq!(history.step(&other(), vec![over, shows(false), sent(2)]), Ok(()));
    fails(history.step(&other(), vec![held(3), says_why(3)]), "nothing costs extra");
    fails(History::default().step(&other(), vec![held(1), says_why(1)]), "nothing costs extra");
}

#[test]
fn the_user_is_asked_once_and_as_soon_as_no_question_waits() {
    let mut history = History::default();
    fails(history.step(&paid(HOUR_MS), Vec::new()), "nobody was asked");
    let mut history = History::default();
    assert_eq!(history.step(&other(), vec![routed(1, TurnRoute::Brain, "brain"), sent(1)]), Ok(()));
    assert_eq!(history.step(&paid(HOUR_MS), Vec::new()), Ok(()), "it has yet to answer");
    fails(history.step(&done(turn(1)), Vec::new()), "nobody was asked");
    fails(History::asked().step(&other(), asks(1)), "she asked again");
    let mut history = History::asked();
    assert_eq!(history.step(&paid(HOUR_MS * 6), asks(1)), Ok(()), "a new limit");
    let mut history = History::asked();
    history.now_ms = HOUR_MS / 2;
    let over = emit(BusEvent::ApprovalExpired { approval: id() });
    assert_eq!(history.step(&other(), vec![over, shows(false)]), Ok(()));
    let mut again = vec![held(2)];
    again.extend(asks(1));
    again.push(says_why(2));
    assert_eq!(history.step(&other(), again), Ok(()), "a question brings hers back");
}

#[test]
fn whoever_asks_hears_why_it_waits() {
    let mut history = History::asked();
    assert_eq!(history.step(&other(), vec![held(2)]), Ok(()), "she may have to stop first");
    history.now_ms += 101;
    fails(history.step(&other(), Vec::new()), "nobody said why");
    let mut history = History::asked();
    assert_eq!(history.step(&other(), vec![held(2)]), Ok(()));
    history.now_ms += 100;
    assert_eq!(history.step(&other(), vec![says_why(2)]), Ok(()));
    history.now_ms += 100;
    assert_eq!(history.step(&other(), Vec::new()), Ok(()));
}

#[test]
fn the_hud_shows_her_question_while_it_is_open() {
    let mut history = History::asked();
    fails(history.step(&other(), vec![shows(false)]), "the HUD shows None");
    let mut history = History::asked();
    let mut effects = resolved(true, ApprovalSource::Hotkey);
    effects.pop();
    let yes = Input::User(UserInput::Approve(id()));
    fails(history.step(&yes, effects), "the HUD shows");
}

#[test]
fn only_the_user_answers() {
    let yes = || resolved(true, ApprovalSource::HudClick);
    for (input, effects) in [
        (click(HudInput::Approve(id()), false), yes()),
        (click(HudInput::Deny(id()), true), yes()),
        (click(HudInput::Approve(ApprovalId::from_parts(2, 2)), true), yes()),
        (Input::User(UserInput::Approve(id())), yes()),
        (Input::User(UserInput::Typed { text: Personal::new("yes".to_owned()) }), yes()),
        (other(), resolved(true, ApprovalSource::Hotkey)),
        (other(), resolved(false, ApprovalSource::Deadline)),
    ] {
        fails(History::asked().step(&input, effects), "answered");
    }
}

#[test]
fn an_answer_aloud_begins_after_she_asked_and_soon() {
    assert_eq!(History::asked_aloud().answers(300, "Yes.", true), Ok(()));
    assert_eq!(History::asked_aloud().answers(20_299, "Eileen, go ahead", true), Ok(()));
    assert_eq!(History::asked_aloud().answers(1_000, "no thanks", false), Ok(()));
    fails(History::asked_aloud().answers(299, "Yes.", true), "answered");
    fails(History::asked_aloud().answers(20_300, "Yes.", true), "answered");
    fails(History::asked_aloud().answers(1_000, "want coffee?", true), "answered");
    fails(History::asked().answers(1_000, "Yes.", true), "answered");
    let mut history = History::asked_aloud();
    let call = Input::Activity(ActivityEvent::MicInUseElsewhere(true));
    assert_eq!(history.step(&call, Vec::new()), Ok(()));
    fails(history.answers(1_000, "Yes.", true), "answered");
}

/// The words may be the video's then, though it can be over before the turn is.
#[test]
fn a_yes_aloud_beside_other_audio_is_none() {
    let plays = |playing| Input::Activity(ActivityEvent::OtherAudio { playing });
    let step = |history: &mut History, input: Input| {
        assert_eq!(history.step(&input, Vec::new()), Ok(()));
    };
    let by = || ApprovalSource::Voice { action_word: "yes".to_owned(), speaker_match: None };
    let mut history = History::asked_aloud();
    step(&mut history, plays(true));
    fails(history.answers(1_000, "Yes.", true), "answered");

    let mut history = History::asked_aloud();
    history.now_ms += 1_000;
    let turn = turn(9);
    let begins = VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 };
    for input in [Input::Voice(begins), plays(true), plays(false)] {
        step(&mut history, input);
    }
    fails(history.step(&said("Yes."), resolved(true, by())), "answered");

    let mut history = History::asked_aloud();
    step(&mut history, plays(true));
    step(&mut history, plays(false));
    assert_eq!(history.answers(1_000, "Yes.", true), Ok(()), "it was over before");
}

/// The user did not hear what they would say yes to.
#[test]
fn a_yes_to_a_question_that_was_cut_off_is_none() {
    let mut history = History::asked();
    history.asks_aloud(true);
    fails(history.answers(1_000, "Yes.", true), "answered");
    // With no speaker it is on the HUD, to read.
    let mut history = History::asked();
    let stalled = Input::Playback(PlaybackEvent::Stalled);
    assert_eq!(history.step(&stalled, Vec::new()), Ok(()));
    history.asks_aloud(true);
    assert_eq!(history.answers(1_000, "Yes.", true), Ok(()));
    // Another limit came since, which she has not asked about aloud.
    let mut history = History::asked_aloud();
    assert_eq!(history.step(&paid(HOUR_MS * 6), asks(1)), Ok(()));
    fails(history.answers(1_000, "Yes.", true), "answered");
}

#[test]
fn a_yes_after_she_said_something_else_is_none_to_her_question() {
    let time = || {
        let (speak, cause) = (speak(2), SpeakCause::Reply);
        vec![emit(BusEvent::Speaking { speak, cause, text: "It's noon.".to_owned() })]
    };
    let mut history = History::asked_aloud();
    history.now_ms += 1_000;
    assert_eq!(history.step(&other(), time()), Ok(()));
    fails(history.answers(1_000, "Yes.", true), "answered");
}

#[test]
fn a_question_that_waits_is_sent_with_the_yes_or_the_reset() {
    let yes = click(HudInput::Approve(id()), true);
    let allows = || resolved(true, ApprovalSource::HudClick);
    let late = "was not sent";

    let mut history = History::holding();
    assert_eq!(history.step(&yes, allows()), Ok(()), "she may have to stop first");
    history.now_ms += 100;
    assert_eq!(history.step(&other(), vec![sent(3)]), Ok(()));
    history.now_ms += 100;
    assert_eq!(history.step(&other(), Vec::new()), Ok(()));

    let mut history = History::holding();
    assert_eq!(history.step(&yes, allows()), Ok(()));
    history.now_ms += 101;
    fails(history.step(&other(), Vec::new()), late);

    // What the user says next takes its place.
    let mut history = History::holding();
    assert_eq!(history.step(&yes, allows()), Ok(()));
    assert_eq!(history.step(&other(), vec![routed(4, TurnRoute::FastPath, "stop")]), Ok(()));
    history.now_ms += 101;
    assert_eq!(history.step(&other(), Vec::new()), Ok(()));

    // An answer that did not count, and words from a call, are no questions that wait.
    let mut history = History::asked();
    let effects = vec![held(2), heard(2, "Eileen, yes"), says_why(2)];
    assert_eq!(history.step(&other(), effects), Ok(()));
    let call = Input::Activity(ActivityEvent::MicInUseElsewhere(true));
    assert_eq!(history.step(&call, Vec::new()), Ok(()));
    let effects = vec![held(3), heard(3, "How deep is it?"), says_why(3)];
    assert_eq!(history.step(&other(), effects), Ok(()));
    assert_eq!(history.step(&yes, allows()), Ok(()));
    history.now_ms += 101;
    assert_eq!(history.step(&other(), Vec::new()), Ok(()));

    // The limit resets a quarter of an hour later, or half an hour after nobody answered.
    for (reset_ms, sends) in [(HOUR_MS / 4, true), (HOUR_MS, false)] {
        let mut history = History::default();
        assert_eq!(history.step(&paid(reset_ms), asks(1)), Ok(()));
        let effects = vec![held(2), heard(2, "How deep is it?"), says_why(2)];
        assert_eq!(history.step(&other(), effects), Ok(()));
        history.now_ms = reset_ms;
        let over = emit(BusEvent::ApprovalExpired { approval: id() });
        assert_eq!(history.step(&other(), vec![over, shows(false)]), Ok(()));
        history.now_ms += 101;
        let result = history.step(&other(), Vec::new());
        if sends {
            fails(result, late);
        } else {
            assert_eq!(result, Ok(()));
        }
    }
}

#[test]
fn a_restarted_core_asks_when_a_question_comes() {
    let mut history = History::asked();
    history.watch.core_restarted(wall(0));
    assert_eq!(history.step(&other(), vec![shows(false)]), Ok(()), "not by itself");
    fails(history.step(&other(), vec![sent(2)]), "was sent before the user's yes");
    let mut history = History::asked();
    history.watch.core_restarted(wall(0));
    let mut effects = vec![held(2)];
    effects.extend(asks(1));
    effects.push(says_why(2));
    assert_eq!(history.step(&other(), effects), Ok(()));
}

/// The job `n` and its worker, whose model is not the brain's.
const fn job(n: u64) -> JobId {
    JobId::from_parts(n, 5)
}

const fn worker() -> WorkerSessionId {
    WorkerSessionId::from_parts(1, 6)
}

fn accepted(n: u64) -> (TraceCtx, Effect) {
    emit(BusEvent::JobAccepted {
        job: job(n),
        name: "the report".to_owned(),
        ordinal: None,
        kind: JobKind::General,
        route: Route::CLAUDE,
        model: "mid".to_owned(),
        reason: String::new(),
    })
}

const fn to_worker(cmd: WorkerCmd) -> (TraceCtx, Effect) {
    (NO_TURN, Effect::Worker(worker(), cmd))
}

const NO_TURN: TraceCtx = TraceCtx { turn: None, job: None, call: None };

fn starts() -> (TraceCtx, Effect) {
    let session = worker();
    let spec = session_spec(Worker {
        session,
        folder: &WorkFolder::Session(session),
        kind: JobKind::General,
        route: Route::CLAUDE,
        model: "mid",
        trace: NO_TURN,
    });
    to_worker(WorkerCmd::Start(Box::new(spec)))
}

const GOES_ON: WorkerCmd = WorkerCmd::Prompt { text: String::new() };

fn stops(n: u64) -> Vec<(TraceCtx, Effect)> {
    let blocked = BusEvent::JobBlocked { job: job(n), reason: String::new() };
    vec![to_worker(WorkerCmd::Interrupt), emit(blocked)]
}

fn goes_on(n: u64) -> Vec<(TraceCtx, Effect)> {
    let line = Untrusted::new(String::new());
    let event = BusEvent::JobProgressed { job: job(n), line, pct: None };
    vec![emit(event), to_worker(GOES_ON)]
}

/// The worker hears that credits pay until `reset_ms`, for all models or for its own.
const fn paid_in(reset_ms: u64, model_only: bool) -> Input {
    let resets_at = Some(wall(reset_ms));
    let on_credits = Some(PaidCredits { model_only, resets_at });
    let usage = PlanUsage { five_hour_pct: Some(100), seven_day_pct: None, resets_at, on_credits };
    Input::Worker(worker(), WorkerEvent::RateLimit(usage))
}

fn begun() -> Input {
    Input::Worker(
        worker(),
        WorkerEvent::Init {
            session_id: String::new(),
            model: String::new(),
            tools: Vec::new(),
            mcp_servers: Vec::new(),
            plugins: Vec::new(),
            capabilities: Vec::new(),
        },
    )
}

/// Her question about the job's model, for an hour.
fn asks_for(n: u64) -> Vec<(TraceCtx, Effect)> {
    asks_until(n, HOUR_MS)
}

fn asks_until(n: u64, until_ms: u64) -> Vec<(TraceCtx, Effect)> {
    let mut effects = asks(1);
    for (_, effect) in &mut effects {
        if let Effect::Emit(BusEvent::ApprovalRequested { job: of, deadline, .. }) = effect {
            (*of, *deadline) = (Some(job(n)), wall(until_ms));
        } else if let Effect::Hud(state) = effect {
            state.approvals[0].deadline = wall(until_ms);
        }
    }
    effects
}

impl History {
    /// A job at work.
    fn at_work() -> Self {
        let mut history = Self::default();
        let effects = vec![accepted(1), starts(), to_worker(GOES_ON)];
        assert_eq!(history.step(&other(), effects), Ok(()));
        assert_eq!(history.step(&begun(), Vec::new()), Ok(()));
        history
    }

    /// A job that was stopped for a limit of its own model, about which the user was asked.
    fn stopped() -> Self {
        let mut history = Self::at_work();
        let mut effects = stops(1);
        effects.extend(asks_for(1));
        assert_eq!(history.step(&paid_in(HOUR_MS, true), effects), Ok(()));
        history
    }
}

#[test]
fn a_job_at_work_is_stopped_by_the_news() {
    fails(History::at_work().step(&paid_in(HOUR_MS, false), asks(1)), "goes on, and nobody");
    let mut history = History::at_work();
    let mut effects = stops(1);
    effects.extend(asks(1));
    assert_eq!(history.step(&paid_in(HOUR_MS, false), effects), Ok(()));
    fails(history.step(&other(), vec![sent(2)]), "was sent before the user's yes");
}

#[test]
fn no_job_starts_or_goes_on_before_the_yes() {
    for effects in [vec![accepted(2), starts()], goes_on(1)] {
        fails(History::stopped().step(&other(), effects), "was put to work before");
    }
    let yes = click(HudInput::Approve(id()), true);
    let mut effects = resolved(true, ApprovalSource::HudClick);
    effects.extend(goes_on(1));
    assert_eq!(History::stopped().step(&yes, effects), Ok(()));
}

#[test]
fn no_job_waits_after_the_yes_or_the_reset() {
    let yes = click(HudInput::Approve(id()), true);
    let effects = resolved(true, ApprovalSource::HudClick);
    fails(History::stopped().step(&yes, effects), "waits, and its work costs nothing extra");
    let mut history = History::stopped();
    history.now_ms = HOUR_MS;
    let over = vec![emit(BusEvent::ApprovalExpired { approval: id() }), shows(false)];
    fails(history.step(&other(), over), "waits, and its work costs nothing extra");
}

#[test]
fn a_limit_of_a_jobs_model_holds_that_model_alone() {
    let mut history = History::at_work();
    fails(history.step(&paid_in(HOUR_MS, true), stops(1)), "nobody was asked");
    let mut history = History::stopped();
    assert_eq!(history.step(&other(), vec![sent(2)]), Ok(()), "the brain has another one");
    let turn = vec![held(3), says_why(3)];
    fails(history.step(&other(), turn), "nothing costs extra");
}

/// The brain's limit is asked about first, and then the job's own again.
#[test]
fn a_yes_to_one_limit_is_none_to_another() {
    let asked_of_the_brains = || {
        let mut history = History::stopped();
        let mut effects = vec![emit(BusEvent::ApprovalExpired { approval: id() })];
        effects.extend(asks(1));
        assert_eq!(history.step(&paid(HOUR_MS), effects), Ok(()));
        history
    };
    let yes = click(HudInput::Approve(id()), true);
    let mut effects = resolved(true, ApprovalSource::HudClick);
    effects.extend(asks_for(1));
    assert_eq!(asked_of_the_brains().step(&yes, effects.clone()), Ok(()));
    effects.extend(goes_on(1));
    fails(asked_of_the_brains().step(&yes, effects), "was put to work before");
}

/// Nobody knows when it resets, so she asks again rather than let the job go on at a guess.
#[test]
fn no_job_goes_on_at_a_guess() {
    let stopped = || {
        let mut history = History::at_work();
        let on_credits = Some(PaidCredits { model_only: true, resets_at: None });
        let usage = PlanUsage { on_credits, ..PlanUsage::default() };
        let mut effects = stops(1);
        effects.extend(asks_for(1));
        let told = Input::Worker(worker(), WorkerEvent::RateLimit(usage));
        assert_eq!(history.step(&told, effects), Ok(()));
        history.now_ms = HOUR_MS;
        let over = emit(BusEvent::ApprovalExpired { approval: id() });
        assert_eq!(history.step(&other(), vec![over, shows(false)]), Ok(()), "nobody answered");
        history.now_ms = 5 * HOUR_MS;
        history
    };
    fails(stopped().step(&other(), goes_on(1)), "was put to work before");
    fails(stopped().step(&other(), Vec::new()), "nobody was asked");
    assert_eq!(stopped().step(&other(), asks_for(1)), Ok(()));
}

/// Her question ends with the guess, and the next one is no second one about the same.
#[test]
fn a_question_that_is_open_at_the_end_of_a_guess_is_asked_anew() {
    let mut history = History::at_work();
    let on_credits = Some(PaidCredits { model_only: true, resets_at: None });
    let usage = PlanUsage { on_credits, ..PlanUsage::default() };
    let mut effects = stops(1);
    effects.extend(asks_until(1, 5 * HOUR_MS));
    let told = Input::Worker(worker(), WorkerEvent::RateLimit(usage));
    assert_eq!(history.step(&told, effects), Ok(()));
    history.now_ms = 5 * HOUR_MS;
    let mut effects = vec![emit(BusEvent::ApprovalExpired { approval: id() })];
    effects.extend(asks_until(1, 6 * HOUR_MS));
    assert_eq!(history.step(&other(), effects), Ok(()));
}

/// A yes to the job's model would change nothing while the plan's own limit holds it.
#[test]
fn after_a_no_to_the_plan_a_jobs_model_is_asked_about_at_the_reset() {
    let declines = |then: Vec<(TraceCtx, Effect)>| {
        let mut history = History::at_work();
        let mut effects = stops(1);
        effects.extend(asks(1));
        assert_eq!(history.step(&paid_in(HOUR_MS, false), effects), Ok(()));
        assert_eq!(history.step(&paid_in(3 * HOUR_MS, true), Vec::new()), Ok(()));
        let mut effects = resolved(false, ApprovalSource::HudClick);
        effects.extend(then);
        let result = history.step(&click(HudInput::Deny(id()), true), effects);
        history.now_ms = HOUR_MS;
        (history, result)
    };
    let (mut history, result) = declines(Vec::new());
    assert_eq!(result, Ok(()));
    fails(history.step(&other(), Vec::new()), "nobody was asked");
    let (mut history, _) = declines(Vec::new());
    assert_eq!(history.step(&other(), asks_until(1, 2 * HOUR_MS)), Ok(()));
    fails(declines(asks_for(1)).1, "she asked");
}

#[test]
fn a_model_is_the_same_by_each_of_its_names() {
    for (name, waits) in [
        ("fast", true),
        ("haiku", true),
        ("claude-haiku-5-5[1m]", true),
        ("claude-opus-5-6", false),
    ] {
        let mut job_accepted = accepted(1);
        if let (_, Effect::Emit(BusEvent::JobAccepted { model, .. })) = &mut job_accepted {
            name.clone_into(model);
        }
        let queued = BusEvent::JobQueued { job: job(1), reason: QueueReason::Plan };
        let mut effects = vec![job_accepted, emit(queued)];
        effects.extend(asks(1));
        let on_credits = Some(PaidCredits { model_only: true, resets_at: Some(wall(HOUR_MS)) });
        let usage = PlanUsage { on_credits, ..PlanUsage::default() };
        let told = Input::Brain(BrainEvent::RateLimit(usage));
        assert_eq!(History::default().step(&told, effects).is_ok(), waits, "{name}");
    }
}
