//! A decoder that stops before each run of its model until the test lets it go on, so a test puts
//! work into the queue at a moment it has chosen and waits for answers, never for time.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Weak};
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport};
use eileen_stdx::clock::ManualClock;
use tokio::sync::oneshot;

use super::super::{Asr, Stream, WAITING_MAX};
use crate::decoder::{DecodeError, Decoder, Flushed};
use crate::lane::Unfit;
use crate::listen::{Final, Heard, Partial, Recognizer as _};
use crate::synth::Stop;

/// A run of the model that waits to be let go on, with all windows of the turn it works on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Call {
    Window(Vec<i16>),
    Flush(Vec<i16>),
    /// The decoder is dropped, on the thread of this name.
    Dropped(Option<String>),
}

/// How a run goes on.
#[derive(Debug, Clone, Copy)]
pub(super) enum Go {
    On,
    Fail,
    Panic,
}

/// A turn is the first samples of its windows. As with a model that runs on several windows at a
/// time, each second one brings words, and the last of them has to wait for a flush.
#[derive(Clone)]
struct Sound {
    windows: Vec<i16>,
    ended: bool,
    _alive: Arc<()>,
}

struct Script {
    calls: SyncSender<Call>,
    /// Once the test has dropped its end, every run goes on.
    go: Receiver<Go>,
    alive: Arc<()>,
    /// Makes the run that waits fail, when the thread is told to end.
    cut: Option<(Stop, SyncSender<Go>)>,
}

impl Script {
    fn run(&self, call: Call) -> Result<(), DecodeError> {
        if let Some((stop, cut)) = &self.cut {
            let cut = cut.clone();
            stop.hook(move || cut.send(Go::Fail).unwrap());
        }
        drop(self.calls.send(call));
        match self.go.recv() {
            Ok(Go::On) | Err(_) => Ok(()),
            Ok(Go::Fail) => Err(DecodeError("no memory".to_owned())),
            Ok(Go::Panic) => panic!("a bug in the decoder"),
        }
    }
}

impl Decoder for Script {
    type State = Sound;

    fn open(&self) -> Sound {
        Sound { windows: Vec::new(), ended: false, _alive: Arc::clone(&self.alive) }
    }

    fn feed(
        &mut self,
        state: &mut Sound,
        window: &[i16; AUDIO_FRAME_SAMPLES],
    ) -> Result<(), DecodeError> {
        assert!(!state.ended, "a window after the padding");
        state.windows.push(window[0]);
        self.run(Call::Window(state.windows.clone()))
    }

    fn flush(
        &mut self,
        state: &mut Sound,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<Flushed, DecodeError> {
        assert!(!state.ended, "flushed twice");
        for _ in 0..2 {
            if !go_on() {
                return Ok(Flushed::GivenUp);
            }
            self.run(Call::Flush(state.windows.clone()))?;
        }
        state.ended = true;
        Ok(Flushed::Whole)
    }

    fn heard(&self, state: &Sound) -> Heard {
        let windows = state.windows.len();
        let said = if state.ended { windows } else { (windows / 2 * 2).saturating_sub(1) };
        let words: Vec<String> = state.windows[..said].iter().map(i16::to_string).collect();
        Heard { text: words.join(" "), confidence_pct: if state.ended { 90 } else { 10 } }
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Listed(vec!["en".to_owned()])
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        let thread = std::thread::current().name().map(str::to_owned);
        drop(self.calls.send(Call::Dropped(thread)));
    }
}

/// The thread, and the test's hold on its decoder.
pub(super) struct Rig {
    pub(super) asr: Asr,
    pub(super) stop: Stop,
    pub(super) clock: Arc<ManualClock>,
    pub(super) calls: Receiver<Call>,
    pub(super) go: Option<SyncSender<Go>>,
    pub(super) alive: Weak<()>,
}

impl Rig {
    pub(super) fn new() -> Self {
        Self::hooked(false)
    }

