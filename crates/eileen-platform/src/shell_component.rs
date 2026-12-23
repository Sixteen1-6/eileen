//! The shell component's rules (BUILD.md sections 2.4, 2.9 and 3.3.15) over any [`ShellHost`]:
//! what the core is asked, what the tray says, what is asked again, and how the shell ends. An
//! operating system's crate brings the host, the thread and the log ([`ShellParts`]) and keeps
//! nothing to decide, so every rule here is compiled and tested on every OS.
//!
//! - **Threads.** A host's call may block, so a thread of the component's own opens the host,
//!   makes every call and drops it. The component's task only hands that thread the latest
//!   mute and the toasts, never waiting. What the user asks reaches the core straight from the
//!   thread that heard it; one the core's full queue refuses waits for the component's thread,
//!   and so for a call of the host's that is under way.
//! - **Mute and unmute.** The host has already decided whether a device made a press or a click:
//!   `ToggleMute` when one did, `SetMute(true)` when nothing vouches for it. A toggle goes on only
//!   at a mute the core told of, that the tray has shown for [`REACTION`]; any other press goes on
//!   as `SetMute(true)`. A press made to mute can come after another mute, a spoken one say, and a
//!   toggle would then open the microphone. Each change of the core's mute is numbered, a drawing
//!   carries the number of the mute it was made for, and the second starts only when the host
//!   answers that it drew that very mute: a drawing refused, late past the host's deadline, or
//!   made for a mute the core has since undone starts none, so a press the host hears late
//!   because it was drawing is still in time. A press tells nothing of what the user saw, not
//!   even their own: they may press twice at a tray that never showed the first. Once the core
//!   takes a toggle, no press toggles until a snapshot changes the mute, or a keep passes with
//!   none, and a drawing after that has shown the mute for [`REACTION`]: a mute from elsewhere
//!   can come between, held and merged with the answer by the driver, and a second toggle would
//!   undo it unseen. A snapshot that leaves the mute as it was answers nothing, since a toggle
//!   always changes the core's mute: it may have been made before the core read the press, or
//!   merged the answer with another mute. The keep, which draws the tray in any case, rests on the
//!   core reading its queue well within [`KEEP_EVERY`]. A drawing refused,
//!   or a host found [`GONE`], forgets what the tray showed, even a mute the user knew. The test
//!   of every order of mutes, drawings, pauses, presses, mutes from elsewhere, snapshots made
//!   before the core read a press, and a queue that fills and empties holds the rule, against the
//!   core's own mute too. The price: a user who
//!   says "mute" and within the second presses to unmute stays muted, and so does every press
//!   while the tray cannot show the mute; the hotkey then only mutes, until a drawing works, and
//!   the log says so ([`Way::MutesOnly`]). One press more is the smaller mistake; the other is a
//!   microphone that is on while they believe it is off.
//! - **Presses that wait.** A core whose input queue is full gets the press again every
//!   [`OFFER_AGAIN`], judged again each time: a mute that changed while it waited makes it
//!   `SetMute(true)`. Presses that wait together become one mute: the user pressed twice without
//!   seeing an answer, and stopping the microphone is the reading that is always safe.
//! - **The tray's truth.** The tray shows the mute of the core's last `Hud` snapshot and nothing
//!   of its own: a click moves nothing until the core answers, and a core that starts again is
//!   followed from its first snapshot. Until one arrives the tooltip says Eileen is starting. The
//!   menu has the mute item alone, and the tooltip names the chord only while it is registered.
//! - **Keeping them alive.** Neither the hotkey nor the tray stops the other or the run. Every
//!   [`KEEP_EVERY`] a host that did not open is opened again, a refused hotkey is asked for again
//!   and the tray is drawn again, refused or not: a PC too busy at sign-in, a chord another app
//!   gives back and an icon the taskbar lost unnoticed all mend by themselves. A hotkey that was
//!   registered is not asked for twice, since a host may refuse a chord it already has. News does
//!   not put this off: an effect the core made a pause after the first since the last keep, by
//!   the core's own stamp, brings it, so it comes within three pauses however busy the core is.
//!   A host that ended by itself says so when the tray is next drawn ([`GONE`]): it is dropped,
//!   with its hotkey, and another is opened at once, unless this one was opened at the last keep
//!   or since: then the next keep opens it, so a host that keeps ending is opened once a pause.
//! - **Bounds.** One waiting press, one mute, [`TOASTS_MAX`] toasts; a toast past them, or with no
//!   host to show it, is dropped.
//! - **The end.** The host is dropped, and the thread joined, before the component's future ends.
//!   A future dropped unfinished stops the thread too. Once told to stop, the thread begins no
//!   other call of the host's, but one under way ends first. How long that and the host's drop may
//!   take is the host's to bound, and the runtime aborts the future after its own
//!   (`Limits::stop_within`).
//!
//! Prior art, read for this design:
//!
//! - Handy (`src-tauri/src/tray.rs`, da0efb5e) keeps one desired snapshot, lets one applier
//!   draw the difference and records it as drawn only once the call worked. Taken; it offers a
//!   failed drawing again only with the next change, and here a pause does.
//! - `EarTrumpet` (`UI/Helpers/ShellNotifyIcon.cs`, 3e76d912) adds the icon again when changing it
//!   fails, and draws once more 5 s after the taskbar returns. Its `HotkeyManager.cs` ignores
//!   what `RegisterHotKey` answers.
//! - `PowerToys` (`src/runner/tray_icon.cpp` and `centralized_hotkeys.cpp`, 6cd20357) remembers
//!   whether the icon was added and tries again on a window message Explorer's start happens to
//!   send; a refused hotkey is logged once and never tried again.
//! - Espanso (`espanso-ui/src/win32/native.cpp`, 67c06647) adds the icon on `TaskbarCreated` and
//!   drops the answer.

