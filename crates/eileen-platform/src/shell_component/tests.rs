//! The component's rules over a shell the test holds: what reaches the core, what the tray says,
//! what is asked again and when, and how the thread ends.

mod ports;

use std::slice;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use eileen_contracts::hud::{Corner, HudLayout, HudState, Indicators};
use eileen_contracts::ids::SessionId;
use eileen_contracts::ports::Backpressure;
use ports::{Bell, Effects, Stop};

use super::*;
use crate::{FakeShellHost, PowerRequest, ShellInputEvent, Subscription, VirtualKey};

/// Longer than any answer takes to come, so a test that waits this long has failed.
const SOON: Duration = Duration::from_secs(10);
const CHORD: &str = "ctrl+alt+m";
const HOTKEY: u32 = 7;
const TAKEN: PlatformError =
    PlatformError::Refused { what: "the hotkey", reason: "another app has this chord" };
const NO_TASKBAR: PlatformError = PlatformError::Unavailable { what: "the taskbar" };
const NO_TOASTS: PlatformError = PlatformError::Unavailable { what: "a toast" };

/// The core's input queue: takes `room` inputs and refuses the rest.
#[derive(Default)]
struct Core {
    room: Mutex<usize>,
    heard: Mutex<Vec<Envelope<Input>>>,
    arrived: Condvar,
}

impl Core {
    fn with_room(room: usize) -> Arc<Self> {
        Arc::new(Self { room: Mutex::new(room), ..Self::default() })
    }

    fn make_room(&self, room: usize) {
        *self.room.lock().unwrap() = room;
    }

    fn heard(&self) -> Vec<UserInput> {
        let heard = self.heard.lock().unwrap();
        heard
            .iter()
            .map(|input| {
                assert_eq!((input.seq, input.mono), (0, MonoTime(0)), "the driver stamps it");
                let Input::User(user) = &input.body else { panic!("not the user's: {input:?}") };
                user.clone()
            })
            .collect()
    }

    /// Waits until the core has heard something.
    fn hears(&self) -> Vec<UserInput> {
        let nothing = |heard: &mut Vec<Envelope<Input>>| heard.is_empty();
        drop(self.arrived.wait_timeout_while(self.heard.lock().unwrap(), SOON, nothing));
        self.heard()
    }
}

struct Queue(Arc<Core>);

impl InputSink for Queue {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        let mut room = self.0.room.lock().unwrap();
        *room = room.checked_sub(1).ok_or(Backpressure { capacity: 0 })?;
        drop(room);
        self.0.heard.lock().unwrap().push(input);
        self.0.arrived.notify_all();
        Ok(())
    }
}

/// A desk where the core said `mic`, and nothing else for a while.
fn desk(core: &Arc<Core>, mic: MicState) -> Desk {
    let desk = Desk::new(Box::new(Queue(Arc::clone(core))));
    desk.take(hud(mic));
    desk.lapse(&mut desk.lock());
    desk
}

fn hud(mic: MicState) -> Effect {
    let layout = HudLayout {
        corner: Corner::default(),
        scale_pct: 100,
        opacity_pct: 100,
        show_transcript: true,
        high_contrast: false,
    };
    Effect::Hud(Box::new(HudState {
        v: 1,
        layout,
        mic,
        conversation: None,
        heard: None,
        speaking: None,
        jobs: Vec::new(),
        approvals: Vec::new(),
        intent: None,
        input_lock: None,
        lease: None,
        watch: None,
        panel: None,
        suggestions: Vec::new(),
        first_run: None,
        indicators: Indicators::default(),
    }))
}

/// What a test's shell refuses, and what it was asked.
#[derive(Default)]
struct Seen {
    /// How many calls came, its opening included.
    calls: usize,
    /// Stops the component during the call of this number.
    stop: Option<(usize, StopOnDrop)>,
    refuse_start: Option<PlatformError>,
    refuse_hotkey: bool,
    refuse_tray: bool,
    refuse_toasts: bool,
    /// What it answers to every call once it has ended by itself, until another is opened.
    ended: Option<PlatformError>,
    hotkeys: Vec<(String, u32)>,
    draws: Vec<TrayState>,
    toasts: Vec<String>,
}

