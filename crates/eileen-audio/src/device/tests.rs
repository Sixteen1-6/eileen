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
use eileen_trace::test_support::capture;

use super::feed::{CaptureFeed, Feed, Reason, Run, Trouble, lock};
use super::keeper::{Host, Keeper, Next, Order, Orders, now};
use super::{CAPTURED, Device, RENDERED, STALLED_AFTER};
use crate::stream::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, RenderCallback, RenderInfo,
    SetupError, StreamFormat, StreamHealth,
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

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<Self::Stream, AudioError> {
        self.0.open(feed.trouble(), |format| feed.capturing(format))
    }

    fn play(stream: &Self::Stream) -> Result<(), AudioError> {
        stream.play();
        Ok(())
    }
}

/// The microphone's fake as a loopback, whose silence is no trouble.
#[derive(Clone)]
struct Loop(Mic);

impl Host for Loop {
    const DEVICE: &'static str = "loopback";
    const STEADY_BUFFERS: bool = false;
    type Callback = CaptureCallback;
    type Stream = FakeStream<CaptureFeed>;

    fn open(&mut self, feed: Feed<CaptureCallback>) -> Result<Self::Stream, AudioError> {
        self.0.open(feed)
    }

    fn play(stream: &Self::Stream) -> Result<(), AudioError> {
        Mic::play(stream)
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

/// A keeper the test steps, serving one start with a callback that records.
struct Stepped<H: Host<Callback = CaptureCallback>> {
    keeper: Keeper<H>,
    orders: Arc<Orders<CaptureCallback>>,
    mic: Arc<Fake<CaptureFeed>>,
    run: Arc<Run>,
    heard: Heard,
}

fn stepped<H: Host<Callback = CaptureCallback>>(host: impl FnOnce(Mic) -> H) -> Stepped<H> {
    let mic = Fake::new();
    let orders = Arc::new(Orders::default());
    let clock: Arc<dyn Clock> = Arc::<ManualClock>::clone(&mic.clock);
    let keeper = Keeper::new(host(Mic(Arc::clone(&mic))), Arc::clone(&orders), clock);
    let (callback, heard) = recorder();
    let run = Arc::new(Run::default());
    orders.place(Order { run: Arc::clone(&run), callback });
    Stepped { keeper, orders, mic, run, heard }
}

impl<H: Host<Callback = CaptureCallback>> Stepped<H> {
    /// Steps until there is nothing to do yet, and says when to come back.
    fn settle(&mut self) -> Next {
        loop {
            let next = self.keeper.step();
            if next != Next::Again {
                return next;
            }
        }
    }

    /// Runs for `time` as the device thread does, with a buffer from the device each 10 ms while
    /// `buffers` and a stream is open.
    fn run_for(&mut self, time: Duration, buffers: bool) {
        for _ in 0..time.as_millis() / 10 {
            let _next = self.settle();
            if buffers && let Some(live) = self.mic.state().live.as_mut() {
                live.feed.push(&[0.25; 960], now(&*self.mic.clock));
            }
            self.mic.clock.advance(ms(10));
        }
        let _next = self.settle();
    }

    /// The device gives a buffer of `level` it captured at `at`.
    fn push(&self, buffer: &[f32], at: Duration) {
        self.mic.state().live.as_mut().unwrap().feed.push(buffer, at);
    }

    fn opens(&self) -> Vec<Duration> {
        self.mic.state().opens.clone()
    }
}

#[test]
fn a_microphone_gives_16_khz_mono_on_its_own_clock_whatever_the_endpoint_runs_at() {
    // Frames in 10 ms, and the 16 kHz samples the first second gives, whose first buffer is a
    // sample ahead where a conversion starts with one.
    for (rate, channels) in [(48_000, 2), (44_100, 2), (16_000, 1)] {
        let mut mic = stepped(|mic| mic);
        mic.mic.answer([Answer::Runs(StreamFormat { sample_rate_hz: rate, channels })]);
        let _next = mic.settle();
        let buffer = vec![0.25; usize::try_from(rate / 100).unwrap() * usize::from(channels)];
        // The device's clock counts from the PC's start, the source's from its first buffer.
        for n in 0..100 {
            mic.push(&buffer, Duration::from_secs(500) + ms(10 * n));
        }
        let heard = samples(&mic.heard);
        assert!((15_999..=16_001).contains(&heard.len()), "{rate} Hz: {} samples", heard.len());
        let settled = &heard[1_000..];
        assert!(
            settled.iter().all(|sample| (sample - 0.25).abs() < 0.001),
            "{rate} Hz: the level of both channels' mean"
        );
        let times = times(&mic.heard);
        assert_eq!((times[0], times[99]), (Duration::ZERO, ms(990)), "{rate} Hz");
    }
}

#[test]
fn a_rate_with_no_conversion_is_refused_with_its_reason_and_tried_again() {
    let mut mic = stepped(|mic| mic);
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
    let mut mic = stepped(|mic| mic);
    let next = StreamFormat { sample_rate_hz: 44_100, channels: 1 };
    mic.mic.answer([Answer::Runs(STEREO_48K), Answer::Runs(next)]);
    let _next = mic.settle();
    mic.push(&[0.5; 960], Duration::from_secs(9));
    let old = Arc::clone(&mic.mic.state().live.as_ref().unwrap().trouble);
    old.report(Reason::Changed);
    let _next = mic.settle();
    mic.push(&[0.5; 441], Duration::from_secs(9) + ms(80));
    assert_eq!(times(&mic.heard), [ms(0), ms(80)], "the source's clock goes on too");
    assert_eq!(mic.opens(), [ms(0), ms(0)], "with no wait");
    assert_eq!((mic.run.opened(), mic.mic.state().closed), (2, 1), "the old stream is closed");
    old.report(Reason::Failed);
    let _next = mic.settle();
    assert_eq!(mic.run.opened(), 2, "a late report on the old stream does not end the new one");
}

#[test]
fn opens_that_fail_wait_longer_each_time_up_to_four_seconds() {
    let mut mic = stepped(|mic| mic);
    mic.mic.answer((0..8).map(|_| Answer::Fails(AudioError::NoDevice)));
    mic.run_for(Duration::from_secs(20), true);
    let expected = [0, 250, 750, 1_750, 3_750, 7_750, 11_750, 15_750, 19_750].map(ms);
    assert_eq!(mic.opens(), expected, "0.25 s, doubling to 4 s, until a device is there");
}

#[test]
fn a_device_lost_right_after_each_open_waits_longer_and_one_that_lasts_starts_over() {
    let mut mic = stepped(|mic| mic);
    for _ in 0..4 {
        mic.run_for(ms(10), true);
        mic.mic.report(Reason::Gone);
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
fn a_default_that_changes_again_within_seconds_is_opened_at_once_each_time() {
    let mut mic = stepped(|mic| mic);
    for _ in 0..3 {
        mic.run_for(ms(1_500), true);
        mic.mic.report(Reason::Changed);
    }
    mic.run_for(ms(10), true);
    let expected = [0, 1_500, 3_000, 4_500].map(ms);
    assert_eq!(mic.opens(), expected, "a device that worked was no failure");
    // One that keeps changing at once is waited for.
    for _ in 0..2 {
        mic.mic.report(Reason::Changed);
        mic.run_for(ms(600), true);
    }
    assert_eq!(mic.opens()[4..], [4_760, 5_610].map(ms), "0.25 s, then 0.5 s");
}

#[test]
fn a_mute_while_the_microphone_opens_never_starts_it() {
    let mut mic = stepped(|mic| mic);
    mic.mic.state().stopped_opening = Some(Arc::clone(&mic.run));
    assert_eq!(mic.settle(), Next::Woken);
    let state = mic.mic.state();
    assert_eq!((state.opens.len(), state.played, state.closed), (1, 0, 1), "closed unstarted");
    drop(state);
    assert_eq!(mic.run.opened(), 0);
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
    let mut mic = stepped(|mic| mic);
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
    assert_eq!(mic.run.opened(), 2, "and it runs on");
}

#[test]
fn a_device_has_five_seconds_for_its_first_buffer() {
    let mut mic = stepped(|mic| mic);
    mic.run_for(ms(4_900), false);
    assert_eq!(mic.opens().len(), 1, "a headset may be changing profile");
    mic.run_for(ms(600), false);
    assert_eq!(mic.opens().len(), 2, "not for ever");
}

#[test]
fn a_loopback_that_gives_nothing_is_left_running_and_a_changed_one_is_not() {
    let mut mic = stepped(Loop);
    mic.run_for(Duration::from_secs(30), false);
    assert_eq!(mic.opens().len(), 1, "nothing plays, so it has no buffers");
    mic.mic.report(Reason::Changed);
    let _next = mic.settle();
    assert_eq!(mic.opens().len(), 2);
}

#[test]
fn a_panic_in_the_devices_library_is_a_failed_open() {
    let mut mic = stepped(|mic| mic);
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
    let mut mic = stepped(|mic| mic);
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
    fake.wait(|state| state.live.is_some())
        .live
        .as_mut()
        .unwrap()
        .feed
        .push(&[0.5; 960], Duration::from_secs(70));
    assert!(
        matches!(source.start(recorder().0), Err(AudioError::Setup(SetupError::AlreadyRunning))),
        "one stream at a time"
    );
    stream.stop();
    let state = fake.state();
    assert!(state.live.is_none() && state.closed == 1, "closed by the time the stop returns");
    drop(state);

    let (callback, later) = recorder();
    let stream = source.start(callback).unwrap();
    fake.wait(|state| state.live.is_some())
        .live
        .as_mut()
        .unwrap()
        .feed
        .push(&[0.5; 960], Duration::from_secs(75));
    assert_eq!(times(&heard), [ms(0)]);
    assert_eq!(times(&later), [ms(5_000)], "the time muted counts");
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
    fake.state().live.as_mut().unwrap().feed.push(&[0.5; 960], Duration::ZERO);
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
        .push(&[0.5; 960], Duration::ZERO);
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
    let play = |out: &mut [f32], at: u64| {
        fake.state().live.as_mut().unwrap().feed.fill(out, Duration::from_secs(at));
    };
    play(&mut out, 60);
    play(&mut out, 63);
    assert!(out.iter().all(|sample| (sample - 3.0).abs() < 1e-6), "3 s on the sink's clock");
    fake.state().hangs = true;
    // The gate closes first; the driver still asks for a buffer while it closes.
    let stopping = eileen_stdx::thread::spawn_named("test-stop", move || stream.stop()).unwrap();
    let silent = (0..1_000_000).any(|_| {
        thread::yield_now();
        play(&mut out, 64);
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
    let take = || fake.state().live.as_mut().unwrap().feed.fill(&mut [0.0; 4], Duration::ZERO);
    let runs = |devices| StreamHealth { stalled: false, devices };
    take();
    assert_eq!(stream.health(), runs(1));
    fake.clock.advance(STALLED_AFTER.checked_sub(ms(1)).unwrap());
    assert_eq!(stream.health(), runs(1), "not yet");
    fake.clock.advance(ms(1));
    assert_eq!(stream.health(), StreamHealth { stalled: true, devices: 1 }, "2 s of nothing");

    fake.report(Reason::Changed);
    drop(fake.wait(|state| state.opens.len() == 2 && state.live.is_some()));
    take();
    // The count of devices follows the open by a moment.
    let back = (0..1_000_000).any(|_| {
        thread::yield_now();
        stream.health() == runs(2)
    });
    assert!(back, "it takes buffers again, on its second device");
}

#[test]
fn no_audio_callback_allocates() {
    let (speakers, _stream) = speakers();
    let mut mic = stepped(|mic| mic);
    mic.mic.answer([Answer::Runs(StreamFormat { sample_rate_hz: 44_100, channels: 2 })]);
    // The recorder allocates, so this start's callback only looks.
    let callback: CaptureCallback = Box::new(|buffer, info| {
        std::hint::black_box((buffer, info));
    });
    mic.orders.place(Order { run: Arc::clone(&mic.run), callback });
    let _next = mic.settle();
    // Longer than one chunk, so the chunking runs too.
    let buffer = vec![0.1_f32; 2 * 1_323];
    let mut out = vec![0.0_f32; 960];
    let mut captured = mic.mic.state().live.take().unwrap();
    let mut played = speakers.state().live.take().unwrap();
    let counted = allocation_counter::measure(|| {
        for n in 0..10 {
            captured.feed.push(&buffer, ms(30 * n));
            played.feed.fill(&mut out, ms(10 * n));
        }
        // An error, and the buffers after a stop, come on the audio thread too.
        captured.trouble.report(Reason::Gone);
        mic.run.stop();
        captured.feed.push(&buffer, ms(300));
    });
    assert_eq!(counted, AllocationInfo::default(), "no allocation, reallocation or free");
    assert_eq!(mic.run.buffers(), 11, "every buffer was counted");
}
