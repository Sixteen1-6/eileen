//! The shell thread with its tray and the mute hotkey: an icon, a tooltip and a menu drawn from
//! `TrayState`, and the mute item's click and the hotkey's press reported as a `UserInput`.
//!
//! One thread owns the hidden window, the Raw Input watches, the hotkey and the tray icon,
//! because Windows ties them to the thread that made them. Other threads reach it through a
//! bounded command queue and a posted wake, and wait for the answer with a deadline.
//!
//! The menu shows only what the core last said. A click never moves a check mark by itself:
//! it becomes an input, and the mark changes when the core answers with a new `TrayState`.
//!
//! **An icon the taskbar lost.** The tray crate adds the icon again on Explorer's
//! `TaskbarCreated`, but says nothing when Windows refuses the add, then or at first. So each
//! `set_tray` writes the tooltip even when it is unchanged: `NIM_MODIFY` fails for an icon that
//! is not there. After a refusal the shell offers the state again by itself every
//! [`REFUSED_MS`], and the next `set_tray` makes the icon anew, since after a refused add no
//! second `TaskbarCreated` comes.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_contracts::core_io::UserInput;
use eileen_platform::chord::Chord;
use eileen_platform::{PlatformError, TrayItem, TrayState};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::WinShell;
use crate::click::Clicks;
use crate::doubt::Doubt;
use crate::ffi::raw_input::{self, Edge, What};
use crate::ffi::window::{self, Note, Seen, WindowRef};
use crate::hotkey::{self, MUTE_HOTKEY, Presses};

/// How many commands may wait for the shell thread.
const COMMANDS_MAX: usize = 8;
/// How long a caller waits for the shell thread to start or to answer a command.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// How often the thread looks whether the open menu has closed, in milliseconds.
const MENU_LOOK_MS: u32 = 100;
/// How often it offers the tray again after a refusal, in milliseconds. A sign-in or a
/// restarting Explorer leaves no taskbar for a few seconds.
const REFUSED_MS: u32 = 1_000;
/// The icon's edge in pixels.
const ICON_EDGE: u32 = 32;

/// Where the shell thread reports what the user asked. It runs on the shell thread, so it
/// must not block or call back into the shell.
type Sink = Arc<dyn Fn(UserInput) + Send + Sync>;

type Answer = SyncSender<Result<(), PlatformError>>;

enum Command {
    SetTray(TrayState, Answer),
    RegisterHotkey { chord: String, id: u32, answer: Answer },
}

impl WinShell {
    /// Starts the shell thread. `on_input` gets what the user asks through the tray and the
    /// hotkey, on that thread: it must hand the input on without blocking, and must not call
    /// the shell.
    ///
    /// The mute item ([`crate::MUTE_ITEM`]) reports `ToggleMute` when Raw Input saw a device
    /// click just before the menu command, and the mute hotkey ([`crate::MUTE_HOTKEY`]) when
    /// Windows says a keyboard pressed it while Raw Input saw a device hold its modifiers.
    /// Otherwise each reports `SetMute(true)`, which can never unmute.
    pub fn start(
        on_input: impl Fn(UserInput) + Send + Sync + 'static,
    ) -> Result<Self, PlatformError> {
        ShellThread::start(Arc::new(on_input)).map(|thread| Self { thread: Some(thread) })
    }
}

/// A handle on the running shell thread; dropping it stops and joins the thread.
pub(crate) struct ShellThread {
    window: WindowRef,
    commands: SyncSender<Command>,
    /// Hangs up when the thread ends; nothing is ever sent on it. In a mutex only because a
    /// receiver cannot be shared between threads, and `ShellHost` is `Sync`.
    done: Mutex<Receiver<()>>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for ShellThread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShellThread").field("window", &self.window).finish_non_exhaustive()
    }
}

/// Whether a shell thread runs in this process. A process has one Raw Input target per kind
/// of device, so a second thread would take the first one's mouse watch, and its stop would
/// remove the watch of the other.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Clears [`RUNNING`] when the shell thread ends, by returning or by a panic.
struct Running;

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::Release);
    }
}

