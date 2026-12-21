//! The activity follower behind `watch_input`'s `PhysicalActivity` ([`super`]'s doc, "Physical
//! activity"): one task on the bridge's thread for each input watch, on a session connection of
//! its own, that keeps one user-active watch with GNOME's idle monitor and sends one
//! `PhysicalActivity` each time it fires.
//!
//! What the follower relies on, read in mutter 46's `src/backends/meta-idle-manager.c` and
//! `meta-idle-monitor.c`: `AddUserActiveWatch` answers a watch's ID; the watch fires once, at the
//! next input event of any device, with `WatchFired` sent to the connection that added it alone,
//! and is then gone; `RemoveWatch` ends one; and Mutter ends a connection's watches when it
//! leaves the bus.

use std::convert::Infallible;
use std::fmt::Display;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use eileen_dbus_linux::{
    Buses, Names, OwnerChange, OwnerChanges, Signals, Stream, name_owner, owner_changes, subscribe,
};
use eileen_platform::ShellInputEvent;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use zbus::names::OwnedUniqueName;
use zbus::{Connection, MatchRule, Message};

use crate::DbusError;

/// How long the follower waits after its watch fires before it adds the next. Mutter fires a
/// user-active watch at the next input event, so a watch added at once would fire again at nearly
/// every event while the user moves the mouse, one call and one signal each. So the sink hears
/// `PhysicalActivity` at the first input after a stillness longer than this, then at most once
/// per pause while the user keeps going, and the last one can come up to a pause before the
/// user's last input.
pub const ACTIVITY_PAUSE: Duration = Duration::from_millis(500);

/// The longest wait between a follower's tries at a watch that the owner refused or did not
/// answer: the first try comes [`ACTIVITY_PAUSE`] after the failure, and each wait doubles up to
/// this one. Short, since the core reads no activity as an idle user (BUILD.md section 2.6).
const RETRY_CAP: Duration = Duration::from_secs(4);

/// The idle monitor's name, which is also its interface's, and its core monitor's object, which
/// counts every device's input.
const MONITOR: &str = "org.gnome.Mutter.IdleMonitor";
const MONITOR_PATH: &str = "/org/gnome/Mutter/IdleMonitor/Core";
/// What the follower's errors name.
const WATCH: &str = "idle monitor watch";
/// Why the follower reports no activity while nothing owns the monitor's name.
const ABSENT: &str = "nothing owns org.gnome.Mutter.IdleMonitor, as on KDE Plasma or weston";

/// One `watch_input`'s events, as the bridge's watch takes them: the dictation key's edges from
/// the shortcuts holder and the activity the follower sends, in the order they were sent. It ends
/// once the holder has let its listener go, and its drop ends the follower.
#[derive(Debug)]
pub(super) struct Input {
    events: mpsc::Receiver<ShellInputEvent>,
    /// Dropped with the stream, which tells the follower the watch has ended.
    _follower: oneshot::Sender<Infallible>,
}

impl Stream for Input {
    type Item = ShellInputEvent;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<ShellInputEvent>> {
        self.events.poll_recv(cx)
    }
}

/// Starts the follower of the input watch whose events `events` takes, on `buses`, and answers
/// the watch's stream. The follower sends through `input`, a weak sender of that channel, so the
/// watch still ends once the holder has let its listener go. It connects on its own, and the
/// call does not wait for it.
pub(super) fn follow(
    buses: Buses,
    input: mpsc::WeakSender<ShellInputEvent>,
    events: mpsc::Receiver<ShellInputEvent>,
) -> Input {
    let (follower, ended) = oneshot::channel();
    drop(tokio::task::spawn_local(run(buses, input, ended)));
    Input { events, _follower: follower }
}

/// The follower's task: connects, follows the monitor, and ends with the watch (`ended`), or once
/// its connection has closed.
async fn run(
    buses: Buses,
    input: mpsc::WeakSender<ShellInputEvent>,
    mut ended: oneshot::Receiver<Infallible>,
) {
    let started = tokio::select! {
        biased;
        _gone = &mut ended => return,
        started = Follower::start(&buses, input) => started,
    };
    drop(buses);
    match started {
        Ok(follower) => follower.follow(ended).await,
        Err(error) => Told::default().tell(&error),
    }
}

