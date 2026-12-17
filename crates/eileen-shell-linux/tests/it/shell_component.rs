//! The shell component as `eileen run` starts it: `component` on a bridge to the private bus,
//! driven through a `ComponentCtx` of the test's own (effects it sends, a shutdown it triggers,
//! an input sink that counts), against a notification server that answers each toast by its
//! title. A toast is shown, refused, or held past its deadline; while one is held, a full queue
//! drops toasts without holding the component; without a session bus the component takes every
//! toast and runs until shutdown; and at shutdown, or once the source
//! closes, it ends with `Ok`, its bridge's connection leaving the bus. The component runs on the
//! test's thread, inside the fakes' runtime or one of the test's own, in real time, since its own
//! thread and the bridge's wait in real time.

use std::collections::HashMap;
use std::future::{Future, pending};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Input, Toast};
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx, WallTime};
use eileen_contracts::ports::{
    Backpressure, ComponentCtx, ComponentError, EffectSource, InputSink, ShutdownSignal,
};
use eileen_dbus_linux::testing::{PrivateBus, SilentBus};
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE, METHOD_TIMEOUT, Names, owner_changes};
use eileen_platform::Deadline;
use eileen_shell_linux::{COMPONENT_STOP_WAIT, NotifierSettings, ShellConfig, component};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use zbus::message::Header;
use zbus::{OwnedVariant, Variant};

use crate::keep_awake::left;
use crate::notifications::{NAME, PATH};
use crate::shell_host::Fakes;

/// The title the fake refuses.
const REFUSED: &str = "Refused";
/// The title the fake never answers.
const SILENT: &str = "Silent";
/// A title the fake shows, and every toast's body.
const SHOWN: &str = "Build finished";
const BODY: &str = "All 12 tests passed";
/// How the config names Eileen, unlike the notifier's defaults.
const DESKTOP_ENTRY: &str = "org.eileen.Eileen";
const ICON: &str = "eileen-tray";
/// The deadline of a test that holds a toast past it, in real time: a toast that is answered
/// takes milliseconds on a private bus, so it leaves them room on a loaded machine.
const BOUND: Deadline = Deadline::after(Duration::from_secs(1));
/// A deadline no toast reaches within a test: nextest ends the test first.
const NEVER: Deadline = Deadline::after(Duration::from_secs(600));

/// One `Notify` as the fake received it.
#[derive(Debug, Clone)]
struct Asked {
    sender: String,
    app_name: String,
    replaces_id: u32,
    app_icon: String,
    summary: String,
    body: String,
    actions: Vec<String>,
    desktop_entry: Option<String>,
    expire_timeout: i32,
}

/// A notification server that reports each `Notify` as it comes and answers it by the toast's
/// title: [`REFUSED`] with an error, [`SILENT`] never, any other with an id. Every method takes
/// `&self`, so a call that never ends holds no other back.
struct Desktop {
    asked: mpsc::Sender<Asked>,
}

impl Desktop {
    fn new() -> (Self, mpsc::Receiver<Asked>) {
        let (asked, reports) = mpsc::channel(8);
        (Self { asked }, reports)
    }
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Desktop {
    #[expect(clippy::unused_self, reason = "an interface method takes self")]
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".to_owned()]
    }

    #[expect(clippy::too_many_arguments, reason = "the specification's Notify takes eight")]
    async fn notify(
        &self,
        #[zbus(header)] header: Header<'_>,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        expire_timeout: i32,
    ) -> zbus::fdo::Result<u32> {
        let desktop_entry = match hints.get("desktop-entry").map(|hint| &**hint) {
            Some(Variant::Str(entry)) => Some(entry.as_str().to_owned()),
            _ => None,
        };
        let sender = header.sender().map(ToString::to_string).unwrap_or_default();
        let answer = summary.clone();
        let asked = Asked {
            sender,
            app_name,
            replaces_id,
            app_icon,
            summary,
            body,
            actions,
            desktop_entry,
            expire_timeout,
        };
        let _ignored = self.asked.send(asked).await;
        match answer.as_str() {
            REFUSED => Err(zbus::fdo::Error::Failed("not now".to_owned())),
            SILENT => pending().await,
            _ => Ok(1),
        }
    }
}

