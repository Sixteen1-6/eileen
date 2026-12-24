//! The component's rules over a shell the test holds: what reaches the core, what the tray says,
//! what is asked again and when, and how the thread ends.

mod orders;
mod ports;
mod running;

use std::slice;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use eileen_contracts::hud::{Corner, HudLayout, HudState, Indicators, MuteMark};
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

/// A desk where the core said `mic`, the tray showed it, and nothing else came for a while.
fn desk(core: &Arc<Core>, mic: MicState) -> Desk {
    let desk = Desk::new(Box::new(Queue(Arc::clone(core))));
    desk.take(hud(mic));
    desk.drew(Some(seq(&desk)));
    desk.lapse(&mut desk.lock());
    desk
}

/// Which mute the desk has now, as a drawing of it would carry.
fn seq(desk: &Desk) -> u64 {
    desk.lock().mute_seq
}

/// `body` as the core made it, `secs` after its start.
fn made_at(secs: u64, body: Effect) -> Envelope<Effect> {
    let mono = MonoTime(secs * 1_000_000_000);
    Envelope { seq: 1, at: WallTime(0), mono, ctx: TraceCtx::default(), body }
}

fn hud(mic: MicState) -> Envelope<Effect> {
    made_at(0, hud_body(mic))
}

fn hud_body(mic: MicState) -> Effect {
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
        mute: MuteMark::default(),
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
    /// What each shell opened answers from its first call, as one that has ended already.
    ending: Option<PlatformError>,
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

fn spawn(name: &'static str, work: ThreadWork) -> io::Result<JoinHandle<()>> {
    eileen_stdx::thread::spawn_named(name, work)
}

fn toast(title: usize) -> Effect {
    Effect::Notify(Toast { title: title.to_string(), body: String::new(), job: None })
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
            seen.ended = seen.ending.clone();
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
            self.desk.take(made_at(0, toast(title)));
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
fn a_press_that_waits_while_the_core_unmutes_and_mutes_again_only_mutes() {
    let core = Core::with_room(0);
    let desk = desk(&core, MicState::Muted);
    desk.ask(UserInput::ToggleMute);
    desk.take(hud(MicState::Listening));
    desk.take(hud(MicState::Muted));
    core.make_room(9);
    desk.lapse(&mut desk.lock());
    assert_eq!(core.heard(), [UserInput::SetMute(true)], "the tray never showed this mute");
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
    assert_eq!(core.heard().last(), Some(&UserInput::SetMute(true)), "the tray has not shown it");
    desk.drew(Some(seq(&desk)));
    desk.lapse(&mut desk.lock());
    desk.ask(UserInput::ToggleMute);
    assert_eq!(core.heard().last(), Some(&UserInput::ToggleMute), "it has, for a second");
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
    desk.drew(Some(seq(&desk)));
    assert_eq!(desk.lock().pause(), REACTION, "nobody here asked for it");
    assert_eq!(press(), UserInput::SetMute(true), "they were reaching for the same");
    assert_eq!(press(), UserInput::SetMute(true), "a press tells nothing of what they saw");
    desk.lapse(&mut desk.lock());
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "they had the time");
    assert_eq!(press(), UserInput::ToggleMute, "so this one means what the tray says");
    says([MicState::Listening, MicState::Muted]);
    assert_eq!(press(), UserInput::SetMute(true), "each mute is news again");
    desk.take(hud(MicState::Listening));
    assert_eq!(press(), UserInput::SetMute(true), "their own mute");
    desk.take(hud(MicState::Muted));
    assert_eq!(press(), UserInput::SetMute(true), "waits for its drawing as well");
    desk.drew(Some(seq(&desk)));
    desk.lapse(&mut desk.lock());
    desk.take(hud(MicState::Muted));
    assert_eq!(press(), UserInput::ToggleMute, "and a snapshot of the same mute keeps it");
    // The first may have been on its way before the press, or after a mute that never showed.
    says([MicState::Hearing { level_pct: 1 }, MicState::Muted]);
    assert_eq!(press(), UserInput::SetMute(true), "either way this mute may be news");
}

#[test]
fn the_second_starts_only_once_the_tray_has_shown_the_mute() {
    let mut bench = Bench::new(controls(), Seen { refuse_tray: true, ..Seen::default() });
    let press = |bench: &Bench| {
        bench.desk.ask(UserInput::ToggleMute);
        bench.core.heard().pop().unwrap()
    };
    bench.core_says(MicState::Listening);
    bench.core_says(MicState::Muted);
    assert_eq!(bench.desk.lock().pause(), KEEP_EVERY, "the tray never said so");
    bench.desk.lapse(&mut bench.desk.lock());
    assert_eq!(press(&bench), UserInput::SetMute(true), "a refused or late drawing is no second");
    bench.draws();
    bench.seen.lock().unwrap().refuse_tray = false;
    bench.core_says(MicState::Listening);
    bench.core_says(MicState::Muted);
    assert_eq!(bench.desk.lock().pause(), REACTION, "counted from the drawing's answer");
    bench.desk.lapse(&mut bench.desk.lock());
    bench.a_pause_passes();
    assert_eq!(press(&bench), UserInput::ToggleMute, "they saw it for a second, drawn again");
    assert_eq!(press(&bench), UserInput::SetMute(true), "until the core answers, a press mutes");
    bench.desk.take(hud(MicState::Listening));
    bench.desk.take(hud(MicState::Muted));
    assert_eq!(bench.desk.lock().pause(), KEEP_EVERY, "a new mute is not shown until drawn");
    bench.turn();
    assert_eq!(bench.draws().len(), 4, "the icon was muted throughout, and is drawn for this mute");
    assert_eq!(bench.desk.lock().pause(), REACTION, "so the second starts");
}

#[test]
fn a_mute_nothing_vouched_for_leaves_the_user_unaware() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Listening);
    desk.ask(UserInput::SetMute(true));
    desk.take(hud(MicState::Muted));
    desk.ask(UserInput::ToggleMute);
    let forged = [UserInput::SetMute(true), UserInput::SetMute(true)];
    assert_eq!(core.heard(), forged, "a program's mute does not make the next press unmute");
}

