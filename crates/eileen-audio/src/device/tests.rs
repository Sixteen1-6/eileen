//! The device source and sink over a host the tests play: its opens are answered from a script,
//! its buffers and errors come when a test says so, and its time is a manual clock. Most tests
//! step the [`Keeper`] themselves; those about starting and stopping run the real device thread.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use allocation_counter::AllocationInfo;
use eileen_contracts::ids::WallTime;
use eileen_stdx::clock::{Clock, ManualClock, SystemClock};
use eileen_trace::test_support::{Captured, capture};

use super::feed::{CaptureFeed, Feed, Reason, Run, Trouble, lock, now};
use super::keeper::{Host, Keeper, Next, Order, Orders};
use super::{BLANK_AFTER, CAPTURED, Device, RENDERED, STALLED_AFTER};
use crate::stream::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, Refusal, RenderCallback,
    RenderInfo, SetupError, StreamFormat, StreamHealth,
};
use crate::testing::{Heard, recorder, samples, times};

const STEREO_48K: StreamFormat = StreamFormat { sample_rate_hz: 48_000, channels: 2 };

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// How a test's device answers an open.
enum Answer {
    Runs(StreamFormat),
    Fails(AudioError),
    Panics,
}

/// The device's side of the running stream.
struct Live<F> {
    feed: F,
    trouble: Arc<Trouble>,
}

struct State<F> {
    /// Why the system keeps the device from Eileen.
    refusal: Option<Refusal>,
    /// The answers to come; with none left, an open gives 48 kHz stereo.
    answers: VecDeque<Answer>,
    /// When each open was made.
    opens: Vec<Duration>,
    /// The running stream, which its drop empties as cpal's drops the callback.
    live: Option<Live<F>>,
    /// Streams started, once open.
    played: usize,
    /// A run the component stops while its device is opening.
    stopped_opening: Option<Arc<Run>>,
    /// Streams closed.
    closed: usize,
    /// The driver hangs: a closing stream keeps its feed and does not end until this is cleared.
    hangs: bool,
}

/// A device the test plays, whose streams feed an `F`.
struct Fake<F> {
    clock: Arc<ManualClock>,
    state: Mutex<State<F>>,
    changed: Condvar,
}

impl<F> Fake<F> {
    fn new() -> Arc<Self> {
        let state = State {
            refusal: None,
            answers: VecDeque::new(),
            opens: Vec::new(),
            live: None,
            played: 0,
            stopped_opening: None,
            closed: 0,
            hangs: false,
        };
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        Arc::new(Self { clock, state: Mutex::new(state), changed: Condvar::new() })
    }

    fn state(&self) -> MutexGuard<'_, State<F>> {
        lock(&self.state)
    }

    fn answer(&self, answers: impl IntoIterator<Item = Answer>) {
        self.state().answers.extend(answers);
    }

    /// Waits for the device thread to bring the state to where `there` says it is.
    fn wait(&self, there: impl Fn(&State<F>) -> bool) -> MutexGuard<'_, State<F>> {
        let (state, waited) = self
            .changed
            .wait_timeout_while(self.state(), Duration::from_secs(20), |state| !there(state))
            .unwrap();
        assert!(!waited.timed_out(), "the device thread never got there");
        state
    }

    /// The device reports `reason` on its running stream.
    fn report(&self, reason: Reason) {
        self.state().live.as_ref().unwrap().trouble.report(reason);
    }

    /// Answers an open, which runs `feed` made for the format it answers with.
    fn open(
        self: &Arc<Self>,
        trouble: Arc<Trouble>,
        feed: impl FnOnce(StreamFormat) -> Result<F, AudioError>,
    ) -> Result<FakeStream<F>, AudioError> {
        let mut state = self.state();
        state.opens.push(now(&*self.clock));
        let format = match state.answers.pop_front().unwrap_or(Answer::Runs(STEREO_48K)) {
            Answer::Runs(format) => format,
            Answer::Fails(error) => return Err(error),
            Answer::Panics => {
                drop(state);
                panic!("the library's own assertion");
            }
        };
        assert!(state.live.is_none(), "one stream at a time");
        state.live = Some(Live { feed: feed(format)?, trouble });
        if let Some(run) = state.stopped_opening.take() {
            run.stop();
        }
        drop(state);
        self.changed.notify_all();
        Ok(FakeStream(Arc::clone(self)))
    }
}