/// The effects the test sends, as the runtime's queue hands them over.
struct Effects(mpsc::Receiver<Envelope<Effect>>);

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}

/// The run's shutdown, once the test sets it.
struct Shutdown(watch::Receiver<bool>);

impl ShutdownSignal for Shutdown {
    fn wait(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let mut shutdown = self.0.clone();
        Box::pin(async move {
            // The test dropping its end shuts nothing down.
            if shutdown.wait_for(|&set| set).await.is_err() {
                pending::<()>().await;
            }
        })
    }
}

/// Counts what the component sends the core, which should be nothing.
#[derive(Clone, Default)]
struct Inputs(Arc<AtomicUsize>);

impl Inputs {
    fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl InputSink for Inputs {
    fn send(&self, _input: Envelope<Input>) -> Result<(), Backpressure> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// A started component: its run, and what the test drives it with.
struct Started {
    run: Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>>,
    effects: mpsc::Sender<Envelope<Effect>>,
    shutdown: watch::Sender<bool>,
    inputs: Inputs,
}

/// The component of `config`, started. The test's copy of the config, and so of its bridge, is
/// dropped first: the component holds the bridge's last handle.
fn start(config: ShellConfig) -> Started {
    let shell = component(&config);
    drop(config);
    assert_eq!(shell.name(), "shell", "named as Windows' shell component is");
    assert_eq!(shell.accepts(), [EffectFamily::Notify], "toasts, and nothing else");
    let (effects, source) = mpsc::channel(1);
    let (shutdown, signal) = watch::channel(false);
    let inputs = Inputs::default();
    let ctx = ComponentCtx {
        inputs: Box::new(inputs.clone()),
        effects: Box::new(Effects(source)),
        data_dir: PathBuf::from("data"),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(Shutdown(signal)),
    };
    Started { run: shell.start(ctx), effects, shutdown, inputs }
}

/// A config on a bridge to `bus`, with `deadline`.
fn config_on(bus: &PrivateBus, deadline: Deadline) -> ShellConfig {
    let notifier =
        NotifierSettings { desktop_entry: DESKTOP_ENTRY.to_owned(), app_icon: ICON.to_owned() };
    ShellConfig { bridge: Some(Bridge::on_private_bus(bus).unwrap()), notifier, deadline }
}

/// A notification server on `bus`, served by `fakes`, and what it is asked.
fn desktop_on(bus: &PrivateBus, fakes: &mut Fakes) -> mpsc::Receiver<Asked> {
    let (desktop, asked) = Desktop::new();
    fakes.serve(bus, NAME, PATH, desktop);
    asked
}

/// The effect of a toast titled `title`, as the core sends it.
fn notify(title: &str) -> Envelope<Effect> {
    let toast = Toast { title: title.to_owned(), body: BODY.to_owned(), job: None };
    Envelope {
        seq: 0,
        at: WallTime(0),
        mono: MonoTime(0),
        ctx: TraceCtx::default(),
        body: Effect::Notify(toast),
    }
}

/// How many threads the process has now.
fn threads() -> usize {
    std::fs::read_dir("/proc/self/task").unwrap().count()
}

#[test]
fn a_toast_is_shown_and_a_closed_source_ends_the_component_and_its_connection() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown: _shutdown, inputs } =
        start(config_on(&bus, DEFAULT_DEADLINE));
    let (outcome, shown, left_the_bus) = fakes.runtime.block_on(async {
        let observer = bus.connect().await;
        let script = async {
            effects.send(notify(SHOWN)).await.unwrap();
            let shown = asked.recv().await.unwrap();
            let leaving = owner_changes(&observer, Names::Name(&shown.sender)).await.unwrap();
            // What the runtime does once it has stopped routing.
            drop(effects);
            (shown, leaving)
        };
        let (outcome, (shown, mut leaving)) = tokio::join!(run, script);
        (outcome, shown, left(&mut leaving).await)
    });
    assert_eq!(outcome, Ok(()), "a closed source ends the component well");
    assert_eq!(
        (shown.app_name.as_str(), shown.summary.as_str(), shown.body.as_str()),
        ("Eileen", SHOWN, BODY),
        "the core's toast, as Eileen's"
    );
    assert_eq!(
        (shown.app_icon.as_str(), shown.desktop_entry.as_deref()),
        (ICON, Some(DESKTOP_ENTRY)),
        "named as the config's notifier settings say"
    );
    assert_eq!(
        (shown.replaces_id, shown.actions.as_slice(), shown.expire_timeout),
        (0, [].as_slice(), -1),
        "a new notification with no actions to answer, for the server's own time"
    );
    assert!(left_the_bus, "the bridge, whose last handle the component held, left the bus");
    assert_eq!(inputs.count(), 0, "a toast has no answer, so the core hears nothing");
}