impl Seen {
    fn call(&mut self) {
        self.calls += 1;
        drop(self.stop.take_if(|(last, _)| *last == self.calls));
    }

    fn answer(&self, refused: bool, error: PlatformError) -> Result<(), PlatformError> {
        self.ended.clone().or_else(|| refused.then_some(error)).map_or(Ok(()), Err)
    }
}

/// A shell that keeps what it is asked in `Seen`, hands each drawing to the test, and counts
/// its drop.
struct Shell {
    seen: Arc<Mutex<Seen>>,
    drawn: Option<SyncSender<TrayState>>,
    dropped: Arc<AtomicUsize>,
    /// Holds the shell's drop until the test lets go.
    held: Option<Mutex<Receiver<()>>>,
    rest: FakeShellHost,
}

impl Shell {
    fn new(seen: &Arc<Mutex<Seen>>) -> Self {
        Self {
            seen: Arc::clone(seen),
            drawn: None,
            dropped: Arc::default(),
            held: None,
            rest: FakeShellHost::default(),
        }
    }

    fn called(&self) -> MutexGuard<'_, Seen> {
        let mut seen = self.seen.lock().unwrap();
        seen.call();
        seen
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        if let Some(held) = &self.held {
            let _released = held.lock().unwrap().recv_timeout(SOON);
        }
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

impl ShellHost for Shell {
    fn register_hotkey(&self, chord: &str, id: u32) -> Result<(), PlatformError> {
        let mut seen = self.called();
        seen.hotkeys.push((chord.to_owned(), id));
        seen.answer(seen.refuse_hotkey, TAKEN)
    }

    fn set_tray(&self, state: TrayState) -> Result<(), PlatformError> {
        if let Some(drawn) = &self.drawn {
            drawn.try_send(state.clone()).expect("the test keeps up");
        }
        let mut seen = self.called();
        seen.draws.push(state);
        seen.answer(seen.refuse_tray, NO_TASKBAR)
    }

    fn toast(&self, toast: &Toast) -> Result<(), PlatformError> {
        let mut seen = self.called();
        seen.toasts.push(toast.title.clone());
        seen.answer(seen.refuse_toasts, NO_TOASTS)
    }

    fn watch_input(
        &self,
        dictation_key: VirtualKey,
        sink: Box<dyn Fn(ShellInputEvent) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        self.rest.watch_input(dictation_key, sink)
    }

    fn set_run_at_sign_in(&self, on: bool) -> Result<(), PlatformError> {
        self.rest.set_run_at_sign_in(on)
    }

    fn keep_awake(&self) -> Result<PowerRequest, PlatformError> {
        self.rest.keep_awake()
    }

    fn lock_workstation(&self) -> Result<(), PlatformError> {
        self.rest.lock_workstation()
    }

    fn session_locked(&self) -> Result<bool, PlatformError> {
        self.rest.session_locked()
    }
}

fn controls() -> MuteControls {
    MuteControls { chord: Some(CHORD.to_owned()), hotkey: HOTKEY, item: "mute" }
}

type Reports = Arc<Mutex<Vec<ShellReport>>>;

fn reporter(reports: &Reports) -> Report {
    let reports = Arc::clone(reports);
    Arc::new(move |report| reports.lock().unwrap().push(report))
}

/// The thread's work without the thread: each `turn` does what the desk has for it now.
struct Bench {
    core: Arc<Core>,
    desk: Arc<Desk>,
    seen: Arc<Mutex<Seen>>,
    reports: Reports,
    keeper: Keeper<Shell>,
}

impl Bench {
    fn new(mute: MuteControls, seen: Seen) -> Self {
        let core = Core::with_room(9);
        let (seen, reports) = (Arc::new(Mutex::new(seen)), Reports::default());
        let desk = Arc::new(Desk::new(Box::new(Queue(Arc::clone(&core)))));
        let host = Arc::clone(&seen);
        let open: OpenShell<Shell> = Box::new(move |_ask| {
            let mut seen = host.lock().unwrap();
            seen.call();
            seen.ended = None;
            seen.refuse_start.clone().map_or_else(|| Ok(Shell::new(&host)), Err)
        });
        let parts = ShellParts { open, spawn, report: reporter(&reports), mute };
        Self { keeper: Keeper::new(parts, Arc::clone(&desk)), desk, core, seen, reports }
    }

