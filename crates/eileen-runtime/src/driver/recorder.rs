//! Capture at the step boundary, where microphone changes and speech have a single order.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use eileen_contracts::bus::BusEvent;
use eileen_contracts::config::PrivacyConfig;
use eileen_contracts::core_io::{ActivityEvent, Input};
use eileen_contracts::ids::{Envelope, Personal, TurnId};
use eileen_contracts::record::{InputRecord, RecordLine};
use eileen_contracts::speech::VoiceEvent;
use eileen_rt::channel;
use eileen_trace::Redactor;
use tokio::sync::broadcast;

use super::Driver;

impl Driver {
    /// Attach the flight recorder before the run. Each step goes directly into its lane,
    /// including timers that fire while a single component input is being taken.
    ///
    /// The lane keeps the newest `capacity` steps independently of the component queue.
    /// Calling this again replaces the lane. Dropping the last handle stops recording.
    /// Call transcripts have empty text. Other speech is as the core heard it, so write the
    /// lane through [`InputWindow::recording_lines`].
    #[must_use]
    pub fn record_inputs(&mut self, capacity: NonZeroUsize) -> Arc<InputLane> {
        let lane = Arc::new(InputLane { capacity, window: Mutex::default() });
        self.recorder.lane = Arc::downgrade(&lane);
        lane
    }

    /// Observe steps live. Call transcripts have empty text. Other speech can be private.
    ///
    /// The broadcast keeps the newest [`Limits::inputs`](super::Limits::inputs) steps, rounded
    /// up to a power of two. A timer and a queued input can run in one poll, so even a waiting
    /// observer can get `Lagged`. Use [`Self::record_inputs`] for replay.
    #[must_use]
    pub fn tap_inputs(&mut self) -> broadcast::Receiver<Arc<InputRecord>> {
        let observers = &mut self.recorder.observers;
        observers.get_or_insert_with(|| channel::broadcast(self.limits.inputs).0).subscribe()
    }
}

/// The flight recorder's bounded history of stamped inputs for one run.
#[derive(Debug)]
pub struct InputLane {
    capacity: NonZeroUsize,
    window: Mutex<InputWindow>,
}

/// A consistent view of the lane, still available after shutdown or a panic in the core.
#[derive(Clone, Default)]
pub struct InputWindow {
    /// Steps evicted since startup. Replay from startup needs this to be zero.
    pub evicted: u64,
    /// The retained steps in core order, oldest first.
    pub records: VecDeque<Arc<InputRecord>>,
}

impl fmt::Debug for InputWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputWindow")
            .field("evicted", &self.evicted)
            .field("records", &self.records.len())
            .finish()
    }
}

impl InputWindow {
    /// The lines to write when the lane goes to disk for an incident, a recording or a saved
    /// scenario (sections 2.12 and 2.13). `events` are the bus events of the same run: a final
    /// counts as heard when they hold its `Heard`, with the same turn and the same words, so a
    /// missing event costs the replay those words, never the user's privacy.
    ///
    /// - Off the record, nothing is written.
    /// - A partial transcript never leaves the core, so its text is empty.
    /// - A final the bus did not hear reads "[not addressed, n words]", which no grammar or
    ///   name rule matches, unless the user opted in with `keep_unaddressed`.
    /// - The words a final keeps go through `redactor`.
    /// - Call speech is already empty in the lane and stays empty.
    ///
    /// `privacy` applies as it stands when the lane is written. Every stamp and every other
    /// field stays as the core saw it, and the lane is unchanged.
    pub fn recording_lines<'a>(
        &'a self,
        events: &'a [Envelope<BusEvent>],
        privacy: &PrivacyConfig,
        redactor: &'a Redactor,
    ) -> impl Iterator<Item = RecordLine> + use<'a> {
        let heard: BTreeSet<(TurnId, &str)> = events
            .iter()
            .filter_map(|event| match (&event.body, event.ctx.turn) {
                (BusEvent::Heard { text }, Some(turn)) => Some((turn, text.get().as_str())),
                _ => None,
            })
            .collect();
        let keep_unaddressed = privacy.keep_unaddressed;
        let steps = if privacy.off_the_record { 0 } else { self.records.len() };
        self.records.range(..steps).map(move |record| {
            let InputRecord { seq, at, mono, ctx, ref input } = **record;
            let mut written = without_words(input);
            if let (
                Input::Voice(VoiceEvent::EndOfTurn { turn, text: said, .. }),
                Input::Voice(VoiceEvent::EndOfTurn { text, .. }),
            ) = (input, &mut written)
                && !said.get().is_empty()
            {
                let said = said.get();
                let kept = keep_unaddressed || heard.contains(&(*turn, said.as_str()));
                let words =
                    if kept { redactor.redact(said).into_owned() } else { placeholder(said) };
                *text = Personal::new(words);
            }
            RecordLine::Input(Box::new(InputRecord { seq, at, mono, ctx, input: written }))
        })
    }
}

