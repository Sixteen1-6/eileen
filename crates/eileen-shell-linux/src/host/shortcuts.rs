//! The shortcuts holder behind `register_hotkey` and `watch_input`: one task on the bridge's
//! thread that keeps Eileen's shortcuts in a `GlobalShortcuts` portal session ([`super`]'s doc,
//! "Hotkeys and the dictation key"), with what the settings name them by, and the shell's events,
//! the tray's choices among them.

mod retries;

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::KeyEdge;
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_dbus_linux::{Buses, Names, OwnerChange, OwnerChanges, owner_changes};
use eileen_platform::{Deadline, ShellInputEvent};
use eileen_stdx::clock::Clock;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use zbus::Connection;
use zbus::names::UniqueName;

use crate::shortcuts::{BACKEND_NAMESPACE, BACKENDS, PORTAL};
use crate::{BoundShortcut, DbusError, Shortcut, ShortcutEvent, ShortcutEvents, ShortcutsSession};

/// How long the set waits after a change for the next one before it is bound, so that the
/// calls Eileen makes as it starts bind together, in one dialog.
pub const SETTLE: Duration = Duration::from_millis(100);

/// How long a bind waits for the desktop's answer, since GNOME's dialog has no timeout of its
/// own; past it the request is closed and the bind is refused. GNOME leaves the dialog up all
/// the same: an accept that comes later is stored but binds nothing, and the next call that
/// binds the shortcut, or Eileen's next start, gets it without a dialog.
pub const CONSENT_WAIT: Duration = Duration::from_secs(300);

/// How long a hotkey's `Activated` signals pause before the next is a new press, though no
/// `Deactivated` came between: GNOME sends none for a key let go after one of its chord's
/// modifiers. GNOME repeats `Activated` while a key is held, by default every 30 ms after a
/// 500 ms delay (`org.gnome.desktop.peripherals.keyboard`), so a held key stays one press.
pub const PRESS_GAP: Duration = Duration::from_millis(600);

use retries::Retries;

pub use retries::PORTAL_RETRY_AFTER;

/// How many asks wait for the holder, at most.
pub(super) const ASKS: usize = 8;
/// How many input events, the dictation key's edges and the activity beside them, wait for a
/// listener, at most: one that falls this far behind is dropped.
pub(super) const EDGES: usize = 32;

/// The ID the desktop keeps the dictation key's trigger under, and the prefix of each hotkey's.
const DICTATION: &str = "dictation";
const HOTKEY: &str = "hotkey-";
/// What the holder's own errors name.
const HOLDER: &str = "GlobalShortcuts holder";
const SESSION: &str = "GlobalShortcuts session";
/// Why the holder ended when the portal closed its session, the shell dropped, or the holder's
/// connection closed.
const CLOSED: &str = "the portal closed it";
const SHELL_GONE: &str = "the shell is gone";
const CONNECTION_GONE: &str = "its connection closed";

