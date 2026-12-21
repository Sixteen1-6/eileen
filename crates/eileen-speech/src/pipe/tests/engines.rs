//! Engines that work on threads of their own behind the pipe: the test rings for them, and says
//! what they send and whether they still work.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::{MonoTime, Personal, WallTime};
use eileen_stdx::clock::Clock;
use eileen_stdx::thread::spawn_named;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

use super::*;
use crate::lane::{Beat, Bell};
use crate::pipe::EVENT_ROOM;

/// The longest call [`Hands`] allows an engine.
const CALL_MAX: Duration = Duration::from_secs(30);

/// What the test and the stages share. All of it is on one task but the bell and the beat.
#[derive(Clone, Default)]
struct Hands {
    bell: Bell,
    /// Rings the bell when one of these audio frames is taken.
    ring_at: Vec<u64>,
    /// Rings it again in each pump, which sends an event too, up to this many times.
    rings_left: Rc<Cell<usize>>,
    /// The numbers the next pump's events carry; `None` for the newest frame's.
    to_send: Rc<RefCell<Vec<Option<u64>>>>,
    /// The audio frames taken before each pump.
    pumped_after: Rc<RefCell<Vec<usize>>>,
    /// The pumps that had come before each audio frame was taken.
    heard_after: Rc<RefCell<Vec<usize>>>,
    /// The pumps that ring it again send a megabyte of PCM each, not an event.
    sound: bool,
    /// The numbers of long events, which the pumps send as far as there is room.
    outbox: Rc<RefCell<VecDeque<u64>>>,
    /// Megabytes of PCM each command is answered with.
    pcm: usize,
    /// What the next pump says, once.
    pump_says: Rc<RefCell<Option<Unfit>>>,
    /// What `fit` says, for as long as it is there.
    unfit: Rc<RefCell<Option<Unfit>>>,
    /// The call an engine is in.
    beat: Option<Beat>,
}

impl Stages for Hands {
    fn audio(&mut self, frame: AudioIn, _replies: &mut Replies<'_>) {
        self.heard_after.borrow_mut().push(self.pumped_after.borrow().len());
        if self.ring_at.contains(&frame.seq) {
            self.bell.ring();
        }
    }

    fn command(&mut self, _frame: SpeechCommandFrame, replies: &mut Replies<'_>) {
        for _ in 0..self.pcm {
            megabyte(replies);
        }
        self.bell.ring();
    }

    fn open_turn(&self) -> Option<TurnId> {
        None
    }

    fn ready(&self) -> impl Future<Output = ()> {
        self.bell.rung()
    }

    fn pump(&mut self, replies: &mut Replies<'_>) -> Result<(), Unfit> {
        self.pumped_after.borrow_mut().push(self.heard_after.borrow().len());
        if let Some(left) = self.rings_left.get().checked_sub(1) {
            self.rings_left.set(left);
            if self.sound {
                megabyte(replies);
            } else {
                self.to_send.borrow_mut().push(None);
            }
            self.bell.ring();
        }
        let mut outbox = self.outbox.borrow_mut();
        while replies.has_room()
            && let Some(seq) = outbox.pop_front()
        {
            replies.event_at(seq, long()).unwrap();
        }
        if !outbox.is_empty() {
            self.bell.ring();
        }
        for seq in self.to_send.borrow_mut().drain(..) {
            match seq {
                Some(seq) => replies.event_at(seq, done()).unwrap(),
                None => replies.event(done()).unwrap(),
            }
        }
        self.pump_says.borrow_mut().take().map_or(Ok(()), Err)
    }

    fn fit(&self) -> Result<(), Unfit> {
        if self.beat.as_ref().and_then(Beat::running).is_some_and(|call| call > CALL_MAX) {
            return Err(stuck());
        }
        self.unfit.borrow().clone().map_or(Ok(()), Err)
    }
}

fn done() -> SpeechEventFrame {
    let event = VoiceEvent::SpeakDone { speak: speak() };
    SpeechEventFrame { ctx: TraceCtx::default(), span: 0, event }
}

