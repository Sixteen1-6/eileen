//! The judge of unnamed speech (BUILD.md section 2.8, decision D113): whether words that nobody
//! addressed were meant for Eileen. [`Judge`] is the connection's end of it and [`Verdicts`] the
//! model, on a thread of its own, `eileen-judge`.
//!
//! **It comes last and holds nothing up.** The thread loads its model once every other engine is
//! loaded, and the connection opens without waiting for it. Until it is there, and where it does not
//! load, the name is needed, and the core is told which.
//!
//! **Only the newest question counts.** The core waits for one answer at a time, and asks about
//! older words again together with newer ones. So a question that waits while the model runs gives
//! way to the next, and an answer that has not left gives way to a newer one: nothing queues.
//!
//! **Failures.** The core takes an answer that is late for a not sure and rests a judge that is late
//! too often, so nothing here watches for a model that hangs; the process's end waits for it as for
//! every engine ([`crate::engines`]). A run that fails is a not sure at once, and after
//! [`FAILED_MAX`] in a row the core is told that there is no judge.
//!
//! **Prior art.** `LiveKit` Agents' turn detector (livekit/agents,
//! `livekit-plugins-turn-detector/base.py`): a small model of text in a process of its own reads the
//! last messages at the end of a turn, for 3 s at most, and when it fails the turn goes on as if it
//! had not been asked. Taken: a place of its own, the lines before, and that a failure is never a no.
//! Better here: the core stops waiting after 0.6 s, a newer question replaces an older one instead of
//! waiting behind it, and the core knows when there is no judge at all.

use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::{Personal, TraceCtx, TurnId};
use eileen_contracts::speech::{JudgeState, Judgement, SaidBefore, SpeechEventFrame, VoiceEvent};
use eileen_stdx::clock::Clock;

use crate::lane::{Bell, EngineThread};
use crate::pipe::Replies;

/// The runs that may fail in a row before there is no judge.
const FAILED_MAX: u8 = 3;

/// What the model reads to warm up.
const WARM_UP: &str = "what time is it";

/// What decides.
pub(crate) trait Verdicts {
    /// Whether `said` was meant for Eileen, `before` being what was said just before it, the newest
    /// last; or why there is no answer, for the log.
    fn verdict(&mut self, said: &str, before: &[SaidBefore]) -> Result<Judgement, String>;
}

/// Words to judge.
#[derive(Debug)]
pub(crate) struct Question {
    pub(crate) ctx: TraceCtx,
    pub(crate) turn: TurnId,
    pub(crate) said: Personal<String>,
    pub(crate) before: Vec<SaidBefore>,
}

/// What passes between the two ends: the newest of each kind alone.
#[derive(Default)]
struct Slots {
    question: Option<Question>,
    state: Option<JudgeState>,
    answer: Option<(TraceCtx, TurnId, Judgement)>,
    /// The connection is over.
    closed: bool,
}

#[derive(Default)]
struct Shared {
    slots: Mutex<Slots>,
    asked: Condvar,
    bell: Bell,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the next question; none once the connection is over.
    fn next(&self) -> Option<Question> {
        let waits = |slots: &mut Slots| slots.question.is_none() && !slots.closed;
        let mut slots =
            self.asked.wait_while(self.lock(), waits).unwrap_or_else(PoisonError::into_inner);
        slots.question.take().filter(|_| !slots.closed)
    }

    fn is(&self, state: JudgeState) {
        self.lock().state = Some(state);
        self.bell.ring();
    }

    fn answers(&self, question: &Question, verdict: Judgement) {
        self.lock().answer = Some((question.ctx, question.turn, verdict));
        self.bell.ring();
    }
}

/// The judge as the connection's task holds it. The thread ends after this is dropped, once the load
/// or the run that it is on is done.
pub(crate) struct Judge(Arc<Shared>);

impl Judge {
    /// None is built in, of which the core hears nothing: its rules alone hold.
    pub(crate) fn none() -> Self {
        Self(Arc::default())
    }