#[test]
fn a_refused_toast_is_dropped_and_the_next_is_shown() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown: _shutdown, inputs } =
        start(config_on(&bus, DEFAULT_DEADLINE));
    let (outcome, titles) = fakes.runtime.block_on(async {
        let script = async {
            effects.send(notify(REFUSED)).await.unwrap();
            effects.send(notify(SHOWN)).await.unwrap();
            let refused = asked.recv().await.unwrap();
            let shown = asked.recv().await.unwrap();
            drop(effects);
            [refused.summary, shown.summary]
        };
        tokio::join!(run, script)
    });
    assert_eq!(titles, [REFUSED, SHOWN], "the refusal ended that toast, and the next went on");
    assert_eq!(outcome, Ok(()), "a refusal fails nothing");
    assert_eq!(inputs.count(), 0, "nor tells the core");
}

#[test]
fn a_toast_past_its_deadline_is_dropped_and_the_next_is_shown() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown: _shutdown, inputs } = start(config_on(&bus, BOUND));
    let (outcome, (titles, waited)) = fakes.runtime.block_on(async {
        let script = async {
            let sent = Instant::now();
            effects.send(notify(SILENT)).await.unwrap();
            effects.send(notify(SHOWN)).await.unwrap();
            let silent = asked.recv().await.unwrap();
            let shown = asked.recv().await.unwrap();
            let waited = sent.elapsed();
            drop(effects);
            ([silent.summary, shown.summary], waited)
        };
        tokio::join!(run, script)
    });
    assert_eq!(titles, [SILENT, SHOWN], "the silent toast was given up, and the next went on");
    // The silent call began after `sent`, and the next toast waited for it to end.
    assert!(waited >= BOUND.budget(), "the silent toast was held to its deadline: {waited:?}");
    assert!(
        waited < METHOD_TIMEOUT,
        "its own deadline ended it, not the connection's method timeout: {waited:?}"
    );
    assert_eq!(outcome, Ok(()), "a toast past its deadline fails nothing");
    assert_eq!(inputs.count(), 0, "nor tells the core");
}

/// Without a session bus at start the component's thread ends at once, and the bridge's with
/// it, since the component held the bridge's last handle; the component then takes every toast
/// and drops it until shutdown. The test counts the process's threads to see both end: on a
/// runtime of the test thread's own, nothing else starts one meanwhile. It yields between counts,
/// with no timer; nextest ends a test whose threads never end.
#[test]
fn without_a_session_bus_the_component_takes_every_toast_and_runs_until_shutdown() {
    let before = threads();
    // A folder with no bus in it: the session bus is not there at start.
    let silent = SilentBus::start();
    let nowhere = format!("unix:path={}", silent.dir().join("no-bus-here").display());
    let bridge = Bridge::on_addresses(&nowhere, &nowhere).unwrap();
    let Started { mut run, effects, shutdown, inputs } =
        start(ShellConfig { bridge: Some(bridge), ..ShellConfig::default() });
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let outcome = runtime.block_on(async {
        let idle_then_toasts = async {
            // The component's first poll, before this, started its thread.
            while threads() > before {
                tokio::task::yield_now().await;
            }
            // Each sent once the one before is taken. The thread has ended, so the queue is
            // closed, not full: `a_full_queue_drops_toasts_and_shutdown_still_ends_the_component`
            // shows a full one.
            for _ in 0..40 {
                effects.send(notify(SHOWN)).await.unwrap();
            }
        };
        tokio::select! {
            biased;
            outcome = &mut run => panic!("the component ended before shutdown: {outcome:?}"),
            () = idle_then_toasts => {}
        }
        shutdown.send(true).unwrap();
        run.await
    });
    assert_eq!(outcome, Ok(()), "a missing session bus never fails the run");
    assert_eq!(inputs.count(), 0, "and tells the core nothing");
}

