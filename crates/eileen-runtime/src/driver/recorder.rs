//! Capture at the step boundary, where microphone changes and speech have a single order.

use std::num::NonZeroUsize;
use std::sync::Arc;

use eileen_contracts::core_io::{ActivityEvent, Input};
use eileen_contracts::ids::{Envelope, Personal};
use eileen_contracts::record::InputRecord;
use eileen_contracts::speech::VoiceEvent;
use eileen_rt::channel;
use tokio::sync::broadcast;

#[derive(Default)]
pub(super) struct Recorder {
    observers: Option<broadcast::Sender<Arc<InputRecord>>>,
    in_call: bool,
}

impl Recorder {
    pub(super) fn subscribe(
        &mut self,
        capacity: NonZeroUsize,
    ) -> broadcast::Receiver<Arc<InputRecord>> {
        self.observers.get_or_insert_with(|| channel::broadcast(capacity).0).subscribe()
    }

    pub(super) fn capture(&mut self, step: &Envelope<Input>) {
        let Some(observers) = &self.observers else { return };
        if let Input::Activity(ActivityEvent::MicInUseElsewhere(active)) = step.body {
            self.in_call = active;
        }
        let input = if self.in_call { without_words(&step.body) } else { step.body.clone() };
        let Envelope { seq, at, mono, ctx, .. } = *step;
        let record = Arc::new(InputRecord { seq, at, mono, ctx, input });
        if observers.send(record).is_err() {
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