struct FakeStream<F>(Arc<Fake<F>>);

impl<F> FakeStream<F> {
    fn play(&self) {
        self.0.state().played += 1;
        self.0.changed.notify_all();
    }
}

impl<F> Drop for FakeStream<F> {
    fn drop(&mut self) {
        let mut state = self.0.wait(|state| !state.hangs);
        state.live = None;
        state.closed += 1;
        drop(state);
        self.0.changed.notify_all();
    }
}

#[derive(Clone)]
struct Mic(Arc<Fake<CaptureFeed>>);

impl Host for Mic {
    const DEVICE: &'static str = "microphone";
    type Callback = CaptureCallback;
    type Stream = FakeStream<CaptureFeed>;

    fn refusal(&mut self) -> Option<Refusal> {
        self.0.state().refusal
    }

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<Self::Stream, AudioError> {
        self.0.open(feed.trouble(), |format| feed.capturing(format))
    }

    fn play(stream: &Self::Stream) -> Result<(), AudioError> {
        stream.play();
        Ok(())
    }
}

#[derive(Clone)]
struct Out(Arc<Fake<Feed<RenderCallback>>>);

impl Host for Out {
    const DEVICE: &'static str = "speakers";
    type Callback = RenderCallback;
    type Stream = FakeStream<Feed<RenderCallback>>;

    fn open(&mut self, feed: Feed<RenderCallback>) -> Result<Self::Stream, AudioError> {
        self.0.open(feed.trouble(), |_| Ok(feed))
    }

    fn play(stream: &Self::Stream) -> Result<(), AudioError> {
        stream.play();
        Ok(())
    }
}

/// The level and message of each event logged.
fn told(captured: &Captured) -> Vec<(&str, &str)> {
    let events = captured.events.iter();
    events.map(|event| (&*event.level, event.fields["message"].as_str().unwrap())).collect()
}

/// A keeper the test steps, serving one start with a callback that records.
struct Stepped {
    keeper: Keeper<Mic>,
    orders: Arc<Orders<CaptureCallback>>,
    mic: Arc<Fake<CaptureFeed>>,
    run: Arc<Run>,
    heard: Heard,
}

fn stepped() -> Stepped {
    let mic = Fake::new();
    let orders = Arc::new(Orders::default());
    let clock: Arc<dyn Clock> = Arc::<ManualClock>::clone(&mic.clock);
    let keeper = Keeper::new(Mic(Arc::clone(&mic)), Arc::clone(&orders), clock);
    let (callback, heard) = recorder();
    let run = Arc::new(Run::default());
    orders.place(Order { run: Arc::clone(&run), callback });
    Stepped { keeper, orders, mic, run, heard }
}

/// Steps `keeper` until there is nothing to do yet, and says when to come back.
pub(super) fn settle<H: Host>(keeper: &mut Keeper<H>) -> Next {
    loop {
        let next = keeper.step();
        if next != Next::Again {
            return next;
        }
    }
}

impl Stepped {
    /// Steps its keeper as [`settle`] does.
    fn settle(&mut self) -> Next {
        settle(&mut self.keeper)
    }

    /// Runs for `time` as the device thread does, with a buffer from the device each 10 ms while
    /// `buffers` and a stream is open.
    fn run_for(&mut self, time: Duration, buffers: bool) {
        for _ in 0..time.as_millis() / 10 {
            let _next = self.settle();
            if buffers && let Some(live) = self.mic.state().live.as_mut() {
                live.feed.push(&[0.25; 960]);
            }
            self.mic.clock.advance(ms(10));
        }
        let _next = self.settle();
    }

