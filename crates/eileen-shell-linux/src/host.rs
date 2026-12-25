//! [`LinuxShell`]: `eileen-platform`'s `ShellHost` on Linux (BUILD.md section 3.4; docs/LINUX.md
//! section 4). It is thin: each method converts types and errors and calls this crate's client
//! for it on `eileen-dbus-linux`'s [`Bridge`], whose thread makes, uses and drops every
//! connection. No `ShellHost` method takes a `Deadline`, so each D-Bus call waits at most the
//! settings' deadline, `eileen-dbus-linux`'s [`DEFAULT_DEADLINE`] unless a caller sets another;
//! past it the call answers `PlatformError::DeadlineExceeded`, naming the call.
//!
//! - `toast`: [`Notifier::notify`] on the session bus. A notifier lives for one toast, made on
//!   the bridge's thread from the session connection of the moment, so it asks the server's
//!   capabilities for every toast, one call more than a kept notifier would make.
//! - `keep_awake`: [`LinuxPowerRequest::keep_awake`], logind's lock on the system bus and the
//!   desktop's hold on the session bus, as the next section says.
//! - `lock_workstation` and `session_locked`: [`SessionLock`] on the system bus.
//! - `set_run_at_sign_in`: [`set_run_at_sign_in`] in the settings' autostart folder, with std
//!   file I/O on the caller's thread; with no folder it is `Unavailable`.
//! - `register_hotkey` and `watch_input`'s dictation key: the `GlobalShortcuts` portal, through a
//!   holder task, as the section after next says.
//! - `set_tray`: the `tray` module's `StatusNotifierItem`, kept by a holder task, as the section
//!   after that says.
//! - `watch_input`'s physical activity: GNOME's idle monitor, through a follower task of each
//!   watch's own, as the section after the tray's says.
//!
//! # The power request
//!
//! A holder task on the bridge's thread takes the [`LinuxPowerRequest`] and keeps it. No deadline
//! cancels the task, since a call cut short could leave a hold that nothing ends, such as a GNOME
//! inhibitor whose cookie never came back: `keep_awake`'s one call starts it and waits for its
//! answer within the settings' deadline, and past it the bridge cancels only that wait. Once it
//! holds, the task answers with a channel and waits. When the `PowerRequest` drops, or at once
//! when the wait has already given up, it ends the holds with [`LinuxPowerRequest::release`].
//! The desktop's hold is taken on a session connection of the task's own
//! ([`Buses::unshared_session`]), as [`LinuxPowerRequest::keep_awake`] asks, which the task drops
//! on the bridge's thread once `release` has run: should `Uninhibit` or the portal's `Close`
//! fail, the desktop still ends its hold when that connection closes.
//!
//! The task connects the system bus and that session connection at once, within half the
//! deadline counted from the call's start, and gives the portal's answers half of what is then
//! left of it, which leaves the other half to the calls around the portal's wait, logind's
//! included. A bus not connected by the end of that first half is a holder that missed. Such a
//! bus is there and has hung, so it misses by `DeadlineExceeded` naming it, not as the absent
//! holder a bus that fails to connect is, and when nothing holds the call fails as
//! [`LinuxPowerRequest::keep_awake`] ranks the misses, never as `Unavailable`. So a bus that
//! accepts and never answers costs half the deadline, and logind's lock, or the desktop's hold,
//! the portal's included, still answers within it.
//!
//! Dropping the `PowerRequest` asks the task to release and waits at most [`RELEASE_WAIT`] for
//! it; past that, the task finishes on its own. Dropped on the bridge's thread, in a job or a
//! sink, it neither asks nor waits, since the bridge refuses a call made there: the task then
//! releases on its own once the release channel closes. The `PowerRequest` keeps a handle to the
//! bridge, so the hold outlives the [`LinuxShell`] that took it. When that handle is the bridge's
//! last, the bridge ends after the wait and drops the task with it: logind's descriptor and the
//! task's own session connection close, which ends both holds.
//!
//! # Hotkeys and the dictation key
//!
//! A second holder task on the bridge's thread keeps Eileen's shortcuts in a session of the
//! `GlobalShortcuts` portal ([`ShortcutsSession`](crate::ShortcutsSession)), on a session
//! connection of its own, whose first portal call registers the settings' desktop entry as the
//! app's ID. The first `register_hotkey` or `watch_input` starts it, and each call returns once
//! the holder has a session that will bind its shortcut: `Ok` means the desktop has the
//! request, not that the user has agreed.
//!
//! - The holder binds the whole set [`SETTLE`] after its last change: `hotkey-<id>` for each
//!   hotkey, and `dictation` once `watch_input` has asked, described as the settings'
//!   [`ShortcutNames`] say. A session takes one bind, so a set that changes once it has had
//!   one is bound again in a new session, after the bind under way is answered. The session
//!   before closes first, so the shortcuts it bound are off until the new bind is answered, for
//!   as long as its dialog waits. If the desktop refuses the changed set, the holder binds the
//!   set it had again in another session, which GNOME answers without a dialog, and the new
//!   shortcut waits for the next call, which shows the dialog again. A call made while the
//!   refused dialog waited is that next call: the whole set is bound once the refusal comes.
//! - A bind waits [`CONSENT_WAIT`] for the desktop's dialog, which GNOME leaves up past it: a
//!   late accept binds at the next call. Its answer, each change of the triggers that the
//!   portal's `ShortcutsChanged` brings later, as when the user changes one in the desktop's
//!   settings, and each hotkey's press reach the sink of [`LinuxShell::with_events`] as
//!   [`LinuxShellEvent`]s. The dictation key's press and release reach each `watch_input` sink as
//!   `DictationKey(Down)` and `DictationKey(Up)`, through the channel its `PhysicalActivity` comes
//!   through too ("Physical activity", below). Each press counts once, though GNOME repeats
//!   `Activated` while a key is held: the dictation key's edges as they change, and a hotkey's
//!   `Activated` when it was up or none came for it in the last [`PRESS_GAP`], since GNOME drops
//!   the `Deactivated` of a key let go after one of its chord's modifiers. A dictation key still
//!   down when its session ends is released then.
//! - `register_hotkey` never fails because another app owns the chord: the desktop resolves
//!   that in its dialog. A chord [`trigger_of_chord`] refuses is `Invalid`, before any call.
//!   Without the portal's `GlobalShortcuts`, as on Ubuntu 24.04's GNOME 46, both calls are
//!   `Unavailable`: docs/LINUX.md section 3's fallback there, GNOME custom shortcuts that run
//!   `eileen ctl`, is a follow-up.
//! - GNOME keeps the trigger the user chose for an ID over a changed chord, and shows its
//!   dialog only for shortcuts it has not stored.
//! - The holder follows the owner of the portal's name, `org.freedesktop.portal.Desktop`. A
//!   session lives in the portal's process, so when the name gets a new owner, as when the
//!   portal restarts, the holder opens a session there and binds again what the old one held
//!   or was binding, within [`CONSENT_WAIT`] as any bind; GNOME answers a set it has stored
//!   without a dialog. While no portal owns the name, the shortcuts are off: the sink hears
//!   `ShortcutsRefused` with `Unavailable`, a dictation key still down is released, and the
//!   holder waits for the first of three things, each of which opens a session at once: the
//!   name's next owner, a call, to bind the whole set with the call's shortcut, or the next of
//!   [`LinuxShellSettings::portal_retry_after`]. Opening lets the bus start the portal where it
//!   can, and for a portal that crashed nothing else may: its systemd unit has no `Restart=`. A
//!   call that still finds no portal is `Unavailable`, its shortcut not taken, and the holder
//!   waits on. Each new session registers the app again, the new portal's first call from the
//!   holder's connection, since the registry lives in the portal's process.
//! - A portal that leaves a new session unanswered, as one that dies in the middle of the call
//!   does, is the same as none, with `DeadlineExceeded` for the sink. One that dies in the bind is
//!   gone like any other, and the next session binds what it was asked.
//! - The opens are limited, so that Eileen does not crash a portal at fault again and again. After
//!   the last wait, which leaves one open more than there are waits, the holder opens none by
//!   itself, and none on a new owner either when that many opens met a portal; an open that found
//!   none does not count against the owner that comes in the end. A call still opens one, and the
//!   waits start over once a call's shortcut is taken or a session has lasted as long as the
//!   longest wait after its bind's answer. A session that ends sooner may have ended because of
//!   the bind, so it counts like one never bound. A portal that answers with a refusal ends the
//!   holder.
//! - It follows GNOME's and KDE's backend names too (`org.freedesktop.impl.portal.desktop`'s
//!   `gnome` and `kde`). The portal keeps a session whose backend restarted, dead, and tells no
//!   one, so when either name loses its owner, whether another takes it or none does, the
//!   holder releases a dictation key still down and closes the dead session, and binds again
//!   in a new session what the old one held or was binding, once per restart and within the
//!   same bounds. The sink hears the bind's answer, with no `ShortcutsRefused` before it. The
//!   new session's call lets the bus start a backend that has gone. A backend that goes again
//!   before the waits have started over may be dying of the bind, so the holder then waits as when
//!   the portal goes, within the same limits, and the sink hears `ShortcutsRefused`. When the new
//!   session's call finds no portal either, or one that dies in it, as when the portal goes with
//!   its backend, the sink hears `ShortcutsRefused` and the holder waits as when the portal alone
//!   goes, whichever of the two changes it heard first.
//! - The holder ends when the [`LinuxShell`] drops, which closes the session and the
//!   connection and ends each `watch_input`'s events, when the portal closes the session or
//!   refuses a new one, or when its first session cannot open, for whatever reason; the next
//!   call then starts a new holder.
//!
//! # The tray
//!
//! The first `set_tray` starts a holder task on the bridge's thread, which keeps the item and its
//! menu on a session connection of its own ([`Buses::unshared_session`]). The holder shows that
//! call's state before it registers the item with the watcher, so that a host's first read has
//! it, and registers whenever the watcher's name has an owner: at once, and again each time the
//! name gets a new one, as when the watcher restarts. Each later `set_tray` asks the holder to
//! show its state. The mute state picks [`TraySettings`]' icon, the tooltip fills the item's, and
//! the menu becomes the dbusmenu items. The answer is `Ok` while a watcher has the item, and
//! `Unavailable` while none does, as on GNOME without its `AppIndicator` extension; the item
//! stays on the bus and registers once a watcher comes.
//!
//! The holder registers beside its other work, so a call never waits for a registration in
//! turn: once its state is shown, it waits for a registration under way until half a second
//! after that registration started, when it counts as stalled, and never past half the settings'
//! deadline from the call's start; past either it answers `Unavailable` at once, the registration
//! going on, and a late answer stands. When the watcher answers with an error, there but saying
//! no, or does not answer within the connection's method timeout, the holder registers again
//! after [`TraySettings::retry_after`]'s next wait, by default 30 s, doubling up to 10 minutes; a
//! new owner of the name is asked at once and starts the waits over. One registration is under
//! way at most. Meanwhile the item is on the bus with each call's state, which no host shows,
//! and the calls answer `Unavailable`, as while there is no watcher. A menu item the
//! user chooses reaches the sink of [`LinuxShell::with_events`] as [`LinuxShellEvent::TrayChoice`],
//! with its `TrayItem::id`. When the shell drops, the holder ends and drops its connection, so
//! the item leaves the bus and the watcher forgets it. A holder whose connection closed has ended
//! too, and the next `set_tray` starts another, under a new name.
//!
//! # Physical activity
//!
//! Each `watch_input` the shortcuts holder takes starts a follower task on the bridge's thread,
//! on a session connection of its own ([`Buses::unshared_session`]), which takes
//! `PhysicalActivity` from GNOME's idle monitor: `org.gnome.Mutter.IdleMonitor`'s core monitor
//! at `/org/gnome/Mutter/IdleMonitor/Core`, which counts every input device. The call does not
//! wait for it. The follower follows the name's owner and the monitor's `WatchFired`, then adds a
//! user-active watch (`AddUserActiveWatch`), which Mutter fires once, at the next input event,
//! sending `WatchFired` to that connection alone.
//!
//! - Each firing of the watch the follower holds, sent by the name's owner, sends the sink one
//!   `PhysicalActivity`, and [`ACTIVITY_PAUSE`] (500 ms) later the follower adds the next watch:
//!   one added at once would fire again at nearly every event while the user moves the mouse. So
//!   the sink hears one at the first input after a stillness longer than the pause, then at most
//!   one per pause while the user keeps going, the last up to a pause before the last input.
//! - The `Subscription`'s drop ends the follower, which removes its watch (`RemoveWatch`). Its
//!   connection then closes, which ends any watch Mutter still keeps for it, as when the bridge
//!   ends first. A watch the shortcuts holder lets go ends, activity and all, as before.
//! - While nothing owns the name, as on KDE Plasma or weston, the dictation key works on and no
//!   activity comes; the follower logs why, once, and waits for the name's next owner. A new
//!   owner, as when GNOME Shell restarts or is replaced, gets a new watch at once.
//! - Every call is bounded by the connection's method timeout (5 s), the connect included. An
//!   owner that refuses a watch, or does not answer within it, is asked again [`ACTIVITY_PAUSE`]
//!   later, the wait doubling up to 4 s while it goes on failing, since the core reads no
//!   activity as an idle user. The follower logs each loss of its watch once, and says when one
//!   comes back.
//!
//! # Inputs
//!
//! [`LinuxShell::with_inputs`] turns the shell's events into the core's inputs on the bridge's
//! thread: a choice of the tray's [`MUTE_ITEM`] gives `SetMute(true)`, since any program can make
//! one, and a press of [`MUTE_HOTKEY`] gives a `MutePress` when it may unmute and `SetMute(true)`
//! otherwise. A `MutePress` names the mute that the tray showed, by the number the core gave it
//! ([`LinuxShell::set_tray_for`]), and the core unmutes only while that is still its mute: one the
//! tray had yet to show stays. Its own number is above every press before it, whichever session of
//! the portal's heard them, and above the last the core answered. No event approves or denies.
//! Only the portal's `Activated`, from the connection that answered the session's
//! `CreateSession`, is a press (BUILD.md section 2.9).
//! Every doubt leaves the microphone off, so a press unmutes only when:
//!
//! - the tray showed the core muted before it was made, and no press may have unmuted since without
//!   another muting after it. The tray shows a mute once the item has drawn it and a watcher has
//!   the item, as the tray's holder tells: not a mute still on its way, nor any with no watcher, or
//!   with one that has not taken the item. A root that does not follow the core has it show none;
//! - the portal's times say it is a new press made just now ([`LinuxShellEvent::Hotkey`]'s `made`),
//!   which the first of a session, a replay, one read over a second late, and one up to
//!   [`PRESS_GAP`] after the last, as a doubled press is, cannot show. Nor can one up to 2.5 s
//!   after the last whose release never came, which may be a held key's repeat: where GNOME drops
//!   the release each time, only a longer pause or a clean release lets a press unmute;
//! - it is not the first since a mute no press asked for, made before it or within a second after:
//!   the user may have meant to mute. Their next press may unmute, as `eileen-shell-win`'s
//!   `doubt.rs` has it. A mute that a new watcher shows again counts from then, but not after a
//!   press made while no tray showed it: that press asked for the mute, so the next may unmute.
//!
//! # Traps
//!
//! - `eileen-dbus-linux` bounds a connect, its handshake and `Hello` included, only by its
//!   method timeout, 5 s, past half the default deadline, and the task's own session connection
//!   costs one more connect per `keep_awake`. The task bounds both of its connects itself, from
//!   the call's start, not from the job's, and the portal's budget from what is left once they
//!   are done, not from their half: a system bus that hangs spends the whole half, which would
//!   leave the portal no time for its `Response` on a desktop without GNOME's session manager.
//! - `keep_awake` fails only when nothing holds. A holder that missed
//!   ([`LinuxPowerRequest::missed`]), such as the desktop's on a desktop with neither GNOME's
//!   session manager nor the portal, goes unreported: the trait's `PowerRequest` has no place
//!   for it, and nothing logs it yet.
//! - Dropped off the bridge's thread as the bridge's last handle, a `PowerRequest` joins that
//!   thread, as a [`Subscription`] does ([`Bridge::watch`]). The join first ends a sink under
//!   way, so a sink must not lock what the dropping thread holds.
//! - The events sink and each `watch_input` sink run on the bridge's thread: one that blocks
//!   stalls every call, and one that calls the shell is refused.
//! - A hotkey's press names no device, and injected input (libei through the `RemoteDesktop`
//!   portal, a uinput device) fires it as a keyboard does, so whatever drives the desktop's
//!   keyboard can unmute, and so can a program that takes the portal's name on the session bus or
//!   its backend's, which both let another take: the session it then answers is its own.
//!   Approve and deny stay voice only ([`LinuxShellEvent::Hotkey`]).
//! - A hotkey held on a desktop whose key repeat delay is longer than [`PRESS_GAP`] is a press
//!   again at its first repeat, and so is one whose first repeat reaches the holder that late:
//!   presses are timed when the holder reads `Activated`, not by the signal's own time, so a
//!   portal, bus daemon or sink slowed by load lengthens the gap as a longer delay would. A
//!   press within [`PRESS_GAP`] of the last `Activated` of one whose `Deactivated` GNOME dropped
//!   is none. So the mute hotkey's unmute rests on the signal's own time ("Inputs"), and a repeat
//!   taken for a press only ever mutes.
//! - `PhysicalActivity` may not come from a physical device. Mutter counts input from virtual
//!   devices as activity, the `RemoteDesktop` portal's and libei's among them, and passes over
//!   only Clutter's own synthetic events (mutter 46's `src/core/events.c`), so another app's
//!   remote session reaches the sink as the user's activity, and so would Eileen's own synthetic
//!   input once its desktop server sends any on Linux, which it does not yet.
//! - Without the portal's `GlobalShortcuts`, `watch_input` is `Unavailable`, so no activity
//!   comes either, though the idle monitor is there, as on Ubuntu 24.04's GNOME 46.
//! - While the holder opens a session, no call is answered: with a portal that is there and hangs
//!   that is two calls of the connection's method timeout (5 s) and the settings' deadline, so a
//!   call made meanwhile passes its own deadline. Its shortcut is not taken then, though the
//!   session may open after: the caller asks again, as the shell component does.
//! - A portal that closes the session ends the holder, and the next call starts one that binds
//!   that call's shortcut alone. The events sink hears `ShortcutsRefused` with an `Io` error, and
//!   `watch_input` nothing more.
//!   A portal that restarts while a bind's dialog is up leaves that dialog to GNOME Settings,
//!   which stores an accept there, and the new session's bind shows a dialog again for the
//!   shortcuts not stored yet.
//! - Of the backends, only GNOME's and KDE's are followed: a restart of another that serves
//!   `GlobalShortcuts`, such as Hyprland's, is not seen here. The portal names no session's
//!   backend, so a restart of either just before a session opens binds the set once more.
//! - A tray choice may not come from a person, as [`LinuxShellEvent::TrayChoice`] says: the mute
//!   item's mutes ("Inputs"), and any program on the session bus can make Eileen mute through it.
//! - A watcher that never answers keeps its registration under way for the holder connection's
//!   method timeout (5 s), and the next one waits for that to end. Past its first half second,
//!   the calls meanwhile answer `Unavailable` as soon as their state is shown, though a watcher
//!   that took the item before it stalled may already show it.
//!
//! [`DEFAULT_DEADLINE`]: eileen_dbus_linux::DEFAULT_DEADLINE