    /// Does the work there is, and says whether there was any.
    fn turn(&mut self) -> bool {
        let work = self.desk.lock().work();
        let some = work.is_some();
        if let Some(work) = work {
            self.keeper.act(work);
        }
        some
    }

    fn core_says(&mut self, mic: MicState) {
        self.desk.take(hud(mic));
        self.turn();
    }

    /// [`KEEP_EVERY`] passes with nothing new in it, after what is left of [`REACTION`].
    fn a_pause_passes(&mut self) {
        let mut state = self.desk.lock();
        while state.kept {
            self.desk.lapse(&mut state);
        }
        drop(state);
        self.turn();
    }

    /// Queues these toasts and shows them.
    fn toasts(&mut self, titles: impl IntoIterator<Item = usize>) {
        for title in titles {
            self.desk.take(Effect::Notify(Toast {
                title: title.to_string(),
                body: String::new(),
                job: None,
            }));
        }
        self.turn();
    }

    fn draws(&self) -> Vec<TrayState> {
        std::mem::take(&mut self.seen.lock().unwrap().draws)
    }

    fn tooltips(&self) -> Vec<String> {
        self.draws().into_iter().map(|draw| draw.tooltip).collect()
    }

    fn reports(&self) -> Vec<ShellReport> {
        std::mem::take(&mut self.reports.lock().unwrap())
    }
}

#[test]
fn a_press_reaches_the_core_at_once_and_says_whether_it_was_physical() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Muted);
    desk.ask(UserInput::ToggleMute);
    desk.ask(UserInput::SetMute(true));
    assert_eq!(core.heard(), [UserInput::ToggleMute, UserInput::SetMute(true)]);
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "nothing waits");
}

#[test]
fn a_press_the_full_queue_refuses_waits_and_is_offered_until_it_is_taken() {
    let core = Core::with_room(0);
    let desk = desk(&core, MicState::Muted);
    desk.ask(UserInput::ToggleMute);
    assert_eq!(desk.lock().pause(), OFFER_AGAIN, "it waits, and not for long");
    desk.lapse(&mut desk.lock());
    assert_eq!(core.heard(), [], "refused again");
    core.make_room(9);
    desk.lapse(&mut desk.lock());
    desk.lapse(&mut desk.lock());
    assert_eq!(core.heard(), [UserInput::ToggleMute], "once, and as it was asked");
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "nothing waits any more");
}

#[test]
fn presses_that_wait_together_are_one_and_only_mute() {
    let core = Core::with_room(0);
    let desk = desk(&core, MicState::Muted);
    for _press in 0..3 {
        desk.ask(UserInput::ToggleMute);
    }
    core.make_room(9);
    desk.lapse(&mut desk.lock());
    assert_eq!(core.heard(), [UserInput::SetMute(true)], "nobody saw an answer in between");
    desk.ask(UserInput::ToggleMute);
    assert_eq!(core.heard().last(), Some(&UserInput::ToggleMute), "the next one toggles");
}

#[test]
fn a_press_made_to_mute_never_opens_the_microphone() {
    let core = Core::with_room(0);
    let desk = desk(&core, MicState::Listening);
    desk.ask(UserInput::ToggleMute);
    desk.take(hud(MicState::Muted));
    core.make_room(9);
    desk.lapse(&mut desk.lock());
    assert_eq!(core.heard(), [UserInput::SetMute(true)], "another mute came before the press did");
    desk.ask(UserInput::ToggleMute);
    assert_eq!(core.heard().last(), Some(&UserInput::ToggleMute), "a press made at that mute");
    let starting = Desk::new(Box::new(Queue(Arc::clone(&core))));
    starting.ask(UserInput::ToggleMute);
    assert_eq!(core.heard().last(), Some(&UserInput::SetMute(true)), "nobody knows yet");
}

