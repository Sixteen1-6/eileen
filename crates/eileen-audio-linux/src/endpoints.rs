//! [`LinuxAudioEndpoints`]: `eileen-platform`'s `AudioEndpoints` on Linux (BUILD.md section 3.4;
//! docs/LINUX.md section 4), on `eileen-dbus-linux`'s [`Bridge`] and `eileen-audioserver-linux`'s
//! [`AudioServer`]. It is thin: the behaviour is [`RealtimeKit`]'s and the audio server's.
//!
//! - `register_audio_thread`: [`RealtimeKit::promote`] for the calling thread, on the system bus.
//!   [`LinuxAudioEndpoints::register_thread`] is the same for any thread of this process, named by
//!   its kernel id, which the trait has no method for.
//! - `set_communications_ducking`: nothing to do to opt out, and nothing to opt back into.
//! - `default_capture`: the audio server's default source, where it is a microphone;
//!   `default_render_loopback`: the default sink's monitor, a source too. The next section says
//!   how.
//! - `endpoints` and `watch_endpoints`: the trait's `Unavailable`. They wait for the client's
//!   requests for the server's sink and source lists, and for the devices' events. It subscribes
//!   to the server's own alone (`DefaultsWatch`), a change of a default, which nothing takes yet.
//!
//! # The default endpoints
//!
//! Each reads the server's defaults, then the device by name: the default source, or the default
//! sink and then its monitor source. It answers the source's name as the endpoint's id, its
//! description, else its name, as the friendly name, and its sample spec's rate and channels as
//! the mix format. A server with no such default, or a sink with no monitor, answers `NotFound`.
//! So does a default source that is a sink's monitor, the one a server falls back to on a machine
//! with no microphone, since it hears what the speakers play, and a default sink that is the
//! server's placeholder, `auto_null`, the one it holds while there is no output device, since
//! nothing is heard there. The category is not read: `PipeWire` and `PulseAudio` have one default
//! source and no communications endpoint, as Windows has.
//!
//! The endpoints keep one [`AudioServer`], since each connection is a thread and a handshake. It
//! is made on a call's first use, at the socket [`LinuxAudioEndpoints::with_audio_server`] names,
//! else at the one the environment names ([`AudioServer::connect`]). A call's connect and its
//! requests share the settings' deadline, each taking what is left of it, in real time. A request
//! that finds the connection ended (the server restarted, say: [`AudioServer::is_closed`]) drops
//! it, and a call whose kept connection had ended so connects again and asks once more, within
//! what is left. An `Io` the server answers with a code, on a live connection, is the call's
//! answer. No server answers `Unavailable` and a passed deadline `DeadlineExceeded`, as the
//! client's errors map. None of it is D-Bus, so none of it runs on the bridge's thread.
//!
//! # The registration
//!
//! The thread's id, nice level and policy are read on the caller's thread, and a policy that cannot
//! be read goes on as unknown ([`RealtimeKit::promote`]). A thread already real-time gets its
//! ticket there and then, [`Promotion::Unchanged`], as `promote` would answer it, with no bridge
//! call: it needs no system bus, and its ticket reverts nothing. Otherwise the registration's one
//! bridge call starts a promoter task on the bridge's thread and waits for its answer within the
//! settings' deadline; past it, the bridge cancels only that wait, never the task, since a
//! promotion cut short could leave a thread real-time with no ticket to revert it. Once promoted,
//! the task reads the policy a grant left the thread on, which rtkit reports nowhere (`SCHED_FIFO`
//! from a rtkit-daemon started with `--scheduling-policy=FIFO`), answers with a channel and waits.
//! When the ticket drops, or at once when no ask can come (the call had given up, its answer
//! arrived too late, or the ticket's ask was dropped unsent), the task reverts the thread with
//! [`RealtimeKit::revert`], to the nice level read before, floored at `MinNiceLevel`
//! ([`Promoted::restore`]), unless the promotion changed nothing ([`Promotion::reverts`]). Just
//! before, it reads the thread's policy and nice level again, on the bridge's thread, as it read
//! the policy after a grant, since these are reads of this process's own task that nothing holds
//! (`thread.rs`'s doc says why), and leaves a thread that something else changed since as it is
//! ([`Promotion::changed`], [`RealtimeKit::leave`]). A request whose system-bus connection failed
//! is reverted over the bridge's next one: the promoter waits for zbus to mark the failed
//! connection closed, which the socket's reader does only once it has failed the calls pending on
//! it and handed the error to the connection's streams, so that `Buses::system` connects again. On
//! the bridge's one thread the promoter runs between the two when a stream on the connection is
//! full: the socket's reader then waits for that stream's consumer.
//!
//! Dropping the ticket asks the task to revert and waits at most [`REVERT_WAIT`] for it; past
//! that, the task finishes on its own. The ticket keeps a handle to the bridge, so a registration
//! outlives the [`LinuxAudioEndpoints`] that made it, and the task keeps one until it has
//! reverted, so no drop of the bridge's last other handle (the endpoints before a late promotion
//! answers, or a ticket whose wait ended first) ends the bridge's thread under it. The task's
//! handle, when it is the last, drops on the bridge's own thread, which then ends on its own. A
//! ticket is not `Send`, and registering a thread that rtkit would be asked about is refused on the
//! bridge's own thread, so no ticket that reverts is ever dropped there.
//!
//! # A thread registered by another
//!
//! An audio client's stream runs its callbacks on a thread of the client's own, which has a period
//! to keep and should not wait for a bus. So another thread registers that one, by the id the
//! client tells, and nothing runs on the audio thread itself: [`AudioThreads`](crate::AudioThreads)
//! has a thread for it, since the one that opened the stream should not wait either. The ticket
//! stays with the thread that registered, since it is not `Send`, and drops there: the revert names
//! the audio thread by its id, so it needs nothing of it.
//!
//! Drop the ticket before the stream, or right after it. When the thread has ended first, both
//! reads of it fail, the revert goes out as after any failed read, and rtkit, which looks the
//! thread up in `/proc/<pid>/task`, answers that it is not there and changes nothing. When the
//! kernel has given its id to a new thread of this process since, the reads find that thread as it
//! runs, not as the promotion left the old one, and leave it as it is. They cannot tell apart a new
//! thread that runs just as the old one was left, as one registered in its turn does; for that, the
//! kernel, which gives ids in order, has to come round to the same one while the old ticket lives.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_audioserver_linux::{AudioServer, AudioServerError, SourceInfo};
use eileen_contracts::ids::{MonoTime, Personal};
use eileen_dbus_linux::{Bridge, Buses, DEFAULT_DEADLINE, METHOD_TIMEOUT};
use eileen_platform::{
    AudioEndpoints, Deadline, EndpointInfo, PlatformError, StreamCategory, ThreadTicket,
};
use eileen_stdx::clock::{self, Clock};
use tokio::sync::oneshot;