use std::collections::VecDeque;
use std::fmt;
use std::future::{Future, poll_fn};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_contracts::core_io::{Effect, EffectFamily, Input, Toast, UserInput};
use eileen_contracts::hud::MicState;
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};

use crate::{PlatformError, ShellHost, TrayItem, TrayState};

/// How long a press the core's full queue refused waits before it is offered again.
pub const OFFER_AGAIN: Duration = Duration::from_millis(20);
/// How often the tray, and a host or a hotkey that was refused, are asked for again while nothing
/// changes.
pub const KEEP_EVERY: Duration = Duration::from_secs(30);
/// The least time the tray says a mute before a press unmutes: until then the user may still be
/// answering a microphone that was on.
pub const REACTION: Duration = Duration::from_secs(1);
/// The most toasts that wait for the thread.
pub const TOASTS_MAX: usize = 16;
/// What a host answers to every call once it has ended by itself. It is then dropped, and another
/// is opened at once, or at the next keep when it was opened at the last keep or since.
pub const GONE: PlatformError = PlatformError::Unavailable { what: "the shell thread" };

/// What the component claims.
const CLAIMS: &[EffectFamily] = &[EffectFamily::Notify, EffectFamily::Hud];
/// The component's name.
const NAME: &str = "shell";
/// The name of the thread that makes the host's calls.
const THREAD: &str = "eileen-shell-run";
/// What the mute item says; its check mark says whether it is so.
const MUTE_LABEL: &str = "Mute microphone";
/// Why there is no hotkey when the settings name no chord.
const UNBOUND: PlatformError = PlatformError::Unavailable { what: "a chord for mute" };

/// Takes what the user asked of the shell, on whichever thread heard it. It never blocks.
pub type AskSink = Box<dyn Fn(UserInput) + Send + Sync>;
/// Opens the host, on the component's own thread; called again only after a refusal, or once the
/// host it opened answered [`GONE`] and is dropped.
pub type OpenShell<H> = Box<dyn FnMut(AskSink) -> Result<H, PlatformError> + Send>;
/// What a thread of the component does.
pub type ThreadWork = Box<dyn FnOnce() + Send>;
/// Starts a named thread: `eileen_stdx::thread::spawn_named`, which this crate may not call
/// itself (BUILD.md section 3.1).
pub type SpawnThread = fn(&'static str, ThreadWork) -> io::Result<JoinHandle<()>>;
/// Writes a [`ShellReport`] to the log.
pub type Report = Arc<dyn Fn(ShellReport) + Send + Sync>;

/// What an operating system's crate brings to its shell component.
pub struct ShellParts<H> {
    /// Opens the host.
    pub open: OpenShell<H>,
    /// Starts the component's thread.
    pub spawn: SpawnThread,
    /// Writes the log.
    pub report: Report,
    /// How the user mutes.
    pub mute: MuteControls,
}

impl<H> fmt::Debug for ShellParts<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShellParts").field("mute", &self.mute).finish_non_exhaustive()
    }
}

