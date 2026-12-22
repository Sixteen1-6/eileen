//! `AudioEndpoints` on Linux: `LinuxAudioEndpoints` through a bridge on the private bus, against
//! the fake rtkit of the client's tests, and its default endpoints against the fake audio server
//! (`audio_server`). The test's thread registers as an audio thread does, blocking; the fake rtkit
//! runs on a runtime of its own, whose workers serve it meanwhile.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_audio_linux::{
    LinuxAudioEndpoints, LinuxAudioSettings, REVERT_WAIT, RealtimePolicy, Scheduling, ThreadId,
};
use eileen_contracts::ids::Personal;
use eileen_dbus_linux::testing::{PrivateBus, serve};
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE};
use eileen_platform::{AudioEndpoints, Deadline, EndpointInfo, PlatformError, StreamCategory};
use eileen_stdx::clock::{self, Clock};
use eileen_stdx::thread::spawn_named;
use tokio::sync::Notify;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::time::Instant;
use tokio::time::error::Elapsed;

use crate::audio_server::{FakeAudioServer, HEADSET, MONITOR, Machine, SOURCE};
use crate::rtkit::{
    Call, DEFAULTS, FakeRtkit, Gate, Limits, RTKIT, RTKIT_PATH, this_nice, this_thread,
};
use crate::thread::read_once_unlisted;

/// The deadline of a registration whose fake holds its answer: it passes whatever its length,
/// and a short one keeps the test short.
const SHORT: Deadline = Deadline::after(Duration::from_millis(100));

/// How long a test waits for a call that comes after the test's thread let go of it: twice the
/// 5 s method timeout of each such call, and short of nextest's slow-timeout, so only a call that
/// never comes reaches it.
const WAIT: Duration = Duration::from_secs(10);

/// The fake, on a multi-thread runtime of its own.
pub(super) struct Fakes {
    runtime: tokio::runtime::Runtime,
    service: Option<zbus::Connection>,
}

impl Fakes {
    /// Serves `fake` as rtkit on `bus` until the fakes drop.
    pub(super) fn serve(bus: &PrivateBus, fake: FakeRtkit) -> Self {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let runtime = runtime.unwrap();
        let service = runtime.block_on(serve(bus, RTKIT, RTKIT_PATH, fake));
        Self { runtime, service: Some(service) }
    }

    /// The next call the fake reports, waited for at most [`WAIT`] on the fakes' runtime, so a
    /// call that never comes fails its assertion, with its message, rather than hanging the test.
    fn next(&self, calls: &mut mpsc::Receiver<Call>) -> Result<Option<Call>, Elapsed> {
        // The timer starts inside the runtime, which drives it.
        self.runtime.block_on(async { tokio::time::timeout(WAIT, calls.recv()).await })
    }
}

impl Drop for Fakes {
    fn drop(&mut self) {
        // The connection ends inside its runtime's context, a panicking test's included.
        let _context = self.runtime.enter();
        drop(self.service.take());
    }
}

/// Endpoints on a bridge to `bus`, with `deadline` and the default policy.
pub(super) fn endpoints_on(bus: &PrivateBus, deadline: Deadline) -> LinuxAudioEndpoints {
    let settings = LinuxAudioSettings { deadline, ..LinuxAudioSettings::default() };
    LinuxAudioEndpoints::new(Bridge::on_private_bus(bus).unwrap(), settings)
}

/// The endpoint the fake audio server's device `id` is, named `name`, with `channels` at 48 kHz.
fn endpoint(id: &str, name: &str, channels: u16) -> EndpointInfo {
    let name = Personal::new(name.to_owned());
    EndpointInfo { id: id.to_owned(), name, sample_rate_hz: 48_000, channels }
}

/// `endpoints`, reading each thread's policy and nice level as the kernel would set them had
/// `fake`'s calls acted on it (`FakeRtkit::scheduling` and `FakeRtkit::nice`), at registration
/// and at the revert. Without privilege they do not act on it, so the live reads would find a
/// thread that rtkit made real-time back on `SCHED_OTHER`, and its revert would leave it.
pub(super) fn as_the_fake_schedules(
    endpoints: LinuxAudioEndpoints,
    fake: &FakeRtkit,
) -> LinuxAudioEndpoints {
    let (policy, nice) = (fake.clone(), fake.clone());
    endpoints
        .reading_scheduling_with(move |thread| policy.scheduling(thread))
        .reading_nice_with(move |thread| nice.nice(thread))
}