impl ShellThread {
    fn start(sink: Sink) -> Result<Self, PlatformError> {
        if RUNNING.swap(true, Ordering::AcqRel) {
            return Err(PlatformError::Refused {
                what: "WinShell::start",
                reason: "a shell thread already runs in this process",
            });
        }
        let (commands, queue) = sync_channel(COMMANDS_MAX);
        let (ready, started) = sync_channel(1);
        let (ending, done) = sync_channel::<()>(1);
        let abandoned = Arc::new(Mutex::new(false));
        let gave_up = Arc::clone(&abandoned);
        let thread = eileen_stdx::thread::spawn_named("eileen-shell", move || {
            // Dropped in reverse order: `RUNNING` is clear before `done` hears the end.
            let _ending = ending;
            let _running = Running;
            run(sink, queue, &Ready { ready, abandoned: gave_up });
        })
        .map_err(|e| {
            RUNNING.store(false, Ordering::Release);
            PlatformError::io("the shell thread", &e)
        })?;
        // Whether the thread has answered, and so ends at once unless it runs the tray.
        let (answer, answered) = match started.recv_timeout(ANSWER_WITHIN) {
            Ok(answer) => (answer, true),
            Err(RecvTimeoutError::Disconnected) => {
                (Err(PlatformError::Unavailable { what: "the shell thread" }), true)
            }
            Err(RecvTimeoutError::Timeout) => {
                // The thread answers only while it holds this lock, so its answer is either
                // here now or never sent: a thread that would run with nobody to stop it
                // sees `gone` and ends instead.
                let mut gone = abandoned.lock().unwrap_or_else(PoisonError::into_inner);
                let last = started.try_recv();
                *gone = last.is_err();
                drop(gone);
                let late = PlatformError::DeadlineExceeded { call: "the shell thread's start" };
                last.map_or((Err(late), false), |answer| (answer, true))
            }
        };
        match answer {
            Ok(window) => {
                Ok(Self { window, commands, done: Mutex::new(done), thread: Some(thread) })
            }
            Err(error) => {
                // A thread that answered with an error is returning, so this join is short,
                // and a retry straight after it is not refused as a second shell.
                if answered {
                    let _joined = thread.join();
                }
                Err(error)
            }
        }
    }

    pub(crate) fn set_tray(&self, state: TrayState) -> Result<(), PlatformError> {
        self.ask("set_tray", |answer| Command::SetTray(state, answer))
    }

    pub(crate) fn register_hotkey(&self, chord: &str, id: u32) -> Result<(), PlatformError> {
        let chord = chord.to_owned();
        self.ask("register_hotkey", |answer| Command::RegisterHotkey { chord, id, answer })
    }

    /// Queues a command for the shell thread and waits for its answer. An error of the wait or
    /// of the wake does not take the command back: the thread may still do it later.
    fn ask(
        &self,
        call: &'static str,
        command: impl FnOnce(Answer) -> Command,
    ) -> Result<(), PlatformError> {
        let (answer, answered) = sync_channel(1);
        self.commands.try_send(command(answer)).map_err(|e| match e {
            TrySendError::Full(_) => {
                PlatformError::Refused { what: call, reason: "the shell thread is busy" }
            }
            TrySendError::Disconnected(_) => {
                PlatformError::Unavailable { what: "the shell thread" }
            }
        })?;
        window::post(self.window, Note::Wake)?;
        answered.recv_timeout(ANSWER_WITHIN).map_err(|e| match e {
            RecvTimeoutError::Timeout => PlatformError::DeadlineExceeded { call },
            RecvTimeoutError::Disconnected => {
                PlatformError::Unavailable { what: "the shell thread" }
            }
        })?
    }
}

