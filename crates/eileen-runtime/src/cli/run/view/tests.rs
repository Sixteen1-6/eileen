//! The view of `eileen run --console` over a bus of its own: what it prints to the run's end, a
//! terminal that takes nothing, and an output that has gone.

use std::future::{Future, poll_fn};
use std::io::{self, Write};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, mpsc as blocking};
use std::task::Poll;
use std::time::Duration;

use eileen_contracts::bus::{BusEvent, SpeakCause};
use eileen_contracts::core_io::{Effect, EffectFamily, Input};
use eileen_contracts::ids::{Envelope, MonoTime, Personal, SessionId, SpeakId, TraceCtx, WallTime};
use eileen_contracts::ports::{Backpressure, Component, ComponentCtx, EffectSource, InputSink};
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};

use super::{LAST_LINES_WITHIN, View, start};
use crate::driver::Shutdown;

/// A guard against a test that hangs.
const HANG: Duration = Duration::from_secs(20);

struct NoInputs;

impl InputSink for NoInputs {
    fn send(&self, _: Envelope<Input>) -> Result<(), Backpressure> {
        Err(Backpressure { capacity: 0 })
    }
}

struct Effects(mpsc::Receiver<Envelope<Effect>>);

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}

fn effect(body: BusEvent) -> Envelope<Effect> {
    let (at, mono, ctx) = (WallTime(0), MonoTime(0), TraceCtx::default());
    Envelope { seq: 1, at, mono, ctx, body: Effect::Emit(body) }
}

/// Runs the components of a view over `out` with `events`, as the driver does, to their end.
async fn show(out: impl Write + Send + 'static, events: Vec<BusEvent>) -> View {
    let mut components: Vec<Box<dyn Component>> = Vec::new();
    let view = start(&mut components, out).unwrap();
    let bus = components.pop().expect("the view brings the bus");
    assert!(components.is_empty() && bus.accepts() == [EffectFamily::Emit]);
    let (sender, effects) = mpsc::channel(8);
    let ctx = ComponentCtx {
        inputs: Box::new(NoInputs),
        effects: Box::new(Effects(effects)),
        data_dir: "data".into(),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(Shutdown::new()),
    };
    for event in events {
        sender.send(effect(event)).await.unwrap();
    }
    drop(sender);
    timeout(HANG, bus.start(ctx)).await.expect("the bus stops").unwrap();
    view
}

fn talk() -> Vec<BusEvent> {
    let speak = SpeakId::from_parts(1, 1);
    vec![
        BusEvent::Heard { text: Personal::new("Eileen, what time is it?".to_owned()) },
        BusEvent::Speaking { speak, cause: SpeakCause::Reply, text: "It's 3:05 pm.".to_owned() },
    ]
}

#[derive(Clone, Default)]
struct Screen(Arc<Mutex<Vec<u8>>>);

impl Write for Screen {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn everything_said_before_the_end_of_a_run_is_printed() {
    let screen = Screen::default();
    let view = show(screen.clone(), talk()).await;
    let over = timeout(HANG, view.over).await.expect("the view ends with the bus");
    assert!(over.is_err(), "its thread ended");
    let printed = String::from_utf8(screen.0.lock().unwrap().clone()).unwrap();
    assert_eq!(printed, "heard  Eileen, what time is it?\nsays   It's 3:05 pm.\n");
}

/// A terminal that takes nothing until its sender goes.
struct Stalled(blocking::Receiver<()>);

impl Write for Stalled {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let _released = self.0.recv();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn the_end_of_a_run_waits_for_the_last_lines_but_not_for_a_stalled_terminal() {
    let (release, held) = blocking::sync_channel(1);
    let view = show(Stalled(held), talk()).await;
    let mut finish = pin!(view.finish());
    let first = poll_fn(|cx| Poll::Ready(finish.as_mut().poll(cx))).await;
    assert!(first.is_pending(), "the last lines are waited for");
    let from = Instant::now();
    timeout(HANG, finish).await.expect("a stalled terminal is left behind");
    assert!(from.elapsed() <= LAST_LINES_WITHIN, "within its deadline");
    drop(release);
}

struct Gone;

impl Write for Gone {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn an_output_that_has_gone_ends_the_view_and_not_the_bus() {
    let view = show(Gone, talk()).await;
    let over = timeout(HANG, view.over).await.expect("the view ends");
    assert!(over.is_err());
}
