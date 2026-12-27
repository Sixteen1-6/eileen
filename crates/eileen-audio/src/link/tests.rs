//! The link's own order rule, with an input queue a test scripts: no input passes a call edge
//! the queue refused (decision D107).

use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use eileen_contracts::core_io::{AudioCmd, Effect, Input};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, TurnId, WallTime};
use eileen_contracts::ports::{Backpressure, EffectSource, InputSink};
use eileen_contracts::speech::VoiceEvent;

use super::Link;
use super::playback::Speakers;
use crate::capture::Capture;

/// An input queue that refuses its first `refusals` sends and takes every later one.
struct Scripted {
    refusals: AtomicUsize,
    taken: Arc<Mutex<Vec<Input>>>,
}

impl InputSink for Scripted {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        if self
            .refusals
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(Backpressure { capacity: 1 });
        }
        self.taken.lock().unwrap().push(input.body);
        Ok(())
    }
}

/// An effect source that never gives one.
struct NoEffects;

impl EffectSource for NoEffects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(std::future::pending())
    }
}

fn envelope<T>(body: T) -> Envelope<T> {
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body }
}

/// A link with no transport, microphone or speakers, whose queue refuses `refusals` sends first.
fn link(refusals: usize) -> (Link, Arc<Mutex<Vec<Input>>>) {
    let taken = Arc::new(Mutex::new(Vec::new()));
    let inputs = Scripted { refusals: AtomicUsize::new(refusals), taken: Arc::clone(&taken) };
    let (speakers, _) = Speakers::start(None, false);
    let capture = Capture::new(None, None, None);
    let link = Link::new(Box::new(inputs), Box::new(NoEffects), None, capture, speakers);
    (link, taken)
}

/// The link takes a call's release, as `MicElsewhere(false)` coming from the core.
fn release(link: &mut Link) {
    let done: super::wait::EffectDone =
        (Box::new(NoEffects), Some(envelope(Effect::Audio(AudioCmd::MicElsewhere(false)))));
    link.incoming.arrived(done, &mut link.capture, &mut link.speakers);
}

fn ended() -> Input {
    Input::Voice(VoiceEvent::SpeechEnded { turn: TurnId::from_parts(1, 1) })
}

#[test]
fn an_input_is_refused_while_a_stamp_the_queue_refused_is_owed_so_it_never_overtakes_it() {
    let (mut link, taken) = link(1);
    release(&mut link);
    // The queue refuses the stamp and would take the input after it.
    link.send(ended(), TraceCtx::default());
    assert_eq!(*taken.lock().unwrap(), [], "the input did not pass the stamp");
    assert_eq!(link.inputs_refused, 2, "the stamp and the input, each counted as a full queue's");
    assert_eq!(link.inputs_capacity, 1);

    link.send(ended(), TraceCtx::default());
    let got = taken.lock().unwrap().clone();
    assert!(
        matches!(
            got.as_slice(),
            [
                Input::Voice(VoiceEvent::MicElsewhereAt { held: false, .. }),
                Input::Voice(VoiceEvent::SpeechEnded { .. }),
            ]
        ),
        "the stamp first, then the input: {got:?}"
    );
    assert_eq!(link.inputs_refused, 2);
}