use crate::{DbusError, Promoted, Promotion, RealtimeKit, RealtimePolicy, Scheduling, ThreadId};

/// How long dropping a ticket waits for the revert, at most. rtkit answers in milliseconds, and
/// a drop should not stall its thread, often the audio thread itself, for a call's whole deadline;
/// past it, the promoter task reverts on its own, since it keeps the bridge until it has.
pub const REVERT_WAIT: Duration = Duration::from_secs(1);

/// What the calls' errors name.
const REGISTER: &str = "audio thread registration";
const REVERT: &str = "audio thread revert";
pub(crate) const CAPTURE: &str = "default capture endpoint";
const RENDER: &str = "default render endpoint";
const LOOPBACK: &str = "default render loopback";
const DUCKING: &str = "communications ducking";

/// The sink a server holds while it has no other, so that it always has a default one: `PulseAudio`
/// 17.0's `module-always-sink` and `PipeWire` 1.4.0's `module-fallback-sink` both name it so. It
/// takes audio as a device does, and plays it into nothing.
const PLACEHOLDER: &str = "auto_null";

/// The detail of a registration whose promoter task ended without answering: it panicked, or
/// the bridge stopped.
const PROMOTER_GONE: &str = "the promoter ended without answering";

/// What the promoter task answers once it has reverted: whether rtkit agreed.
type Reverted = oneshot::Sender<Result<(), DbusError>>;
/// The channel through which a ticket asks its promoter task to revert.
type Revert = oneshot::Sender<Reverted>;
/// What the promoter task answers the registration.
type Answer = Result<(Promotion, Revert), PlatformError>;
/// A read of a thread's policy or nice level.
type Read<T> = Arc<dyn Fn(ThreadId) -> Result<T, PlatformError> + Send + Sync>;