/// An event of 200 KB, near the most one may have.
fn long() -> SpeechEventFrame {
    let event = VoiceEvent::Partial {
        turn: turn(),
        text: Personal::new("x".repeat(200_000)),
        stable: true,
    };
    SpeechEventFrame { ctx: TraceCtx::default(), span: 0, event }
}

/// Sends a megabyte of PCM.
fn megabyte(replies: &mut Replies<'_>) {
    let header = PcmHeader { speak: speak(), clause: 0, sample_rate: 24_000 };
    replies.pcm(header, vec![3; 500_000]).unwrap();
}

fn stuck() -> Unfit {
    Unfit::Stuck { engine: "the recognizer" }
}

fn failing() -> Unfit {
    Unfit::Failing { engine: "the recognizer", why: "no memory".to_owned() }
}

/// How the connection ends on [`failing`].
fn failed() -> Result<(), PipeError> {
    Err(PipeError::Failing { engine: "the recognizer", why: "no memory".to_owned() })
}

/// Asks for a `Pong` and returns whether one came within a tenth of a second.
async fn answers(core: &mut Core) -> bool {
    core.send(&[ping()]).await;
    let pong = timeout(Duration::from_millis(100), core.next_reply()).await;
    pong.is_ok_and(|frame| frame.body.kind() == FrameKind::Pong)
}

#[tokio::test(start_paused = true)]
async fn what_an_engine_rings_for_goes_while_the_core_says_nothing() {
    let mut stages = Hands::default();
    let hands = stages.clone();
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        core.send(&[audio(9, AudioFlags::NONE)]).await;
        sleep(Duration::from_millis(300)).await;
        let rang = Instant::now();
        *hands.to_send.borrow_mut() = vec![Some(4), None];
        hands.bell.ring();
        // An event that waited says which audio it is about; any other follows the newest.
        assert_eq!(core.next().await, speak_done(4));
        assert_eq!(core.next().await, speak_done(9));
        assert_eq!(rang.elapsed(), Duration::ZERO, "no frame of the core's was needed");
    })
    .await;
    assert_eq!(ended, Ok(()));
}

#[test]
fn an_event_that_waited_is_refused_once_what_waits_leaves_no_room_for_events() {
    let full = WAITING_MAX + EVENT_ROOM;
    for (waiting, expected) in [(full, Ok(())), (full + 1, Err(ReplyError::Full))] {
        let mut out = vec![0; waiting];
        let sent = Replies { seq: 9, out: &mut out }.event_at(4, done());
        assert_eq!(sent, expected);
        assert_eq!(out.len() > waiting, expected.is_ok(), "a refused one leaves nothing");
    }
}

#[test]
fn a_pump_is_told_of_no_room_exactly_when_sound_is_refused() {
    for (waiting, room) in [(WAITING_MAX, true), (WAITING_MAX + 1, false)] {
        let mut out = vec![0; waiting];
        let mut replies = Replies { seq: 0, out: &mut out };
        assert_eq!(replies.has_room(), room);
        let header = PcmHeader { speak: speak(), clause: 0, sample_rate: 24_000 };
        assert_eq!(replies.pcm(header, vec![3]).is_ok(), room);
    }
}