/// What the shell reports beyond `ShellHost`'s answers, to the sink of
/// [`LinuxShell::with_events`](super::LinuxShell::with_events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinuxShellEvent {
    /// The hotkey `register_hotkey` was given this ID for went down: once for each press. An
    /// `Activated` is a press when the hotkey was up, or when none came for it in the last
    /// [`PRESS_GAP`], since GNOME repeats it while the key is held and sends no `Deactivated`
    /// for a key let go after one of its chord's modifiers.
    ///
    /// A press names no device. The portal does not say whether a keyboard sent the chord
    /// (xdg-desktop-portal-gnome drops the device gnome-shell names), and input injected through
    /// libei, as the `RemoteDesktop` portal hands it to Eileen's desktop server or any app the
    /// user granted it, fires the shortcut too. So a press cannot meet the rule that the approve,
    /// deny and unmute hotkeys count only when a keyboard sent them (BUILD.md sections 2.5 and
    /// 2.9, and `UserInput`'s doc in `eileen-contracts`). The shell itself maps a press of
    /// [`MUTE_HOTKEY`](super::MUTE_HOTKEY) to `SetMute(true)` alone, as the owner's Windows rule
    /// lets a press nothing vouches for mute ([`mute_input`](super::mute_input)), and a root must
    /// not map one to `Approve`, `Deny` or an unmuting `SetMute` or `ToggleMute` until the owner
    /// decides how Linux meets it.
    Hotkey(u32),
    /// The shortcuts the desktop binds, each with its trigger: a bind's answer, and again the
    /// whole list each time the portal's `ShortcutsChanged` changes it, as when the user changes
    /// a trigger in the desktop's settings. The latest replaces any before.
    ShortcutsBound(Vec<BoundHotkey>),
    /// The desktop bound none: the user dismissed its dialog or the portal refused, both of
    /// which GNOME answers with 2 ("refused or cancelled"), no answer came within
    /// [`CONSENT_WAIT`], a new session could not open, or the portal left the bus
    /// (`Unavailable`) or a new session's calls unanswered (`DeadlineExceeded`), after either of
    /// which the holder binds the set again once a portal answers. A changed set is bound in a new
    /// session once the one before has closed, so the shortcuts bound before are off while its
    /// dialog waits. Once the desktop refuses the changed set, the holder binds the set it had
    /// again, which GNOME answers from what it stored, without a dialog, and the new shortcut
    /// waits for the next call. When a call came while the refused dialog waited, the holder
    /// binds the whole set instead, with its dialog, as it does for a call after the refusal.
    ShortcutsRefused(DbusError),
    /// The user chose the tray menu's item with this `TrayItem::id` (dbusmenu's `clicked`).
    ///
    /// Nothing says that a person chose it. Any program on the session bus may send the menu the
    /// same event, and the item cannot tell a device's click from it, so a choice cannot meet the
    /// rule that the shell emits `Approve`, `Deny` and an unmuting `SetMute` or `ToggleMute` from
    /// the tray only when the click came from a device (BUILD.md section 3.3, beside
    /// `UserInput`). The shell itself maps a choice of [`MUTE_ITEM`](super::MUTE_ITEM) to
    /// `SetMute(true)` alone ([`mute_input`](super::mute_input)), and a root must not map one to
    /// them until the owner decides how Linux meets it.
    TrayChoice(String),
}

/// One of Eileen's shortcuts, as the desktop bound it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundHotkey {
    /// Which one.
    pub id: ShortcutId,
    /// How to trigger it, in the desktop's words, such as GNOME's "Press Ctrl+Alt+M"; empty when
    /// it has none yet.
    pub trigger: Untrusted<String>,
}

/// Which of Eileen's shortcuts a bound one is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShortcutId {
    /// The hotkey `register_hotkey` was given this ID for: the portal's `hotkey-<id>`.
    Hotkey(u32),
    /// The dictation key of `watch_input`: the portal's `dictation`.
    Dictation,
}

impl ShortcutId {
    /// The shortcut a portal ID names; `None` for one Eileen does not bind.
    fn of(id: &str) -> Option<Self> {
        if id == DICTATION {
            return Some(Self::Dictation);
        }
        id.strip_prefix(HOTKEY)?.parse().ok().map(Self::Hotkey)
    }
}

/// What the desktop's dialog shows beside each of Eileen's shortcuts: `ShellHost` gives a
/// chord and an ID, and no description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutNames {
    /// Each hotkey's description, by its `register_hotkey` ID; one not listed is `Eileen
    /// shortcut 7` for the ID 7.
    pub hotkeys: BTreeMap<u32, String>,
    /// The dictation key's: "Hold to dictate" by default.
    pub dictation: String,
}

impl Default for ShortcutNames {
    fn default() -> Self {
        Self { hotkeys: BTreeMap::new(), dictation: "Hold to dictate".to_owned() }
    }
}

impl ShortcutNames {
    /// The shortcut `id` stands for, under the ID the portal knows it by, offered with `trigger`.
    pub(super) fn shortcut(&self, id: ShortcutId, trigger: Option<String>) -> Shortcut {
        let (id, description) = match id {
            ShortcutId::Hotkey(n) => {
                let named = self.hotkeys.get(&n).cloned();
                (format!("{HOTKEY}{n}"), named.unwrap_or_else(|| format!("Eileen shortcut {n}")))
            }
            ShortcutId::Dictation => (DICTATION.to_owned(), self.dictation.clone()),
        };
        Shortcut { id, description, trigger }
    }
}

/// The composition root's sink for [`LinuxShellEvent`]s, shown by its type alone.
#[derive(Clone)]
pub(super) struct EventSink(pub(super) Arc<dyn Fn(LinuxShellEvent) + Send + Sync>);

impl fmt::Debug for EventSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EventSink")
    }
}