/// How a registration, and the revert of what it got, read the thread: its policy with
/// [`ThreadId::scheduling`] and its nice level with [`ThreadId::nice`], unless a test sets others
/// ([`LinuxAudioEndpoints::reading_scheduling_with`], [`LinuxAudioEndpoints::reading_nice_with`]).
#[derive(Clone)]
struct Reads {
    scheduling: Read<Scheduling>,
    nice: Read<i32>,
}

impl Reads {
    /// The live reads, from procfs and `getpriority`.
    fn live() -> Self {
        Self { scheduling: Arc::new(ThreadId::scheduling), nice: Arc::new(ThreadId::nice) }
    }

    /// How `thread` runs now: its policy and its nice level, each `None` when its read failed.
    fn now(&self, thread: ThreadId) -> (Option<Scheduling>, Option<i32>) {
        ((self.scheduling)(thread).ok(), (self.nice)(thread).ok())
    }
}

impl fmt::Debug for Reads {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reads").finish_non_exhaustive()
    }
}

/// What a [`LinuxAudioEndpoints`] needs besides its bridge, given by the composition root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinuxAudioSettings {
    /// How long a registration, or a default endpoint's read, may take: `DEFAULT_DEADLINE`, as for
    /// any trait method that takes none, unless a caller, such as a test, sets a shorter one.
    pub deadline: Deadline,
    /// What a registration asks `RealtimeKit` for.
    pub policy: RealtimePolicy,
}

impl Default for LinuxAudioSettings {
    fn default() -> Self {
        Self { deadline: DEFAULT_DEADLINE, policy: RealtimePolicy::default() }
    }
}

/// `AudioEndpoints` on Linux, over a [`Bridge`] and the audio server; the module's doc says what
/// each method does.
#[derive(Debug)]
pub struct LinuxAudioEndpoints {
    bridge: Bridge,
    settings: LinuxAudioSettings,
    reads: Reads,
    audio: KeptServer,
}

impl LinuxAudioEndpoints {
    /// Endpoints on `bridge`, a clone of the process's one bridge, as `settings` say, and on the
    /// audio server the environment names. It calls nothing yet.
    #[must_use]
    pub fn new(bridge: Bridge, settings: LinuxAudioSettings) -> Self {
        Self { bridge, settings, reads: Reads::live(), audio: KeptServer::at(None) }
    }

    /// These endpoints, on the audio server listening at `socket` instead of the one the
    /// environment names: for tests, whose fake server has a socket of its own, and for a caller
    /// that knows the session's. A path, so it is no field of the settings, which are `Copy`.
    #[must_use]
    pub fn with_audio_server(mut self, socket: impl Into<PathBuf>) -> Self {
        self.audio = KeptServer::at(Some(socket.into()));
        self
    }

    /// Registers `thread`, any thread of this process ([`ThreadId::of_this_process`]), as
    /// `register_audio_thread` registers the calling one: [`RealtimeKit::promote`], reverted when
    /// the ticket drops unless something else changed the thread since, and nothing at all for a
    /// thread already real-time. The ticket's task says what the thread got. It blocks the caller,
    /// never `thread`, and the ticket stays with the caller; the module's doc says when to drop it,
    /// and what a thread that ends first means. A thread that has ended already is an error, before
    /// any call to rtkit.
    pub fn register_thread(&self, thread: ThreadId) -> Result<ThreadTicket, PlatformError> {
        let nice = (self.reads.nice)(thread)?;
        let scheduling = (self.reads.scheduling)(thread).ok();
        if scheduling.is_some_and(Scheduling::is_realtime) {
            return Ok(ThreadTicket::new(Promotion::Unchanged { nice }.task(), || {}));
        }
        let policy = self.settings.policy;
        let (bridge, reads) = (self.bridge.clone(), self.reads.clone());
        let job = move |buses| async move {
            let (answer, answered) = oneshot::channel();
            let now = (thread, nice, scheduling);
            drop(tokio::task::spawn_local(promoter(bridge, buses, now, reads, policy, answer)));
            // Cancelled, the job drops `answered`, which makes the promoter revert what it got.
            answered.await.unwrap_or_else(|_gone| {
                Err(PlatformError::Io { what: REGISTER, detail: PROMOTER_GONE.to_owned() })
            })
        };
        let (promotion, revert) = self.bridge.call(REGISTER, self.settings.deadline, job)?;
        Ok(reverted_on_drop(self.bridge.clone(), promotion, revert))
    }