#[test]
fn the_first_press_after_another_mute_only_mutes_until_there_was_time_to_see_it() {
    let core = Core::with_room(9);
    let desk = Desk::new(Box::new(Queue(Arc::clone(&core))));
    let press = || {
        desk.ask(UserInput::ToggleMute);
        core.heard().pop().unwrap()
    };
    let says = |mics: [MicState; 2]| mics.into_iter().for_each(|mic| desk.take(hud(mic)));
    desk.take(hud(MicState::Muted));
    assert_eq!(desk.lock().pause(), REACTION, "nobody here asked for it");
    assert_eq!(press(), UserInput::SetMute(true), "they were reaching for the same");
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "and know now");
    assert_eq!(press(), UserInput::ToggleMute, "so the next one unmutes, however soon");
    says([MicState::Listening, MicState::Muted]);
    assert_eq!(press(), UserInput::SetMute(true), "each such mute is news again");
    says([MicState::Listening, MicState::Muted]);
    desk.lapse(&mut desk.lock());
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "they had the time");
    assert_eq!(press(), UserInput::ToggleMute, "so this one means what the tray says");
    desk.take(hud(MicState::Listening));
    assert_eq!(press(), UserInput::SetMute(true), "their own mute");
    // The first of these was on its way before the press.
    says([MicState::Hearing { level_pct: 1 }, MicState::Muted]);
    assert_eq!(press(), UserInput::ToggleMute, "is no news to them");
}

#[test]
fn the_tray_says_only_what_the_core_said() {
    let mut bench = Bench::new(controls(), Seen::default());
    assert!(bench.turn(), "the first drawing waits for nothing");
    bench.core_says(MicState::LoadingSpeech);
    bench.core_says(MicState::Muted);
    let draws = bench.draws();
    let tooltips: Vec<&str> = draws.iter().map(|draw| draw.tooltip.as_str()).collect();
    assert_eq!(
        tooltips,
        [
            "Eileen is starting",
            "Eileen: not muted (ctrl+alt+m mutes)",
            "Eileen: muted (ctrl+alt+m unmutes)",
        ]
    );
    let muted: Vec<bool> = draws.iter().map(|draw| draw.muted).collect();
    assert_eq!(muted, [false, false, true], "the icon");
    for draw in &draws {
        let item = TrayItem {
            id: "mute".to_owned(),
            label: "Mute microphone".to_owned(),
            checked: Some(draw.muted),
        };
        assert_eq!(draw.menu, [item], "the one thing the tray can do");
    }
    bench.desk.ask(UserInput::ToggleMute);
    assert!(!bench.turn(), "a click draws nothing: the core's answer does");
}

#[test]
fn only_a_changed_mute_is_drawn() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.core_says(MicState::Listening);
    bench.draws();
    for level_pct in 0..3 {
        bench.desk.take(hud(MicState::Hearing { level_pct }));
        assert!(!bench.turn(), "a level is not news");
    }
    bench.desk.take(hud(MicState::Muted));
    bench.desk.take(hud(MicState::Listening));
    bench.desk.take(hud(MicState::Muted));
    assert!(bench.turn(), "the mute is");
    assert_eq!(bench.draws().len(), 1, "a busy thread draws the last of several, once");
}

#[test]
fn a_core_that_starts_again_is_followed_whatever_the_tray_showed() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.core_says(MicState::Muted);
    bench.core_says(MicState::LoadingSpeech);
    let last = bench.draws().pop().unwrap();
    assert!(!last.muted, "the new core's first snapshot is not muted, and neither is the tray");
    bench.core_says(MicState::Muted);
    assert!(bench.draws().pop().unwrap().muted, "nor the other way round");
}

