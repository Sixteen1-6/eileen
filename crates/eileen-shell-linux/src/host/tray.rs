//! The tray holder behind `set_tray`: one task on the bridge's thread that keeps Eileen's
//! [`StatusNotifier`] on a session connection of its own, registered with the watcher whenever
//! one is there, and passes the menu's choices to the shell's events ([`super`]'s doc, "The
//! tray").
//!
//! The holder registers beside its other work, never in turn with it, and publishes where the
//! item stands as a [`Status`]. A call gets that status once the holder has shown its state, and
//! waits for a registration under way only until it stalls ([`STALLS_AFTER`]) or [`answer_by`],
//! whichever comes first, so what the watcher does never holds a `set_tray` past either. A
//! watcher that refused the item or did not answer is asked again on
//! [`TraySettings::retry_after`]'s waits, and at once by each new owner of its name, with one
//! registration under way at most.
//!
//! The holder tells the mute hotkey which of the core's mutes the tray shows ([`Shown`]): the one
//! the item has drawn, by its number, while a watcher has the item. A watcher comes and goes
//! between the calls, so no call's answer says it. [`LinuxShell::with_tray_told`]'s sink hears
//! the same comings and goings, muted or not, for the log.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_dbus_linux::{Buses, Names, OwnerChanges, name_owner, owner_changes};
use eileen_platform::{Deadline, PlatformError, TrayState};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, Sleep};

use super::{EventSink, LinuxShell, LinuxShellEvent, TRAY};
use crate::tray::{StatusNotifier, WATCHER};
use crate::{DbusError, TraySettings};

/// How many asks wait for the holder, at most.
pub(super) const ASKS: usize = 8;
/// How many choices wait for the holder, at most: past that, the menu drops a click.
const CHOICES: usize = 16;
/// How long a registration goes unanswered before it counts as stalled: calls wait for one under
/// way until then and no longer, so a watcher that stalls costs the calls that much once per
/// registration, not each call half its deadline. A watcher that works answers within
/// milliseconds; half a second leaves room for a busy session, as GNOME Shell's at sign-in. The
/// registration goes on, within its connection's method timeout, and a late answer stands.
const STALLS_AFTER: Duration = Duration::from_millis(500);
/// The detail of a call whose holder ended without answering: its connection closed, it
/// panicked, or the bridge stopped.
const HOLDER_GONE: &str = "the tray holder ended without answering";

/// Where the item stands with the watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    /// A registration is under way and has not stalled: calls wait for its answer.
    Registering,
    /// The watcher has the item.
    Registered,
    /// No watcher has it: there is none, it refused or did not answer, or a registration under
    /// way has stalled.
    Unregistered,
}

/// One `set_tray`: the state to show, and where to answer, once it is shown, with the item's
/// status to follow.
#[derive(Debug)]
pub(super) struct Ask {
    state: TrayState,
    /// The number of the core's mute that `state` shows, if it shows one.
    mute: Option<u64>,
    shown: oneshot::Sender<watch::Receiver<Status>>,
}

/// Where a holder tells the mute hotkey the number of the mute the tray shows, or that it shows
/// none ([`Unmuting::shown`](super::mute::Unmuting::shown)). Dropped, as with a holder that ends,
/// it tells that the tray shows none.
pub(super) struct Shown(pub(super) Box<dyn Fn(Option<u64>) + Send>);

impl Drop for Shown {
    fn drop(&mut self) {
        (self.0)(None);
    }
}

/// Hears whether a watcher has the item, on the bridge's thread, so it must not block.
pub(super) type Told = Arc<dyn Fn(bool) + Send + Sync>;

impl LinuxShell {
    /// The shell, with `told` for whether a tray shows its item: once the first watcher has
    /// answered or none is there, then each time that is settled anew, the same answer or not,
    /// and `false` once the holder has ended.
    #[must_use]
    pub(crate) fn with_tray_told(mut self, told: Told) -> Self {
        self.tray_told = Some(told);
        self
    }
}

/// A holder that has not started: the asks it takes, and what it needs to serve the item.
pub(super) struct Holder {
    pub(super) asks: mpsc::Receiver<Ask>,
    /// The item's application ID: the desktop entry toasts give.
    pub(super) id: String,
    pub(super) settings: TraySettings,
    pub(super) shown: Shown,
    pub(super) told: Option<Told>,
    pub(super) sink: Option<EventSink>,
}