/// Lowers the calling thread's priority by one nice level, up to 19, which needs no privilege,
/// so that a revert to nice 0 cannot pass for one to the level the thread had. Returns the
/// level.
fn lower_priority() -> i32 {
    let nice = (this_nice() + 1).min(19);
    rustix::process::setpriority_process(Some(rustix::thread::gettid()), nice).unwrap();
    assert_eq!(this_nice(), nice, "this thread's own nice level");
    nice
}

/// A living thread of the test's own, as an audio client's stream keeps one, one nice level lower in
/// priority than the test's thread. It tells its kernel id, then only waits for this to drop, which
/// waits for its end.
pub(super) struct OtherThread {
    /// Its kernel id, as it told it.
    pub(super) id: u64,
    /// Its nice level.
    pub(super) nice: i32,
    stop: Option<SyncSender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl OtherThread {
    pub(super) fn start() -> Self {
        let (told, tells) = sync_channel(1);
        let (stop, stopped) = sync_channel::<()>(0);
        let thread = spawn_named("other", move || {
            told.send((this_thread(), lower_priority())).unwrap();
            // Nothing is sent: it ends when the other end drops, a panicking test's included.
            let _dropped = stopped.recv();
        });
        let (id, nice) = tells.recv().unwrap();
        Self { id, nice, stop: Some(stop), thread: Some(thread.unwrap()) }
    }
}

impl Drop for OtherThread {
    fn drop(&mut self) {
        drop(self.stop.take());
        let _ignored = self.thread.take().map(JoinHandle::join);
    }
}

/// Registers the thread of kernel id `id`, as whoever was told an id does.
fn register(
    endpoints: &LinuxAudioEndpoints,
    id: u64,
) -> Result<eileen_platform::ThreadTicket, PlatformError> {
    endpoints.register_thread(ThreadId::of_this_process(id)?)
}

#[test]
fn register_audio_thread_promotes_the_calling_thread_and_its_ticket_reverts_it() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let (thread, nice) = (this_thread(), lower_priority());
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(ticket.task(), "RealtimeKit real-time", "as the fake grants");
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "the calling thread, at 10");
    drop(ticket);
    // The drop returns once the promoter has the revert's outcome, which the fake sends after
    // its report.
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(thread, nice)),
        "back to the nice level it had, by then"
    );
    assert_eq!(fake.resume(), [], "and forgotten, so a resume after a suspend leaves it alone");
}

#[test]
fn a_ticket_reverts_a_grant_that_rtkit_made_sched_fifo() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    // As rtkit-daemon grants when started with --scheduling-policy=FIFO.
    fake.fifo.store(true, Ordering::SeqCst);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let (thread, nice) = (this_thread(), lower_priority());
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(ticket.task(), "RealtimeKit real-time", "as the fake grants");
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "SCHED_FIFO at 10");
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(thread, nice)),
        "rtkit's own SCHED_FIFO grant is reverted, to the nice level the thread had"
    );
    assert_eq!(fake.resume(), [], "and forgotten, so a resume after a suspend leaves it alone");
}

#[test]
fn a_refused_registration_falls_back_to_high_priority_and_its_ticket_reverts_it() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    fake.refuse_realtime.store(true, Ordering::SeqCst);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let (thread, nice) = (this_thread(), lower_priority());
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(ticket.task(), "RealtimeKit high priority", "as the fake grants");
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "real-time first");
    assert_eq!(calls.try_recv(), Ok(Call::HighPriority(thread, -11)), "then high priority");
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(thread, nice)),
        "back to the nice level it had"
    );
}

#[test]
fn register_thread_promotes_the_thread_an_id_names_and_its_ticket_reverts_it() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let other = OtherThread::start();
    let ticket = register(&endpoints, other.id).unwrap();
    assert_eq!(ticket.task(), "RealtimeKit real-time", "as the fake grants");
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(other.id, 10)), "the thread named, at 10");
    assert_eq!(fake.raised(), BTreeSet::from([other.id]), "and not the calling thread");
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(other.id, other.nice)),
        "back to the nice level it had, not the calling thread's, from the calling thread"
    );
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "with no call for the calling thread");
    assert_eq!(fake.resume(), [], "and forgotten, so a resume after a suspend leaves it alone");
}