impl InputLane {
    /// Copy just the handles under the lock so readers can process the records independently.
    #[must_use]
    pub fn snapshot(&self) -> InputWindow {
        self.window.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn push(&self, record: Arc<InputRecord>) {
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        if window.records.len() == self.capacity.get() {
            window.records.pop_front();
            window.evicted = window.evicted.saturating_add(1);
        }
        window.records.push_back(record);
    }
}

/// How many turns heard during a call the recorder follows until their final. Turns follow
/// one another, so one or two are open at a time; past this, the oldest is dropped.
const OPEN_CALL_TURNS: usize = 8;

#[derive(Default)]
pub(super) struct Recorder {
    lane: Weak<InputLane>,
    observers: Option<broadcast::Sender<Arc<InputRecord>>>,
    in_call: bool,
    /// Turns heard during a call whose final has not come yet, oldest first.
    call_turns: VecDeque<TurnId>,
}

impl Recorder {
    pub(super) fn capture(&mut self, step: &Envelope<Input>) {
        let lane = self.lane.upgrade();
        if lane.is_none() && self.observers.is_none() {
            return;
        }
        if let Input::Activity(ActivityEvent::MicInUseElsewhere(active)) = step.body {
            self.in_call = active;
        }
        let in_call = self.heard_in_call(&step.body);
        let input = if in_call { without_words(&step.body) } else { step.body.clone() };
        let Envelope { seq, at, mono, ctx, .. } = *step;
        let record = Arc::new(InputRecord { seq, at, mono, ctx, input });
        if let Some(lane) = lane {
            lane.push(Arc::clone(&record));
        }
        if let Some(observers) = &self.observers
            && observers.send(record).is_err()
        {
            self.observers = None;
        }
    }

    /// Whether `input` was heard during a call: anything while another app has the
    /// microphone, and the rest of a turn heard then, whose final comes after the call ends
    /// when the user hangs up mid-sentence.
    fn heard_in_call(&mut self, input: &Input) -> bool {
        let (turn, ended) = if let Input::Voice(
            VoiceEvent::SpeechStarted { turn, .. }
            | VoiceEvent::Partial { turn, .. }
            | VoiceEvent::SpeechEnded { turn },
        ) = *input
        {
            (turn, false)
        } else if let Input::Voice(VoiceEvent::EndOfTurn { turn, .. }) = *input {
            (turn, true)
        } else {
            return self.in_call;
        };
        let known = self.call_turns.iter().position(|open| *open == turn);
        if let Some(at) = known
            && ended
        {
            self.call_turns.remove(at);
        } else if known.is_none() && self.in_call && !ended {
            if self.call_turns.len() == OPEN_CALL_TURNS {
                self.call_turns.pop_front();
            }
            self.call_turns.push_back(turn);
        }
        self.in_call || known.is_some()
    }
}

/// The step with its transcript's text empty and every other field kept. Section 2.12 rules out
/// even an in-memory copy of call speech, so this copies no words, and it never changes the
/// input the core receives.
fn without_words(input: &Input) -> Input {
    if let Input::Voice(VoiceEvent::Partial { turn, stable, .. }) = *input {
        return Input::Voice(VoiceEvent::Partial { turn, text: Personal::default(), stable });
    }
    if let Input::Voice(VoiceEvent::EndOfTurn {
        turn,
        smart_turn_pct,
        silence_ms,
        asr_confidence_pct,
        reason,
        source,
        level_db,
        frame,
        ..
    }) = *input
    {
        return Input::Voice(VoiceEvent::EndOfTurn {
            turn,
            text: Personal::default(),
            smart_turn_pct,
            silence_ms,
            asr_confidence_pct,
            reason,
            source,
            level_db,
            frame,
        });
    }
    input.clone()
}

/// What a written final says in place of words not addressed to Eileen (section 2.13).
fn placeholder(words: &str) -> String {
    format!("[not addressed, {} words]", words.split_whitespace().count())
}

#[cfg(test)]
pub(super) mod tests;