mod activity;
mod mute;
mod shortcuts;
mod tray;

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::{Toast, UserInput};
use eileen_contracts::hud::MuteMark;
use eileen_dbus_linux::{Bridge, Buses};
use eileen_platform::{
    Deadline, PlatformError, PowerRequest, ShellHost, ShellInputEvent, Subscription, TrayState,
    VirtualKey,
};
use eileen_stdx::clock::Clock;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use crate::{
    DbusError, LinuxPowerRequest, Notifier, NotifierSettings, SessionLock, TraySettings,
    set_run_at_sign_in, trigger_of_chord, trigger_of_key,
};
use mute::Unmuting;
use shortcuts::{ASKS, Ask, EDGES, EventSink, Holder, put};

pub use activity::ACTIVITY_PAUSE;
pub use mute::{MUTE_HOTKEY, MUTE_ITEM};
pub use shortcuts::{
    BoundHotkey, CONSENT_WAIT, LinuxShellEvent, PORTAL_RETRY_AFTER, PRESS_GAP, SETTLE, ShortcutId,
    ShortcutNames,
};

/// How long dropping a `PowerRequest` waits for its holds to end, at most. A desktop that answers
/// does so in milliseconds, and a drop should not stall its caller for a call's whole deadline;
/// past it, the holder task ends the holds on its own.
pub const RELEASE_WAIT: Duration = Duration::from_secs(1);

