//! [`DefaultsWatch`]: the audio server's default sink and source, and when another takes either's
//! place, on a connection and a named thread of its own, as a stream has.
//!
//! On `PulseAudio`, a stream opened on a device by name does not follow the default. The echo
//! reference is one: it records the default sink's monitor, and when a headset takes the speakers'
//! place the server moves the playback stream alone, so the reference goes on with the old sink's
//! silence and hears nothing of it. Only a client that asks for the server's events is told. On
//! `pipewire-pulse` with `WirePlumber`, Ubuntu's own server, the reference follows the new default
//! and hears [`Trouble::Moved`](crate::Trouble::Moved) for the same change (measured in #793).
//!
//! [`DefaultsWatch::open`] starts the thread, `eileen-defaults`, and shakes hands as
//! [`AudioServer`](crate::AudioServer) does. It sends `SUBSCRIBE` for the server's own facility
//! alone (`PA_SUBSCRIPTION_MASK_SERVER`), then `GET_SERVER_INFO`, in that order, so a change
//! between the two still brings an event. `PulseAudio` 17.0 (`pulsecore/core.c`) sends that
//! facility's event for each change of a default, of the one the user configured or of the one a
//! policy sets, and `pipewire-pulse` 1.4.0 (`send_default_change_subscribe_event` in
//! `module-protocol-pulse/pulse-server.c`) when another device object is the default. Neither
//! says what changed, and one change can bring several, or one that leaves both names as they
//! were. So at each event the thread asks `GET_SERVER_INFO` again, and the reader is told only of
//! a name that differs from the one it knows. An event heard before an answer has it ask once
//! more, since the answer can be older than the last change: `pipewire-pulse` sends no event for a
//! change while the event of an earlier one waits to be sent, even with an answer queued behind it
//! (`client_prune_subscribe_events` in `client.c`). Other events, unknown ones and audio are
//! skipped.
//!
//! The thread keeps the newest answer alone, in one place it overwrites, so a reader that is slow,
//! or never comes, holds neither the thread nor more than one pair of names. Nothing is polled:
//! between events the thread waits on the socket, a wait with no deadline, since a server whose
//! defaults stay as they are has nothing to say. An answer it waits for has [`ANSWER_WITHIN`].
//!
//! The watch has a connection of its own because a server keeps one subscription for each
//! (`command_subscribe` in `pulsecore/protocol-native.c` replaces the last), so watches do not
//! share a mask, and because dropping the watch closes the connection, which ends the subscription
//! on the server with nothing left to send or wait for.

use std::convert::Infallible;
use std::path::Path;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_platform::Deadline;

use crate::client::{self, Connection, Worker, handshake};
use crate::error::AudioServerError;
use crate::info::{self, SERVER_INFO, ServerInfo};
use crate::packet::{self, Frame};
use crate::tagstruct::{Reader, Value};

/// How long the server has to answer the watch's own `GET_SERVER_INFO`, before the watch ends:
/// what BUILD.md section 2.1 rule 2 gives a UIA call by default.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// The thread's name, as logs and dumps show it.
const THREAD: &str = "eileen-defaults";
/// What an open's deadline and the thread's own failures name.
const OPEN: &str = "watching the audio server's default devices";
/// What the subscription's errors name.
const SUBSCRIBE: &str = "the audio server's SUBSCRIBE";
/// What the end of an open watch names.
const WATCH: &str = "the audio server's default devices";

/// `PA_SUBSCRIPTION_MASK_SERVER`: the server's own facility.
const SERVER_MASK: u32 = 0x80;
/// The bits of an event's word that say its facility, and those that say its type
/// (`PA_SUBSCRIPTION_EVENT_FACILITY_MASK` and `PA_SUBSCRIPTION_EVENT_TYPE_MASK`).
const FACILITY_AND_TYPE: u32 = 0x0F | 0x30;
/// The server's own facility changed (`PA_SUBSCRIPTION_EVENT_SERVER` and
/// `PA_SUBSCRIPTION_EVENT_CHANGE`, the one type that facility has).
const SERVER_CHANGED: u32 = 0x07 | 0x10;

/// The names of the audio server's default devices, each `None` where it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defaults {
    /// The default sink's name, as [`ServerInfo::default_sink`] gives it.
    pub sink: Option<String>,
    /// The default source's name, as [`ServerInfo::default_source`] gives it.
    pub source: Option<String>,
}

impl From<ServerInfo> for Defaults {
    fn from(info: ServerInfo) -> Self {
        Self { sink: info.default_sink, source: info.default_source }
    }
}