    /// These endpoints, with each registration, and its revert, reading its thread's policy
    /// through `read` instead of [`ThreadId::scheduling`]. For tests only: without privilege, a
    /// test cannot make its thread real-time for the live read to see.
    #[doc(hidden)]
    #[must_use]
    pub fn reading_scheduling_with(
        mut self,
        read: impl Fn(ThreadId) -> Result<Scheduling, PlatformError> + Send + Sync + 'static,
    ) -> Self {
        self.reads.scheduling = Arc::new(read);
        self
    }

    /// These endpoints, with each registration, and its revert, reading its thread's nice level
    /// through `read` instead of [`ThreadId::nice`]. For tests only: without privilege, a test
    /// cannot give its thread the negative level of a fallback for the live read to see.
    #[doc(hidden)]
    #[must_use]
    pub fn reading_nice_with(
        mut self,
        read: impl Fn(ThreadId) -> Result<i32, PlatformError> + Send + Sync + 'static,
    ) -> Self {
        self.reads.nice = Arc::new(read);
        self
    }
}

impl AudioEndpoints for LinuxAudioEndpoints {
    /// The audio server's default source, where it is a microphone, whatever `category` is: the
    /// server has one default source, and no communications endpoint of its own (the module's doc).
    fn default_capture(&self, _category: StreamCategory) -> Result<EndpointInfo, PlatformError> {
        self.audio.ask(self.settings.deadline, |server, budget| {
            Ok(endpoint(default_microphone(server, budget)?))
        })
    }

    /// The default sink's monitor, the source that records what the sink plays: the far-end
    /// reference echo cancellation needs, as WASAPI's loopback is on Windows. A server with no
    /// output device has none, though its placeholder has a monitor (the module's doc).
    fn default_render_loopback(&self) -> Result<EndpointInfo, PlatformError> {
        self.audio.ask(self.settings.deadline, |server, budget| {
            let monitor = default_monitor(server, budget)?;
            Ok(endpoint(server.source_by_name(&monitor, budget.left())?))
        })
    }

    /// Opting out needs nothing: `WirePlumber` ducks other streams only for a stream that
    /// declares a `media.role`, and Eileen's declare none [inferred for `WirePlumber` 0.5, on
    /// Ubuntu 26.04]. Ubuntu 24.04's `WirePlumber` 0.4.17 ships its role-based policy commented
    /// out, so it ducks nothing at all. Opting back in is `Unavailable`: there is no ducking of
    /// the OS's to opt into.
    fn set_communications_ducking(&self, opt_out: bool) -> Result<(), PlatformError> {
        if opt_out { Ok(()) } else { Err(PlatformError::Unavailable { what: DUCKING }) }
    }

    /// [`RealtimeKit::promote`] for the calling thread, reverted when the ticket drops unless
    /// something else changed the thread since, and nothing at all for a thread already
    /// real-time; the module's doc says how. The ticket's task says which the thread got.
    fn register_audio_thread(&self) -> Result<ThreadTicket, PlatformError> {
        self.register_thread(ThreadId::current())
    }
}

/// `server`'s default source, within `budget`: `NotFound` when there is none, or it is a sink's
/// monitor (the module's doc). The microphone's stream asks it too (`streams.rs`).
pub(crate) fn default_microphone(
    server: &AudioServer,
    budget: &Budget,
) -> Result<SourceInfo, AudioServerError> {
    let source = server.server_info(budget.left())?.default_source;
    microphone_named(server, budget, &source.ok_or(AudioServerError::NotFound { what: CAPTURE })?)
}

/// `server`'s source `name`, within `budget`: `NotFound` when it is a sink's monitor, or gone. The
/// microphone's stream asks it for a source the server gave it that is not the default.
pub(crate) fn microphone_named(
    server: &AudioServer,
    budget: &Budget,
    name: &str,
) -> Result<SourceInfo, AudioServerError> {
    let source = server.source_by_name(name, budget.left())?;
    if source.monitor_of_sink.is_some() {
        return Err(AudioServerError::NotFound { what: CAPTURE });
    }
    Ok(source)
}

/// The name of `server`'s default sink, within `budget`: `NotFound` when there is none, or it is
/// the server's placeholder (the module's doc). The speakers' stream asks it (`streams.rs`).
pub(crate) fn default_speakers(
    server: &AudioServer,
    budget: &Budget,
) -> Result<String, AudioServerError> {
    default_sink(server, budget, RENDER)
}