impl Drop for ShellThread {
    fn drop(&mut self) {
        // The post fails when the window is gone, and then the thread has ended; or when the
        // thread's queue is full, and then the wait below gives up on it.
        let _posted = window::post(self.window, Note::Stop);
        // The thread drops its end of `done` as it ends. One that has not ended within the
        // deadline (held in a sink that blocks, say) is left behind rather than holding the
        // caller.
        let done = self.done.get_mut().unwrap_or_else(PoisonError::into_inner);
        if done.recv_timeout(ANSWER_WITHIN) == Err(RecvTimeoutError::Disconnected)
            && let Some(thread) = self.thread.take()
        {
            // A panic on the shell thread has been reported by the panic hook already.
            let _joined = thread.join();
        }
    }
}

/// What the shell thread keeps, reached from the window procedure and the menu handler,
/// which Windows calls with no argument of ours.
struct Shell {
    window: WindowRef,
    queue: Receiver<Command>,
    sink: Sink,
    clicks: Clicks,
    mute: Option<MuteHotkey>,
    doubt: Doubt,
    drawn: Option<Drawn>,
    /// A state not drawn yet: a change of the menu's items that waits for the open menu to
    /// close, or one the taskbar refused.
    pending: Option<TrayState>,
}

/// The mute hotkey as it is registered now.
struct MuteHotkey {
    /// The id Windows has it under, 1 or 2: a new chord takes the other one, so both can be
    /// registered at once.
    os_id: i32,
    presses: Presses,
}

/// The tray as it is drawn now.
struct Drawn {
    icon: TrayIcon,
    rows: Vec<Row>,
    state: TrayState,
}

enum Row {
    Plain(MenuItem),
    Check(CheckMenuItem),
}

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
    /// The registered chord, apart from [`SHELL`] so the Raw Input module can be told it while
    /// the shell is at work.
    static WATCHED: Cell<Option<Chord>> = const { Cell::new(None) };
}

/// The chord whose keys the Raw Input module may report: the registered hotkey's, if any.
pub(crate) fn watched_chord() -> Option<Chord> {
    WATCHED.get()
}

/// How the shell thread tells its starter whether it started.
struct Ready {
    ready: SyncSender<Result<WindowRef, PlatformError>>,
    /// Set by a starter that stopped waiting.
    abandoned: Arc<Mutex<bool>>,
}

impl Ready {
    /// Tells the starter, and says whether it still waits to hear.
    fn tell(&self, answer: Result<WindowRef, PlatformError>) -> bool {
        let gone = self.abandoned.lock().unwrap_or_else(PoisonError::into_inner);
        !*gone && self.ready.try_send(answer).is_ok()
    }
}

fn run(sink: Sink, queue: Receiver<Command>, ready: &Ready) {
    let made = window::create().and_then(|window| {
        raw_input::watch_mouse(window).inspect_err(|_| window::destroy(window)).map(|()| window)
    });
    let window = match made {
        Ok(window) => window,
        Err(error) => {
            // The thread ends either way, so whether the starter still waits does not matter.
            let _told = ready.tell(Err(error));
            return;
        }
    };
    MenuEvent::set_event_handler(Some(|event: MenuEvent| {
        guarded(|| on_menu(event.id.as_ref()));
    }));
    // A click on the icon opens the menu. Its events are handled here, because otherwise they
    // and the icon's move events would pile up in the crate's unbounded queue.
    TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
        if let TrayIconEvent::Click { .. } | TrayIconEvent::DoubleClick { .. } = event {
            guarded(on_icon_click);
        }
    }));
    let clicks = Clicks::default();
    SHELL.set(Some(Shell {
        window,
        queue,
        sink,
        clicks,
        mute: None,
        doubt: Doubt::default(),
        drawn: None,
        pending: None,
    }));
    // Nobody could stop this thread for a starter that gave up waiting, so it skips the loop
    // and ends.
    if ready.tell(Ok(window)) {
        window::run_loop();
    }
    // Every loop has unwound here, a menu's modal one included, so nothing of the tray
    // crate's is on the stack while its icon and menu are dropped.
    if let Some(mute) = SHELL.take().and_then(|shell| shell.mute) {
        crate::ffi::hotkey::unregister(window, mute.os_id);
        raw_input::unwatch_keyboard();
    }
    raw_input::unwatch_mouse();
    window::destroy(window);
}