#[test]
fn a_drawing_that_answers_after_an_unmute_shows_no_later_mute() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Listening);
    desk.take(hud(MicState::Muted));
    let drawn = seq(&desk);
    desk.take(hud(MicState::Listening));
    desk.drew(Some(drawn));
    // Neither the unmute nor this mute is drawn: the taskbar refuses, or Explorer hangs.
    desk.take(hud(MicState::Muted));
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "the tray drew the mute before the unmute");
    desk.lapse(&mut desk.lock());
    desk.ask(UserInput::ToggleMute);
    assert_eq!(core.heard(), [UserInput::SetMute(true)], "so this mute was never shown");
}

#[test]
fn a_drawing_that_answers_after_an_unmute_and_a_mute_shows_neither_mute() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Listening);
    desk.take(hud(MicState::Muted));
    let first = seq(&desk);
    desk.take(hud(MicState::Listening));
    desk.take(hud(MicState::Muted));
    desk.drew(Some(first));
    assert_eq!(desk.lock().pause(), KEEP_EVERY, "the icon was red, but for the first");
    desk.lapse(&mut desk.lock());
    desk.ask(UserInput::ToggleMute);
    assert_eq!(core.heard(), [UserInput::SetMute(true)], "that mute waits for its own drawing");
}

#[test]
fn a_press_whose_mute_never_showed_tells_nothing_of_a_later_one() {
    let core = Core::with_room(9);
    let desk = desk(&core, MicState::Listening);
    desk.ask(UserInput::ToggleMute);
    // Undone within the driver's hold, or lost to a core that started again.
    desk.take(hud(MicState::Listening));
    desk.take(hud(MicState::Muted));
    desk.ask(UserInput::ToggleMute);
    let mutes = [UserInput::SetMute(true), UserInput::SetMute(true)];
    assert_eq!(core.heard(), mutes, "the spoken mute after it is news to them");
}