/// The reason the desktop and `systemd-inhibit --list` show beside "Eileen" while it keeps the
/// session awake, which `ShellHost::keep_awake` does for an armed run (BUILD.md section 4.8).
const KEEP_AWAKE_REASON: &str = "An armed run is in progress";

/// What the calls' errors name.
const TOAST: &str = "toast";
const KEEP_AWAKE: &str = "keep-awake request";
const RELEASE: &str = "keep-awake release";
const LOCK: &str = "workstation lock";
const LOCKED: &str = "session lock state";
const AUTOSTART: &str = "autostart folder";
const HOTKEY: &str = "global hotkey";
const TRAY: &str = "tray";
const INPUT: &str = "input watch";
/// The buses, as a holder's miss names one the holder task could not reach.
const SYSTEM_BUS: &str = "system bus";
const SESSION_BUS: &str = "session bus";

/// The detail of a keep-awake call whose holder task ended without answering: it panicked, or
/// the bridge stopped.
const HOLDER_GONE: &str = "the holder ended without answering";

/// What the holder task answers once the holds have ended: whether the desktop agreed.
type Released = oneshot::Sender<Result<(), DbusError>>;
/// The channel through which a `PowerRequest` asks its holder task to release.
type Release = oneshot::Sender<Released>;

/// What a [`LinuxShell`] needs besides its bridge, each given by the composition root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxShellSettings {
    /// How toasts name Eileen.
    pub notifier: NotifierSettings,
    /// The folder `set_run_at_sign_in` writes the entry in: [`crate::default_autostart_dir`] on
    /// a real session. `None`, as where there is no home folder, makes it `Unavailable`.
    pub autostart_dir: Option<PathBuf>,
    /// The autostart entry's desktop file ID, without `.desktop`, such as `eileen`.
    pub autostart_id: String,
    /// The program the entry starts: Eileen's own executable, an absolute path, checked when the
    /// entry is written.
    pub program: PathBuf,
    /// The arguments the entry gives `program`, each quoted on its own and checked when the entry
    /// is written: [`crate::SIGN_IN_ARGUMENTS`] for Eileen's own executable, since a bare
    /// `eileen` is a usage error.
    pub arguments: Vec<String>,
    /// How long each D-Bus call may take: `eileen_dbus_linux::DEFAULT_DEADLINE`, as for any trait
    /// method that takes none, unless a caller, such as a test, sets a shorter one.
    pub deadline: Deadline,
    /// What the desktop's dialog shows beside each of Eileen's shortcuts. The portal knows
    /// Eileen by `notifier`'s desktop entry, whose desktop file the portal's host registry asks
    /// for.
    pub shortcut_names: ShortcutNames,
    /// How long the shortcuts holder waits before each session it opens by itself while the
    /// portal is gone or leaves its calls unanswered, or it or a backend goes again soon after a
    /// bind (the module's doc, "Hotkeys and the dictation key"): [`PORTAL_RETRY_AFTER`], unless a
    /// caller, such as a test, gives others. After the last it opens none by itself; a call still
    /// opens one, and so does a new owner of the portal's name, unless one more open than there
    /// are waits has met a portal by then.
    pub portal_retry_after: Vec<Duration>,
    /// The tray's icons. The tray names Eileen by `notifier`'s desktop entry.
    pub tray: TraySettings,
}