    /// Starts the thread, which loads the model with `load`, runs it twice, since the first run is
    /// the slowest, and then says that it is ready. `clock` times the second run.
    ///
    /// # Errors
    ///
    /// When the OS gives no thread. A model that does not load is said to the core.
    pub(crate) fn spawn<V: Verdicts>(
        load: impl FnOnce() -> Result<V, String> + Send + 'static,
        clock: Arc<dyn Clock>,
    ) -> io::Result<(Self, EngineThread)> {
        let judge = Self::none();
        let shared = Arc::clone(&judge.0);
        let thread = EngineThread::spawn(
            "eileen-judge",
            "the judge of unnamed speech",
            move || {
                let serving = Serving(shared);
                match load().and_then(|model| serving.warm(model, &*clock)) {
                    Ok(None) => {}
                    Ok(Some((model, cost))) => {
                        let cost_ms = u64::try_from(cost.as_millis()).unwrap_or(u64::MAX);
                        tracing::info!(
                            warm_run_ms = cost_ms,
                            "the judge of unnamed speech is ready"
                        );
                        serving.0.is(JudgeState::Ready);
                        serving.serve(model);
                    }
                    Err(why) => {
                        tracing::warn!(%why, "the judge of unnamed speech did not load; the name is needed");
                        serving.0.is(JudgeState::NotLoaded);
                    }
                }
            },
        )?;
        Ok((judge, thread))
    }

    /// Asks `question` in the place of any that waits. Without a judge it stays without an answer.
    pub(crate) fn ask(&self, question: Question) {
        self.0.lock().question = Some(question);
        self.0.asked.notify_one();
    }

    /// Waits until there is something for [`Judge::pump`].
    pub(crate) fn ready(&self) -> impl Future<Output = ()> {
        self.0.bell.rung()
    }

    /// Tells the core what the thread has said since.
    pub(crate) fn pump(&self, replies: &mut Replies<'_>) {
        let (state, answer) = {
            let mut slots = self.0.lock();
            (slots.state.take(), slots.answer.take())
        };
        let state = state.map(|state| (TraceCtx::default(), VoiceEvent::Judge(state)));
        let answer = answer.map(|(ctx, turn, verdict)| (ctx, VoiceEvent::Judged { turn, verdict }));
        for (ctx, event) in answer.into_iter().chain(state) {
            if let Err(why) = replies.event(SpeechEventFrame { ctx, span: 0, event }) {
                tracing::warn!(%why, "the core did not hear from the judge of unnamed speech");
            }
        }
    }
}

impl Drop for Judge {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.asked.notify_one();
    }
}

/// The thread's end. If the model panics, it tells the core that there is no judge any more.
struct Serving(Arc<Shared>);

impl Serving {
    /// `model` once it has run twice, and the second run's time by `clock`; none when the connection
    /// was over before a run.
    fn warm<V: Verdicts>(
        &self,
        mut model: V,
        clock: &dyn Clock,
    ) -> Result<Option<(V, Duration)>, String> {
        let mut taken = 0;
        for _ in 0..2 {
            if self.0.lock().closed {
                return Ok(None);
            }
            let before = clock.mono().0;
            model.verdict(WARM_UP, &[])?;
            taken = clock.mono().0.saturating_sub(before);
        }
        Ok(Some((model, Duration::from_nanos(taken))))
    }

    fn serve(&self, mut model: impl Verdicts) {
        let mut failed = 0_u8;
        while let Some(question) = self.0.next() {
            let verdict = match model.verdict(question.said.get(), &question.before) {
                Ok(verdict) => {
                    failed = 0;
                    verdict
                }
                Err(why) => {
                    failed += 1;
                    tracing::warn!(%why, failed, "the judge of unnamed speech failed");
                    Judgement::Unsure
                }
            };
            self.0.answers(&question, verdict);
            if failed >= FAILED_MAX {
                self.0.is(JudgeState::NotLoaded);
                return;
            }
        }
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.is(JudgeState::NotLoaded);
        }
    }
}

#[cfg(test)]
mod tests;