    /// The device gives a buffer.
    fn push(&self, buffer: &[f32]) {
        self.mic.state().live.as_mut().unwrap().feed.push(buffer);
    }

    fn opens(&self) -> Vec<Duration> {
        self.mic.state().opens.clone()
    }
}

#[test]
fn a_microphone_gives_16_khz_mono_on_its_own_clock_whatever_the_endpoint_runs_at() {
    // Frames in 10 ms, and the 16 kHz samples the first second gives, whose first buffer is a
    // sample ahead where a conversion starts with one.
    let headset = cfg!(target_os = "macos").then_some((24_000, 1));
    for (rate, channels) in [(48_000, 2), (44_100, 2), (16_000, 1)].into_iter().chain(headset) {
        let mut mic = stepped();
        mic.mic.answer([Answer::Runs(StreamFormat { sample_rate_hz: rate, channels })]);
        let _next = mic.settle();
        let buffer = vec![0.25; usize::try_from(rate / 100).unwrap() * usize::from(channels)];
        for _ in 0..100 {
            // A buffer comes once its last sample is captured.
            mic.mic.clock.advance(ms(10));
            mic.push(&buffer);
        }
        let heard = samples(&mic.heard);
        assert!((15_999..=16_001).contains(&heard.len()), "{rate} Hz: {} samples", heard.len());
        let settled = &heard[1_000..];
        assert!(
            settled.iter().all(|sample| (sample - 0.25).abs() < 0.001),
            "{rate} Hz: the level of both channels' mean"
        );
        let times = times(&mic.heard);
        assert_eq!((times[0], times[99]), (ms(0), ms(990)), "{rate} Hz: each first sample's time");
    }
}

#[test]
fn a_captured_buffer_is_stamped_less_the_delay_before_the_device_gave_it() {
    let mut mic = stepped();
    mic.mic.answer([Answer::Runs(StreamFormat { sample_rate_hz: 16_000, channels: 1 })]);
    let _next = mic.settle();
    mic.mic.clock.advance(ms(1_000));
    let Live { feed, .. } = mic.mic.state().live.take().unwrap();
    let mut feed = feed.behind(ms(127));
    feed.push(&[0.25; 160]);
    assert_eq!(times(&mic.heard), [ms(1_000 - 10 - 127)], "heard 127 ms before its buffer came");
}

#[test]
fn a_rate_with_no_conversion_is_refused_with_its_reason_and_tried_again() {
    let mut mic = stepped();
    let odd = StreamFormat { sample_rate_hz: 32_000, channels: 1 };
    mic.mic.answer([Answer::Runs(odd), Answer::Runs(odd), Answer::Runs(odd)]);
    let ((), captured) = capture(|| mic.run_for(ms(2_000), true));
    let refused: Vec<_> = captured
        .events
        .iter()
        .filter(|event| event.fields["message"] == "the audio device did not open")
        .collect();
    assert_eq!(refused.len(), 1, "three refusals for one reason are logged once: {captured:?}");
    assert_eq!(refused[0].level, "WARN");
    let reason = refused[0].fields["error"].as_str().unwrap();
    assert!(reason.contains("not supported") && reason.contains("32000"), "{reason}");
    assert_eq!(mic.opens(), [0, 250, 750, 1_750].map(ms), "until an endpoint at 48 kHz is there");
    assert!(!mic.heard.lock().unwrap().is_empty(), "which is captured");
}