/// What a shell call asks the holder: to bind `shortcut` with the rest of the set and, for the
/// dictation key, to send its edges to `edges`. `answer` is `Ok` once the holder has a session
/// that will bind it.
#[derive(Debug)]
pub(super) struct Ask {
    shortcut: Shortcut,
    edges: Option<mpsc::Sender<ShellInputEvent>>,
    answer: oneshot::Sender<Result<(), DbusError>>,
}

/// What a new holder takes from the shell that starts it.
pub(super) struct Holder {
    /// The asks, from every call while the holder lives.
    pub(super) asks: mpsc::Receiver<Ask>,
    /// The shell's deadline, which bounds connecting, and opening each session.
    pub(super) deadline: Deadline,
    /// How long it waits before each session it opens by itself ([`PORTAL_RETRY_AFTER`]).
    pub(super) retry_after: Vec<Duration>,
    /// The app ID the portal's host registry is given.
    pub(super) app_id: String,
    pub(super) sink: Option<EventSink>,
    /// What the hotkeys' presses are timed by ([`PRESS_GAP`]).
    pub(super) clock: Arc<dyn Clock>,
}

/// Asks the holder to bind `shortcut` and send its edges to `edges`, first starting the holder
/// on `buses` when `holder` is a new one, and waits for the answer.
pub(super) async fn put(
    buses: Buses,
    asks: mpsc::Sender<Ask>,
    holder: Option<Holder>,
    shortcut: Shortcut,
    edges: Option<mpsc::Sender<ShellInputEvent>>,
) -> Result<(), DbusError> {
    if let Some(holder) = holder {
        drop(tokio::task::spawn_local(hold(buses, holder)));
    }
    let gone = || DbusError::Io { what: HOLDER, detail: "it ended without answering".to_owned() };
    let (answer, answered) = oneshot::channel();
    asks.send(Ask { shortcut, edges, answer }).await.map_err(|_ended| gone())?;
    answered.await.unwrap_or_else(|_ended| Err(gone()))
}

/// The holder: on a session connection of its own, so that its close ends the session and the
/// registry's call is the connection's first, it follows the portal's name and its backends' and
/// opens a session and serves it, and a new one each time a set must be bound again, the name
/// has a new owner, or a backend loses its owner. The old one is closed first, when its portal
/// still owns the name, so that its grabs stand in no new one's way. While the portal is gone or
/// leaves its calls unanswered, it waits for the next, as [`Holding::without_portal`] says. It
/// ends when the shell's end of the asks drops, when the portal ends the session, when the
/// portal refuses a new one, or when the first cannot open, which every ask then waiting is
/// answered with; the next ask starts a new holder.
async fn hold(buses: Buses, holder: Holder) {
    let Holder { asks, deadline, retry_after, app_id, sink, clock } = holder;
    // A connect gives up on its own only at its method timeout, so the holder bounds its own by
    // the deadline, as the keep-awake holder does.
    let until = Instant::now().checked_add(deadline.budget());
    let conn = match super::within(until, super::SESSION_BUS, buses.unshared_session()).await {
        Ok(conn) => conn,
        Err(error) => return refuse(asks, &error),
    };
    drop(buses);
    // Followed before the first session opens, so that no new owner goes unseen.
    let owners = match owner_changes(&conn, Names::Name(PORTAL)).await {
        Ok(owners) => owners,
        Err(error) => return refuse(asks, &error),
    };
    let backends = match owner_changes(&conn, Names::Namespace(BACKEND_NAMESPACE)).await {
        Ok(backends) => backends,
        Err(error) => return refuse(asks, &error),
    };
    let (retries, wanted) = (Retries::new(retry_after), Wanted::default());
    let holding =
        Holding { conn, app_id, deadline, retries, asks, owners, backends, sink, clock, wanted };
    holding.run().await;
}

/// A started holder: its connection, the asks, the owner changes of the portal and its backends,
/// the sink, the clock, and the set.
struct Holding {
    conn: Connection,
    /// The app ID the portal's host registry is given.
    app_id: String,
    /// The shell's deadline, which bounds opening each session.
    deadline: Deadline,
    /// The opens since the desktop last answered a bind, and the waits between them.
    retries: Retries,
    asks: mpsc::Receiver<Ask>,
    /// The owner changes of the portal's name, from before the first session.
    owners: OwnerChanges,
    /// The owner changes of every backend's name, from before the first session: the portal
    /// keeps a session whose backend has gone, and tells no one (`crate::shortcuts`' Traps).
    backends: OwnerChanges,
    sink: Option<EventSink>,
    clock: Arc<dyn Clock>,
    wanted: Wanted,
}