/// Runs `work`, which Windows reached through a window procedure. No unwinding may cross
/// one, so a panic there would abort the whole core; it is stopped here instead, after the
/// panic hook has reported it.
fn guarded(work: impl FnOnce()) {
    let _ran = panic::catch_unwind(AssertUnwindSafe(work));
}

/// Called by the window procedure, on the shell thread.
pub(crate) fn on_seen(seen: Seen) {
    guarded(|| {
        SHELL.with(|cell| {
            // A sight that arrives while the shell is at work is dropped. A lost press or
            // click only counts as injected, and a modifier whose release is lost stops
            // counting as held by itself.
            let Ok(mut held) = cell.try_borrow_mut() else { return };
            let Some(shell) = held.as_mut() else { return };
            match seen {
                Seen::Edge { edge, at } => shell.edge(edge, at),
                Seen::Wake => shell.serve(),
                Seen::Redraw => shell.redraw(),
                Seen::Retry => shell.retry(),
            }
        });
    });
}

/// The shell's window, once the Raw Input that waits for it has been handled, and whether all of
/// it was. Input can reach the thread after a menu message the same click caused.
fn caught_up() -> Option<(WindowRef, bool)> {
    let window = SHELL.with(|cell| cell.try_borrow().ok()?.as_ref().map(|s| s.window))?;
    let all = window::drain_input(window);
    Some((window, all))
}

/// Called by the tray crate when the icon is clicked, just before it opens the menu.
fn on_icon_click() {
    if let Some((_window, all)) = caught_up() {
        SHELL.with(|cell| {
            if let Ok(mut held) = cell.try_borrow_mut()
                && let Some(shell) = held.as_mut()
            {
                if all {
                    shell.clicks.menu_opened();
                } else {
                    // The click that opens the menu may still wait, and read later it would pass
                    // for one in the menu.
                    shell.clicks.menu_closed();
                }
                window::start_retry(shell.window, MENU_LOOK_MS);
            }
        });
    }
}

/// Called by the tray crate when a menu item is chosen, on the shell thread.
fn on_menu(item: &str) {
    // Read before the drain, which makes its own messages the current ones.
    let at = window::message_time();
    let sent = window::handling_sent_message();
    let Some((window, _all)) = caught_up() else { return };
    let asked = SHELL.with(|cell| {
        let mut held = cell.try_borrow_mut().ok()?;
        let shell = held.as_mut()?;
        let input = shell.clicks.menu_click(item, at, sent)?;
        Some((shell.doubt.settle(input, at, window::now()), Arc::clone(&shell.sink)))
    });
    // The tray crate flips a check item's mark by itself on a click. The marks are drawn
    // again from the core's last word once that crate has finished with the click.
    let _posted = window::post(window, Note::Redraw);
    if let Some((input, sink)) = asked {
        sink(input);
    }
}

/// Called by the window procedure when a hotkey's message arrives, on the shell thread.
pub(crate) fn on_hotkey(os_id: i32) {
    guarded(|| {
        // Read before the drain, as for a menu command. Windows puts a hotkey's message ahead
        // of the rest of the queue, so the modifiers' Raw Input may still wait behind it.
        let at = window::message_time();
        let from_a_keyboard = window::from_a_keyboard();
        let Some((_window, all)) = caught_up() else { return };
        let asked = SHELL.with(|cell| {
            let mut held = cell.try_borrow_mut().ok()?;
            let shell = held.as_mut()?;
            // The id of a chord just given back, or one another process made up, asks nothing.
            let mute = shell.mute.as_ref().filter(|mute| mute.os_id == os_id)?;
            // With Raw Input still waiting, a modifier may have been let go unseen.
            let input = mute.presses.pressed(at, from_a_keyboard && all);
            Some((shell.doubt.settle(input, at, window::now()), Arc::clone(&shell.sink)))
        });
        if let Some((input, sink)) = asked {
            sink(input);
        }
    });
}