#[test]
fn a_changed_default_is_opened_at_once_and_the_same_callback_carries_on() {
    let mut mic = stepped();
    let next = StreamFormat { sample_rate_hz: 44_100, channels: 1 };
    mic.mic.answer([Answer::Runs(STEREO_48K), Answer::Runs(next)]);
    let _next = mic.settle();
    mic.push(&[0.5; 960]);
    let old = Arc::clone(&mic.mic.state().live.as_ref().unwrap().trouble);
    old.report(Reason::Changed);
    let _next = mic.settle();
    mic.mic.clock.advance(ms(80));
    mic.push(&[0.5; 441]);
    assert_eq!(times(&mic.heard), [ms(0), ms(70)], "the source's clock goes on too");
    assert_eq!(mic.opens(), [ms(0), ms(0)], "with no wait");
    assert_eq!((mic.run.devices(), mic.mic.state().closed), (2, 1), "the old stream is closed");
    old.report(Reason::Failed);
    let _next = mic.settle();
    assert_eq!(mic.opens().len(), 2, "a late report on the old stream does not end the new one");
}

#[test]
fn opens_that_fail_wait_longer_each_time_up_to_four_seconds() {
    let mut mic = stepped();
    mic.mic.answer((0..8).map(|_| Answer::Fails(AudioError::NoDevice)));
    mic.run_for(Duration::from_secs(20), true);
    let expected = [0, 250, 750, 1_750, 3_750, 7_750, 11_750, 15_750, 19_750].map(ms);
    assert_eq!(mic.opens(), expected, "0.25 s, doubling to 4 s, until a device is there");
}

#[test]
fn a_device_lost_right_after_each_open_waits_longer_and_one_that_lasts_starts_over() {
    let mut mic = stepped();
    for reason in [Reason::Gone, Reason::Changed, Reason::Failed, Reason::Changed] {
        mic.run_for(ms(10), true);
        mic.mic.report(reason);
        // Longer than the wait it is due.
        mic.run_for(ms(1_100), true);
    }
    assert_eq!(
        mic.opens(),
        [ms(0), ms(10), ms(1_120 + 250), ms(2_230 + 500), ms(3_340 + 1_000)],
        "the first loss is made up at once, and the next ones wait"
    );
    // A stream that lasted 10 s was a success.
    mic.run_for(Duration::from_secs(12), true);
    let lost = now(&*mic.mic.clock);
    mic.mic.report(Reason::Failed);
    let _next = mic.settle();
    assert_eq!(mic.opens().last(), Some(&lost), "at once again");
}

#[test]
fn opens_that_gave_nothing_do_not_delay_the_one_after_a_device_that_worked() {
    let mut refused = stepped();
    refused.mic.answer((0..4).map(|_| Answer::Fails(AudioError::NoDevice)));
    refused.run_for(ms(3_800), true);
    let mut silent = stepped();
    for _ in 0..4 {
        let _next = silent.settle();
        silent.mic.report(Reason::Failed);
        // Longer than the waits due, up to 1 s.
        silent.run_for(ms(1_100), false);
    }
    for (mut mic, before) in [(refused, "refused"), (silent, "lost before a buffer")] {
        mic.run_for(ms(5_000), true);
        assert_eq!((mic.opens().len(), mic.run.devices()), (5, 1), "{before}: the fifth works");
        let changed = now(&*mic.mic.clock);
        mic.mic.report(Reason::Changed);
        let _next = mic.settle();
        assert_eq!(mic.opens().last(), Some(&changed), "{before}: the new default, at once");
    }
}

/// What the log says a device did not open for, or was lost to.
fn why(captured: &Captured) -> Vec<&str> {
    let fields = captured.events.iter().map(|event| &event.fields);
    fields.filter_map(|f| f.get("error").or_else(|| f.get("reason"))?.as_str()).collect()
}