/// A session the holder opened, or why it could not, with what it binds at once and the ask
/// whose call opened it, when one did.
struct Opening {
    opened: Result<(ShortcutsSession, ShortcutEvents), DbusError>,
    rebind: Option<Rebind>,
    ask: Option<Ask>,
}

impl Holding {
    /// Opens a session and serves it, then the next one, as [`hold`] says, until the holder
    /// ends.
    async fn run(mut self) {
        let mut next = Opening { opened: self.open().await, rebind: None, ask: None };
        loop {
            let Opening { opened, rebind, ask } = next;
            let (session, mut events) = match opened {
                Ok(opened) => opened,
                Err(error) => {
                    // The session before is gone, so the desktop now binds none of the set.
                    if rebind.is_some() {
                        self.report(LinuxShellEvent::ShortcutsRefused(error.clone()));
                    }
                    if let Some(ask) = ask {
                        let _ignored = ask.answer.send(Err(error.clone()));
                    }
                    return refuse(self.asks, &error);
                }
            };
            if let Some(ask) = ask {
                let _taken = self.wanted.take(ask);
            }
            let served = self.serve(&session, &mut events, rebind).await;
            drop(events);
            self.wanted.session_ended();
            next = match served {
                // After a backend's restart too: the portal keeps the dead session until closed.
                Ok(Next::Again(rebind)) => {
                    let _ignored = session.close().await;
                    match self.reopen(rebind).await {
                        Ok(next) => next,
                        Err(ended) => return refuse(self.asks, &ended),
                    }
                }
                // The session went with its portal: a `Close` would only reach the new one.
                Ok(Next::Moved(rebind)) => match self.reopen(rebind).await {
                    Ok(next) => next,
                    Err(ended) => return refuse(self.asks, &ended),
                },
                Ok(Next::Lost(rebind)) => {
                    let off = DbusError::Unavailable { what: SESSION };
                    self.report(LinuxShellEvent::ShortcutsRefused(off));
                    match self.without_portal(rebind).await {
                        Ok(next) => next,
                        Err(ended) => return refuse(self.asks, &ended),
                    }
                }
                Err(ended) => {
                    let _ignored = session.close().await;
                    return refuse(self.asks, &ended);
                }
            };
        }
    }

    /// A session on the holder's connection, whose portal's answer waits the shell's deadline,
    /// and its events, subscribed before any bind.
    async fn open(&self) -> Result<(ShortcutsSession, ShortcutEvents), DbusError> {
        let session =
            ShortcutsSession::open(&self.conn, &self.app_id, self.deadline.budget()).await?;
        let events = session.events().await?;
        Ok((session, events))
    }

    /// [`Self::open`] for a holder that has served a session, counted in its [`Retries`].
    async fn open_again(&mut self) -> Result<(ShortcutsSession, ShortcutEvents), DbusError> {
        let opened = self.open().await;
        self.retries.opened(!matches!(opened, Err(DbusError::Unavailable { .. })));
        opened
    }

    /// A new session at once, which binds `rebind`. When no portal answers ([`unanswered`]), as
    /// when the portal went at the same time as its backend and the holder heard the backend's
    /// change first, or went in the middle of the open, the sink hears that the shortcuts are
    /// off and the holder waits as after `Lost`; so neither which change it heard first nor when
    /// the portal went decides whether the holder ends. `Err` ends the holder.
    async fn reopen(&mut self, rebind: Option<Rebind>) -> Result<Opening, DbusError> {
        match self.open_again().await {
            Err(error) if unanswered(&error) => {
                if rebind.is_some() {
                    self.report(LinuxShellEvent::ShortcutsRefused(error));
                }
                self.without_portal(rebind).await
            }
            opened => Ok(Opening { opened, rebind, ask: None }),
        }
    }

    /// Passes `event` to the sink, if there is one.
    fn report(&self, event: LinuxShellEvent) {
        if let Some(EventSink(sink)) = &self.sink {
            sink(event);
        }
    }