impl Shell {
    fn edge(&mut self, edge: Edge, at: u32) {
        match edge.what {
            What::Button => self.clicks.button_edge(edge.from_device, at),
            What::Modifier { place, down } => {
                if let Some(mute) = &mut self.mute {
                    mute.presses.modifier_edge(place, down, edge.from_device, at);
                }
            }
        }
    }

    fn serve(&mut self) {
        while let Ok(command) = self.queue.try_recv() {
            match command {
                Command::SetTray(state, answer) => {
                    // The caller may have passed its deadline; then nobody reads this.
                    let _told = answer.try_send(self.set_tray(state, true));
                }
                Command::RegisterHotkey { chord, id, answer } => {
                    let _told = answer.try_send(self.register_hotkey(&chord, id));
                }
            }
        }
    }

    fn register_hotkey(&mut self, chord: &str, id: u32) -> Result<(), PlatformError> {
        if id != MUTE_HOTKEY {
            return Err(PlatformError::Unavailable { what: "a hotkey other than mute" });
        }
        let chord = hotkey::chord(chord)?;
        if self.mute.as_ref().is_some_and(|mute| mute.presses.chord() == chord) {
            return Ok(());
        }
        // The new chord is registered before the old one is given back, so a refusal leaves
        // the user the hotkey they had.
        let os_id = self.mute.as_ref().map_or(1, |mute| 3 - mute.os_id);
        raw_input::watch_keyboard(self.window)?;
        crate::ffi::hotkey::register(self.window, os_id, chord).inspect_err(|_| {
            if self.mute.is_none() {
                raw_input::unwatch_keyboard();
            }
        })?;
        WATCHED.set(Some(chord));
        let mute = MuteHotkey { os_id, presses: Presses::new(chord) };
        if let Some(old) = self.mute.replace(mute) {
            crate::ffi::hotkey::unregister(self.window, old.os_id);
        }
        Ok(())
    }

    /// Draws `state`. With `anew`, an icon that is not there is made again; without it the
    /// drawing only waits for the taskbar's return, because the tray crate prints a line for each
    /// icon it removes that is not there, and the timer comes every second.
    fn set_tray(&mut self, state: TrayState, anew: bool) -> Result<(), PlatformError> {
        let menu_open = window::menu_open();
        if menu_open
            && let Some(drawn) = &self.drawn
            && !same_shape(&drawn.state.menu, &state.menu)
        {
            // A new menu would destroy the one the user has open, and the click they are
            // making would be lost. The change waits for the menu to close, and a later one
            // replaces it.
            self.pending = Some(state);
            window::start_retry(self.window, MENU_LOOK_MS);
            return Ok(());
        }
        let mut shown = self.drawn.as_mut().map_or(Ok(()), |drawn| drawn.update(&state));
        // Never while the menu is open: it belongs to the icon that would go.
        if self.drawn.is_none() || (shown.is_err() && anew && !menu_open) {
            shown = Drawn::new(&state).and_then(|drawn| self.drawn.insert(drawn).update(&state));
        }
        // A refused state is offered again until the taskbar takes it. Without that, an icon
        // that comes back with a restarted Explorer could show muted while the microphone is
        // on, until the next change.
        self.pending = shown.is_err().then(|| {
            window::start_retry(self.window, if menu_open { MENU_LOOK_MS } else { REFUSED_MS });
            state
        });
        shown
    }

    /// The timer fired: once the menu has closed, notes that and draws what waits.
    fn retry(&mut self) {
        if window::menu_open() {
            return;
        }
        window::stop_retry(self.window);
        self.clicks.menu_closed();
        if let Some(state) = self.pending.take() {
            // Its caller has had its answer. A refusal starts the timer again.
            let _drawn = self.set_tray(state, false);
        }
    }

    fn redraw(&self) {
        if let Some(drawn) = &self.drawn {
            drawn.mark();
        }
    }
}

impl Drawn {
    /// Makes the icon with its menu. The tray crate does not say whether the taskbar took it;
    /// [`Self::update`] does.
    fn new(state: &TrayState) -> Result<Self, PlatformError> {
        let (menu, rows) = build_menu(&state.menu)?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(&state.tooltip)
            .with_icon(icon(state.muted)?)
            .build()
            .map_err(|e| tray_error(&e))?;
        Ok(Self { icon, rows, state: state.clone() })
    }