/// How long a call that started at `start` with `deadline` waits for a registration under way,
/// at most: until half the deadline (`None` for no bound, past what an instant holds), or sooner
/// if the registration stalls ([`STALLS_AFTER`]). The other half is for what the call does
/// before, the holder's connect and its first calls when the call starts one, and leaves the
/// answer before the bridge gives up on the call.
pub(super) fn answer_by(start: Instant, deadline: Deadline) -> Option<Instant> {
    start.checked_add(deadline.budget() / 2)
}

/// What `set_tray` does on the bridge's thread: starts `holder` on `state`, when the call brings
/// one, or else asks the holder on `asks` to show `state`, with the number of the core's `mute` it
/// shows, if any. `Ok` once a watcher has the item, and
/// `Unavailable` while none does, the item staying on the bus to register once one comes. A
/// registration still under way at `by`, or stalled, counts as none.
pub(super) async fn show(
    buses: Buses,
    asks: mpsc::Sender<Ask>,
    holder: Option<Holder>,
    (state, mute): (TrayState, Option<u64>),
    by: Option<Instant>,
) -> Result<(), PlatformError> {
    let gone = || PlatformError::Io { what: TRAY, detail: HOLDER_GONE.to_owned() };
    let (shown, answer) = oneshot::channel();
    let ask = Ask { state, mute, shown };
    match holder {
        Some(holder) => start(&buses, holder, ask).await?,
        None => asks.send(ask).await.map_err(|_closed| gone())?,
    }
    drop(buses);
    let mut status = answer.await.map_err(|_gone| gone())?;
    let settled = status.wait_for(|status| *status != Status::Registering);
    let registered = match by {
        Some(by) => tokio::time::timeout_at(by, settled).await.ok(),
        None => Some(settled.await),
    };
    match registered {
        Some(Ok(status)) if *status == Status::Registered => Ok(()),
        Some(Ok(_)) | None => Err(PlatformError::Unavailable { what: TRAY }),
        Some(Err(_ended)) => Err(gone()),
    }
}

/// Serves the item on a session connection of the holder's own, shows `first`'s state, follows
/// the watcher's owner from before it asks who that is, and leaves the rest, the registration
/// and `first`'s answer among it, to the holder's task. Cut short, it drops the connection, and
/// with it everything it served.
async fn start(buses: &Buses, holder: Holder, first: Ask) -> Result<(), DbusError> {
    let Holder { asks, id, settings, shown, told, sink } = holder;
    let retry_after = settings.retry_after.clone();
    let conn = buses.unshared_session().await?;
    let (choose, choices) = mpsc::channel(CHOICES);
    let item = StatusNotifier::serve(&conn, &id, settings, choose).await?;
    // Before any watcher hears of the item, so that a host's first read shows the state.
    item.show(&first.state, || {}).await;
    let watchers = owner_changes(&conn, Names::Name(WATCHER)).await?;
    let watched = name_owner(&conn, WATCHER).await?.is_some();
    let status = watch::Sender::new(Status::Unregistered);
    let mut held = Held {
        item,
        watchers,
        asks,
        choices,
        sink,
        mute: first.mute,
        shown,
        told,
        status,
        registering: None,
        stalls: None,
        retry: None,
        retry_after,
        tries: 0,
    };
    if watched {
        held.register();
    } else {
        held.stands(Status::Unregistered);
    }
    let _ignored = first.shown.send(held.status.subscribe());
    drop(tokio::task::spawn_local(held.run()));
    Ok(())
}

/// A registration under way, which holds no borrow of the holder.
type Registration = Pin<Box<dyn Future<Output = Result<(), DbusError>>>>;