/// A watch on the audio server's default devices, on a connection and a thread of its own.
/// Dropping it closes the connection, which ends the subscription, and waits for the thread, a
/// short wait, since past the handshake nothing there blocks.
///
/// To follow the default sink's monitor, open the watch first and the stream on the sink
/// [`DefaultsWatch::defaults`] names, so that no change between the two is missed. A stream that
/// the server moves by itself says so too ([`Trouble::Moved`](crate::Trouble::Moved)), so a reader
/// of both can hear of one change twice.
#[derive(Debug)]
pub struct DefaultsWatch {
    place: Arc<Place>,
    known: Defaults,
    _thread: Worker,
}

impl DefaultsWatch {
    /// Watches the defaults of this session's audio server, at the socket
    /// [`socket_path`](crate::socket_path) finds from the environment. The connect, the
    /// handshake, the subscription and the first answer all come within `deadline`.
    pub fn open(deadline: Deadline) -> Result<Self, AudioServerError> {
        Self::open_at(&client::session_socket()?, deadline)
    }

    /// Watches the defaults of the audio server at `socket`, as [`DefaultsWatch::open`] does.
    pub fn open_at(socket: &Path, deadline: Deadline) -> Result<Self, AudioServerError> {
        let place = Arc::new(Place::default());
        let teller = Teller(Arc::clone(&place));
        let socket = socket.to_owned();
        let work = move |ready| async move { watch(&socket, ready, teller).await };
        let (thread, known) = Worker::start(THREAD, OPEN, deadline, work)?;
        Ok(Self { place, known, _thread: thread })
    }

    /// The defaults as the reader knows them: those at the open, then those of each change
    /// [`DefaultsWatch::changed`] gave.
    #[must_use]
    pub const fn defaults(&self) -> &Defaults {
        &self.known
    }