/// `ShellHost` on Linux, over a [`Bridge`]; the module's doc says what each method uses.
pub struct LinuxShell {
    bridge: Bridge,
    settings: LinuxShellSettings,
    /// The shortcuts holder's asks, once a call has started one.
    shortcuts: Mutex<Option<mpsc::Sender<Ask>>>,
    /// The tray holder's asks, once `set_tray` has started one.
    tray: Mutex<Option<mpsc::Sender<tray::Ask>>>,
    /// Where the shell's own events go; with none, they are dropped.
    events: Option<EventSink>,
    /// Where the inputs [`Unmuting`] makes of those events go; with none, none are made.
    inputs: Option<Arc<dyn Fn(UserInput) + Send + Sync>>,
    /// What settles whether a press of the mute hotkey unmutes: both holders tell it their events,
    /// the tray's which mute the tray shows, and `set_tray` an unmute.
    unmuting: Arc<Mutex<Unmuting>>,
    /// What the hotkeys' presses are timed by; `eileen_stdx`'s system clock when `None`.
    clock: Option<Arc<dyn Clock>>,
    /// Who hears whether a tray shows the item ([`LinuxShell::with_tray_told`]), if anyone.
    tray_told: Option<tray::Told>,
}

impl fmt::Debug for LinuxShell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinuxShell")
            .field("bridge", &self.bridge)
            .field("settings", &self.settings)
            .field("events", &self.events)
            .field("inputs", &self.inputs.is_some())
            .finish_non_exhaustive()
    }
}