#[test]
fn news_does_not_put_off_the_keep() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.core_says(MicState::Muted);
    assert_eq!(bench.draws().len(), 1);
    let news = |bench: &mut Bench, secs| {
        bench.desk.take(made_at(secs, toast(0)));
        bench.turn();
        bench.draws().len()
    };
    assert_eq!([news(&mut bench, 10), news(&mut bench, 39)], [0, 0], "not a pause yet");
    assert_eq!(news(&mut bench, 40), 1, "a toast a pause after the first is a keep");
    assert_eq!(news(&mut bench, 45), 0, "counted again from there");
    assert_eq!([news(&mut bench, 5), news(&mut bench, 34)], [0, 0], "a core that started again");
    assert_eq!(news(&mut bench, 35), 1, "is counted from its own start");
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
    let missing = Mutes { hotkey: Way::MutesOnly, tray: Way::Missing(NO_TASKBAR) };
    assert_eq!(bench.reports(), [ShellReport::Mutes(missing)], "the hotkey cannot unmute");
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
fn a_tray_that_loses_the_icon_forgets_the_mute_it_showed() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.core_says(MicState::Muted);
    bench.a_pause_passes();
    bench.seen.lock().unwrap().refuse_tray = true;
    bench.a_pause_passes();
    let missing = Mutes { hotkey: Way::MutesOnly, tray: Way::Missing(NO_TASKBAR) };
    assert_eq!(bench.reports().last(), Some(&ShellReport::Mutes(missing)));
    bench.desk.ask(UserInput::ToggleMute);
    assert_eq!(bench.core.heard(), [UserInput::SetMute(true)], "as the log says, it only mutes");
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
    let mut seen = bench.seen.lock().unwrap();
    (seen.ended, seen.refuse_start) = (Some(GONE), Some(TAKEN));
    drop(seen);
    bench.reports();
    bench.a_pause_passes();
    bench.turn();
    let gone = Mutes { hotkey: Way::Missing(GONE), tray: Way::Missing(GONE) };
    let told = [ShellReport::Mutes(gone), ShellReport::NotStarted(TAKEN)];
    assert_eq!(bench.reports(), told, "a reason told before a start that worked is news again");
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
    bench.desk.ask(UserInput::ToggleMute);
    assert_eq!(bench.core.heard(), [UserInput::SetMute(true)], "the icon is gone, so it mutes");
    bench.draws();
    assert!(bench.turn(), "another is opened at once");
    assert_eq!(bench.tooltips(), ["Eileen: muted (ctrl+alt+m unmutes)"], "and has both");
    assert_eq!(bench.reports(), [both]);
    let mut seen = bench.seen.lock().unwrap();
    (seen.ended, seen.ending) = (Some(GONE), Some(GONE));
    drop(seen);
    bench.a_pause_passes();
    assert!(bench.turn(), "opened at once again");
    let calls = bench.seen.lock().unwrap().calls;
    assert!(bench.keeper.host.is_none(), "but it ended before its first drawing");
    assert!(!bench.turn(), "so the one after waits for a pause");
    bench.a_pause_passes();
    assert_eq!(bench.seen.lock().unwrap().calls, calls + 3, "one opening, its hotkey, its tray");
}

#[test]
fn a_shell_that_keeps_ending_is_opened_once_a_pause() {
    let mut bench = Bench::new(controls(), Seen::default());
    bench.core_says(MicState::Muted);
    bench.a_pause_passes();
    let mut opened = Vec::new();
    for mic in [MicState::Listening, MicState::Muted, MicState::Listening] {
        // Its loop ends after a drawing that worked, so not at its first.
        bench.seen.lock().unwrap().ended = Some(GONE);
        bench.core_says(mic);
        bench.turn();
        opened.push(bench.keeper.host.is_some());
    }
    assert_eq!(opened, [true, false, false], "one that lived a pause comes back at once, once");
    bench.a_pause_passes();
    assert!(bench.keeper.host.is_some(), "the next after the pause");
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
    assert_eq!(Way::MutesOnly.to_string(), "it mutes, and unmutes once the tray shows the mute");
    let missing = Way::Missing(TAKEN).to_string();
    assert_eq!(missing, "the hotkey was refused: another app has this chord");
}