#[test]
fn a_refused_hotkey_leaves_the_tray_which_does_not_promise_it() {
    let mut bench = Bench::new(controls(), Seen { refuse_hotkey: true, ..Seen::default() });
    bench.core_says(MicState::Muted);
    assert_eq!(bench.tooltips(), ["Eileen: muted"], "no chord that does nothing");
    let missing = Mutes { hotkey: Way::Missing(TAKEN), tray: Way::Ready };
    assert_eq!(bench.reports(), [ShellReport::Mutes(missing)]);
    bench.a_pause_passes();
    assert_eq!(bench.reports(), [], "the same answer is told once");
    bench.seen.lock().unwrap().refuse_hotkey = false;
    bench.a_pause_passes();
    assert_eq!(bench.tooltips().last().unwrap(), "Eileen: muted (ctrl+alt+m unmutes)");
    let both = Mutes { hotkey: Way::Ready, tray: Way::Ready };
    assert_eq!(bench.reports(), [ShellReport::Mutes(both)], "the other app gave it back");
    bench.a_pause_passes();
    let asked = bench.seen.lock().unwrap().hotkeys.clone();
    assert_eq!(asked, vec![(CHORD.to_owned(), HOTKEY); 3], "once a pause until it is registered");
}

#[test]
fn a_refused_tray_leaves_the_hotkey_and_is_offered_again() {
    let mut bench = Bench::new(controls(), Seen { refuse_tray: true, ..Seen::default() });
    bench.core_says(MicState::Muted);
    let missing = Mutes { hotkey: Way::Ready, tray: Way::Missing(NO_TASKBAR) };
    assert_eq!(bench.reports(), [ShellReport::Mutes(missing)]);
    bench.draws();
    bench.toasts([0]);
    assert_eq!(bench.draws().len(), 1, "offered again with whatever else there is to do");
    bench.seen.lock().unwrap().refuse_tray = false;
    bench.a_pause_passes();
    assert_eq!(bench.draws().len(), 1, "and after a pause");
    let both = Mutes { hotkey: Way::Ready, tray: Way::Ready };
    assert_eq!(bench.reports(), [ShellReport::Mutes(both)]);
}

#[test]
fn a_tray_that_was_drawn_is_drawn_again_after_a_pause() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.core_says(MicState::Muted);
    let first = bench.draws();
    bench.a_pause_passes();
    assert_eq!(bench.draws(), first, "an icon the taskbar lost unnoticed comes back");
}

#[test]
fn a_shell_that_does_not_start_is_told_once_and_tried_again() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.seen.lock().unwrap().refuse_start = Some(NO_TASKBAR);
    bench.core_says(MicState::Muted);
    bench.a_pause_passes();
    assert_eq!(bench.reports(), [ShellReport::NotStarted(NO_TASKBAR)], "the same answer once");
    bench.seen.lock().unwrap().refuse_start = Some(TAKEN);
    bench.a_pause_passes();
    assert_eq!(bench.reports(), [ShellReport::NotStarted(TAKEN)], "another answer is news");
    bench.seen.lock().unwrap().refuse_start = None;
    bench.core_says(MicState::Listening);
    assert_eq!(bench.draws(), [], "not before a pause ends, however much the core says");
    bench.a_pause_passes();
    assert_eq!(bench.tooltips(), ["Eileen: not muted (ctrl+alt+m mutes)"], "the PC was busy");
    assert_eq!(bench.seen.lock().unwrap().calls, 6, "four openings, the hotkey and the tray");
    bench.a_pause_passes();
    assert_eq!(bench.seen.lock().unwrap().calls, 7, "a shell that is there is only drawn again");
}

#[test]
fn a_shell_that_ends_during_the_run_is_opened_again() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.core_says(MicState::Muted);
    bench.draws();
    let both = ShellReport::Mutes(Mutes { hotkey: Way::Ready, tray: Way::Ready });
    assert_eq!(bench.reports(), slice::from_ref(&both));
    bench.seen.lock().unwrap().ended = Some(GONE);
    bench.toasts([0]);
    assert!(bench.keeper.host.is_some(), "a toast alone does not tell");
    bench.a_pause_passes();
    assert!(bench.keeper.host.is_none(), "dropped at once: two may not run");
    let neither = Mutes { hotkey: Way::Missing(GONE), tray: Way::Missing(GONE) };
    assert_eq!(bench.reports().last(), Some(&ShellReport::Mutes(neither)), "the hotkey went too");
    bench.draws();
    bench.a_pause_passes();
    assert_eq!(bench.tooltips(), ["Eileen: muted (ctrl+alt+m unmutes)"], "another has both");
    assert_eq!(bench.reports(), [both]);
}