/// How the user mutes and unmutes through the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MuteControls {
    /// The hotkey's chord, the settings' `hotkeys.mute`; `None` leaves it unbound.
    pub chord: Option<String>,
    /// The id the host takes for the mute hotkey.
    pub hotkey: u32,
    /// The id the host takes for the tray's mute item.
    pub item: &'static str,
}

/// What the log should say about the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellReport {
    /// The shell did not start, told again only for another reason or after a start that worked:
    /// until it does, the run has no tray and no mute hotkey.
    NotStarted(PlatformError),
    /// The ways to mute and unmute besides speech, at start and after each change.
    Mutes(Mutes),
    /// A toast could not be shown; told again only after one could.
    NoToasts(PlatformError),
}

/// The ways the user has to mute and unmute besides speech. No input carries them to the core,
/// so only the log knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutes {
    /// The mute hotkey.
    pub hotkey: Way,
    /// The tray's mute item.
    pub tray: Way,
}

/// One way to mute and unmute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// It mutes and unmutes.
    Ready,
    /// The hotkey is registered, but the tray is missing: a press undoes only a mute the tray
    /// has shown, a refused drawing forgets the one it showed, so until a drawing works every
    /// press mutes.
    MutesOnly,
    /// It does not, and why.
    Missing(PlatformError),
}

impl From<Result<(), PlatformError>> for Way {
    fn from(answer: Result<(), PlatformError>) -> Self {
        answer.map_or_else(Self::Missing, |()| Self::Ready)
    }
}

impl fmt::Display for Way {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => f.write_str("ready"),
            Self::MutesOnly => f.write_str("it mutes, and unmutes once the tray shows the mute"),
            Self::Missing(why) => why.fmt(f),
        }
    }
}

/// The shell component over the host `parts` opens. It starts nothing until the runtime
/// starts it, and never ends the run: without a host it takes its effects and drops them.
#[must_use]
pub fn component<H: ShellHost + 'static>(parts: ShellParts<H>) -> Box<dyn Component> {
    Box::new(Shell { parts })
}

struct Shell<H> {
    parts: ShellParts<H>,
}

impl<H: ShellHost + 'static> Component for Shell<H> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        CLAIMS
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(run(self.parts, ctx))
    }
}

/// Hands the thread the effects until shutdown or the source's close, then waits for it to end.
async fn run<H: ShellHost + 'static>(
    parts: ShellParts<H>,
    ctx: ComponentCtx,
) -> Result<(), ComponentError> {
    let ComponentCtx { inputs, mut effects, shutdown, .. } = ctx;
    let desk = Arc::new(Desk::new(inputs));
    let stopping = StopOnDrop(Arc::clone(&desk));
    let thread = start_thread(parts, &desk);
    let mut stop = shutdown.wait();
    loop {
        let mut next = effects.recv();
        let effect = poll_fn(|cx| match stop.as_mut().poll(cx) {
            Poll::Ready(()) => Poll::Ready(None),
            Poll::Pending => next.as_mut().poll(cx),
        });
        let Some(effect) = effect.await else { break };
        desk.take(effect);
    }
    drop(stopping);
    poll_fn(|cx| desk.poll_ended(cx)).await;
    // It has said it is ending, so this is short. A panic on it was reported by the panic hook.
    let _joined = thread.map(JoinHandle::join);
    Ok(())
}

/// Starts the thread that opens the host, keeps it and drops it.
fn start_thread<H: ShellHost + 'static>(
    parts: ShellParts<H>,
    desk: &Arc<Desk>,
) -> Option<JoinHandle<()>> {
    let (spawn, report) = (parts.spawn, Arc::clone(&parts.report));
    let ended = EndOnDrop(Arc::clone(desk));
    let work = move || {
        // Dropped last, after the host, or with the closure when no thread takes it.
        let ended = ended;
        let mut keeper = Keeper::new(parts, Arc::clone(&ended.0));
        while let Some(work) = ended.0.next() {
            keeper.act(work);
        }
    };
    spawn(THREAD, Box::new(work))
        .inspect_err(|error| report(ShellReport::NotStarted(PlatformError::io(THREAD, error))))
        .ok()
}

