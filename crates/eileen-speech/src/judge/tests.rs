//! The judge's two ends, with a model that the test answers for.

use std::pin::pin;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::task::{Context, Waker};
use std::time::Duration;

use eileen_contracts::ids::{Personal, TraceCtx, TurnId, WallTime};
use eileen_contracts::speech::{
    Frame, FrameBody, JudgeState, Judgement, SaidBefore, SaidBy, SpeechEventFrame, VoiceEvent,
};
use eileen_stdx::clock::ManualClock;
use tokio::time::{Instant, timeout};

use super::{FAILED_MAX, Judge, Question, Verdicts, WARM_UP};
use crate::lane::EngineThread;
use crate::pipe::{Replies, decode};

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

const READY: VoiceEvent = VoiceEvent::Judge(JudgeState::Ready);
const NOT_LOADED: VoiceEvent = VoiceEvent::Judge(JudgeState::NotLoaded);

type Answer = Result<Judgement, String>;

/// Tells the test what it reads, then waits for the answer. It warms up by itself.
struct Gated {
    given: SyncSender<(String, Vec<SaidBefore>)>,
    answers: Receiver<Answer>,
}

impl Verdicts for Gated {
    fn verdict(&mut self, said: &str, before: &[SaidBefore]) -> Answer {
        if said == WARM_UP {
            return Ok(Judgement::Unsure);
        }
        self.given.send((said.to_owned(), before.to_vec())).unwrap();
        // The test ending the channel is this model breaking down.
        self.answers.recv().expect("the test ends this thread")
    }
}

/// It loads, and no run of it works.
struct Dead;

impl Verdicts for Dead {
    fn verdict(&mut self, _: &str, _: &[SaidBefore]) -> Answer {
        Err("it is no model".to_owned())
    }
}

struct Rig {
    judge: Judge,
    thread: EngineThread,
    given: Receiver<(String, Vec<SaidBefore>)>,
    answer: SyncSender<Answer>,
}

fn started<V: Verdicts>(
    load: impl FnOnce() -> Result<V, String> + Send + 'static,
) -> (Judge, EngineThread) {
    Judge::spawn(load, Arc::new(ManualClock::new(WallTime(0)))).unwrap()
}

/// A judge whose model is loaded, which the core has heard.
async fn rig() -> Rig {
    let (given, read) = sync_channel(1);
    let (answer, answers) = sync_channel(1);
    let (judge, thread) = started(move || Ok(Gated { given, answers }));
    assert_eq!(events(&judge).await, [READY]);
    Rig { judge, thread, given: read, answer }
}

impl Rig {
    fn ask(&self, n: u64) {
        self.judge.ask(Question {
            ctx: asked_by(n),
            turn: turn(n),
            said: Personal::new(n.to_string()),
            before: vec![line()],
        });
    }

    /// What the model reads next.
    fn reads(&self) -> String {
        self.given.recv_timeout(HANG).unwrap().0
    }
}

fn turn(n: u64) -> TurnId {
    TurnId::from_parts(n, n.into())
}

fn asked_by(n: u64) -> TraceCtx {
    TraceCtx { turn: Some(turn(n)), ..TraceCtx::default() }
}

fn line() -> SaidBefore {
    let text = Personal::new("it is four thousand miles".to_owned());
    SaidBefore { by: SaidBy::Eileen, text, ms_ago: 900 }
}

fn judged(n: u64, verdict: Judgement) -> VoiceEvent {
    VoiceEvent::Judged { turn: turn(n), verdict }
}

/// What the core gets at the next ring, each answer in the context of its question.
async fn events(judge: &Judge) -> Vec<VoiceEvent> {
    timeout(HANG, judge.ready()).await.expect("a hang");
    let mut out = Vec::new();
    judge.pump(&mut Replies::stamped(7, &mut out));
    let event = |Frame { body, .. }| {
        let FrameBody::Event(SpeechEventFrame { ctx, event, .. }) = body else {
            panic!("the judge sends events alone: {body:?}");
        };
        if let VoiceEvent::Judged { turn, .. } = event {
            assert_eq!(ctx.turn, Some(turn));
        }
        event
    };
    decode(&out).into_iter().map(event).collect()
}