impl LinuxShell {
    /// A shell on `bridge`, a clone of the process's one bridge, as `settings` say. It calls
    /// nothing yet.
    #[must_use]
    pub fn new(bridge: Bridge, settings: LinuxShellSettings) -> Self {
        Self {
            bridge,
            settings,
            shortcuts: Mutex::new(None),
            tray: Mutex::new(None),
            events: None,
            inputs: None,
            unmuting: Arc::default(),
            clock: None,
            tray_told: None,
        }
    }

    /// The shell, with `sink` for what no `ShellHost` method returns: each hotkey's press, the
    /// desktop's answer to the shortcuts and the tray menu's choices ([`LinuxShellEvent`]). The
    /// sink runs on the bridge's thread, so it must not block, nor call the shell, which the
    /// bridge refuses there.
    #[must_use]
    pub fn with_events(mut self, sink: Arc<dyn Fn(LinuxShellEvent) + Send + Sync>) -> Self {
        self.events = Some(EventSink(sink));
        self
    }

    /// The shell, with `on_input` for what the user asks of the core through it: `SetMute(true)`
    /// for each choice of the tray's [`MUTE_ITEM`] and each press of [`MUTE_HOTKEY`], but
    /// `MutePress` for a press that may unmute the core, which the tray shows muted (the module's
    /// doc, "Inputs"), and never one that approves or denies. Each event reaches `on_input` before
    /// the sink of [`Self::with_events`] when the shell has both. It runs on the bridge's thread
    /// too, so it must not block, nor call the shell.
    #[must_use]
    pub fn with_inputs(mut self, on_input: Arc<dyn Fn(UserInput) + Send + Sync>) -> Self {
        self.inputs = Some(on_input);
        self
    }