#[test]
fn a_refused_thread_named_by_its_id_falls_back_to_high_priority_and_is_reverted() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    fake.refuse_realtime.store(true, Ordering::SeqCst);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let other = OtherThread::start();
    let ticket = register(&endpoints, other.id).unwrap();
    assert_eq!(ticket.task(), "RealtimeKit high priority", "as the fake grants");
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(other.id, 10)), "real-time first");
    assert_eq!(calls.try_recv(), Ok(Call::HighPriority(other.id, -11)), "then high priority");
    assert_eq!(fake.raised(), BTreeSet::from([other.id]), "and not the calling thread");
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(other.id, other.nice)),
        "back to the nice level it had"
    );
}

#[test]
fn an_id_no_thread_of_this_process_has_is_refused_with_no_call() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    fake.report_reads.store(true, Ordering::SeqCst);
    let _fakes = Fakes::serve(&bus, fake);
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE);
    let parent = rustix::process::getppid().unwrap().as_raw_pid().unsigned_abs();
    let cases = [
        ("another process's", u64::from(parent)),
        ("no thread's: the kernel's largest is 4194304", u64::from(i32::MAX.unsigned_abs())),
        ("0, which rtkit takes for the main thread", 0),
    ];
    for (whose, id) in cases {
        let refused = register(&endpoints, id).unwrap_err();
        assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "{whose}: not a limit's read");
        assert_eq!(
            refused,
            PlatformError::NotFound { what: "a thread of this process" },
            "{whose}"
        );
    }
}

#[test]
fn a_ticket_whose_thread_has_ended_reverts_no_other_and_does_not_hold_its_drop() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let _fakes = Fakes::serve(&bus, fake.clone());
    // The live reads, which fail once the thread has ended.
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE);
    let other = OtherThread::start();
    let (thread, nice) = (ThreadId::of_this_process(other.id).unwrap(), other.nice);
    let ticket = endpoints.register_thread(thread).unwrap();
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread.get(), 10)), "real-time at 10");
    drop(other);
    read_once_unlisted(thread).unwrap_err();
    fake.report_reads.store(true, Ordering::SeqCst);
    let before = Instant::now();
    drop(ticket);
    let waited = before.elapsed();
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(thread.get(), nice)),
        "asked for the thread that ended, which rtkit does not find"
    );
    assert_eq!(calls.try_recv(), Ok(Call::Read("RTTimeUSecMax")), "and the read after it");
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "and nothing for any other thread");
    assert!(waited < REVERT_WAIT, "rtkit's answer ends the wait, not its bound: {waited:?}");
    assert_eq!(
        endpoints.register_thread(thread).unwrap_err(),
        PlatformError::Os { call: "getpriority", code: 3 },
        "ESRCH: its id, taken while it lived, registers nothing now"
    );
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "with no call");
}

#[test]
fn a_ticket_leaves_a_new_thread_that_has_its_threads_id_as_it_is() {
    // After a grant, and after the fallback of a refusal.
    for refused in [false, true] {
        let bus = PrivateBus::start();
        let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
        fake.refuse_realtime.store(refused, Ordering::SeqCst);
        let _fakes = Fakes::serve(&bus, fake.clone());
        // The live reads. The fake's calls change nothing the kernel does, so at the revert they
        // find the thread as they would a new one that the kernel gave the id to: on SCHED_OTHER,
        // at a nice level of its own.
        let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE);
        let other = OtherThread::start();
        let ticket = register(&endpoints, other.id).unwrap();
        assert_eq!(calls.try_recv(), Ok(Call::Realtime(other.id, 10)), "real-time ({refused})");
        if refused {
            assert_eq!(calls.try_recv(), Ok(Call::HighPriority(other.id, -11)), "the fallback");
        }
        fake.report_reads.store(true, Ordering::SeqCst);
        drop(ticket);
        assert_eq!(
            calls.try_recv(),
            Ok(Call::Read("RTTimeUSecMax")),
            "no revert, only the read that follows one ({refused})"
        );
        assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "and nothing after it ({refused})");
    }
}