/// What passes between the component's task, its thread and the host's own threads.
struct Desk {
    inputs: Box<dyn InputSink>,
    state: Mutex<State>,
    changed: Condvar,
}

/// Held only for moments: no call of the host's is made under it.
#[derive(Default)]
struct State {
    /// A press the core's queue has not taken yet.
    waiting: Option<UserInput>,
    /// The mute of the core's last snapshot; `None` before the first.
    muted: Option<bool>,
    /// Raised at each change of `muted`, so that a drawing tells which mute it showed.
    mute_seq: u64,
    /// What the user can know of the mute.
    notice: Notice,
    toasts: VecDeque<Toast>,
    /// The mute or the toasts changed since the thread last looked.
    news: bool,
    /// What is missing, and the tray, have been asked for since the last pause ended.
    kept: bool,
    /// When the core made the first effect since then, by its stamp.
    news_since: Option<MonoTime>,
    phase: Phase,
    /// Wakes the component's task when its thread ends.
    waker: Option<Waker>,
}

/// What the user can know of the mute.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Notice {
    /// The tray has not shown it, as far as the host answered.
    #[default]
    Unshown,
    /// The host said it drew it; after [`REACTION`] the user knows.
    Shown,
    /// They know: the tray showed this mute for [`REACTION`].
    Known,
    /// A toggle went to the core, and no snapshot has changed the mute since, nor has a keep
    /// passed. The mute they saw is about to change, and another may come between unheard, so no
    /// drawing shows anything until then.
    Asked,
}

/// Where the component's thread is.
#[derive(Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Running,
    /// Told to stop.
    Stopping,
    /// Done with the host, or never had one.
    Ended,
}

/// What the thread has to do now.
struct Work {
    muted: Option<bool>,
    mute_seq: u64,
    toasts: VecDeque<Toast>,
    /// Whether to ask for what is missing, and for the tray, though nothing changed.
    keep: bool,
}

impl State {
    /// What there is to do, if anything.
    fn work(&mut self) -> Option<Work> {
        let (news, kept) = (self.news, self.kept);
        (self.news, self.kept) = (false, true);
        if !kept {
            self.news_since = None;
        }
        (news || !kept).then(|| Work {
            muted: self.muted,
            mute_seq: self.mute_seq,
            toasts: std::mem::take(&mut self.toasts),
            keep: !kept,
        })
    }

    /// Whether a press may go on as a toggle now: at a mute the core told of, that the tray has
    /// shown for [`REACTION`].
    const fn may_toggle(&self) -> bool {
        matches!((self.muted, self.notice), (Some(true), Notice::Known))
    }

    /// Whether the tray shows a mute the user may not know of yet.
    const fn unseen(&self) -> bool {
        matches!((self.muted, self.notice), (Some(true), Notice::Shown))
    }

    /// An effect the core made at `made` puts the keep off by no more than [`KEEP_EVERY`] from
    /// the first since the last. A stamp from before it is a core that started again.
    fn made(&mut self, made: MonoTime) {
        match self.news_since {
            Some(since) if since <= made => {
                if Duration::from_nanos(made.0 - since.0) >= KEEP_EVERY {
                    self.kept = false;
                }
            }
            Some(_) | None => self.news_since = Some(made),
        }
    }

    /// How long the thread waits when there is nothing to do.
    const fn pause(&self) -> Duration {
        if self.waiting.is_some() {
            OFFER_AGAIN
        } else if self.unseen() {
            REACTION
        } else {
            KEEP_EVERY
        }
    }
}