    /// The shell, timing the hotkeys' presses ([`PRESS_GAP`]) by `clock`, because the clock is a
    /// port (`clippy.toml`): `eileen_stdx::clock::system()` unless a caller, such as a test with a
    /// `ManualClock`, gives another.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = Some(clock);
        self
    }

    /// The one sink the holders report to: each event reaches the inputs sink first, as the
    /// input [`Unmuting`] makes of it, if any, then the events sink. `None` with neither.
    fn sink(&self) -> Option<EventSink> {
        let Some(on_input) = self.inputs.clone() else { return self.events.clone() };
        let (events, unmuting, clock) =
            (self.events.clone(), Arc::clone(&self.unmuting), self.clock());
        Some(EventSink(Arc::new(move |event| {
            // Let go before the sink runs, which may take a lock of its own.
            let input = settling(&unmuting).settle(&event, clock.mono());
            if let Some(input) = input {
                on_input(input);
            }
            if let Some(EventSink(events)) = &events {
                events(event);
            }
        })))
    }

    /// What times the hotkeys' presses and the mutes.
    fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone().unwrap_or_else(|| Arc::new(*eileen_stdx::clock::system()))
    }

    /// The shortcuts holder's asks, and, when there is no holder yet or the last has ended, a
    /// new one to start on them.
    fn holder(&self) -> (mpsc::Sender<Ask>, Option<Holder>) {
        let mut held = self.shortcuts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(asks) = held.as_ref().filter(|asks| !asks.is_closed()) {
            return (asks.clone(), None);
        }
        let (asks, taken) = mpsc::channel(ASKS);
        *held = Some(asks.clone());
        drop(held);
        let LinuxShellSettings { notifier, deadline, portal_retry_after, .. } = &self.settings;
        let entry = &notifier.desktop_entry;
        let app_id = entry.strip_suffix(".desktop").unwrap_or(entry).to_owned();
        let (sink, deadline, clock) = (self.sink(), *deadline, self.clock());
        let retry_after = portal_retry_after.clone();
        (asks, Some(Holder { asks: taken, deadline, retry_after, app_id, sink, clock }))
    }

    /// As [`ShellHost::set_tray`], for the core's mute that `mark` numbers: a press of the mute
    /// hotkey made once the tray shows `state` muted names that mute (the module's doc, "Inputs").
    /// `set_tray` alone gives no number, so no press unmutes what it shows.
    ///
    /// # Errors
    ///
    /// As `set_tray`'s: `Unavailable` while no watcher has the item.
    pub fn set_tray_for(&self, state: TrayState, mark: MuteMark) -> Result<(), PlatformError> {
        settling(&self.unmuting).answered(mark.answers);
        self.draw(state, Some(mark.epoch))
    }

    /// Shows `state` through the tray holder, with the core's number for its mute, if one came.
    fn draw(&self, state: TrayState, epoch: Option<u64>) -> Result<(), PlatformError> {
        if !state.muted {
            settling(&self.unmuting).shown(None, self.clock().mono());
        }
        let mute = epoch.filter(|_epoch| state.muted);
        // The call starts here, on the caller's thread, as `keep_awake`'s does.
        let by = tray::answer_by(Instant::now(), self.settings.deadline);
        let (asks, holder) = self.tray();
        self.bridge.call(TRAY, self.settings.deadline, move |buses| {
            tray::show(buses, asks, holder, (state, mute), by)
        })
    }

    /// Whether a tray holder is there: its item is on the bus, or a call is about to put it there.
    pub(crate) fn holds_tray(&self) -> bool {
        let held = self.tray.lock().unwrap_or_else(PoisonError::into_inner);
        held.as_ref().is_some_and(|asks| !asks.is_closed())
    }

    /// The tray holder's asks, and, when there is no holder yet or the last has ended, a new one
    /// to start on them.
    fn tray(&self) -> (mpsc::Sender<tray::Ask>, Option<tray::Holder>) {
        let mut held = self.tray.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(asks) = held.as_ref().filter(|asks| !asks.is_closed()) {
            return (asks.clone(), None);
        }
        let (asks, taken) = mpsc::channel(tray::ASKS);
        *held = Some(asks.clone());
        drop(held);
        let LinuxShellSettings { notifier, tray: settings, .. } = &self.settings;
        let (id, settings) = (notifier.desktop_entry.clone(), settings.clone());
        let (unmuting, clock) = (Arc::clone(&self.unmuting), self.clock());
        let shown = move |mute| settling(&unmuting).shown(mute, clock.mono());
        let shown = tray::Shown(Box::new(shown));
        let (told, sink) = (self.tray_told.clone(), self.sink());
        (asks, Some(tray::Holder { asks: taken, id, settings, shown, told, sink }))
    }
}