#[test]
fn a_call_under_way_at_the_stop_is_the_last() {
    // Its opening, the hotkey, the tray and three toasts.
    for last in 1..=6 {
        let mut bench = Bench::new(controls(), Seen::default());
        bench.seen.lock().unwrap().stop = Some((last, StopOnDrop(Arc::clone(&bench.desk))));
        bench.toasts(0..3);
        assert_eq!(bench.seen.lock().unwrap().calls, last, "none is begun after it");
    }
}

#[test]
fn a_mute_with_no_chord_registers_nothing() {
    let mut bench = Bench::new(MuteControls { chord: None, ..controls() }, Seen::default());
    bench.core_says(MicState::Muted);
    bench.a_pause_passes();
    assert_eq!(bench.seen.lock().unwrap().hotkeys, [], "the user left it unbound");
    let mutes = ShellReport::Mutes(Mutes { hotkey: Way::Missing(UNBOUND), tray: Way::Ready });
    assert_eq!(bench.reports(), slice::from_ref(&mutes));
    bench.seen.lock().unwrap().ended = Some(GONE);
    bench.a_pause_passes();
    bench.a_pause_passes();
    assert_eq!(bench.reports().last(), Some(&mutes), "still unbound once another is open");
}

#[test]
fn toasts_are_shown_in_order_up_to_a_bound_and_a_refusal_is_told_until_one_is_shown() {
    let mut bench = Bench::new(controls(), Seen { refuse_toasts: true, ..Seen::default() });
    bench.turn();
    bench.reports();
    bench.toasts(0..=TOASTS_MAX);
    let shown = bench.seen.lock().unwrap().toasts.clone();
    let expected: Vec<String> = (0..TOASTS_MAX).map(|n| n.to_string()).collect();
    assert_eq!(shown, expected, "the one past the bound is dropped");
    assert_eq!(bench.reports(), [ShellReport::NoToasts(NO_TOASTS)], "once, without its text");
    bench.seen.lock().unwrap().refuse_toasts = false;
    bench.toasts([0]);
    assert_eq!(bench.reports(), [], "one is shown");
    bench.seen.lock().unwrap().refuse_toasts = true;
    bench.toasts([0]);
    assert_eq!(bench.reports(), [ShellReport::NoToasts(NO_TOASTS)], "so the next refusal is news");
    assert_eq!(bench.core.heard(), [], "a toast asks the core nothing");
    assert_eq!(bench.draws().len(), 1, "and draws nothing");
}

#[test]
fn a_way_to_mute_reads_as_ready_or_why_not() {
    assert_eq!(Way::Ready.to_string(), "ready");
    let missing = Way::Missing(TAKEN).to_string();
    assert_eq!(missing, "the hotkey was refused: another app has this chord");
}

/// A component running on a thread of the test's own, and the ends the test holds.
struct Running {
    core: Arc<Core>,
    effects: Arc<Mutex<(VecDeque<Effect>, Option<Waker>)>>,
    stop: Stop,
    drawn: Receiver<TrayState>,
    presses: Arc<Mutex<Option<AskSink>>>,
    dropped: Arc<AtomicUsize>,
    reports: Reports,
    outcome: Receiver<Result<(), ComponentError>>,
}

fn spawn(name: &'static str, work: ThreadWork) -> io::Result<JoinHandle<()>> {
    eileen_stdx::thread::spawn_named(name, work)
}