/// A started holder: the item, the watcher's owner changes, its channels, where the item
/// stands, and its timers.
struct Held {
    item: StatusNotifier,
    watchers: OwnerChanges,
    asks: mpsc::Receiver<Ask>,
    choices: mpsc::Receiver<String>,
    sink: Option<EventSink>,
    /// The number of the core's mute that the item shows, if it shows one.
    mute: Option<u64>,
    shown: Shown,
    told: Option<Told>,
    /// Where the item stands, which each ask's answer follows. Set through [`Self::stands`].
    status: watch::Sender<Status>,
    /// The registration under way, if one is.
    registering: Option<Registration>,
    /// When the registration under way stalls, until it has.
    stalls: Option<Pin<Box<Sleep>>>,
    /// When to register again, once the watcher has refused or not answered. Set only while no
    /// registration is under way, so one is at most.
    retry: Option<Pin<Box<Sleep>>>,
    /// The waits between registrations ([`TraySettings::retry_after`]).
    retry_after: Vec<Duration>,
    /// How many of them the watcher's owner has had: its error answers so far.
    tries: usize,
}

impl Held {
    /// Settles each registration, marks one that stalls, registers again when a retry is due
    /// and for each new owner of the watcher's name, shows each ask's state and answers it with
    /// the status, and passes each choice to the sink. It ends when the shell drops its end of
    /// the asks or the connection closes, and the connection, its last holder, closes with it.
    async fn run(mut self) {
        loop {
            tokio::select! {
                outcome = ready(&mut self.registering) => self.settle(&outcome),
                () = ready(&mut self.stalls) => {
                    self.stalls = None;
                    self.stands(Status::Unregistered);
                }
                () = ready(&mut self.retry) => {
                    self.retry = None;
                    self.register();
                }
                ask = self.asks.recv() => {
                    let Some(Ask { state, mute, shown }) = ask else { break };
                    self.show(&state, mute).await;
                    let _ignored = shown.send(self.status.subscribe());
                }
                change = self.watchers.next() => {
                    let Some(change) = change else { break };
                    self.tries = 0;
                    if change.new.is_some() {
                        self.register();
                    } else {
                        self.registering = None;
                        self.stalls = None;
                        self.retry = None;
                        self.stands(Status::Unregistered);
                    }
                }
                Some(choice) = self.choices.recv() => {
                    if let Some(EventSink(sink)) = &self.sink {
                        sink(LinuxShellEvent::TrayChoice(choice));
                    }
                }
            }
        }
        self.tell(false);
    }

    /// Tells whether a watcher has the item.
    fn tell(&self, has: bool) {
        if let Some(told) = &self.told {
            told(has);
        }
    }

    /// Has the item show `state`, whose `mute` it is, and tells the mute hotkey before any host
    /// hears of it.
    async fn show(&mut self, state: &TrayState, mute: Option<u64>) {
        self.mute = mute;
        let shown = mute.filter(|_mute| *self.status.borrow() == Status::Registered);
        self.item.show(state, || (self.shown.0)(shown)).await;
    }

    /// Takes where the item stands from now on, and tells the mute hotkey, and the shell once it
    /// is settled, before the calls that wait for it.
    fn stands(&self, status: Status) {
        (self.shown.0)(self.mute.filter(|_mute| status == Status::Registered));
        if status != Status::Registering {
            self.tell(status == Status::Registered);
        }
        self.status.send_replace(status);
    }

    /// Starts a registration, in place of any under way or due, so that one at most is.
    fn register(&mut self) {
        self.registering = Some(Box::pin(self.item.register()));
        self.stalls = Some(Box::pin(tokio::time::sleep(STALLS_AFTER)));
        self.retry = None;
        self.stands(Status::Registering);
    }

    /// Takes a registration's `outcome`. An error, from a watcher that is there and said no or
    /// did not answer within the connection's method timeout, has the holder register again
    /// after the next of [`TraySettings::retry_after`]'s waits; a watcher that has gone has its
    /// retry dropped when its name's owner changes.
    fn settle(&mut self, outcome: &Result<(), DbusError>) {
        self.registering = None;
        self.stalls = None;
        let status = match outcome {
            Ok(()) => Status::Registered,
            Err(_turned_down) => {
                let wait = wait_after(&self.retry_after, self.tries);
                self.retry = wait.map(|wait| Box::pin(tokio::time::sleep(wait)));
                self.tries = self.tries.saturating_add(1);
                Status::Unregistered
            }
        };
        self.stands(status);
    }
}

/// The wait before the registration that follows `tries` error answers from one owner of the
/// watcher's name: `waits` in turn, then the last again; none when `waits` is empty.
fn wait_after(waits: &[Duration], tries: usize) -> Option<Duration> {
    waits.get(tries).or_else(|| waits.last()).copied()
}