/// The name of the source that records what `server`'s default sink plays, its monitor, within
/// `budget`: `NotFound` when there is no such sink, it is the server's placeholder, or it has no
/// monitor. The loopback's stream opens on it too (`streams.rs`).
pub(crate) fn default_monitor(
    server: &AudioServer,
    budget: &Budget,
) -> Result<String, AudioServerError> {
    let sink = default_sink(server, budget, LOOPBACK)?;
    let monitor = server.sink_by_name(&sink, budget.left())?.monitor_source_name;
    monitor.ok_or(AudioServerError::NotFound { what: LOOPBACK })
}

/// The name of `server`'s default sink, or `NotFound` of `what` when no device is behind it.
fn default_sink(
    server: &AudioServer,
    budget: &Budget,
    what: &'static str,
) -> Result<String, AudioServerError> {
    let sink = server.server_info(budget.left())?.default_sink;
    sink.filter(|name| name != PLACEHOLDER).ok_or(AudioServerError::NotFound { what })
}

/// The endpoint `source` is: its name as the id, its description, else its name, as the friendly
/// name, and its sample spec's rate and channels as the mix format.
fn endpoint(source: SourceInfo) -> EndpointInfo {
    let SourceInfo { name, description, sample_spec, .. } = source;
    let friendly = description.unwrap_or_else(|| name.clone());
    EndpointInfo {
        id: name,
        name: Personal::new(friendly),
        sample_rate_hz: sample_spec.rate,
        channels: u16::from(sample_spec.channels),
    }
}

/// The connection to the audio server that the endpoints keep, at `socket` or, with none, where
/// the environment says, made on first use and dropped once a request finds it has ended (the
/// module's doc).
#[derive(Debug)]
struct KeptServer {
    socket: Option<PathBuf>,
    server: Mutex<Option<Arc<AudioServer>>>,
}

impl KeptServer {
    /// No connection yet, to the server at `socket`, or the environment's.
    const fn at(socket: Option<PathBuf>) -> Self {
        Self { socket, server: Mutex::new(None) }
    }

    /// `ask` within `deadline`, the connect's included, on the kept connection, or once more on
    /// a new one when the kept one has ended.
    fn ask<T>(
        &self,
        deadline: Deadline,
        ask: impl Fn(&AudioServer, &Budget) -> Result<T, AudioServerError>,
    ) -> Result<T, PlatformError> {
        let budget = Budget::start(deadline);
        let (server, new) = self.server(&budget)?;
        match self.asked(&server, &budget, &ask) {
            // An `Io` that the server answered with a code, on a connection that lives on, is
            // the call's answer.
            Err(AudioServerError::Io { .. }) if !new && server.is_closed() => {
                let (server, _new) = self.server(&budget)?;
                Ok(self.asked(&server, &budget, &ask)?)
            }
            answer => Ok(answer?),
        }
    }

    /// `ask` on `server`, which is no longer kept once its connection has ended.
    fn asked<T>(
        &self,
        server: &Arc<AudioServer>,
        budget: &Budget,
        ask: &impl Fn(&AudioServer, &Budget) -> Result<T, AudioServerError>,
    ) -> Result<T, AudioServerError> {
        let answer = ask(server, budget);
        if server.is_closed() {
            let ended = self.lock().take_if(|kept| Arc::ptr_eq(kept, server));
            // Outside the lock: the last handle's drop joins the connection's thread.
            drop(ended);
        }
        answer
    }

    /// The kept connection, or a new one, kept from now on, within what is left of `budget`;
    /// `true` with a new one. A call that connects while another does keeps the later one, and
    /// the earlier closes once its calls are done with it.
    fn server(&self, budget: &Budget) -> Result<(Arc<AudioServer>, bool), AudioServerError> {
        let kept = self.lock().clone();
        if let Some(server) = kept {
            return Ok((server, false));
        }
        let server = Arc::new(match &self.socket {
            Some(socket) => AudioServer::connect_to(socket, budget.left())?,
            None => AudioServer::connect(budget.left())?,
        });
        let earlier = self.lock().replace(Arc::clone(&server));
        drop(earlier);
        Ok((server, true))
    }