#[tokio::test]
async fn the_words_are_read_with_the_lines_before_them_and_the_answer_names_their_turn() {
    let rig = rig().await;
    for (n, verdict) in [(1, Judgement::No), (2, Judgement::Unsure), (3, Judgement::Yes)] {
        rig.ask(n);
        assert_eq!(rig.given.recv_timeout(HANG).unwrap(), (n.to_string(), vec![line()]));
        rig.answer.send(Ok(verdict)).unwrap();
        assert_eq!(events(&rig.judge).await, [judged(n, verdict)]);
    }
}

#[tokio::test]
async fn the_newest_question_and_the_newest_answer_count() {
    let rig = rig().await;
    rig.ask(1);
    assert_eq!(rig.reads(), "1");
    rig.ask(2);
    rig.ask(3);
    rig.answer.send(Ok(Judgement::No)).unwrap();
    assert_eq!(rig.reads(), "3", "the second one gave way");
    rig.answer.send(Ok(Judgement::Yes)).unwrap();
    rig.ask(4);
    assert_eq!(rig.reads(), "4");
    assert_eq!(events(&rig.judge).await, [judged(3, Judgement::Yes)], "the first was not taken");
}

#[tokio::test]
async fn a_failure_is_a_not_sure_and_three_in_a_row_are_no_judge() {
    let rig = rig().await;
    let failed = || Err("no memory".to_owned());
    let answers = [failed(), failed(), Ok(Judgement::Yes), failed(), failed(), failed()];
    let last = u64::try_from(answers.len()).unwrap();
    for (n, answer) in (1..).zip(answers) {
        rig.ask(n);
        assert_eq!(rig.reads(), n.to_string());
        let verdict = answer.clone().unwrap_or(Judgement::Unsure);
        rig.answer.send(answer).unwrap();
        let mut told = events(&rig.judge).await;
        if n == last && told.len() < 2 {
            told.extend(events(&rig.judge).await);
        }
        let ends = (n == last).then_some(NOT_LOADED);
        assert_eq!(told, [judged(n, verdict)].into_iter().chain(ends).collect::<Vec<_>>());
    }
    assert_eq!(FAILED_MAX, 3);
    assert!(rig.thread.join_by(Instant::now() + HANG).await, "and nothing reads any more");
}

#[tokio::test]
async fn a_judge_that_does_not_load_or_breaks_down_is_said_to_be_gone() {
    let (judge, _thread) = started(|| Err::<Gated, _>("not enough memory".to_owned()));
    assert_eq!(events(&judge).await, [NOT_LOADED]);

    let (judge, _thread) = started(|| Ok(Dead));
    assert_eq!(events(&judge).await, [NOT_LOADED], "it has to run before it is ready");

    let rig = rig().await;
    rig.ask(1);
    assert_eq!(rig.reads(), "1");
    drop(rig.answer);
    assert_eq!(events(&rig.judge).await, [NOT_LOADED], "it panicked");
}

#[tokio::test]
async fn the_thread_ends_with_the_connection() {
    let rig = rig().await;
    rig.ask(1);
    assert_eq!(rig.reads(), "1");
    rig.ask(2);
    drop(rig.judge);
    rig.answer.send(Ok(Judgement::No)).unwrap();
    assert!(rig.thread.join_by(Instant::now() + HANG).await);
    assert!(rig.given.try_recv().is_err(), "nobody waits for the second one");
}

/// The judge is the one engine that can still load when the connection is over.
#[tokio::test]
async fn a_judge_that_loads_when_the_connection_ends_does_not_run() {
    let (loads, load) = sync_channel(0);
    let (judge, thread) = started(move || {
        load.recv().map_err(|why| why.to_string())?;
        Ok(Dead)
    });
    let shared = Arc::clone(&judge.0);
    drop(judge);
    loads.send(()).unwrap();
    assert!(thread.join_by(Instant::now() + HANG).await);
    assert_eq!(shared.lock().state, None, "a run would have failed and said so");
}

#[test]
fn without_a_model_the_core_hears_nothing_of_a_judge() {
    let judge = Judge::none();
    judge.ask(Question {
        ctx: asked_by(1),
        turn: turn(1),
        said: Personal::new("hello".to_owned()),
        before: Vec::new(),
    });
    assert!(pin!(judge.ready()).poll(&mut Context::from_waker(Waker::noop())).is_pending());
}