#[test]
fn a_refused_microphone_stays_closed_says_why_and_opens_once_it_is_allowed() {
    let mut mic = stepped();
    for refusal in [Refusal::NotAsked, Refusal::Denied, Refusal::Restricted] {
        mic.mic.state().refusal = Some(refusal);
        let ((), captured) = capture(|| mic.run_for(Duration::from_secs(9), true));
        assert_eq!(why(&captured), [refusal.to_string()], "once, however often it is tried");
        assert_eq!(told(&captured), [("WARN", "the audio device did not open")]);
        assert_eq!(mic.run.refusal(), Some(refusal), "the stream's state names it too");
    }
    assert!(mic.opens().is_empty(), "an open would ask the user, or give zeros");
    mic.mic.state().refusal = None;
    mic.run_for(Duration::from_secs(4), true);
    assert_eq!((mic.opens().len(), mic.run.refusal()), (1, None), "within 4 s of the user's yes");
    assert!(!mic.heard.lock().unwrap().is_empty());
}

#[test]
fn a_microphone_taken_away_while_it_runs_is_closed_once_it_gives_only_zeros() {
    let mut mic = stepped();
    mic.run_for(ms(100), true);
    mic.mic.state().refusal = Some(Refusal::Denied);
    mic.run_for(ms(1_000), true);
    assert_eq!(mic.mic.state().closed, 0, "while there is sound there is no reason to ask");
    let zeros = |mic: &mut Stepped| {
        for _ in 0..500 {
            let _next = mic.settle();
            if let Some(live) = mic.mic.state().live.as_mut() {
                live.feed.push(&[0.0; 960]);
            }
            mic.mic.clock.advance(ms(10));
        }
        let _next = mic.settle();
    };
    let ((), captured) = capture(|| zeros(&mut mic));
    assert_eq!(mic.mic.state().closed, 1, "after 5 s of zeros");
    assert_eq!(why(&captured), ["Refused", &Refusal::Denied.to_string()]);
    assert_eq!(mic.run.refusal(), Some(Refusal::Denied));

    // The same zeros from a microphone that is allowed are its own business: a mute on it, say.
    let mut muted = stepped();
    let ((), captured) = capture(|| zeros(&mut muted));
    assert_eq!((muted.mic.state().closed, muted.run.blank()), (0, BLANK_AFTER), "{captured:?}");
}

#[test]
fn exact_zeros_are_told_from_a_quiet_room() {
    let fake = Fake::new();
    let clock: Arc<dyn Clock> = Arc::<ManualClock>::clone(&fake.clock);
    let mut source = Device::new(Mic(Arc::clone(&fake)), clock);
    let mut stream = source.start(recorder().0).unwrap();
    drop(fake.wait(|state| state.live.is_some()));
    let mut second = |sample: f32| {
        let mut buffer = vec![0.0; 96_000];
        // The least a 24-bit device can say, once in the second.
        buffer[95_999] = sample;
        fake.state().live.as_mut().unwrap().feed.push(&buffer);
        fake.clock.advance(ms(10));
        stream.health()
    };
    for _ in 0..10 {
        assert!(!second(-1.0 / 8_388_608.0).blank, "a quiet room");
    }
    // Both zeros a float has are silence.
    let blank: Vec<_> = [0.0, -0.0, 0.0, 0.0, 0.0, 0.0, 1e-7].map(|s| second(s).blank).into();
    assert_eq!(blank, [false, false, false, false, true, true, false], "after 5 s, until a sound");
}

#[test]
fn a_mute_while_the_microphone_opens_never_starts_it() {
    let mut mic = stepped();
    mic.mic.state().stopped_opening = Some(Arc::clone(&mic.run));
    assert_eq!(mic.settle(), Next::Woken);
    let state = mic.mic.state();
    assert_eq!((state.opens.len(), state.played, state.closed), (1, 0, 1), "closed unstarted");
    drop(state);
    assert_eq!(mic.run.devices(), 0);
    assert!(mic.run.wait_closed(Duration::ZERO));
}

#[test]
fn a_report_wakes_the_device_thread() {
    let clock = SystemClock::new();
    Trouble::new(thread::current()).report(Reason::Gone);
    thread::park_timeout(Duration::from_secs(20));
    assert!(now(&clock) < Duration::from_secs(10), "it did not wait for its next look");
}