#[test]
fn a_ticket_leaves_a_thread_made_real_time_since_it_registered_as_it_is() {
    // Under rtkit's default SCHED_RR, and under SCHED_FIFO, which rtkit-daemon started with
    // --scheduling-policy=FIFO grants to both requests.
    for fifo in [false, true] {
        let bus = PrivateBus::start();
        let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
        fake.fifo.store(fifo, Ordering::SeqCst);
        let _fakes = Fakes::serve(&bus, fake.clone());
        let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
        let thread = this_thread();
        let ticket = endpoints.register_audio_thread().unwrap();
        assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "real-time at 10 ({fifo})");
        // Another library of the process has rtkit make the thread real-time at its own priority.
        fake.grant(thread, 15);
        fake.report_reads.store(true, Ordering::SeqCst);
        // The drop returns once the promoter has its outcome, which comes after the read's report.
        drop(ticket);
        assert_eq!(
            calls.try_recv(),
            Ok(Call::Read("RTTimeUSecMax")),
            "no revert, which would put it on SCHED_OTHER: only the read that follows one ({fifo})"
        );
        assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "and nothing after it ({fifo})");
        assert_eq!(
            fake.resume(),
            [(thread, 15)],
            "still real-time at the other library's priority ({fifo})"
        );
    }
}

/// What something else does to a thread after its registration, named, as the fake records it.
type Change = (&'static str, fn(&FakeRtkit, u64));

#[test]
fn a_ticket_leaves_a_fallback_that_something_changed_since_as_it_is() {
    // Made real-time since through rtkit, as another library may, or given another nice level.
    let changes: [Change; 2] = [
        ("made real-time", |fake, thread| fake.grant(thread, 10)),
        ("given nice -5", |fake, thread| fake.demote(thread, -5)),
    ];
    for (change, make) in changes {
        let bus = PrivateBus::start();
        let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
        fake.refuse_realtime.store(true, Ordering::SeqCst);
        let _fakes = Fakes::serve(&bus, fake.clone());
        let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
        let thread = this_thread();
        let ticket = endpoints.register_audio_thread().unwrap();
        assert_eq!(ticket.task(), "RealtimeKit high priority", "{change}");
        assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "{change}: refused");
        assert_eq!(calls.try_recv(), Ok(Call::HighPriority(thread, -11)), "{change}: the fallback");
        make(&fake, thread);
        fake.report_reads.store(true, Ordering::SeqCst);
        drop(ticket);
        assert_eq!(
            calls.try_recv(),
            Ok(Call::Read("RTTimeUSecMax")),
            "{change}: no revert, only the read that follows one"
        );
        assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "{change}: and nothing after it");
    }
}

#[test]
fn a_ticket_leaves_a_thread_taken_off_real_time_since_and_rtkit_forgets_it() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let (thread, nice) = (this_thread(), lower_priority());
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "real-time at 10");
    // Something takes it off real-time at nice 0, as rtkit's canary may after a starved system.
    fake.demote(thread, 0);
    fake.report_reads.store(true, Ordering::SeqCst);
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::Read("RTTimeUSecMax")),
        "no revert to nice {nice}, which would undo the 0 it was given: only the read"
    );
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "and nothing after it");
    assert_eq!(fake.resume(), [], "which lets rtkit forget the grant, so a resume leaves it alone");
}

#[test]
fn a_thread_its_ticket_leaves_at_a_negative_nice_level_keeps_its_grant_with_rtkit() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let thread = this_thread();
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "real-time at 10");
    // Another library has rtkit take it off real-time at nice -5 (`MakeThreadHighPriority`).
    fake.demote(thread, -5);
    fake.report_reads.store(true, Ordering::SeqCst);
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::Read("RTTimeUSecMax")),
        "no revert, which would undo the other library's -5: only the read"
    );
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "and nothing after it");
    // rtkit 0.14 keeps every thread at a negative nice level, and with it the ticket's grant: the
    // crate doc's Traps.
    assert_eq!(fake.resume(), [(thread, 10)], "so a resume makes it real-time at 10 again");
}

#[test]
fn a_refused_registration_leaves_a_thread_that_already_runs_higher_alone() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    fake.refuse_realtime.store(true, Ordering::SeqCst);
    let _fakes = Fakes::serve(&bus, fake);
    // Nice 19, the lowest priority there is, is to this thread what -11 is to a thread at -16,
    // which a test cannot make without privilege.
    let policy = RealtimePolicy { fallback_nice: 19, ..RealtimePolicy::default() };
    let settings = LinuxAudioSettings { policy, ..LinuxAudioSettings::default() };
    let endpoints = LinuxAudioEndpoints::new(Bridge::on_private_bus(&bus).unwrap(), settings);
    let thread = this_thread();
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(ticket.task(), "RealtimeKit unchanged", "real-time refused, and nothing else asked");
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "real-time asked");
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Err(TryRecvError::Empty),
        "neither the fallback, which would lower the thread, nor a revert, with nothing to revert"
    );
}