#[tokio::test(start_paused = true)]
async fn a_replay_whose_reads_never_wait_does_not_hold_up_an_engine() {
    // 200 frames wait in the pipe, a dozen reads, and the engine rings at two of them.
    let mut stages = Hands { ring_at: vec![1, 100], ..Hands::default() };
    let hands = stages.clone();
    let (ended, _) = run(1024 * 1024, &mut stages, |mut core| async move {
        let replay: Vec<Frame> = (1..=200).map(|seq| audio(seq, AudioFlags::REPLAYED)).collect();
        core.send(&replay).await;
        core.hello().await;
        core.send(&[ping()]).await;
        assert_eq!(core.next().await, pong(200, None));
    })
    .await;
    assert_eq!(ended, Ok(()));
    assert_eq!(hands.heard_after.borrow().len(), 200);
    // A read of 16 KiB is at most 16 frames.
    let pumped_after = hands.pumped_after.borrow();
    assert!(matches!(pumped_after[..], [1..=16, 100..=116]), "{pumped_after:?}");
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_rings_without_end_does_not_hold_up_the_reads() {
    // It has something to send each time, and the core takes all of it.
    let mut stages = Hands { ring_at: vec![1], ..Hands::default() };
    stages.rings_left.set(1_000);
    let hands = stages.clone();
    let (ended, _) = run(1024 * 1024, &mut stages, |mut core| async move {
        let replay: Vec<Frame> = (1..=100).map(|seq| audio(seq, AudioFlags::REPLAYED)).collect();
        core.send(&replay).await;
        core.hello().await;
        for _ in 0..1_000 {
            assert_eq!(core.next_reply().await.body.kind(), FrameKind::Event);
        }
    })
    .await;
    assert_eq!(ended, Ok(()));
    let heard_after = hands.heard_after.borrow();
    // The 100 frames are seven reads, and each waits for one pump at most.
    let pumps = heard_after.last().copied();
    assert_eq!(heard_after.len(), 100);
    assert!(pumps.is_some_and(|pumps| (1..=7).contains(&pumps)), "{pumps:?} before the last");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_pumped_while_over_the_maximum_waits_for_the_core() {
    let mut stages = Hands { pcm: 3, ..Hands::default() };
    let hands = stages.clone();
    let (ended, _) = run(64 * 1024, &mut stages, |mut core| async move {
        core.hello().await;
        hands.to_send.borrow_mut().push(None);
        core.send(&[command(1)]).await;
        // Three megabytes wait, and the engine has rung, but the core takes none of them.
        sleep(Duration::from_millis(500)).await;
        assert_eq!(hands.pumped_after.borrow().len(), 0, "it would only pile up more");
        for _ in 0..3 {
            assert_eq!(core.next_reply().await.body.kind(), FrameKind::Pcm);
        }
        assert_eq!(core.next_reply().await, speak_done(0), "the ring was kept");
    })
    .await;
    assert_eq!(ended, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_has_a_lot_to_say_is_pumped_no_faster_than_the_core_takes_it() {
    // Six megabytes, one for each ring, with nothing to read between two of them.
    let mut stages = Hands { sound: true, ..Hands::default() };
    stages.rings_left.set(6);
    let hands = stages.clone();
    let (ended, _) = run(64 * 1024, &mut stages, |mut core| async move {
        core.hello().await;
        hands.bell.ring();
        for _ in 0..6 {
            assert_eq!(core.next_reply().await.body.kind(), FrameKind::Pcm);
        }
    })
    .await;
    assert_eq!(ended, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn what_a_pump_leaves_for_lack_of_room_goes_later_and_in_order() {
    // Eight megabytes of events in one pump, of which three may wait.
    let mut stages = Hands::default();
    let hands = stages.clone();
    let (ended, _) = run(64 * 1024, &mut stages, |mut core| async move {
        core.hello().await;
        hands.outbox.borrow_mut().extend(1..=40);
        hands.bell.ring();
        for seq in 1..=40 {
            assert_eq!(core.next_reply().await.seq, seq);
        }
    })
    .await;
    assert_eq!(ended, Ok(()));
}

/// The paused clock of the test's runtime, also for a thread outside it.
struct Paused {
    runtime: Handle,
    start: Instant,
}

impl Clock for Paused {
    fn mono(&self) -> MonoTime {
        let _entered = self.runtime.enter();
        MonoTime(u64::try_from(self.start.elapsed().as_nanos()).unwrap())
    }

    fn wall(&self) -> WallTime {
        WallTime(0)
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_that_never_returns_stops_the_pongs_while_the_core_is_still_heard() {
    let clock = Paused { runtime: Handle::current(), start: Instant::now() };
    let beat = Beat::new(Arc::new(clock));
    let (began, has_begun) = oneshot::channel();
    let (let_go, gate) = oneshot::channel::<()>();
    let engine = beat.clone();
    // A real thread inside a real call, which never rings and comes back only when let go.
    let thread = spawn_named("eileen-test-hung", move || {
        engine.call(|| {
            began.send(()).unwrap();
            gate.blocking_recv().unwrap();
        });
    })
    .unwrap();
    has_begun.await.unwrap();

    let mut stages = Hands { beat: Some(beat), ..Hands::default() };
    let hands = stages.clone();
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        // The stages are asked on each whole second and at each audio frame, half way between.
        sleep(Duration::from_millis(500)).await;
        for second in 0..=37 {
            core.send(&[audio(second + 1, AudioFlags::NONE)]).await;
            // The call is 30 s old at the tick of second 30, and over its limit at the audio.
            assert_eq!(answers(&mut core).await, second < 30, "at {second}.5 s");
            sleep(Duration::from_millis(if second < 30 { 1_000 } else { 900 })).await;
        }
        assert_eq!(hands.heard_after.borrow().len(), 38, "the audio was taken all the while");
        let_go.send(()).unwrap();
        thread.join().unwrap();
        sleep(Duration::from_secs(1)).await;
        // The call came back, so the Pings of its last seconds get their Pong with the next audio.
        core.send(&[audio(39, AudioFlags::NONE)]).await;
        let owed = timeout(Duration::from_millis(100), core.next_reply()).await;
        assert_eq!(owed, Ok(pong(39, None)));
    })
    .await;
    assert_eq!(ended, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn a_pump_that_says_stuck_holds_the_pongs_until_the_stages_are_asked_again() {
    let mut stages = Hands::default();
    let hands = stages.clone();
    let (ended, _) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        assert!(answers(&mut core).await);
        *hands.pump_says.borrow_mut() = Some(stuck());
        hands.bell.ring();
        sleep(Duration::from_millis(200)).await;
        assert!(!answers(&mut core).await);
        hands.bell.ring();
        sleep(Duration::from_millis(200)).await;
        assert!(!answers(&mut core).await, "a pump that is well says nothing of the engine");
        sleep(Duration::from_millis(600)).await;
        assert!(answers(&mut core).await, "the stages were asked at 1 s");
    })
    .await;
    assert_eq!(ended, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_keeps_failing_ends_the_connection() {
    // Asked once a second, also while so much waits that no Ping goes and nothing is pumped.
    for pcm in [0, 3] {
        let mut stages = Hands { pcm, ..Hands::default() };
        let hands = stages.clone();
        let (ended, lasted) = run(4096, &mut stages, |mut core| async move {
            core.send(&[command(1)]).await;
            sleep(Duration::from_millis(300)).await;
            *hands.unfit.borrow_mut() = Some(failing());
            sleep(Duration::from_secs(1)).await;
        })
        .await;
        assert_eq!((ended, lasted), (failed(), PING_EVERY), "{pcm} MB wait");
    }
}

#[tokio::test(start_paused = true)]
async fn a_pump_that_says_failing_ends_the_connection_at_once() {
    let mut stages = Hands::default();
    let hands = stages.clone();
    let (ended, lasted) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        sleep(Duration::from_millis(300)).await;
        *hands.pump_says.borrow_mut() = Some(failing());
        hands.bell.ring();
        sleep(Duration::from_millis(100)).await;
    })
    .await;
    assert_eq!((ended, lasted), (failed(), Duration::from_millis(300)));
}

#[tokio::test(start_paused = true)]
async fn what_an_engine_that_is_gone_left_behind_never_reaches_the_core() {
    let mut stages = Hands::default();
    let hands = stages.clone();
    let (ended, lasted) = run(4096, &mut stages, |mut core| async move {
        core.hello().await;
        sleep(Duration::from_millis(300)).await;
        // The recognizer's thread died: the pump finds its answer closed, takes that for a turn
        // without words, and sends its end.
        *hands.unfit.borrow_mut() = Some(failing());
        hands.to_send.borrow_mut().push(Some(4));
        hands.bell.ring();
        let mut left = core.unread;
        core.pipe.read_to_end(&mut left).await.unwrap();
        assert!(left.is_empty(), "the next process has to hear that turn again");
    })
    .await;
    assert_eq!((ended, lasted), (failed(), Duration::from_millis(300)));
}