#[test]
fn a_device_that_goes_quiet_without_an_error_is_opened_again() {
    let mut mic = stepped();
    mic.run_for(ms(3_000), true);
    assert_eq!(mic.opens().len(), 1, "a device with a buffer each 10 ms is left alone");
    let ((), captured) = capture(|| mic.run_for(ms(1_600), false));
    let opens = mic.opens();
    assert_eq!(opens.len(), 2, "opened again within 1.5 s: {opens:?}");
    assert!((ms(3_990)..=ms(4_500)).contains(&opens[1]), "after a second of nothing: {opens:?}");
    assert!(
        captured
            .events
            .iter()
            .any(|event| event.fields.get("reason").is_some_and(|r| r == "Quiet")),
        "with its reason: {captured:?}"
    );
    mic.run_for(ms(100), true);
    assert_eq!(mic.run.devices(), 2, "and it runs on");
}

#[test]
fn each_device_has_five_seconds_for_its_first_buffer() {
    let mut mic = stepped();
    mic.run_for(ms(4_900), false);
    assert_eq!(mic.opens().len(), 1, "a headset may be changing profile");
    mic.run_for(ms(10), true);
    mic.mic.report(Reason::Changed);
    mic.run_for(ms(4_900), false);
    assert_eq!(mic.opens().len(), 2, "so may the next, after one that gave buffers");
    mic.run_for(ms(600), false);
    assert_eq!(mic.opens().len(), 3, "not for ever");
}

#[test]
fn a_device_that_opens_and_gives_nothing_is_not_counted_and_is_logged_once() {
    let mut mic = stepped();
    let ((), captured) = capture(|| {
        for _ in 0..3 {
            mic.run_for(ms(600), false);
            mic.mic.report(Reason::Failed);
        }
        let _next = mic.settle();
    });
    assert_eq!((mic.mic.state().played, mic.run.devices()), (3, 0), "none of the three ran");
    assert_eq!(told(&captured), [("WARN", "the audio device was lost")]);
    let ((), captured) = capture(|| {
        for _ in 0..2 {
            // Longer than the waits due, 0.5 s and 1 s.
            mic.run_for(ms(1_100), true);
            mic.mic.report(Reason::Failed);
        }
        let _next = mic.settle();
    });
    assert_eq!(mic.run.devices(), 2, "one that gives buffers is counted");
    let each = [("INFO", "the audio device is open"), ("WARN", "the audio device was lost")];
    assert_eq!(told(&captured), [each, each].concat(), "and each loss of it is logged");
}

#[test]
fn a_panic_in_the_devices_library_is_a_failed_open() {
    let mut mic = stepped();
    mic.mic.answer([Answer::Panics]);
    mic.run_for(ms(300), true);
    assert_eq!(mic.opens(), [ms(0), ms(250)], "tried again like any other");
    assert!(!mic.heard.lock().unwrap().is_empty(), "with the callback it had");
}

/// Notes, when the callback that holds it drops, whether its run was closed already.
struct Dropped {
    run: Arc<Run>,
    after_close: Arc<Mutex<Option<bool>>>,
}

impl Drop for Dropped {
    fn drop(&mut self) {
        *lock(&self.after_close) = Some(self.run.wait_closed(Duration::ZERO));
    }
}

#[test]
fn a_stopped_run_is_closed_and_its_callback_dropped_before_the_component_hears_so() {
    let mut mic = stepped();
    let after_close = Arc::default();
    let held = Dropped { run: Arc::clone(&mic.run), after_close: Arc::clone(&after_close) };
    let callback: CaptureCallback = Box::new(move |_, _| {
        let _held = &held;
    });
    mic.orders.place(Order { run: Arc::clone(&mic.run), callback });
    let _next = mic.settle();
    mic.run.stop();
    assert!(!mic.run.wait_closed(Duration::ZERO), "not before the device thread closed it");
    assert_eq!(mic.settle(), Next::Woken, "the thread rests");
    assert!(mic.run.wait_closed(Duration::ZERO));
    assert_eq!(mic.mic.state().closed, 1);
    assert_eq!(*lock(&after_close), Some(false), "the callback was gone by then");
}