/// A started follower: its connection, the monitor's owner changes and `WatchFired` signals, the
/// owner and the watch it holds there.
struct Follower {
    /// The follower's own connection, which `WatchFired` comes to and whose close ends the watch.
    conn: Connection,
    input: mpsc::WeakSender<ShellInputEvent>,
    owners: OwnerChanges,
    fired: Signals,
    /// Who owns the monitor's name, while anyone does.
    owner: Option<OwnedUniqueName>,
    /// The watch the follower holds with `owner`, until it fires.
    watch: Option<u32>,
    /// When to add the next watch, after one fired or a try failed.
    due: Option<Instant>,
    /// How long to wait after the next failed try, from [`ACTIVITY_PAUSE`] up to [`RETRY_CAP`].
    retry: Duration,
    told: Told,
}

impl Follower {
    /// Connects on a session connection of the follower's own, within its method timeout, and
    /// follows the monitor's owner and its `WatchFired` before it asks who owns the name, so that
    /// no change and no firing goes unseen.
    async fn start(
        buses: &Buses,
        input: mpsc::WeakSender<ShellInputEvent>,
    ) -> Result<Self, DbusError> {
        let conn = buses.unshared_session().await?;
        let owners = owner_changes(&conn, Names::Name(MONITOR)).await?;
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(MONITOR)
            .path(MONITOR_PATH)
            .interface(MONITOR)
            .member("WatchFired")
            .build();
        let fired = subscribe(&conn, rule, WATCH).await?;
        let owner = name_owner(&conn, MONITOR).await?;
        let told = Told::default();
        let retry = ACTIVITY_PAUSE;
        Ok(Self { conn, input, owners, fired, owner, watch: None, due: None, retry, told })
    }

    /// Adds a watch with the name's owner, or says why there is none, then follows: each firing
    /// of the watch sends one activity and [`ACTIVITY_PAUSE`] later adds the next, and a new
    /// owner gets a new watch at once. Once the watch has ended (`ended`), the follower removes
    /// what it holds; once its connection has closed, there is nothing to remove.
    async fn follow(mut self, mut ended: oneshot::Receiver<Infallible>) {
        if self.owner.is_some() {
            self.add().await;
        } else {
            self.told.tell(&ABSENT);
        }
        loop {
            tokio::select! {
                _gone = &mut ended => break,
                change = self.owners.next() => match change {
                    Some(change) => self.moved(change).await,
                    None => return,
                },
                message = self.fired.next() => match message {
                    Some(message) => self.fired(&message),
                    None => return,
                },
                () = tokio::time::sleep_until(self.due.unwrap_or_else(Instant::now)),
                    if self.due.is_some() =>
                {
                    self.due = None;
                    self.add().await;
                }
            }
        }
        self.remove().await;
    }

    /// Adds a user-active watch with the owner, within the connection's method timeout. An owner
    /// that refuses or does not answer is asked again after the follower's retry wait, which
    /// doubles up to [`RETRY_CAP`] while it goes on failing; the follower says why once, and once
    /// more after each time a watch comes back.
    async fn add(&mut self) {
        let Some(owner) = self.owner.clone() else { return };
        let reply = self
            .conn
            .call_method(
                Some(owner.as_str()),
                MONITOR_PATH,
                Some(MONITOR),
                "AddUserActiveWatch",
                &(),
            )
            .await;
        match reply.and_then(|reply| reply.body().deserialize::<u32>()) {
            Ok(watch) => {
                (self.watch, self.retry) = (Some(watch), ACTIVITY_PAUSE);
                self.told.heard();
            }
            Err(error) => {
                self.told.tell(&DbusError::from_zbus(WATCH, &error));
                self.due = Some(later(self.retry));
                self.retry = self.retry.saturating_mul(2).min(RETRY_CAP);
            }
        }
    }

    /// Takes `change` of the monitor's owner: one from the owner the follower knows, as when GNOME
    /// Shell restarts or is replaced, drops the watch, which went with it, and any retry, and adds
    /// one with the next owner at once. A change from another owner came before the follower
    /// asked whose the name was, since a unique name is never given twice, and says nothing.
    async fn moved(&mut self, change: OwnerChange) {
        if change.old != self.owner {
            return;
        }
        (self.owner, self.watch, self.due, self.retry) = (change.new, None, None, ACTIVITY_PAUSE);
        if self.owner.is_some() {
            self.add().await;
        } else {
            self.told.tell(&"the idle monitor left the session bus");
        }
    }

    /// Takes `message`, a `WatchFired`: the follower's watch, fired by the name's owner, sends one
    /// activity and makes the next watch due. Any other is passed over, since the bus delivers a
    /// signal sent to the follower's connection from anyone.
    fn fired(&mut self, message: &Message) {
        if !fires(message, self.owner.as_ref(), self.watch) {
            return;
        }
        self.watch = None;
        self.due = Some(later(ACTIVITY_PAUSE));
        if let Some(input) = self.input.upgrade() {
            // A full channel already holds events the sink has still to take: one more activity
            // would tell it nothing new.
            let _ignored = input.try_send(ShellInputEvent::PhysicalActivity);
        }
    }