    /// Waits, once the portal has gone or has left an open unanswered, for the first of: the
    /// next wait of its [`Retries`], the name's next owner, or an ask. Each opens a session at
    /// once, whose call lets the bus start the portal where it can, and the session binds
    /// `rebind`, or for an ask the whole set with the ask's shortcut. An open that no portal
    /// answers either has the holder wait on, the ask answered so and its shortcut not taken.
    /// The waits come to an end, and so do the opens on new owners once enough portals have
    /// died of them ([`Retries::welcomes_an_owner`]); an ask is always opened for. `Err` ends
    /// the holder.
    async fn without_portal(&mut self, rebind: Option<Rebind>) -> Result<Opening, DbusError> {
        let after = |wait: Option<Duration>| wait.and_then(|wait| Instant::now().checked_add(wait));
        let mut open_at = after(self.retries.wait());
        loop {
            let ask = tokio::select! {
                ask = self.asks.recv() => Some(ask.ok_or_else(|| ended(HOLDER, SHELL_GONE))?),
                change = self.owners.next() => {
                    let change = change.ok_or_else(|| ended(HOLDER, CONNECTION_GONE))?;
                    if !self.owned_since(change).await || !self.retries.welcomes_an_owner() {
                        continue;
                    }
                    None
                }
                // Passed over: no session is open, and the next opens on the backend of then.
                change = self.backends.next() => {
                    let _change = change.ok_or_else(|| ended(HOLDER, CONNECTION_GONE))?;
                    continue;
                }
                () = tokio::time::sleep_until(open_at.unwrap_or_else(Instant::now)),
                    if open_at.is_some() => None,
            };
            match self.open_again().await {
                Err(error) if unanswered(&error) => {
                    if let Some(ask) = ask {
                        let _ignored = ask.answer.send(Err(error));
                    }
                    open_at = after(self.retries.wait());
                }
                opened => {
                    let rebind = if ask.is_some() { Some(Rebind::Whole) } else { rebind };
                    return Ok(Opening { opened, rebind, ask });
                }
            }
        }
    }

    /// Whether the portal's name has an owner after `change` and every change queued behind it:
    /// an open takes seconds when no portal answers, and an owner that came and went meanwhile
    /// is none to open on.
    async fn owned_since(&mut self, change: OwnerChange) -> bool {
        let mut latest = change;
        loop {
            tokio::select! {
                biased;
                Some(change) = self.owners.next() => latest = change,
                () = std::future::ready(()) => return latest.new.is_some(),
            }
        }
    }

    /// Serves `session`: takes each ask in, binds the whole set [`SETTLE`] after the last ask
    /// that finds the session holding another, hands the session's events on, and follows the
    /// names of the portal and its backends; a session opened to bind again binds `first` at
    /// once, or the whole set once an ask taken before that bind settles. A session takes one
    /// bind, so a set that changes once it has had one, a changed set the desktop refuses, or a
    /// backend that loses its owner asks for a new session ([`Next::Again`]). So after a
    /// refusal any call binds again, and shows the dialog again, as one made while the refused
    /// dialog waited does. `Err` ends the holder, with what the asks still waiting are answered.
    async fn serve(
        &mut self,
        session: &ShortcutsSession,
        events: &mut ShortcutEvents,
        first: Option<Rebind>,
    ) -> Result<Next, DbusError> {
        let mut turn =
            Turn { bind_at: first.is_some().then(Instant::now), first, ..Turn::default() };
        let mut binding: Option<Binding> = None;
        let sink = self.sink.clone();
        let report = move |event: LinuxShellEvent| {
            if let Some(EventSink(sink)) = &sink {
                sink(event);
            }
        };
        loop {
            tokio::select! {
                ask = self.asks.recv() => {
                    let ask = ask.ok_or_else(|| ended(HOLDER, SHELL_GONE))?;
                    turn.take(&mut self.wanted, ask);
                }
                event = events.next() => self.wanted.hand_on(event, self.clock.mono(), &report)?,
                change = self.owners.next() => {
                    let change = change.ok_or_else(|| ended(HOLDER, CONNECTION_GONE))?;
                    if let Some(next) = turn.after(session.portal(), &change) {
                        return Ok(next);
                    }
                }
                change = self.backends.next() => {
                    let change = change.ok_or_else(|| ended(HOLDER, CONNECTION_GONE))?;
                    if let Some(next) = turn.after_backend(&change) {
                        return Ok(next);
                    }
                }
                () = tokio::time::sleep_until(turn.bind_at.unwrap_or_else(Instant::now)),
                    if turn.bind_at.is_some() && binding.is_none() =>
                {
                    if turn.had_bind {
                        return Ok(Next::Again(Some(Rebind::Whole)));
                    }
                    let list = turn.start(&self.wanted);
                    let session = session.clone();
                    binding = Some(Box::pin(async move {
                        let answer = session.bind(&list, CONSENT_WAIT).await;
                        (list, answer)
                    }));
                }
                (list, answer) = async {
                    match binding.as_mut() {
                        Some(bind) => bind.await,
                        None => std::future::pending().await,
                    }
                }, if binding.is_some() => {
                    binding = None;
                    if !answer.as_ref().is_err_and(unanswered) {
                        self.retries.answered();
                    }
                    if let Some(next) = turn.answered(&mut self.wanted, list, answer, &report) {
                        return Ok(next);
                    }
                }
            }
        }
    }
}

