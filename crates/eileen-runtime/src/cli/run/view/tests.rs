//! The view of `eileen run --console` over a bus of its own: what it prints to the run's end, a
//! terminal that takes nothing, an output that has gone, and the part whose effects it copies.

use std::future::{Future, poll_fn};
use std::io::{self, Write};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, mpsc as blocking};
use std::task::Poll;
use std::time::Duration;

use eileen_contracts::bus::{BusEvent, SpeakCause};
use eileen_contracts::core_io::{AudioCmd, Effect, EffectFamily, Input};
use eileen_contracts::hud::MicState;
use eileen_contracts::ids::{Envelope, MonoTime, Personal, SessionId, SpeakId, TraceCtx, WallTime};
use eileen_contracts::ports::{
    Backpressure, Component, ComponentCtx, ComponentError, EffectSource, InputSink,
};
use eileen_contracts::speech::SpeechCmd;
use eileen_core::{CoreConfig, MuteKey};
use eileen_stdx::clock::ManualClock;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};

use super::keys::KeySource;
use super::{LAST_LINES_WITHIN, NAME, View, start};
use crate::console::tests::screen::state;
use crate::driver::Shutdown;

/// The view's first line.
const STARTING: &str = "eileen starting: speech and the brain load first, up to a minute\n";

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

fn effect(body: Effect) -> Envelope<Effect> {
    let (at, mono, ctx) = (WallTime(0), MonoTime(0), TraceCtx::default());
    Envelope { seq: 1, at, mono, ctx, body }
}

/// Runs `component` with `effects`, as the driver does, to its end.
async fn give(component: Box<dyn Component>, effects: Vec<Effect>) {
    let (sender, received) = mpsc::channel(8);
    let ctx = ComponentCtx {
        inputs: Box::new(NoInputs),
        effects: Box::new(Effects(received)),
        data_dir: "data".into(),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(Shutdown::new()),
    };
    for body in effects {
        sender.send(effect(body)).await.unwrap();
    }
    drop(sender);
    timeout(HANG, component.start(ctx)).await.expect("it stops with its effects").unwrap();
}

/// Runs the components of a view over `out` with `events`, as the driver does, to their end.
async fn show(out: impl Write + Send + 'static, events: Vec<BusEvent>) -> View {
    let mut components: Vec<Box<dyn Component>> = Vec::new();
    let view = start(&mut components, &mut CoreConfig::default(), out, None, false).unwrap();
    let bus = components.pop().expect("the view brings the bus");
    assert_eq!(bus.accepts(), [EffectFamily::Emit]);
    let shown = components.pop().expect("and takes the HUD's state, which no part here does");
    assert_eq!((shown.name(), shown.accepts()), (NAME, &[EffectFamily::Hud][..]));
    assert!(components.is_empty(), "and nothing else");
    give(shown, Vec::new()).await;
    give(bus, events.into_iter().map(Effect::Emit).collect()).await;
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

impl Screen {
    fn printed(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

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
    let talk = "heard  Eileen, what time is it?\nsays   It's 3:05 pm.\n";
    assert_eq!(screen.printed(), format!("{STARTING}{talk}"));
}

/// A part that shows and says, as the tray and the audio will: it keeps what it is told.
struct Part(&'static [EffectFamily], Arc<Mutex<Vec<Effect>>>);

impl Component for Part {
    fn name(&self) -> &'static str {
        "part"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        self.0
    }

    fn start(
        self: Box<Self>,
        mut ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(async move {
            while let Some(effect) = ctx.effects.recv().await {
                self.1.lock().unwrap().push(effect.body);
            }
            Ok(())
        })
    }
}

#[tokio::test]
async fn a_part_that_shows_and_says_keeps_its_effects_and_the_console_tells_them_too() {
    const FAMILIES: [&[EffectFamily]; 3] = [
        &[EffectFamily::Notify, EffectFamily::Hud],
        &[EffectFamily::Audio, EffectFamily::Speech],
        &[EffectFamily::Persist],
    ];
    let kept = Arc::new(Mutex::new(Vec::new()));
    let mut components: Vec<Box<dyn Component>> = Vec::new();
    for families in FAMILIES {
        components.push(Box::new(Part(families, Arc::clone(&kept))));
    }
    let screen = Screen::default();
    let mut config = CoreConfig::default();
    let view = start(&mut components, &mut config, screen.clone(), None, false).unwrap();
    let claimed: Vec<_> = components.iter().map(|part| (part.name(), part.accepts())).collect();
    let parts = FAMILIES.map(|families| ("part", families));
    assert_eq!(claimed[..3], parts, "each part keeps its name and its families");
    assert_eq!(claimed[3..], [("bus", &[EffectFamily::Emit][..])], "and no family has two");

    let speak = SpeakId::from_parts(1, 1);
    let say = |line: &str| {
        let (voice, whole_line) = ("af_heart".to_owned(), line.to_owned());
        Effect::Speech(SpeechCmd::Speak {
            speak,
            voice,
            clauses: vec![line.to_owned()],
            whole_line,
        })
    };
    let muted = Effect::Hud(Box::new(state(MicState::Muted)));
    let told = [
        vec![muted],
        vec![Effect::Audio(AudioCmd::Unduck), say("It's 3:05 pm."), say("Tea time.")],
        Vec::new(),
    ];
    let mut components = components.into_iter();
    for effects in &told {
        give(components.next().unwrap(), effects.clone()).await;
    }
    assert_eq!(*kept.lock().unwrap(), told.concat(), "every effect, unchanged and in order");
    let talk = talk().into_iter().map(Effect::Emit).collect();
    give(components.next().unwrap(), talk).await;
    let over = timeout(HANG, view.over).await.expect("the view ends with the bus");
    assert!(over.is_err(), "its thread ended");
    let printed = screen.printed();
    for line in ["mic    muted: ", "heard  Eileen, ", "says   It's 3:05 pm.\nsays   Tea time.\n"] {
        assert!(printed.contains(line), "{line:?} in {printed}");
    }
}

/// The core sends the user to that key where a click may not end a mute.
#[tokio::test]
async fn the_core_hears_of_the_terminals_key_in_a_run_that_reads_it() {
    let (_presses, pressed) = mpsc::channel(1);
    let clock = Arc::new(ManualClock::default());
    let keys = KeySource { pressed, held: Box::new(()), clock };
    let hotkey = Some(MuteKey::Hotkey);
    for (keys, key) in [(None, hotkey), (Some(keys), Some(MuteKey::Terminal))] {
        let mut config = CoreConfig { mute_key: hotkey, ..CoreConfig::default() };
        let _view = start(&mut Vec::new(), &mut config, Screen::default(), keys, false).unwrap();
        assert_eq!(config.mute_key, key);
    }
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