/// The policy read of a thread under `SCHED_FIFO` at 5, which a test cannot give its thread
/// without privilege.
#[expect(clippy::unnecessary_wraps, reason = "the read's signature, which can fail")]
fn fifo(_thread: ThreadId) -> Result<Scheduling, PlatformError> {
    Ok(Scheduling::Fifo { priority: 5 })
}

#[test]
fn a_thread_already_real_time_registers_unchanged_and_its_ticket_reverts_nothing() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    // What the old registration asked first, and how it fell back to SCHED_OTHER.
    fake.refuse_realtime.store(true, Ordering::SeqCst);
    fake.report_reads.store(true, Ordering::SeqCst);
    let _fakes = Fakes::serve(&bus, fake);
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).reading_scheduling_with(fifo);
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(ticket.task(), "RealtimeKit unchanged", "the policy read is passed on");
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "no call, a limit's read included");
    drop(ticket);
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "and no revert");
}

#[test]
fn a_thread_named_by_its_id_that_is_already_real_time_is_left_as_it_is() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    fake.report_reads.store(true, Ordering::SeqCst);
    let _fakes = Fakes::serve(&bus, fake);
    let other = OtherThread::start();
    let named = ThreadId::of_this_process(other.id).unwrap();
    // The thread named alone is real-time, not the calling one.
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).reading_scheduling_with(move |thread| {
        if thread == named { fifo(thread) } else { Ok(Scheduling::Other) }
    });
    let ticket = endpoints.register_thread(named).unwrap();
    assert_eq!(ticket.task(), "RealtimeKit unchanged", "the policy of the thread named");
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "no call, a limit's read included");
    drop(ticket);
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "and no revert");
}

#[test]
fn a_real_time_thread_registers_another_that_is_not() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let other = OtherThread::start();
    let (this, policy) = (ThreadId::current(), fake.clone());
    // The calling thread alone is real-time; the fake says how any other runs.
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake)
        .reading_scheduling_with(move |thread| {
            if thread == this { fifo(thread) } else { policy.scheduling(thread) }
        });
    let ticket = register(&endpoints, other.id).unwrap();
    assert_eq!(ticket.task(), "RealtimeKit real-time", "whatever the calling thread has");
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(other.id, 10)), "the thread named, at 10");
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(other.id, other.nice)),
        "back to the nice level it had"
    );
}

#[test]
fn a_thread_already_real_time_registers_with_no_system_bus() {
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).reading_scheduling_with(fifo);
    // The bridge connects on its first call, and there is no bus left to connect to.
    drop(bus);
    let ticket = endpoints.register_audio_thread();
    assert_eq!(
        ticket.as_ref().map(eileen_platform::ThreadTicket::task),
        Ok("RealtimeKit unchanged"),
        "a thread left as it is needs no bus, so a missing one is no error"
    );
}

#[test]
fn a_thread_whose_policy_cannot_be_read_registers_and_reverts_as_before() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let _fakes = Fakes::serve(&bus, fake);
    let unreadable = |_thread| Err(PlatformError::Unavailable { what: "a policy" });
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).reading_scheduling_with(unreadable);
    let (thread, nice) = (this_thread(), lower_priority());
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(ticket.task(), "RealtimeKit real-time", "asked for as a thread not real-time");
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "the request");
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(thread, nice)),
        "and its revert, which a read that fails again does not stop"
    );
}

#[test]
fn register_audio_thread_on_an_empty_bus_is_unavailable() {
    let bus = PrivateBus::start();
    assert_eq!(
        endpoints_on(&bus, DEFAULT_DEADLINE).register_audio_thread().unwrap_err(),
        PlatformError::Unavailable { what: "org.freedesktop.RealtimeKit1.RTTimeUSecMax" },
        "the promoter's own error: the private bus has no activation, so the first read answers \
         ServiceUnknown"
    );
}

#[test]
fn a_ticket_reverts_a_thread_whose_nice_level_is_below_the_minimum_to_the_minimum() {
    let bus = PrivateBus::start();
    let (thread, nice) = (this_thread(), lower_priority());
    assert!(nice < 19, "a nice level that a minimum can be above: {nice}");
    let (fake, mut calls) = FakeRtkit::new(Limits { min_nice_level: nice + 1, ..DEFAULTS }, None);
    let _fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "real-time");
    drop(ticket);
    assert_eq!(
        calls.try_recv(),
        Ok(Call::HighPriority(thread, nice + 1)),
        "the minimum: rtkit refuses the level the thread had, which is below it"
    );
    assert_eq!(fake.resume(), [], "granted, so the thread is off real-time and forgotten");
}