    /// Waits within `deadline` for defaults that differ from [`DefaultsWatch::defaults`], and
    /// gives the newest, those between them skipped: `Ok(None)` when none came. A deadline of zero
    /// looks without waiting. An error is the watch's end, once any change before it is given,
    /// and says why: the connection ended, or the server sent what ends it or did not answer. It
    /// stays the answer, and a new watch starts over.
    pub fn changed(&mut self, deadline: Deadline) -> Result<Option<Defaults>, AudioServerError> {
        let known = &self.known;
        let (mut told, _timeout) = self
            .place
            .changed
            .wait_timeout_while(self.place.lock(), deadline.budget(), |told| {
                told.end.is_none() && told.newest.as_ref().is_none_or(|newest| newest == known)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let newest = told.newest.take().filter(|newest| newest != known);
        let end = told.end.clone();
        drop(told);
        if let Some(newest) = newest {
            self.known.clone_from(&newest);
            return Ok(Some(newest));
        }
        end.map_or(Ok(None), Err)
    }
}

/// Where the thread leaves what it has to tell.
#[derive(Debug, Default)]
struct Place {
    told: Mutex<Told>,
    changed: Condvar,
}

/// What the reader has not taken yet: the server's newest answer, and why the watch ended.
#[derive(Debug, Default)]
struct Told {
    newest: Option<Defaults>,
    end: Option<AudioServerError>,
}

impl Place {
    /// What is there, locked. A panic while it was held cannot leave it half written (each change
    /// is one assignment), so a poisoned lock is used as it is.
    fn lock(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The thread's half of the place. Its drop ends the watch, so a reader never waits on a thread
/// that has gone.
struct Teller(Arc<Place>);

impl Teller {
    /// Leaves `defaults` in place of any the reader has not taken.
    fn tell(&self, defaults: Defaults) {
        self.0.lock().newest = Some(defaults);
        self.0.changed.notify_all();
    }

    /// Says why the watch ended.
    fn end(self, why: AudioServerError) {
        self.0.lock().end = Some(why);
    }
}

impl Drop for Teller {
    fn drop(&mut self) {
        self.0.lock().end.get_or_insert_with(|| client::ended(WATCH));
        self.0.changed.notify_all();
    }
}

/// The thread's work: subscribes and tells the caller the defaults, then follows them, and says
/// why it stopped.
async fn watch(
    socket: &Path,
    ready: SyncSender<Result<Defaults, AudioServerError>>,
    teller: Teller,
) {
    let (mut connection, first) = match subscribe(socket).await {
        Ok(subscribed) => subscribed,
        Err(error) => {
            let _ignored = ready.try_send(Err(error));
            return;
        }
    };
    // A caller that has stopped waiting gets nothing, and the connection closes.
    if ready.try_send(Ok(first.defaults)).is_err() {
        return;
    }
    let Err(why) = follow(&mut connection, first.outdated, &teller).await;
    teller.end(why);
}

/// Connects, shakes hands, subscribes and asks for the defaults, in that order (the module's
/// doc).
async fn subscribe(socket: &Path) -> Result<(Connection, Answer), AudioServerError> {
    let (mut connection, _hello) = handshake(socket).await?;
    let mask = [Value::U32(SERVER_MASK)];
    connection.call(SUBSCRIBE, packet::SUBSCRIBE, &mask, |_empty| Ok(())).await?;
    let first = ask(&mut connection).await?;
    Ok((connection, first))
}

/// Asks for the defaults at each change of the server's, at once when the last answer is
/// `outdated`, and tells each answer, until the connection ends or an answer does not come within
/// [`ANSWER_WITHIN`].
async fn follow(
    connection: &mut Connection,
    mut outdated: bool,
    teller: &Teller,
) -> Result<Infallible, AudioServerError> {
    loop {
        if !outdated {
            server_change(connection).await?;
        }
        let answer = tokio::time::timeout(ANSWER_WITHIN, ask(connection)).await;
        let late = AudioServerError::DeadlineExceeded { call: SERVER_INFO };
        let answer = answer.map_err(|_elapsed| late)??;
        teller.tell(answer.defaults);
        outdated = answer.outdated;
    }
}

/// What `GET_SERVER_INFO` answered.
struct Answer {
    defaults: Defaults,
    /// The server changed after it was asked, so the names may be those from before.
    outdated: bool,
}

/// Asks for the server's defaults.
async fn ask(connection: &mut Connection) -> Result<Answer, AudioServerError> {
    let mut outdated = false;
    let hear = |mut message: packet::Message<'_>| {
        outdated |= server_changed(message.command, &mut message.body);
    };
    let command = packet::GET_SERVER_INFO;
    let info = connection.call_hearing(SERVER_INFO, command, &[], info::server_info, hear).await?;
    Ok(Answer { defaults: info.into(), outdated })
}

/// Reads frames until the server says it changed, skipping every other one.
async fn server_change(connection: &mut Connection) -> Result<(), AudioServerError> {
    loop {
        let (frame, payload) = client::next_frame(&mut connection.stream, WATCH).await?;
        if matches!(frame, Frame::Audio { .. }) {
            continue;
        }
        let mut message = packet::message(&payload).map_err(AudioServerError::invalid(WATCH))?;
        if server_changed(message.command, &mut message.body) {
            return Ok(());
        }
    }
}

/// Whether the command `command` with `body` is the event of a change of the server's own
/// facility. The index after its word is `PA_INVALID_INDEX`, since there is one server, and is
/// left unread. Another facility's event, one of an unknown type and one that does not read are
/// not.
pub(crate) fn server_changed(command: u32, body: &mut Reader<'_>) -> bool {
    command == packet::SUBSCRIBE_EVENT
        && body.u32().is_ok_and(|event| event & FACILITY_AND_TYPE == SERVER_CHANGED)
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt;
    use tokio::net::UnixStream;

    use super::*;

    /// On paused time, which runs on at once when only a timer is left to wait for.
    #[tokio::test(start_paused = true)]
    async fn a_server_that_does_not_answer_ends_the_watch_at_its_bound() {
        let (stream, mut server) = UnixStream::pair().unwrap();
        let mut connection = Connection { stream, next_tag: 4 };
        let changed = [Value::U32(SERVER_CHANGED), Value::U32(u32::MAX)];
        let event = packet::command(packet::SUBSCRIBE_EVENT, packet::NO_TAG, &changed).unwrap();
        server.write_all(&event).await.unwrap();
        let started = tokio::time::Instant::now();
        let Err(why) = follow(&mut connection, false, &Teller(Arc::default())).await;
        assert_eq!(why, AudioServerError::DeadlineExceeded { call: SERVER_INFO }, "typed");
        assert_eq!(started.elapsed(), ANSWER_WITHIN, "when its answer is due, and no later");
        drop(server);
    }

    /// What a panic on the thread leaves its reader with, since nothing then says why.
    #[test]
    fn a_thread_that_goes_without_a_word_ends_the_watch() {
        let place = Arc::new(Place::default());
        drop(Teller(Arc::clone(&place)));
        assert_eq!(place.lock().end, Some(client::ended(WATCH)), "no reader waits on it");
    }
}