#[test]
fn a_muted_microphone_is_closed_and_unmuting_opens_it_again_on_the_same_clock() {
    let fake = Fake::new();
    let clock: Arc<dyn Clock> = Arc::<ManualClock>::clone(&fake.clock);
    let mut source = Device::new(Mic(Arc::clone(&fake)), clock);
    assert_eq!(source.format(), CAPTURED);
    let (callback, heard) = recorder();
    let stream = source.start(callback).unwrap();
    fake.wait(|state| state.live.is_some()).live.as_mut().unwrap().feed.push(&[0.5; 960]);
    assert!(
        matches!(source.start(recorder().0), Err(AudioError::Setup(SetupError::AlreadyRunning))),
        "one stream at a time"
    );
    stream.stop();
    let state = fake.state();
    assert!(state.live.is_none() && state.closed == 1, "closed by the time the stop returns");
    drop(state);

    fake.clock.advance(ms(5_000));
    let (callback, later) = recorder();
    let stream = source.start(callback).unwrap();
    fake.wait(|state| state.live.is_some()).live.as_mut().unwrap().feed.push(&[0.5; 960]);
    assert_eq!(times(&heard), [ms(0)]);
    assert_eq!(times(&later), [ms(4_990)], "the time muted counts");
    drop(stream);
    assert_eq!(fake.state().closed, 2, "a drop stops it as a stop does");
}

#[test]
fn a_stop_takes_effect_at_once_even_when_the_driver_hangs_and_the_next_start_waits_for_it() {
    let fake = Fake::new();
    let clock: Arc<dyn Clock> = Arc::<ManualClock>::clone(&fake.clock);
    let mut source = Device::new(Mic(Arc::clone(&fake)), clock);
    source.stop_within = Duration::ZERO;
    let (callback, heard) = recorder();
    let stream = source.start(callback).unwrap();
    fake.wait(|state| state.live.is_some()).hangs = true;
    let ((), captured) = capture(|| stream.stop());
    assert!(
        captured.events.iter().any(|event| event.level == "WARN"
            && event.fields["message"]
                .as_str()
                .is_some_and(|message| message.contains("did not close in time"))),
        "the stop gave up on the driver and said so: {captured:?}"
    );
    fake.state().live.as_mut().unwrap().feed.push(&[0.5; 960]);
    assert!(heard.lock().unwrap().is_empty(), "the driver's late buffer goes nowhere");

    let (callback, later) = recorder();
    let _stream = source.start(callback).unwrap();
    assert_eq!(fake.state().opens.len(), 1, "the hung stream still has the device thread");
    fake.state().hangs = false;
    fake.changed.notify_all();
    fake.wait(|state| state.opens.len() == 2 && state.live.is_some())
        .live
        .as_mut()
        .unwrap()
        .feed
        .push(&[0.5; 960]);
    assert_eq!(times(&later), [ms(0)], "then the new start is served");
}

#[test]
fn a_dropped_source_ends_its_device_thread() {
    let fake = Fake::new();
    let clock: Arc<dyn Clock> = Arc::<ManualClock>::clone(&fake.clock);
    let mut source = Device::new(Mic(Arc::clone(&fake)), clock);
    source.start(recorder().0).unwrap().stop();
    drop(source);
    // The thread holds the host, and the host the fake.
    for _ in 0..1_000_000 {
        if Arc::strong_count(&fake) == 1 {
            return;
        }
        thread::yield_now();
    }
    panic!("the device thread still runs");
}