#[test]
fn a_promotion_answered_after_the_deadline_is_reverted() {
    let bus = PrivateBus::start();
    let gate = Arc::new(Notify::new());
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, Some(Gate::Realtime(Arc::clone(&gate))));
    let fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, SHORT), &fake);
    let (thread, nice) = (this_thread(), this_nice());
    assert_eq!(
        endpoints.register_audio_thread().unwrap_err(),
        PlatformError::DeadlineExceeded { call: "audio thread registration" },
        "rtkit has not answered"
    );
    gate.notify_one();
    assert_eq!(fakes.next(&mut calls), Ok(Some(Call::Realtime(thread, 10))), "the request it held");
    assert_eq!(
        fakes.next(&mut calls),
        Ok(Some(Call::HighPriority(thread, nice))),
        "the promotion rtkit granted after the call gave up is reverted at once"
    );
}

#[test]
fn a_late_promotion_is_reverted_after_the_endpoints_drop() {
    let bus = PrivateBus::start();
    let gate = Arc::new(Notify::new());
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, Some(Gate::Realtime(Arc::clone(&gate))));
    let fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, SHORT), &fake);
    let (thread, nice) = (this_thread(), this_nice());
    assert_eq!(
        endpoints.register_audio_thread().unwrap_err(),
        PlatformError::DeadlineExceeded { call: "audio thread registration" },
        "rtkit has not answered"
    );
    assert_eq!(
        fakes.next(&mut calls),
        Ok(Some(Call::Realtime(thread, 10))),
        "the request it holds"
    );
    // The bridge's last handle but the promoter's, which keeps the bridge's thread running.
    drop(endpoints);
    gate.notify_one();
    assert_eq!(
        fakes.next(&mut calls),
        Ok(Some(Call::HighPriority(thread, nice))),
        "the promotion rtkit granted after the call gave up is reverted all the same"
    );
}

#[test]
fn a_promotion_whose_connection_failed_is_reverted_over_the_bridges_next_one() {
    let bus = PrivateBus::start();
    let gate = Arc::new(Notify::new());
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, Some(Gate::Realtime(Arc::clone(&gate))));
    let fakes = Fakes::serve(&bus, fake.clone());
    let bridge = Bridge::on_private_bus(&bus).unwrap();
    let settings = LinuxAudioSettings { deadline: SHORT, ..LinuxAudioSettings::default() };
    let endpoints = LinuxAudioEndpoints::new(bridge.clone(), settings);
    let (thread, nice) = (this_thread(), lower_priority());
    assert_eq!(
        endpoints.register_audio_thread().unwrap_err(),
        PlatformError::DeadlineExceeded { call: "audio thread registration" },
        "rtkit has not answered"
    );
    assert_eq!(
        fakes.next(&mut calls),
        Ok(Some(Call::Realtime(thread, 10))),
        "the request it holds"
    );
    // The bridge's system-bus connection fails under the request.
    let closed = bridge.call("closing the system bus", DEFAULT_DEADLINE, |buses| async move {
        let _ignored = buses.system().await?.close().await;
        Ok(())
    });
    assert_eq!(closed, Ok(()), "the promoter's connection, which the bridge shares");
    fake.report_reads.store(true, Ordering::SeqCst);
    gate.notify_one();
    assert_eq!(
        fakes.next(&mut calls),
        Ok(Some(Call::HighPriority(thread, nice))),
        "the grant that came after the connection failed is reverted over a new one"
    );
    assert_eq!(
        fakes.next(&mut calls),
        Ok(Some(Call::Read("RTTimeUSecMax"))),
        "and the read after it"
    );
    assert_eq!(fake.resume(), [], "so the thread is off real-time and forgotten");
}