/// The component over a shell that opens as `opening` says, its future, and the test's ends.
fn made(
    mut opening: impl FnMut(Shell) -> Result<Shell, PlatformError> + Send + 'static,
    spawn: SpawnThread,
) -> (Running, impl Future<Output = Done>) {
    let core = Core::with_room(9);
    let (draw, drawn) = sync_channel(64);
    let (dropped, presses) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(None)));
    let (reports, stop) = (Reports::default(), Stop::default());
    let (hold, drops) = (Arc::clone(&presses), Arc::clone(&dropped));
    let shell = component(ShellParts {
        open: Box::new(move |ask| {
            *hold.lock().unwrap() = Some(ask);
            let mut shell = Shell::new(&Arc::default());
            (shell.drawn, shell.dropped) = (Some(draw.clone()), Arc::clone(&drops));
            opening(shell)
        }),
        spawn,
        report: reporter(&reports),
        mute: controls(),
    });
    assert_eq!(shell.name(), "shell");
    assert_eq!(shell.accepts(), [EffectFamily::Notify, EffectFamily::Hud]);
    let effects = Arc::default();
    let ctx = ComponentCtx {
        inputs: Box::new(Queue(Arc::clone(&core))),
        effects: Box::new(Effects { queue: Arc::clone(&effects) }),
        data_dir: "data".into(),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(stop.clone()),
    };
    let (_never, outcome) = sync_channel(1);
    let running = Running { core, effects, stop, drawn, presses, dropped, reports, outcome };
    (running, shell.start(ctx))
}

type Done = Result<(), ComponentError>;

fn running(opening: impl FnMut(Shell) -> Result<Shell, PlatformError> + Send + 'static) -> Running {
    let (mut running, future) = made(opening, spawn);
    let mut future = Box::pin(future);
    let (done, outcome) = sync_channel(1);
    running.outcome = outcome;
    let _runs = eileen_stdx::thread::spawn_named("test-executor", move || {
        let (bell, rung) = sync_channel(1);
        let waker = Waker::from(Arc::new(Bell(bell)));
        loop {
            if let Poll::Ready(result) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
                return done.send(result).unwrap();
            }
            rung.recv_timeout(SOON).unwrap();
        }
    })
    .unwrap();
    running
}

impl Running {
    fn core_says(&self, mic: MicState) {
        let mut held = self.effects.lock().unwrap();
        held.0.push_back(hud(mic));
        if let Some(waker) = held.1.take() {
            waker.wake();
        }
    }

    fn ends(&self) {
        self.stop.trigger();
        assert_eq!(self.outcome.recv_timeout(SOON), Ok(Ok(())), "it ends cleanly");
    }
}

#[test]
fn a_started_shell_draws_hears_and_is_gone_when_the_component_ends() {
    let run = running(Ok);
    assert_eq!(run.drawn.recv_timeout(SOON).unwrap().tooltip, "Eileen is starting");
    run.core_says(MicState::Muted);
    assert!(run.drawn.recv_timeout(SOON).unwrap().muted, "the core's mute");
    for _press in 0..2 {
        run.presses.lock().unwrap().as_ref().unwrap()(UserInput::ToggleMute);
    }
    let heard = run.core.heard();
    assert_eq!(heard.last(), Some(&UserInput::ToggleMute), "at the latest the second unmutes");
    assert_eq!(run.dropped.load(Ordering::SeqCst), 0, "still there");
    run.ends();
    assert_eq!(run.dropped.load(Ordering::SeqCst), 1, "icon and hotkey went before it ended");
}

#[test]
fn a_press_the_full_queue_refused_arrives_by_itself() {
    let run = running(Ok);
    assert!(run.drawn.recv_timeout(SOON).is_ok(), "the shell is up");
    run.core.make_room(0);
    run.presses.lock().unwrap().as_ref().unwrap()(UserInput::SetMute(true));
    assert_eq!(run.core.heard(), [], "refused");
    run.core.make_room(1);
    assert_eq!(run.core.hears(), [UserInput::SetMute(true)], "with no other press or snapshot");
    run.ends();
}