#[test]
fn shutdown_stops_the_toast_under_way_and_ends_the_component_and_its_connection() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown, inputs } = start(config_on(&bus, NEVER));
    let (outcome, ending, left_the_bus) = fakes.runtime.block_on(async {
        let observer = bus.connect().await;
        let script = async {
            effects.send(notify(SILENT)).await.unwrap();
            let silent = asked.recv().await.unwrap();
            let leaving = owner_changes(&observer, Names::Name(&silent.sender)).await.unwrap();
            shutdown.send(true).unwrap();
            (Instant::now(), leaving)
        };
        let (outcome, (shut_down, mut leaving)) = tokio::join!(run, script);
        let ending = shut_down.elapsed();
        (outcome, ending, left(&mut leaving).await)
    });
    assert_eq!(outcome, Ok(()), "shutdown ends the component well");
    // A toast left running would hold the thread, and the end would wait out the whole wait.
    assert!(
        ending < COMPONENT_STOP_WAIT,
        "the toast under way stopped at once, and the thread with it: {ending:?}"
    );
    assert!(left_the_bus, "the bridge, whose last handle the component held, left the bus");
    assert_eq!(inputs.count(), 0, "a toast has no answer, so the core hears nothing");
    drop(effects);
}

/// While the server holds a toast, the component keeps taking effects and drops what its full
/// queue cannot hold, rather than waiting for room. Every send goes through the effects channel
/// of one, so the sends past the queue's room finish only if the component goes on taking
/// effects; one that waited for room would hold them, and nextest would end the test, with no
/// timer of the test's own.
#[test]
fn a_full_queue_drops_toasts_and_shutdown_still_ends_the_component() {
    /// More than the component's queue of 16 holds, with room for the one the effects channel
    /// buffers and the one a component that waited would be stuck on.
    const MORE: usize = 40;
    let bus = PrivateBus::start();
    let mut fakes = Fakes::new();
    let mut asked = desktop_on(&bus, &mut fakes);
    let Started { run, effects, shutdown, inputs } = start(config_on(&bus, NEVER));
    let (outcome, ending, notified) = fakes.runtime.block_on(async {
        let script = async {
            effects.send(notify(SILENT)).await.unwrap();
            // The thread is held by the silent toast from here on.
            let silent = asked.recv().await.unwrap();
            for _ in 0..MORE {
                effects.send(notify(SHOWN)).await.unwrap();
            }
            shutdown.send(true).unwrap();
            (Instant::now(), silent.summary)
        };
        let (outcome, (shut_down, silent)) = tokio::join!(run, script);
        (outcome, shut_down.elapsed(), silent)
    });
    assert_eq!(notified, SILENT, "the held toast reached the server");
    assert_eq!(outcome, Ok(()), "shutdown ends the component well");
    assert!(
        ending < COMPONENT_STOP_WAIT,
        "the component was taking effects, not waiting for room, when shutdown came: {ending:?}"
    );
    assert!(
        asked.try_recv().is_err(),
        "the server was asked for the held toast alone: the queued toasts were dropped at the end"
    );
    assert_eq!(inputs.count(), 0, "dropped toasts tell the core nothing");
    drop(effects);
}