impl ShellHost for LinuxShell {
    /// A global shortcut from the `GlobalShortcuts` portal, through the shortcuts holder; the
    /// module's doc says how. `Ok` once the desktop has the request: it never fails because
    /// another app owns the chord, and the user may still refuse it, or choose another trigger.
    fn register_hotkey(&self, chord: &str, id: u32) -> Result<(), PlatformError> {
        let trigger = trigger_of_chord(chord)?;
        let shortcut = self.settings.shortcut_names.shortcut(ShortcutId::Hotkey(id), Some(trigger));
        let (asks, holder) = self.holder();
        self.bridge.call(HOTKEY, self.settings.deadline, move |buses| async move {
            put(buses, asks, holder, shortcut, None).await.map_err(unavailable(HOTKEY))
        })
    }

    /// Shows `state` as Eileen's `StatusNotifierItem`, through the tray holder; the module's doc
    /// says how. `Unavailable` while no watcher has the item. The mute hotkey takes an unmute from
    /// this call at once, and a mute from the holder alone, once the tray shows it, whatever the
    /// answer here, and only one that [`LinuxShell::set_tray_for`] numbered (the module's doc,
    /// "Inputs").
    fn set_tray(&self, state: TrayState) -> Result<(), PlatformError> {
        self.draw(state, None)
    }

    /// [`Notifier::notify`] on the session bus. The notification's id is dropped: no trait
    /// method withdraws a toast.
    fn toast(&self, toast: &Toast) -> Result<(), PlatformError> {
        let toast = toast.clone();
        let settings = self.settings.notifier.clone();
        self.bridge.call(TOAST, self.settings.deadline, move |buses| async move {
            let session = buses.session().await?;
            Notifier::new(&session, &settings).notify(&toast).await?;
            Ok(())
        })
    }

    /// The dictation key's press and release, from the `GlobalShortcuts` portal's `dictation`
    /// shortcut, offered with `dictation_key`'s trigger, through the shortcuts holder, and
    /// `PhysicalActivity` from GNOME's idle monitor, through a follower task of the watch's own;
    /// the module's doc says how. Without the portal's `GlobalShortcuts` it is `Unavailable`, and
    /// without the idle monitor it reports the dictation key alone.
    fn watch_input(
        &self,
        dictation_key: VirtualKey,
        sink: Box<dyn Fn(ShellInputEvent) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        let trigger = trigger_of_key(dictation_key);
        let shortcut = self.settings.shortcut_names.shortcut(ShortcutId::Dictation, trigger);
        let (asks, holder) = self.holder();
        let open = move |buses: Buses| async move {
            let (input, events) = mpsc::channel(EDGES);
            let follower = input.downgrade();
            let asked = put(buses.clone(), asks, holder, shortcut, Some(input));
            asked.await.map_err(unavailable(INPUT))?;
            Ok(activity::follow(buses, follower, events))
        };
        self.bridge.watch(INPUT, self.settings.deadline, open, sink)
    }

    /// [`set_run_at_sign_in`] with the settings' folder, ID, program and arguments.
    fn set_run_at_sign_in(&self, on: bool) -> Result<(), PlatformError> {
        let LinuxShellSettings { autostart_dir, autostart_id, program, arguments, .. } =
            &self.settings;
        let dir = autostart_dir.as_deref().ok_or(PlatformError::Unavailable { what: AUTOSTART })?;
        Ok(set_run_at_sign_in(dir, autostart_id, program, arguments, on)?)
    }

    /// [`LinuxPowerRequest::keep_awake`], held by a task on the bridge's thread until the
    /// returned request drops; the module's doc says how.
    fn keep_awake(&self) -> Result<PowerRequest, PlatformError> {
        // The call starts here, on the caller's thread: the holder's bounds count from now, not
        // from when the bridge's thread takes the job.
        let start = Instant::now();
        let deadline = self.settings.deadline;
        let job = move |buses| async move {
            let (answer, answered) = oneshot::channel();
            drop(tokio::task::spawn_local(hold(buses, start, deadline, answer)));
            // Cancelled, the job drops `answered`, which makes the holder release what it took.
            answered.await.unwrap_or_else(|_gone| {
                Err(PlatformError::Io { what: KEEP_AWAKE, detail: HOLDER_GONE.to_owned() })
            })
        };
        let release = self.bridge.call(KEEP_AWAKE, deadline, job)?;
        Ok(released_on_drop(self.bridge.clone(), release))
    }

    /// [`SessionLock::lock_workstation`] on the system bus.
    fn lock_workstation(&self) -> Result<(), PlatformError> {
        self.bridge.call(LOCK, self.settings.deadline, |buses| async move {
            Ok(SessionLock::new(&buses.system().await?).lock_workstation().await?)
        })
    }

    /// [`SessionLock::session_locked`] on the system bus.
    fn session_locked(&self) -> Result<bool, PlatformError> {
        self.bridge.call(LOCKED, self.settings.deadline, |buses| async move {
            Ok(SessionLock::new(&buses.system().await?).session_locked().await?)
        })
    }
}

/// The lock on `unmuting`, which nothing holds for longer than one event.
fn settling(unmuting: &Mutex<Unmuting>) -> MutexGuard<'_, Unmuting> {
    unmuting.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long the holder's connects may take, which `eileen-dbus-linux` bounds only by the method
/// timeout: half the call's deadline, counted from its start, so that a bus that never finishes
/// connecting is a missed holder and the call still answers in time with the other holder.
fn connect_budget(deadline: Deadline) -> Duration {
    deadline.budget() / 2
}