/// A sink on its device thread, playing a constant.
fn speakers() -> (Arc<Fake<Feed<RenderCallback>>>, Box<dyn AudioStream>) {
    let fake = Fake::new();
    let clock: Arc<dyn Clock> = Arc::<ManualClock>::clone(&fake.clock);
    let mut sink = Device::new(Out(Arc::clone(&fake)), clock);
    assert_eq!(sink.format(), RENDERED);
    let fill: RenderCallback = Box::new(|out: &mut [f32], info: RenderInfo| {
        out.fill(info.plays_at.as_secs_f32());
    });
    let stream = sink.start(fill).unwrap();
    drop(fake.wait(|state| state.live.is_some()));
    (fake, stream)
}

#[test]
fn speakers_play_the_components_audio_and_silence_once_it_stops_them() {
    let (fake, stream) = speakers();
    let mut out = [9.0; 4];
    let play = |out: &mut [f32]| {
        fake.state().live.as_mut().unwrap().feed.fill(out);
    };
    fake.clock.advance(ms(3_000));
    play(&mut out);
    assert!(out.iter().all(|sample| (sample - 3.0).abs() < 1e-6), "3 s on the sink's clock");
    fake.state().hangs = true;
    // The gate closes first; the driver still asks for a buffer while it closes.
    let stopping = eileen_stdx::thread::spawn_named("test-stop", move || stream.stop()).unwrap();
    let silent = (0..1_000_000).any(|_| {
        thread::yield_now();
        play(&mut out);
        out.iter().all(|sample| sample.to_bits() == 0)
    });
    assert!(silent, "a stopped sink plays silence, not what the buffer held");
    fake.state().hangs = false;
    fake.changed.notify_all();
    stopping.join().unwrap();
}

#[test]
fn a_streams_health_tells_a_stall_and_each_device_it_ran_on() {
    let (fake, mut stream) = speakers();
    let take = || fake.state().live.as_mut().unwrap().feed.fill(&mut [0.0; 4]);
    let runs = |devices| StreamHealth { devices, ..StreamHealth::default() };
    take();
    assert_eq!(stream.health(), runs(1));
    fake.clock.advance(STALLED_AFTER.checked_sub(ms(1)).unwrap());
    assert_eq!(stream.health(), runs(1), "not yet");
    fake.clock.advance(ms(1));
    assert_eq!(stream.health(), StreamHealth { stalled: true, ..runs(1) }, "2 s of nothing");

    fake.report(Reason::Changed);
    drop(fake.wait(|state| state.opens.len() == 2 && state.live.is_some()));
    take();
    assert_eq!(stream.health(), runs(2), "it takes buffers again, on its second device");
}

#[test]
fn no_audio_callback_allocates() {
    let (speakers, _stream) = speakers();
    let mut mic = stepped();
    mic.mic.answer([Answer::Runs(StreamFormat { sample_rate_hz: 44_100, channels: 2 })]);
    // The recorder allocates, so this start's callback only looks.
    let callback: CaptureCallback = Box::new(|buffer, info| {
        std::hint::black_box((buffer, info));
    });
    mic.orders.place(Order { run: Arc::clone(&mic.run), callback });
    let _next = mic.settle();
    // Longer than one chunk, so the chunking runs too.
    let buffer = vec![0.1_f32; 2 * 1_323];
    let zeros = vec![0.0_f32; 2 * 441];
    let mut out = vec![0.0_f32; 960];
    let mut captured = mic.mic.state().live.take().unwrap();
    let mut played = speakers.state().live.take().unwrap();
    // What stamps a real device's buffers.
    let clock = SystemClock::new();
    let counted = allocation_counter::measure(|| {
        std::hint::black_box(now(&clock));
        for _ in 0..10 {
            captured.feed.push(&buffer);
            captured.feed.push(&zeros);
            played.feed.fill(&mut out);
        }
        // An error, and the buffers after a stop, come on the audio thread too.
        captured.trouble.report(Reason::Gone);
        mic.run.stop();
        captured.feed.push(&buffer);
    });
    assert_eq!(counted, AllocationInfo::default(), "no allocation, reallocation or free");
    assert_eq!(mic.run.buffers(), 21, "every buffer was counted");
}