/// What a new session binds at once, when the holder opened it to bind again.
#[derive(Debug, Clone)]
enum Rebind {
    /// The whole set, as it then stands.
    Whole,
    /// This set: the one the desktop bound last, which the close of the session that held it
    /// unbound, or the one the session before held or was binding when its portal went.
    These(Vec<Shortcut>),
}

/// Why a session's service ended without ending the holder.
#[derive(Debug)]
enum Next {
    /// The session cannot bind what the holder wants, or went with its backend: once it is
    /// closed, a new session on the same portal binds this, when there is anything to bind.
    Again(Option<Rebind>),
    /// The portal's name has a new owner: the session went with the old one, and a new session
    /// there binds this, when the old one held or was binding anything.
    Moved(Option<Rebind>),
    /// The portal's name has no owner: the session went with it, and the next owner's session
    /// binds this.
    Lost(Option<Rebind>),
}

/// A bind under way: the set it sent, and the desktop's answer once the user has seen its
/// dialog.
type Binding =
    Pin<Box<dyn Future<Output = (Vec<Shortcut>, Result<Vec<BoundShortcut>, DbusError>)>>>;

/// Where one session's bind stands.
#[derive(Debug, Default)]
struct Turn {
    /// What the session binds at once, until its bind starts.
    first: Option<Rebind>,
    /// When the session binds, or asks for a new session once it has had its bind.
    bind_at: Option<Instant>,
    /// Whether this session has had its bind.
    had_bind: bool,
    /// What its bind sent, unless the desktop refused it.
    held: Option<Vec<Shortcut>>,
}

impl Turn {
    /// Takes `ask` into `wanted`. When that leaves a set other than the one the session's bind
    /// sent, the session binds the whole set [`SETTLE`] from now, not `first`'s, which lacks the
    /// ask's shortcut, or asks then for a new session once it has had its bind.
    fn take(&mut self, wanted: &mut Wanted, ask: Ask) {
        if wanted.take(ask) && self.held.as_ref() != Some(&wanted.whole()) {
            (self.first, self.bind_at) = (None, Instant::now().checked_add(SETTLE));
        }
    }

    /// Starts the session's one bind: answers what it sends, `first`'s set or else the whole of
    /// `wanted`.
    fn start(&mut self, wanted: &Wanted) -> Vec<Shortcut> {
        (self.bind_at, self.had_bind) = (None, true);
        let list = match self.first.take() {
            Some(Rebind::These(list)) => list,
            Some(Rebind::Whole) | None => wanted.whole(),
        };
        self.held = Some(list.clone());
        list
    }

    /// Takes the desktop's `answer` to the bind of `list`, reporting it; answers a new session
    /// that binds again the set the desktop bound last, once it refuses a changed set, since the
    /// session before, which held that set, is closed. A change asked while the dialog waited
    /// is owed a bind of the whole set instead, as a call after the refusal is, which `serve`
    /// gives it once the change settles.
    fn answered(
        &mut self,
        wanted: &mut Wanted,
        list: Vec<Shortcut>,
        answer: Result<Vec<BoundShortcut>, DbusError>,
        report: &impl Fn(LinuxShellEvent),
    ) -> Option<Next> {
        match answer {
            Ok(bound) => {
                let bound = hotkeys(bound);
                report(LinuxShellEvent::ShortcutsBound(bound.clone()));
                (wanted.bound, wanted.accepted) = (Some(bound), list);
                None
            }
            Err(error) => {
                self.held = None;
                report(LinuxShellEvent::ShortcutsRefused(error));
                let changed = !wanted.accepted.is_empty() && list != wanted.accepted;
                let again = changed && self.bind_at.is_none();
                again.then(|| Next::Again(Some(Rebind::These(wanted.accepted.clone()))))
            }
        }
    }