#[test]
fn a_run_whose_shell_does_not_start_goes_on() {
    let (opened, openings) = sync_channel(1);
    let run = running(move |_shell| {
        opened.send(()).unwrap();
        Err(NO_TASKBAR)
    });
    openings.recv_timeout(SOON).unwrap();
    run.core_says(MicState::Muted);
    assert!(run.outcome.try_recv().is_err(), "the component takes its effects until shutdown");
    run.ends();
    assert!(run.drawn.try_recv().is_err(), "nothing is drawn");
    assert_eq!(*run.reports.lock().unwrap(), [ShellReport::NotStarted(NO_TASKBAR)]);
}

#[test]
fn a_thread_that_does_not_start_is_told_and_the_run_goes_on() {
    let (run, future) = made(Ok, |_name, _work| Err(io::Error::from(io::ErrorKind::OutOfMemory)));
    let mut future = Box::pin(future);
    let mut cx = Context::from_waker(Waker::noop());
    run.core_says(MicState::Muted);
    assert!(future.as_mut().poll(&mut cx).is_pending(), "the component outlives its thread");
    assert!(run.effects.lock().unwrap().0.is_empty(), "and still takes its effects");
    run.stop.trigger();
    assert_eq!(future.as_mut().poll(&mut cx), Poll::Ready(Ok(())), "until shutdown");
    let reports = run.reports.lock().unwrap().clone();
    let why = PlatformError::io(THREAD, &io::Error::from(io::ErrorKind::OutOfMemory));
    assert_eq!(reports, [ShellReport::NotStarted(why)]);
}

#[test]
fn a_shell_that_panics_leaves_the_run_going() {
    let run = running(|_shell| panic!("the shell's thread"));
    assert!(run.drawn.recv_timeout(SOON).is_err(), "it is gone");
    assert!(run.outcome.try_recv().is_err(), "the component is not");
    run.ends();
}

#[test]
fn a_component_dropped_before_its_end_takes_the_shell_with_it() {
    let (run, future) = made(Ok, spawn);
    let mut future = Box::pin(future);
    let first = future.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    assert!(first.is_pending(), "it runs");
    assert!(run.drawn.recv_timeout(SOON).is_ok(), "with its tray");
    drop(future);
    while run.drawn.recv_timeout(SOON).is_ok() {}
    assert_eq!(run.dropped.load(Ordering::SeqCst), 1, "an aborted run leaves no icon behind");
}

#[test]
fn a_shell_slow_to_go_holds_no_worker_of_the_runtime() {
    let (release, held) = sync_channel(1);
    let mut held = Some(Mutex::new(held));
    let slow = move |mut shell: Shell| {
        shell.held = held.take();
        Ok(shell)
    };
    let (run, future) = made(slow, spawn);
    let mut future = Box::pin(future);
    let (bell, rung) = sync_channel(1);
    let waker = Waker::from(Arc::new(Bell(bell)));
    let mut cx = Context::from_waker(&waker);
    assert!(future.as_mut().poll(&mut cx).is_pending(), "it runs");
    assert!(run.drawn.recv_timeout(SOON).is_ok(), "with its tray");
    run.stop.trigger();
    rung.recv_timeout(SOON).unwrap();
    assert!(future.as_mut().poll(&mut cx).is_pending(), "it waits, and gives the worker back");
    release.send(()).unwrap();
    rung.recv_timeout(SOON).unwrap();
    assert_eq!(future.as_mut().poll(&mut cx), Poll::Ready(Ok(())), "woken once the shell is gone");
    assert_eq!(run.dropped.load(Ordering::SeqCst), 1, "gone");
}

#[test]
fn the_component_ends_after_its_thread() {
    static OVER: AtomicUsize = AtomicUsize::new(0);
    let (run, future) = made(Ok, |name, work| {
        eileen_stdx::thread::spawn_named(name, move || {
            work();
            // Time enough for a component that did not join it to end first.
            (0..1_000).for_each(|_| std::thread::yield_now());
            OVER.store(1, Ordering::SeqCst);
        })
    });
    let mut future = Box::pin(future);
    let mut cx = Context::from_waker(Waker::noop());
    run.stop.trigger();
    while future.as_mut().poll(&mut cx).is_pending() {
        std::thread::yield_now();
    }
    assert_eq!(OVER.load(Ordering::SeqCst), 1, "the thread it started has ended");
}