/// The output of the future in `slot`, once it has one; with none, never. Cancel-safe: the
/// future stays where it is.
async fn ready<F: Future + Unpin>(slot: &mut Option<F>) -> F::Output {
    match slot.as_mut() {
        Some(under_way) => under_way.await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use eileen_contracts::core_io::UserInput;
    use eileen_contracts::hud::{MuteMark, MuteSeen};
    use eileen_contracts::ids::PressId;
    use eileen_dbus_linux::Bridge;
    use eileen_platform::{Deadline, PlatformError, TrayState};
    use eileen_stdx::clock::{Clock, ManualClock};

    use super::super::{MUTE_HOTKEY, settling};
    use super::{Shown, TRAY, wait_after};
    use crate::{
        LinuxShell, LinuxShellEvent, LinuxShellSettings, NotifierSettings, ShortcutNames,
        TraySettings,
    };

    /// A shell whose calls end soon, on a bridge to a bus that is not there.
    fn shell(clock: Arc<ManualClock>) -> LinuxShell {
        let nowhere = "unix:path=/nonexistent/eileen-bus";
        let settings = LinuxShellSettings {
            notifier: NotifierSettings::default(),
            autostart_dir: None,
            autostart_id: String::new(),
            program: PathBuf::new(),
            arguments: Vec::new(),
            deadline: Deadline::after(Duration::from_millis(20)),
            shortcut_names: ShortcutNames::default(),
            portal_retry_after: Vec::new(),
            tray: TraySettings::default(),
        };
        LinuxShell::new(Bridge::on_addresses(nowhere, nowhere).unwrap(), settings).with_clock(clock)
    }

    /// The test is the holder: it leaves the ask for the new mute where it is, as a slow one does,
    /// then tells what the item has drawn, as the real one does.
    #[test]
    fn a_press_names_the_mute_the_holder_drew_not_the_one_the_shell_was_given() {
        let clock = Arc::new(ManualClock::default());
        let shell = shell(Arc::<ManualClock>::clone(&clock));
        let (_asks, holder) = shell.tray();
        let holder = holder.unwrap();
        // Each press comes 2 s after the last mute, past any doubt about who asked for it.
        let press = || {
            clock.advance(Duration::from_secs(2));
            let made = Some(clock.mono());
            let press = LinuxShellEvent::Hotkey { id: MUTE_HOTKEY, made };
            settling(&shell.unmuting).settle(&press, clock.mono())
        };
        let unmute = |press: u64, epoch: u64| {
            let seen = Some(MuteSeen { muted: true, epoch });
            Some(UserInput::MutePress { press: PressId(press), seen })
        };
        (holder.shown.0)(Some(1));
        let anew = MuteMark { epoch: 3, answers: None };
        let muted = TrayState { muted: true, ..TrayState::default() };
        let late = Err(PlatformError::DeadlineExceeded { call: TRAY });
        assert_eq!(shell.set_tray_for(muted, anew), late, "the holder has yet to take it");
        assert_eq!(press(), unmute(0, 1), "the mute the tray shows, not the new one");
        (holder.shown.0)(Some(3));
        assert_eq!(press(), unmute(1, 3), "the new one, once it is drawn");
    }

    #[test]
    fn a_holder_that_ends_tells_that_the_tray_shows_no_mute() {
        let (told, hears) = mpsc::channel();
        let shown = Shown(Box::new(move |mute| told.send(mute).unwrap()));
        (shown.0)(Some(4));
        drop(shown);
        assert_eq!(hears.iter().collect::<Vec<_>>(), [Some(4), None], "shown, then no longer");
    }

    #[test]
    fn the_waits_come_in_turn_then_the_last_again_and_none_without_any() {
        let (first, second) = (Duration::from_secs(1), Duration::from_secs(2));
        assert_eq!(wait_after(&[first, second], 0), Some(first), "after the first error");
        assert_eq!(wait_after(&[first, second], 1), Some(second), "after the second");
        assert_eq!(wait_after(&[first, second], 7), Some(second), "the last, again");
        assert_eq!(wait_after(&[], 0), None, "none: the item waits for a new owner");
    }
}