#[test]
fn a_ticket_that_holds_the_bridges_last_handle_leaves_a_slow_revert_to_finish() {
    let bus = PrivateBus::start();
    let gate = Arc::new(Notify::new());
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, Some(Gate::HighPriority(Arc::clone(&gate))));
    let fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let (thread, nice) = (this_thread(), lower_priority());
    let ticket = endpoints.register_audio_thread().unwrap();
    assert_eq!(calls.try_recv(), Ok(Call::Realtime(thread, 10)), "real-time");
    drop(endpoints);
    fake.report_reads.store(true, Ordering::SeqCst);
    // Waits REVERT_WAIT for the revert the gate holds, then drops the bridge's last handle but
    // the promoter's.
    drop(ticket);
    gate.notify_one();
    assert_eq!(fakes.next(&mut calls), Ok(Some(Call::HighPriority(thread, nice))), "the revert");
    assert_eq!(
        fakes.next(&mut calls),
        Ok(Some(Call::Read("RTTimeUSecMax"))),
        "and the read after it, which only a promoter that outlived the ticket's wait sends"
    );
    assert_eq!(fake.resume(), [], "so the thread is off real-time and forgotten");
}

#[test]
fn the_default_capture_is_the_servers_default_source() {
    let audio = FakeAudioServer::answering(HEADSET);
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    for category in [StreamCategory::Speech, StreamCategory::Communications] {
        assert_eq!(
            endpoints.default_capture(category),
            Ok(endpoint(SOURCE, "USB Headset Microphone", 1)),
            "the microphone, by its name and description, in mono, whatever the category: \
             {category:?}"
        );
    }
}

#[test]
fn the_loopback_is_the_default_sinks_monitor() {
    let audio = FakeAudioServer::answering(HEADSET);
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_render_loopback(),
        Ok(endpoint(MONITOR, "Monitor of USB Headset", 2)),
        "the source that records what the default sink plays, in stereo, not the microphone"
    );
}

#[test]
fn a_device_with_no_description_is_named_by_its_name() {
    let audio = FakeAudioServer::answering(Machine { described: false, ..HEADSET });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Ok(endpoint(SOURCE, SOURCE, 1)),
        "the microphone's name, for want of a description"
    );
    assert_eq!(
        endpoints.default_render_loopback(),
        Ok(endpoint(MONITOR, MONITOR, 2)),
        "and the monitor's"
    );
}

#[test]
fn a_server_with_no_defaults_answers_not_found() {
    let audio = FakeAudioServer::answering(Machine { sink: None, source: None, ..HEADSET });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Err(PlatformError::NotFound { what: "default capture endpoint" }),
        "as on a machine with no microphone"
    );
    assert_eq!(
        endpoints.default_render_loopback(),
        Err(PlatformError::NotFound { what: "default render loopback" }),
        "or no speakers"
    );
}

#[test]
fn a_default_sink_with_no_monitor_has_no_loopback() {
    let audio = FakeAudioServer::answering(Machine { monitored: false, ..HEADSET });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    assert_eq!(
        endpoints.default_render_loopback(),
        Err(PlatformError::NotFound { what: "default render loopback" }),
        "no source records what the default sink plays"
    );
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Ok(endpoint(SOURCE, "USB Headset Microphone", 1)),
        "and the microphone is there still"
    );
}

#[test]
fn with_no_audio_server_both_answer_unavailable() {
    let bus = PrivateBus::start();
    // In a folder that does not exist, so nothing listens there.
    let folder = format!("eileen-no-audio-server-{}", std::process::id());
    let socket = std::env::temp_dir().join(folder).join("native");
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(socket);
    let unavailable = Err(PlatformError::Unavailable { what: "the audio server" });
    assert_eq!(endpoints.default_capture(StreamCategory::Speech), unavailable, "no source");
    assert_eq!(endpoints.default_render_loopback(), unavailable, "and no monitor");
}

#[test]
fn a_server_that_never_answers_misses_the_deadline() {
    let audio = FakeAudioServer::start(|client, _| {
        client.answer(HEADSET, 0);
        // Reads each request and answers none, until the client closes.
        while client.read().is_some() {}
    });
    let bus = PrivateBus::start();
    let deadline = Duration::from_millis(300);
    let endpoints = endpoints_on(&bus, Deadline::after(deadline)).with_audio_server(audio.socket());
    let started = clock::system().mono().0;
    let late = endpoints.default_capture(StreamCategory::Speech);
    let waited = Duration::from_nanos(clock::system().mono().0 - started);
    assert_eq!(
        late,
        Err(PlatformError::DeadlineExceeded { call: "the audio server's information" }),
        "the defaults' request, unanswered"
    );
    assert!(waited >= deadline && waited < deadline * 5, "answered at the deadline: {waited:?}");
}