    /// With `hooked` the decoder's runs can be cut short, as the real one's can.
    pub(super) fn hooked(hooked: bool) -> Self {
        let (call, calls) = sync_channel(2 * WAITING_MAX);
        let (sender, go) = sync_channel(1);
        let (alive, stop) = (Arc::new(()), Stop::default());
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let watched = Arc::downgrade(&alive);
        let cut = hooked.then(|| (stop.clone(), sender.clone()));
        let script = Script { calls: call, go, alive, cut };
        let cost = Some(Duration::from_millis(15));
        let asr =
            Asr::start(script, stop.clone(), cost, Arc::<ManualClock>::clone(&clock)).unwrap();
        Self { asr, stop, clock, calls, go: Some(sender), alive: watched }
    }

    /// Waits until the decoder stands before `call`.
    pub(super) fn stands_at(&self, call: &Call) {
        assert_eq!(self.calls.recv().unwrap(), *call);
    }

    pub(super) fn go(&self, how: Go) {
        self.go.as_ref().unwrap().send(how).unwrap();
    }

    /// Lets the decoder through `calls`, which must be the next ones.
    pub(super) fn through(&self, calls: &[Call]) {
        for call in calls {
            self.stands_at(call);
            self.go(Go::On);
        }
    }

    /// Lets the decoder run from here on.
    pub(super) fn free(&mut self) {
        self.go = None;
    }

    /// The states there are, copies among them.
    pub(super) fn states(&self) -> usize {
        // The script has one of its own.
        self.alive.strong_count() - 1
    }

    /// Waits for the thread's next ring.
    pub(super) fn rung(&self) {
        block_on(self.asr.ready());
    }

    /// Waits until the partial of `stream` is `text`, and whole or not.
    pub(super) fn partial(&self, stream: &mut Stream, text: &str, whole: bool) {
        while !says(stream, text, whole) {
            self.rung();
        }
    }

    /// Waits for the thread to end, and returns the calls nobody has looked at.
    pub(super) fn end(mut self) -> Vec<Call> {
        self.free();
        block_on(self.asr.ended());
        self.calls.iter().collect()
    }
}

pub(super) fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(future)
}

pub(super) fn give(stream: &mut Stream, windows: impl IntoIterator<Item = i16>) {
    for window in windows {
        stream.accept(&[window; AUDIO_FRAME_SAMPLES]);
    }
}

/// Whether the partial of `stream` is `text` now, and covers every window or not. Words before
/// the final are never stable. It has no equality of its own, so the two are compared as they
/// print.
pub(super) fn says(stream: &mut Stream, text: &str, whole: bool) -> bool {
    let partial = Partial { text: text.to_owned(), stable: false, current: whole };
    format!("{:?}", stream.partial()) == format!("{partial:?}")
}

pub(super) fn window<const N: usize>(windows: [i16; N]) -> Call {
    Call::Window(windows.to_vec())
}

pub(super) fn flush<const N: usize>(windows: [i16; N]) -> Call {
    Call::Flush(windows.to_vec())
}

pub(super) fn dropped() -> Call {
    Call::Dropped(Some("eileen-asr".to_owned()))
}

/// The words of a turn decoded to its end.
pub(super) fn whole(text: &str) -> Heard {
    Heard { text: text.to_owned(), confidence_pct: 90 }
}

pub(super) fn awaited(words: Final) -> oneshot::Receiver<Heard> {
    match words {
        Final::Awaited(words) => words,
        Final::Ready(words) => panic!("ready: {words:?}"),
    }
}

pub(super) fn ready(words: Final) -> Heard {
    match words {
        Final::Ready(words) => words,
        Final::Awaited(_) => panic!("still to come"),
    }
}

pub(super) fn failing(why: &str) -> Result<(), Unfit> {
    Err(Unfit::Failing { engine: "speech recognition", why: why.to_owned() })
}