impl Desk {
    fn new(inputs: Box<dyn InputSink>) -> Self {
        Self { inputs, state: Mutex::default(), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the user asked, from the thread that heard it. Only a press at a mute the core has
    /// told of, and the tray has shown for [`REACTION`], may go on as a toggle. A press tells
    /// nothing of what the user saw.
    fn ask(&self, asked: UserInput) {
        let mut state = self.lock();
        let may_toggle = state.waiting.is_none() && state.may_toggle();
        self.offer(&mut state, if may_toggle { asked } else { UserInput::SetMute(true) });
        drop(state);
        self.changed.notify_one();
    }

    /// Offers the core `input`, which waits when the queue is full. Under the lock, so that two
    /// presses keep their order. Once the core takes a toggle, every press only mutes until the
    /// core's answer has been shown for [`REACTION`].
    fn offer(&self, state: &mut State, input: UserInput) {
        let body = Input::User(input.clone());
        // The driver stamps it.
        let envelope =
            Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx: TraceCtx::default(), body };
        let taken = self.inputs.send(envelope).is_ok();
        if taken && input == UserInput::ToggleMute {
            state.notice = Notice::Asked;
        }
        state.waiting = (!taken).then_some(input);
    }

    /// An effect from the core. The runtime routes only the families in [`CLAIMS`].
    fn take(&self, effect: Envelope<Effect>) {
        let mut state = self.lock();
        state.made(effect.mono);
        if let Effect::Hud(hud) = effect.body {
            let muted = hud.mic == MicState::Muted;
            // Only a change answers a toggle, which always changes the core's mute: a snapshot
            // that leaves it as it was may have been made before the core read the press.
            if state.muted != Some(muted) {
                state.mute_seq += 1;
                (state.muted, state.notice, state.news) = (Some(muted), Notice::Unshown, true);
            }
        } else if let Effect::Notify(toast) = effect.body
            && state.toasts.len() < TOASTS_MAX
        {
            state.toasts.push_back(toast);
            state.news = true;
        }
        drop(state);
        self.changed.notify_one();
    }

    /// The tray shows the mute numbered `drawn` now, as the host answered, or nothing it can
    /// vouch for: a drawing was refused, and the icon may be gone. From here the user may see
    /// that mute, but no other: not one the core undid while the tray drew it, nor a later one,
    /// which waits for its own drawing, nor one a toggle is changing.
    fn drew(&self, drawn: Option<u64>) {
        let mut state = self.lock();
        let shown = drawn == Some(state.mute_seq) && state.muted == Some(true);
        state.notice = match state.notice {
            Notice::Asked => Notice::Asked,
            Notice::Unshown | Notice::Shown | Notice::Known if !shown => Notice::Unshown,
            Notice::Unshown => Notice::Shown,
            notice @ (Notice::Shown | Notice::Known) => notice,
        };
    }

    /// Asks the thread for a keep now, as for a host dropped after it answered [`GONE`].
    fn keep_now(&self) {
        self.lock().kept = false;
    }

    fn running(&self) -> bool {
        self.lock().phase == Phase::Running
    }

    /// The thread's next work, once there is some; `None` when the component stops.
    fn next(&self) -> Option<Work> {
        loop {
            let mut state = self.lock();
            if state.phase != Phase::Running {
                return None;
            }
            let work = state.work();
            if work.is_some() {
                return work;
            }
            self.wait(state);
        }
    }

    /// Waits for something to do, or for the pause to end. A wake that brings nothing, such as
    /// a snapshot with the same mute, does not start the pause again.
    fn wait(&self, state: MutexGuard<'_, State>) {
        let pause = state.pause();
        let idle = |state: &mut State| {
            state.phase == Phase::Running && !state.news && state.pause() == pause
        };
        let (mut state, waited) = self
            .changed
            .wait_timeout_while(state, pause, idle)
            .unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            self.lapse(&mut state);
        }
    }

    /// A pause ended with nothing new in it. A press that waited is judged again: the mute it
    /// was made for may have changed since, and a toggle would then open the microphone.
    fn lapse(&self, state: &mut State) {
        match state.waiting.take() {
            Some(input) if state.may_toggle() => self.offer(state, input),
            Some(_) => self.offer(state, UserInput::SetMute(true)),
            None if state.unseen() => state.notice = Notice::Known,
            None => {
                // A keep with no change since a toggle: the core read it long since, and another
                // mute merged with its answer. The keep draws it, and that drawing counts.
                if state.notice == Notice::Asked {
                    state.notice = Notice::Unshown;
                }
                state.kept = false;
            }
        }
    }