    /// What follows `change` of the portal's owner for a session that `portal` serves: `None`
    /// unless the change takes the name from that portal. The session opened on the name's
    /// owner of the time, and a unique name is never given twice, so every change after it
    /// starts from `portal`, and one that does not is from before the session opened.
    fn after(&self, portal: &UniqueName<'_>, change: &OwnerChange) -> Option<Next> {
        match (&change.old, &change.new) {
            (Some(old), _) if old.as_str() != portal.as_str() => None,
            (Some(_), Some(_)) => Some(Next::Moved(self.rebind())),
            (Some(_), None) => Some(Next::Lost(self.rebind())),
            (None, _) => None,
        }
    }

    /// What follows `change` of a backend's owner: a new session, once a backend of `BACKENDS`
    /// loses the owner it had, whether another took the name or none did. In the second case
    /// the new session's call lets the bus start the backend again, which nothing else does:
    /// GNOME's systemd unit has no `Restart=`. A restart takes the name from an owner once, so
    /// it binds again once, and the name's next owner ends nothing. The portal names no
    /// session's backend, so a change from before the session opened counts too, once.
    fn after_backend(&self, change: &OwnerChange) -> Option<Next> {
        let followed = BACKENDS.contains(&change.name.as_str());
        (followed && change.old.is_some()).then(|| Next::Again(self.rebind()))
    }

    /// What a session that follows this one binds: this one's `first` set, the whole set when a
    /// change waits, or else what its bind sent, unless the desktop refused it.
    fn rebind(&self) -> Option<Rebind> {
        let waiting = self.bind_at.map(|_at| Rebind::Whole);
        let first = self.first.clone().or(waiting);
        first.or_else(|| self.held.clone().map(Rebind::These))
    }
}

/// The set the holder binds, kept across its sessions, where the dictation key's edges go, and
/// which of Eileen's shortcuts are down in the session.
#[derive(Debug, Default)]
struct Wanted {
    /// The shortcuts, by their portal IDs.
    shortcuts: BTreeMap<String, Shortcut>,
    /// One sender for each `watch_input` that is still subscribed, or ended since the last ask
    /// or edge, each of which lets the ended ones go.
    listeners: Vec<mpsc::Sender<ShellInputEvent>>,
    /// Whether the dictation key went down in this session and has not come up.
    dictation_down: bool,
    /// The hotkeys that went down in this session and have not come up, each with the time of
    /// its latest `Activated`.
    hotkeys_down: BTreeMap<u32, MonoTime>,
    /// The set the desktop bound last, which a refused change of it binds again.
    accepted: Vec<Shortcut>,
    /// What the desktop has bound in this session, each with its trigger, as the sink last
    /// heard it; `None` until the session's bind is answered.
    bound: Option<Vec<BoundHotkey>>,
}

impl Wanted {
    /// Takes `ask` in and answers it, once the listeners whose watch has ended are let go; says
    /// whether it was taken. A caller that has stopped waiting was answered `DeadlineExceeded`
    /// by the bridge, so its ask is passed over.
    fn take(&mut self, ask: Ask) -> bool {
        self.listeners.retain(|listener| !listener.is_closed());
        let Ask { shortcut, edges, answer } = ask;
        if answer.send(Ok(())).is_err() {
            return false;
        }
        self.listeners.extend(edges);
        self.shortcuts.insert(shortcut.id.clone(), shortcut);
        true
    }

    /// The whole set, in the order of its IDs.
    fn whole(&self) -> Vec<Shortcut> {
        self.shortcuts.values().cloned().collect()
    }

    /// Hands `event`, the session's next, which came at `at`, on: a hotkey's press and a change
    /// of what the desktop binds to `report`, and the dictation key's edges to each listener.
    /// GNOME repeats `Activated` while a key is held, so for the dictation key only a change is
    /// an edge, and a hotkey's `Activated` is a press as [`Self::hotkey`] says; a hotkey's release
    /// says nothing. `Err` once the session has ended, the portal having closed it or its signals
    /// having stopped, which the asks still waiting are answered with.
    fn hand_on(
        &mut self,
        event: Option<ShortcutEvent>,
        at: MonoTime,
        report: &impl Fn(LinuxShellEvent),
    ) -> Result<(), DbusError> {
        let (id, down) = match event.ok_or_else(|| ended(SESSION, "its signals ended"))? {
            ShortcutEvent::Activated(id) => (id, true),
            ShortcutEvent::Deactivated(id) => (id, false),
            ShortcutEvent::Changed(list) => {
                self.changed(hotkeys(list), report);
                return Ok(());
            }
            ShortcutEvent::Closed => return Err(ended(SESSION, CLOSED)),
        };
        match ShortcutId::of(&id) {
            Some(ShortcutId::Hotkey(number)) => self.hotkey(number, down, at, report),
            Some(ShortcutId::Dictation) if self.dictation_down != down => {
                self.dictation_down = down;
                self.send(if down { KeyEdge::Down } else { KeyEdge::Up });
            }
            Some(ShortcutId::Dictation) | None => {}
        }
        Ok(())
    }