    /// The kept connection's place, held for a moment at a time; a panic while it was held leaves
    /// nothing half done.
    fn lock(&self) -> MutexGuard<'_, Option<Arc<AudioServer>>> {
        self.server.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What is left of a call's deadline, which its connect and its requests share. In real time,
/// as the client waits, whatever clock a tokio runtime around the call keeps.
pub(crate) struct Budget {
    started: MonoTime,
    deadline: Deadline,
}

impl Budget {
    /// A budget of `deadline` from now.
    pub(crate) fn start(deadline: Deadline) -> Self {
        Self { started: clock::system().mono(), deadline }
    }

    /// The deadline of the next step: what is left, at least nothing.
    pub(crate) fn left(&self) -> Deadline {
        let spent = Duration::from_nanos(clock::system().mono().0.saturating_sub(self.started.0));
        Deadline::after(self.deadline.budget().saturating_sub(spent))
    }
}

/// The promoter task: promotes the thread of `now`, with its nice level and policy, as `policy`
/// asks, reads the policy a grant left it on through `reads`, hands the promotion over
/// ([`hand_over`]), then reverts the thread ([`revert`], which reads it again), and answers the
/// ask, if one came. It keeps `bridge` until it has reverted, so the bridge's thread, which runs
/// it, lives as long.
async fn promoter(
    bridge: Bridge,
    buses: Buses,
    now: (ThreadId, i32, Option<Scheduling>),
    reads: Reads,
    policy: RealtimePolicy,
    answer: oneshot::Sender<Answer>,
) {
    let (thread, nice, scheduling) = now;
    let promoted = match buses.system().await {
        Ok(system) => {
            let fresh = || reconnect(&buses, &system);
            RealtimeKit::new(&system).promote(thread, nice, scheduling, policy, fresh).await
        }
        Err(error) => Err(error),
    };
    let promoted = match promoted {
        Ok(promoted) => promoted,
        Err(error) => {
            let _ignored = answer.send(Err(error.into()));
            return;
        }
    };
    // rtkit-daemon grants the policy it was started with, which none of its properties reports.
    let granted = match promoted.promotion {
        Promotion::Realtime { .. } => (reads.scheduling)(thread).ok(),
        Promotion::HighPriority { .. } | Promotion::Unchanged { .. } => None,
    };
    let asked = hand_over(answer, promoted.promotion).await;
    let outcome = revert(&buses, &reads, thread, promoted, granted).await;
    // Before the outcome goes out, so a ticket still waiting for it holds the last handle, if
    // this was the other one, and its drop ends the bridge's thread and waits for it.
    drop(bridge);
    if let Some(reverted) = asked {
        let _ignored = reverted.send(outcome);
    }
}

/// Reverts what `promoted` made of `thread` ([`RealtimeKit::revert`]), unless it made nothing
/// ([`Promotion::reverts`]) or something else changed the thread since, by its policy and nice
/// level read through `reads` just before the call, against `granted`, the policy read right
/// after a grant ([`Promotion::changed`]): then the thread is left as it is
/// ([`RealtimeKit::leave`]).
async fn revert(
    buses: &Buses,
    reads: &Reads,
    thread: ThreadId,
    promoted: Promoted,
    granted: Option<Scheduling>,
) -> Result<(), DbusError> {
    let Promoted { promotion, restore } = promoted;
    if !promotion.reverts() {
        return Ok(());
    }
    // The system bus of the moment: the bridge connects it again if it has closed since.
    let rtkit = RealtimeKit::new(&buses.system().await?);
    let (scheduling, nice) = reads.now(thread);
    match promotion.changed(granted, scheduling, nice) {
        None => rtkit.revert(thread, restore).await,
        Some(changed) => rtkit.leave(thread, promotion, changed).await,
    }
}

/// The system bus again, for the revert of a request whose connection, `failed`, failed. It waits
/// for zbus to mark `failed` closed, at most [`METHOD_TIMEOUT`] (an error from a write alone may
/// leave it open, and then usable), so that [`Buses::system`] makes a new connection rather
/// than answer the failed one, which the socket's reader may not have marked yet.
async fn reconnect(
    buses: &Buses,
    failed: &zbus::Connection,
) -> Result<zbus::Connection, DbusError> {
    let _closed_or_open = tokio::time::timeout(METHOD_TIMEOUT, failed.closed()).await;
    buses.system().await
}

/// Answers the registration with `promotion` and a channel to ask for the revert through, then
/// waits for that ask. Returns the channel the ask brought, to answer it on, or `None` when no
/// ask will come: the registration did not take its answer (its wait had ended), or the ask's
/// channel dropped unsent (the answer reached the bridge's reply as the wait ended, or the bridge
/// refused or cancelled the ticket's call). The promoter reverts next in every case.
async fn hand_over(answer: oneshot::Sender<Answer>, promotion: Promotion) -> Option<Reverted> {
    let (revert, asked) = oneshot::channel();
    if answer.send(Ok((promotion, revert))).is_err() {
        return None;
    }
    asked.await.ok()
}

/// The ticket of a promotion. Dropped, it asks the promoter task to revert through `revert` and
/// waits at most [`REVERT_WAIT`] for it; it keeps `bridge` until then.
fn reverted_on_drop(bridge: Bridge, promotion: Promotion, revert: Revert) -> ThreadTicket {
    ThreadTicket::new(promotion.task(), move || {
        // Nothing to tell the dropping thread: past the wait, the task reverts without it.
        let _ignored = bridge.call(REVERT, Deadline::after(REVERT_WAIT), |_buses| async move {
            let (reverted, outcome) = oneshot::channel();
            let _ignored = revert.send(reverted);
            let _ignored = outcome.await;
            Ok(())
        });
    })
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::{Pin, pin};
    use std::task::{Context, Poll, Waker};

    use eileen_dbus_linux::testing::PrivateBus;
    use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE};
    use tokio::sync::oneshot;