    fn poll_ended(&self, cx: &Context<'_>) -> Poll<()> {
        let mut state = self.lock();
        if state.phase == Phase::Ended {
            return Poll::Ready(());
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Tells the thread to stop, however the component's future goes.
struct StopOnDrop(Arc<Desk>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        if state.phase == Phase::Running {
            state.phase = Phase::Stopping;
        }
        drop(state);
        self.0.changed.notify_one();
    }
}

/// Tells the component that its thread is done with the host, by returning or by a panic.
struct EndOnDrop(Arc<Desk>);

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.phase = Phase::Ended;
        let waker = state.waker.take();
        drop(state);
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// Keeps the host, its hotkey and its tray as they should be, on the component's thread.
struct Keeper<H> {
    parts: ShellParts<H>,
    desk: Arc<Desk>,
    host: Option<H>,
    /// Why the host did not open, as last told.
    unopened: Option<PlatformError>,
    hotkey: Way,
    /// The host was opened at the last keep or since, so one that ends waits for the next keep.
    fresh: bool,
    /// What the tray shows, and for which mute, once the host took it.
    drawn: Option<(u64, TrayState)>,
    /// What was last told.
    told: Option<Mutes>,
    toasts: Way,
}

impl<H: ShellHost> Keeper<H> {
    const fn new(parts: ShellParts<H>, desk: Arc<Desk>) -> Self {
        Self {
            parts,
            desk,
            host: None,
            unopened: None,
            hotkey: Way::Missing(UNBOUND),
            fresh: false,
            drawn: None,
            told: None,
            toasts: Way::Ready,
        }
    }

    /// Does `work`. Each call of the host's may block, so none begins once the component stops.
    fn act(&mut self, work: Work) {
        if work.keep {
            self.fresh = self.host.is_none();
            if self.fresh {
                self.open();
            }
        }
        let Some(host) = self.host.as_ref().filter(|_| self.desk.running()) else { return };
        if work.keep
            && self.hotkey != Way::Ready
            && let Some(chord) = &self.parts.mute.chord
        {
            self.hotkey = host.register_hotkey(chord, self.parts.mute.hotkey).into();
        }
        let wanted = (work.mute_seq, self.tray(work.muted));
        let mut gone = false;
        if (work.keep || self.drawn.as_ref() != Some(&wanted)) && self.desk.running() {
            let shown = Way::from(host.set_tray(wanted.1.clone()));
            gone = shown == Way::Missing(GONE);
            if gone && self.hotkey == Way::Ready {
                self.hotkey = shown.clone();
            }
            self.drawn = (shown == Way::Ready).then_some(wanted);
            let hotkey = if self.hotkey == Way::Ready && shown != Way::Ready {
                Way::MutesOnly
            } else {
                self.hotkey.clone()
            };
            let ways = Mutes { hotkey, tray: shown };
            if self.told.as_ref() != Some(&ways) {
                (self.parts.report)(ShellReport::Mutes(ways.clone()));
                self.told = Some(ways);
            }
        }
        self.desk.drew(self.drawn.as_ref().map(|(mute_seq, _)| *mute_seq));
        if gone {
            self.host = None;
            if !self.fresh {
                self.desk.keep_now();
            }
            return;
        }
        for toast in work.toasts.into_iter().take_while(|_| self.desk.running()) {
            let shown = Way::from(host.toast(&toast));
            if let Way::Missing(why) = &shown
                && self.toasts == Way::Ready
            {
                (self.parts.report)(ShellReport::NoToasts(why.clone()));
            }
            self.toasts = shown;
        }
    }

    fn open(&mut self) {
        let desk = Arc::clone(&self.desk);
        match (self.parts.open)(Box::new(move |asked| desk.ask(asked))) {
            Ok(host) => (self.host, self.unopened) = (Some(host), None),
            Err(why) if self.unopened.as_ref() == Some(&why) => {}
            Err(why) => {
                (self.parts.report)(ShellReport::NotStarted(why.clone()));
                self.unopened = Some(why);
            }
        }
    }

    /// The tray for the core's `muted`.
    fn tray(&self, muted: Option<bool>) -> TrayState {
        let chord = self.parts.mute.chord.as_ref().filter(|_| self.hotkey == Way::Ready);
        let (now, press) = match muted {
            None => ("Eileen is starting", None),
            Some(false) => ("Eileen: not muted", chord.map(|chord| format!(" ({chord} mutes)"))),
            Some(true) => ("Eileen: muted", chord.map(|chord| format!(" ({chord} unmutes)"))),
        };
        let muted = muted.unwrap_or(false);
        let item = TrayItem {
            id: self.parts.mute.item.to_owned(),
            label: MUTE_LABEL.to_owned(),
            checked: Some(muted),
        };
        let tooltip = format!("{now}{}", press.unwrap_or_default());
        TrayState { muted, tooltip, menu: vec![item] }
    }
}

#[cfg(test)]
mod tests;
