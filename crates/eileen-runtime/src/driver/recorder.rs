//! Capture at the step boundary, where microphone changes and speech have a single order.

use std::collections::VecDeque;
use std::fmt;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use eileen_contracts::core_io::{ActivityEvent, Input};
use eileen_contracts::ids::{Envelope, Personal};
use eileen_contracts::record::InputRecord;
use eileen_contracts::speech::VoiceEvent;
use eileen_rt::channel;
use tokio::sync::broadcast;

use super::Driver;

impl Driver {
    /// Attach the flight recorder before the run. Each step goes directly into its lane,
    /// including timers that fire while a single component input is being taken.
    ///
    /// The lane keeps the newest `capacity` steps independently of the component queue.
    /// Calling this again replaces the lane. Dropping the last handle stops recording.
    /// Call transcripts have empty text. Apply section 2.12 to other speech before writing it.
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

#[derive(Default)]
pub(super) struct Recorder {
    lane: Weak<InputLane>,
    observers: Option<broadcast::Sender<Arc<InputRecord>>>,
    in_call: bool,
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
        let input = if self.in_call { without_words(&step.body) } else { step.body.clone() };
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
}

/// Section 2.12 rules out even an in-memory copy of call speech. Keep the step and its
/// metadata without copying the transcript or changing the input the core receives.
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
        });
    }
    input.clone()
}