    /// Takes hotkey `number`'s edge at `at`, reporting a press. An `Activated` is one when the
    /// hotkey was up, or when no `Activated` came for it in the last [`PRESS_GAP`]: GNOME sends
    /// no `Deactivated` for a key let go after one of its chord's modifiers, which would
    /// otherwise leave the hotkey down, and every later press of it unheard, for the session's
    /// life. A held key's repeats keep the latest `Activated` fresh, so they are no press.
    fn hotkey(&mut self, number: u32, down: bool, at: MonoTime, report: &impl Fn(LinuxShellEvent)) {
        if !down {
            self.hotkeys_down.remove(&number);
            return;
        }
        let since = |before: MonoTime| Duration::from_nanos(at.0.saturating_sub(before.0));
        let before = self.hotkeys_down.insert(number, at);
        if before.is_none_or(|before| since(before) >= PRESS_GAP) {
            report(LinuxShellEvent::Hotkey(number));
        }
    }

    /// Takes the desktop's `list` of what the session now binds (`ShortcutsChanged`), and
    /// reports it as [`LinuxShellEvent::ShortcutsBound`] when it differs from what the sink last
    /// heard. One before the session's bind is answered is passed over: GNOME sends one just
    /// before its answer, which says the same.
    fn changed(&mut self, list: Vec<BoundHotkey>, report: &impl Fn(LinuxShellEvent)) {
        let Some(bound) = self.bound.as_mut() else { return };
        if *bound != list {
            bound.clone_from(&list);
            report(LinuxShellEvent::ShortcutsBound(list));
        }
    }

    /// Ends the session's part: a dictation key still down is released, since the session's
    /// `Deactivated` can no longer come, and the next session starts with every key up and
    /// nothing bound.
    fn session_ended(&mut self) {
        if std::mem::take(&mut self.dictation_down) {
            self.send(KeyEdge::Up);
        }
        self.hotkeys_down.clear();
        self.bound = None;
    }

    /// Sends `edge` to each listener, dropping one that is full or gone.
    fn send(&mut self, edge: KeyEdge) {
        let event = ShellInputEvent::DictationKey(edge);
        self.listeners.retain(|listener| listener.try_send(event).is_ok());
    }
}

/// Eileen's shortcuts among `bound`, each with its trigger.
fn hotkeys(bound: Vec<BoundShortcut>) -> Vec<BoundHotkey> {
    let hotkey = |bound: BoundShortcut| {
        Some(BoundHotkey { id: ShortcutId::of(&bound.id)?, trigger: bound.trigger })
    };
    bound.into_iter().filter_map(hotkey).collect()
}

/// What the holder ends with when `what` ends for `detail`: an `Io` error, never `Unavailable`,
/// which a call would read as a desktop without the portal's `GlobalShortcuts`.
fn ended(what: &'static str, detail: &str) -> DbusError {
    DbusError::Io { what, detail: detail.to_owned() }
}

/// Whether `error` says that no portal answered, so that another try may be: none was there, or
/// the one there left the call without an answer, as one that dies in it does (the bus's
/// `NoReply`, or a `Response` that never comes) and one still starting. Any other is an answer.
const fn unanswered(error: &DbusError) -> bool {
    matches!(error, DbusError::Unavailable { .. } | DbusError::DeadlineExceeded { .. })
}

/// Ends the holder: it takes no ask any more, and each one still waiting is answered `error`.
fn refuse(mut asks: mpsc::Receiver<Ask>, error: &DbusError) {
    asks.close();
    while let Ok(ask) = asks.try_recv() {
        let _ignored = ask.answer.send(Err(error.clone()));
    }
}

#[cfg(test)]
mod tests;