    /// Removes the watch the follower holds, within the connection's method timeout. One that
    /// fails still ends, as the follower's connection closes.
    async fn remove(self) {
        let (Some(owner), Some(watch)) = (&self.owner, self.watch) else { return };
        let _ignored = self
            .conn
            .call_method(
                Some(owner.as_str()),
                MONITOR_PATH,
                Some(MONITOR),
                "RemoveWatch",
                &(watch,),
            )
            .await;
    }
}

/// Whether `message`, a `WatchFired`, fires `watch` with `owner`: `owner` sent it, and it names
/// `watch`. With no owner or no watch, none does.
fn fires(message: &Message, owner: Option<&OwnedUniqueName>, watch: Option<u32>) -> bool {
    let header = message.header();
    let from_owner =
        header.sender().zip(owner).is_some_and(|(sender, owner)| sender.as_str() == owner.as_str());
    from_owner && watch.is_some() && message.body().deserialize::<u32>().ok() == watch
}

/// The time `wait` from now.
fn later(wait: Duration) -> Instant {
    Instant::now().checked_add(wait).unwrap_or_else(Instant::now)
}

/// Whether a follower has said why its watch reports no physical activity: it says it once, until
/// a watch comes back, so that each loss of the source is logged once.
#[derive(Debug, Default)]
struct Told(bool);

impl Told {
    /// Logs `reason`, unless the follower has logged one since it last held a watch.
    fn tell(&mut self, reason: &dyn Display) {
        if !std::mem::replace(&mut self.0, true) {
            tracing::warn!(%reason, "the input watch reports no physical activity");
        }
    }

    /// Takes a watch the follower now holds: says the activity is back, if the follower had said
    /// why it had none, so that the next loss is logged too.
    fn heard(&mut self) {
        if std::mem::replace(&mut self.0, false) {
            tracing::info!("the input watch reports physical activity again");
        }
    }
}

#[cfg(test)]
mod tests {
    use zbus::Message;
    use zbus::names::OwnedUniqueName;

    use super::{ABSENT, MONITOR, MONITOR_PATH, Told, fires};

    /// A `WatchFired` of the watch `id`, from `sender`.
    fn fired(sender: &str, id: u32) -> Message {
        Message::signal(MONITOR_PATH, MONITOR, "WatchFired").sender(sender).build(&(id,)).unwrap()
    }

    #[test]
    fn only_the_owners_firing_of_the_held_watch_counts() {
        let name = OwnedUniqueName::try_from(":1.30").unwrap();
        let (held, owner) = (Some(7), Some(&name));
        assert!(fires(&fired(":1.30", 7), owner, held), "the owner's firing of the watch");
        // The bus delivers a signal sent to the follower's connection from any sender.
        assert!(!fires(&fired(":1.31", 7), owner, held), "another's, as a replaced owner's");
        assert!(!fires(&fired(":1.30", 6), owner, held), "another watch's, one no longer held");
        assert!(!fires(&fired(":1.30", 7), owner, None), "while the follower holds no watch");
        assert!(!fires(&fired(":1.30", 7), None, held), "while nothing owns the name");
    }

    #[test]
    fn a_follower_says_once_why_it_reports_no_activity() {
        let ((), captured) = eileen_trace::test_support::capture(|| {
            let mut told = Told::default();
            told.tell(&ABSENT);
            told.tell(&"the idle monitor left the session bus");
        });
        let reasons: Vec<_> = captured
            .events
            .iter()
            .filter_map(|event| event.fields.get("reason").and_then(|reason| reason.as_str()))
            .collect();
        assert_eq!(reasons, [ABSENT], "the first reason alone");
    }

    #[test]
    fn a_follower_whose_watch_came_back_tells_its_next_loss_too() {
        let refused = "idle monitor watch: refused";
        let ((), captured) = eileen_trace::test_support::capture(|| {
            let mut told = Told::default();
            told.heard();
            told.tell(&ABSENT);
            told.heard();
            told.heard();
            told.tell(&refused);
            told.tell(&ABSENT);
        });
        let logged: Vec<_> = captured
            .events
            .iter()
            .map(|event| {
                let field = |name| event.fields.get(name).and_then(|value| value.as_str());
                (event.level.as_str(), field("reason").or_else(|| field("message")))
            })
            .collect();
        let back = Some("the input watch reports physical activity again");
        let expected = [("WARN", Some(ABSENT)), ("INFO", back), ("WARN", Some(refused))];
        assert_eq!(logged, expected, "each loss once, and the return between them");
    }
}