/// How long the portal's answers may take, which no method timeout bounds, in a call that ends
/// at `end` (`None` for never): half of what is left of the call once the connects are done, so
/// that a portal that never answers is a missed holder, and the other half leaves the calls
/// around the portal's wait, logind's included, time to answer within the deadline.
fn portal_budget(end: Option<Instant>) -> Duration {
    end.map_or(Duration::MAX, |end| end.saturating_duration_since(Instant::now()) / 2)
}

/// The holder task: takes the request on `buses` within `deadline`, counted from `start`, the
/// call's start, and answers with a channel to release it through. It releases the request once
/// asked through that channel, or once the channel or the wait for the answer is gone without
/// asking.
async fn hold(
    buses: Buses,
    start: Instant,
    deadline: Deadline,
    answer: oneshot::Sender<Result<Release, PlatformError>>,
) {
    // A bus not reached by `until` is a holder that `keep_awake` names as missed: absent when its
    // connect failed, late when the connect had not answered by then. The two connect at once,
    // so a bus that hangs costs no more than the bound. `None`, past what an instant holds, is no
    // bound. The session connection is the holder's own: the request keeps it, and it closes
    // here once `release` has run, or with the task when the bridge ends first, which ends the
    // desktop's hold even when `release` failed.
    let until = start.checked_add(connect_budget(deadline));
    let (system, session) = tokio::join!(
        within(until, SYSTEM_BUS, buses.system()),
        within(until, SESSION_BUS, buses.unshared_session()),
    );
    drop(buses);
    let portal = portal_budget(start.checked_add(deadline.budget()));
    let system = system.as_ref().map_err(Clone::clone);
    let taken = LinuxPowerRequest::keep_awake(system, session, KEEP_AWAKE_REASON, portal).await;
    let request = match taken {
        Ok(request) => request,
        Err(error) => {
            let _ignored = answer.send(Err(error.into()));
            return;
        }
    };
    let (release, asked) = oneshot::channel();
    // `None` when the call or the `PowerRequest` went without asking: release at once.
    let released = if answer.send(Ok(release)).is_ok() { asked.await.ok() } else { None };
    let outcome = request.release().await;
    if let Some(released) = released {
        let _ignored = released.send(outcome);
    }
}

/// What `connect` answers by `until` (`None` for no bound), its errors naming `bus` as
/// [`LinuxPowerRequest::keep_awake`] takes them: [`DbusError::Unavailable`] when it fails, as for
/// a bus that is not there, and [`DbusError::DeadlineExceeded`] when it has not answered by
/// then, or its own bound, the connection's method timeout, passed first, as for a bus that is
/// there and has hung. A connect cut short drops here, on the bridge's thread and inside its
/// runtime, which closes its socket.
async fn within<T>(
    until: Option<Instant>,
    bus: &'static str,
    connect: impl Future<Output = Result<T, DbusError>>,
) -> Result<T, DbusError> {
    let late = || DbusError::DeadlineExceeded { call: bus };
    let connected = match until {
        Some(until) => tokio::time::timeout_at(until, connect).await.map_err(|_late| late())?,
        None => connect.await,
    };
    connected.map_err(|failed| match failed {
        DbusError::DeadlineExceeded { .. } => late(),
        DbusError::Unavailable { .. }
        | DbusError::Refused { .. }
        | DbusError::NotFound { .. }
        | DbusError::Invalid { .. }
        | DbusError::Io { .. } => DbusError::Unavailable { what: bus },
    })
}

/// The `PowerRequest` of a hold. Dropped, it asks the holder task to release through `release`
/// and waits at most [`RELEASE_WAIT`] for the holds to end; it keeps `bridge` until then.
fn released_on_drop(bridge: Bridge, release: Release) -> PowerRequest {
    PowerRequest::new(move || {
        // Nothing to tell the dropping thread: past the wait, the holds end without it.
        let _ignored = bridge.call(RELEASE, Deadline::after(RELEASE_WAIT), |_buses| async move {
            let (released, outcome) = oneshot::channel();
            // A holder that is gone has released already.
            let _ignored = release.send(released);
            let _ignored = outcome.await;
            Ok(())
        });
    })
}

/// What a shortcut call to `what` answers for `error`: `Unavailable` naming the call for a
/// desktop without the portal or its `GlobalShortcuts`, else the error's platform twin.
fn unavailable(what: &'static str) -> impl Fn(DbusError) -> PlatformError {
    move |error| {
        if matches!(error, DbusError::Unavailable { .. } | DbusError::NotFound { .. }) {
            PlatformError::Unavailable { what }
        } else {
            error.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Ready;

    use super::{SESSION_BUS, within};
    use crate::DbusError;

    /// A connect that has failed with `error`.
    fn failed(error: DbusError) -> Ready<Result<(), DbusError>> {
        std::future::ready(Err(error))
    }

    #[tokio::test]
    async fn a_connect_past_its_own_bound_is_late_and_any_other_failure_absent() {
        let own_bound = DbusError::DeadlineExceeded { call: "the session bus" };
        assert_eq!(
            within(None, SESSION_BUS, failed(own_bound)).await,
            Err(DbusError::DeadlineExceeded { call: SESSION_BUS }),
            "the connection's method timeout passed before the holder's bound: there and hung"
        );
        for error in [
            DbusError::Unavailable { what: "the session bus" },
            DbusError::Io { what: "the session bus", detail: "handshake failed".to_owned() },
        ] {
            assert_eq!(
                within(None, SESSION_BUS, failed(error.clone())).await,
                Err(DbusError::Unavailable { what: SESSION_BUS }),
                "{error}: not there"
            );
        }
    }
}