/// The deadline the next two tests give a call, and how much of it the server's handshake takes.
const SHARED: Duration = Duration::from_secs(1);
const LATE: Duration = Duration::from_millis(700);

/// `default_capture`, called through `run`, against a server that answers `AUTH` only after
/// [`LATE`] and the first request never, within [`SHARED`]: what it answered, and how long it took.
fn late_then_silent(
    run: impl FnOnce(
        &dyn Fn() -> Result<EndpointInfo, PlatformError>,
    ) -> Result<EndpointInfo, PlatformError>,
) -> (Result<EndpointInfo, PlatformError>, Duration) {
    let audio = FakeAudioServer::start(|client, _| {
        client.shake_hands_after(Some(LATE));
        while client.read().is_some() {}
    });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, Deadline::after(SHARED)).with_audio_server(audio.socket());
    let started = clock::system().mono().0;
    let answer = run(&|| endpoints.default_capture(StreamCategory::Speech));
    (answer, Duration::from_nanos(clock::system().mono().0 - started))
}

/// What `late_then_silent` should see: the request misses what the handshake left of the one
/// deadline, so the call ends at it, not at the handshake's wait and a whole deadline more.
fn assert_one_deadline(answer: &Result<EndpointInfo, PlatformError>, waited: Duration) {
    assert_eq!(
        answer,
        &Err(PlatformError::DeadlineExceeded { call: "the audio server's information" }),
        "the defaults' request, with what the slow handshake left"
    );
    assert!(
        waited >= SHARED && waited < SHARED + LATE * 2 / 3,
        "one deadline for the connect and the request together, not one each: {waited:?}"
    );
}

#[test]
fn a_calls_connect_and_requests_share_its_deadline() {
    let (answer, waited) = late_then_silent(|call| call());
    assert_one_deadline(&answer, waited);
}

#[test]
fn the_shared_deadline_is_kept_in_real_time_under_paused_tokio_time() {
    let (answer, waited) = late_then_silent(|call| {
        // A caller's test runtime, whose clock stands still while the call blocks it.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        runtime.block_on(async { call() })
    });
    assert_one_deadline(&answer, waited);
}

#[test]
fn one_connection_serves_each_call_until_it_ends_and_a_new_one_follows() {
    // The first client is hung up on after four requests, two calls' worth, as by a server
    // that restarts.
    let requests = |client: u32| if client == 0 { 4 } else { usize::MAX };
    let audio = FakeAudioServer::start(move |client, n| client.answer(HEADSET, requests(n)));
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    let microphone = Ok(endpoint(SOURCE, "USB Headset Microphone", 1));
    assert_eq!(endpoints.default_capture(StreamCategory::Speech), microphone, "connected");
    assert_eq!(endpoints.default_capture(StreamCategory::Speech), microphone, "again");
    assert_eq!(audio.clients(), 1, "both calls on the connection the first made");
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        microphone,
        "the call that finds the connection ended connects again and asks once more"
    );
    assert_eq!(audio.clients(), 2, "on a new connection");
}

#[test]
fn a_server_error_on_a_live_connection_is_the_answer_and_the_connection_is_kept() {
    let audio = FakeAudioServer::start(|client, _| {
        client.shake_hands();
        // PA_ERR_INTERNAL, which the client answers as `Io`, as it does a connection that ended.
        client.fail(10);
        client.serve(HEADSET, usize::MAX);
    });
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE).with_audio_server(audio.socket());
    let detail = "the server's error 10".to_owned();
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Err(PlatformError::Io { what: "the audio server's information", detail }),
        "the server's error, not asked again on a new connection"
    );
    assert_eq!(
        endpoints.default_capture(StreamCategory::Speech),
        Ok(endpoint(SOURCE, "USB Headset Microphone", 1)),
        "the next call"
    );
    assert_eq!(audio.clients(), 1, "on the connection kept, which lives on");
}

#[test]
fn opting_out_of_ducking_succeeds_and_opting_in_is_unavailable() {
    let bus = PrivateBus::start();
    let endpoints = endpoints_on(&bus, DEFAULT_DEADLINE);
    assert_eq!(endpoints.set_communications_ducking(true), Ok(()), "nothing ducks for Eileen");
    assert_eq!(
        endpoints.set_communications_ducking(false),
        Err(PlatformError::Unavailable { what: "communications ducking" }),
        "no ducking of the OS's to opt into"
    );
}