    use super::{hand_over, reconnect};
    use crate::Promotion;

    const PROMOTION: Promotion = Promotion::Realtime { priority: 10 };

    /// `future` polled once with a waker that does nothing: the channels need no runtime, and
    /// each step below is ready or not when it is polled.
    fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
        future.poll(&mut Context::from_waker(Waker::noop()))
    }

    #[test]
    fn an_answer_nobody_takes_means_revert_now() {
        let (answer, answered) = oneshot::channel();
        drop(answered);
        let mut handing = pin!(hand_over(answer, PROMOTION));
        assert!(matches!(poll_once(handing.as_mut()), Poll::Ready(None)), "no ask will come");
    }

    #[test]
    fn an_ask_dropped_unsent_means_revert_now() {
        let (answer, mut answered) = oneshot::channel();
        let mut handing = pin!(hand_over(answer, PROMOTION));
        assert!(poll_once(handing.as_mut()).is_pending(), "answered, and waiting for the ask");
        let (promotion, revert) = answered.try_recv().unwrap().unwrap();
        assert_eq!(promotion, PROMOTION, "the promotion");
        drop(revert);
        assert!(matches!(poll_once(handing.as_mut()), Poll::Ready(None)), "no ask will come");
    }

    #[test]
    fn an_ask_is_answered_on_the_channel_it_brings() {
        let (answer, mut answered) = oneshot::channel();
        let mut handing = pin!(hand_over(answer, PROMOTION));
        assert!(poll_once(handing.as_mut()).is_pending(), "answered, and waiting for the ask");
        let (_promotion, revert) = answered.try_recv().unwrap().unwrap();
        let (reverted, mut outcome) = oneshot::channel();
        revert.send(reverted).unwrap();
        let Poll::Ready(Some(reverted)) = poll_once(handing.as_mut()) else {
            panic!("the ask's channel");
        };
        reverted.send(Ok(())).unwrap();
        assert_eq!(outcome.try_recv(), Ok(Ok(())), "the ticket hears how the revert went");
    }

    #[test]
    fn a_reconnect_waits_for_zbus_to_mark_the_failed_connection_closed() {
        let bus = PrivateBus::start();
        let bridge = Bridge::on_private_bus(&bus).unwrap();
        let seen = bridge.call("reconnecting", DEFAULT_DEADLINE, move |buses| async move {
            let failed = buses.system().await.unwrap();
            // The bus goes, which fails the connection from the far side. Its socket's reader
            // runs on this thread, which the job holds until it awaits, so zbus has not marked
            // the connection closed yet, as when the promoter runs before the reader is done.
            drop(bus);
            let marked_before = failed.is_closed();
            let again = reconnect(&buses, &failed).await;
            Ok((marked_before, failed.is_closed(), again.is_err()))
        });
        let (marked_before, marked_after, connected_again) = seen.unwrap();
        assert!(!marked_before, "the failure is not marked yet");
        assert!(marked_after, "reconnect waited for the mark");
        assert!(
            connected_again,
            "then connected anew, which fails with the bus gone, not answered the failed one"
        );
    }
}