    /// Draws `state`. The menu always follows; the icon and the tooltip are recorded as
    /// drawn only once the taskbar took them, so after a refusal (no taskbar yet, say) the
    /// next call tries them again. `Ok` means that the taskbar has the icon.
    fn update(&mut self, state: &TrayState) -> Result<(), PlatformError> {
        if !same_shape(&self.state.menu, &state.menu) {
            let (menu, rows) = build_menu(&state.menu)?;
            self.icon.set_menu(Some(Box::new(menu)));
            self.rows = rows;
        }
        self.state.menu.clone_from(&state.menu);
        self.mark();
        if self.state.muted != state.muted {
            self.icon.set_icon(Some(icon(state.muted)?)).map_err(|e| tray_error(&e))?;
            self.state.muted = state.muted;
        }
        // Written even when unchanged: this is what tells whether the icon is still there.
        self.icon.set_tooltip(Some(&state.tooltip)).map_err(|e| tray_error(&e))?;
        self.state.tooltip.clone_from(&state.tooltip);
        Ok(())
    }

    /// Writes the state's labels and check marks into the menu's rows, in place: a menu
    /// that is open keeps its items.
    fn mark(&self) {
        for (row, item) in self.rows.iter().zip(&self.state.menu) {
            match row {
                Row::Plain(plain) => plain.set_text(&item.label),
                Row::Check(check) => {
                    check.set_text(&item.label);
                    check.set_checked(item.checked.unwrap_or(false));
                }
            }
        }
    }
}

fn build_menu(items: &[TrayItem]) -> Result<(Menu, Vec<Row>), PlatformError> {
    let menu = Menu::new();
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let id = item.id.as_str();
        let row = if let Some(checked) = item.checked {
            let check = CheckMenuItem::with_id(id, &item.label, true, checked, None);
            menu.append(&check).map_err(|e| tray_error(&e))?;
            Row::Check(check)
        } else {
            let plain = MenuItem::with_id(id, &item.label, true, None);
            menu.append(&plain).map_err(|e| tray_error(&e))?;
            Row::Plain(plain)
        };
        rows.push(row);
    }
    Ok((menu, rows))
}

/// Whether two menus have the same items of the same kinds in the same order, so one can be
/// turned into the other by changing labels and check marks.
fn same_shape(drawn: &[TrayItem], wanted: &[TrayItem]) -> bool {
    drawn.len() == wanted.len()
        && drawn
            .iter()
            .zip(wanted)
            .all(|(a, b)| a.id == b.id && a.checked.is_some() == b.checked.is_some())
}

fn tray_error(error: &dyn fmt::Display) -> PlatformError {
    PlatformError::Invalid { what: "the tray", detail: error.to_string() }
}

fn icon(muted: bool) -> Result<Icon, PlatformError> {
    Icon::from_rgba(icon_pixels(muted), ICON_EDGE, ICON_EDGE).map_err(|e| tray_error(&e))
}

/// The icon as RGBA: a disc, red when muted as the HUD's microphone is (BUILD.md section 1),
/// light grey when listening. A placeholder until the HUD package brings the artwork.
fn icon_pixels(muted: bool) -> Vec<u8> {
    let colour: [u8; 4] = if muted { [0xD0, 0x30, 0x30, 0xFF] } else { [0xE0, 0xE0, 0xE0, 0xFF] };
    let edge = i64::from(ICON_EDGE);
    let mut pixels = Vec::new();
    for y in 0..edge {
        for x in 0..edge {
            // Distances from the centre in half pixels, so the centre sits between pixels.
            let (dx, dy) = (2 * x + 1 - edge, 2 * y + 1 - edge);
            let inside = dx * dx + dy * dy <= (edge - 4) * (edge - 4);
            pixels.extend_from_slice(if inside { &colour } else { &[0; 4] });
        }
    }
    pixels
}

#[cfg(test)]
mod tests;
