//! `ThreadId` live: which ids name a thread of this process, and the scheduling of the calling
//! thread and of a thread that has ended, read from procfs on this machine.

use std::time::Duration;

use eileen_audio_linux::{Scheduling, ThreadId};
use eileen_platform::PlatformError;
use eileen_stdx::thread::spawn_named;
use tokio::time::Instant;

use crate::endpoints::OtherThread;

/// How long a thread that has ended may still be listed in `/proc/self/task` after its join.
const UNLISTED: Duration = Duration::from_secs(5);

/// Reads the scheduling of `ended`, a thread already joined, until the read fails, at most for
/// [`UNLISTED`], and returns the last read. `join` returns once the kernel has cleared the
/// thread's id, a little before it takes the thread out of `/proc/self/task`.
pub(super) fn read_once_unlisted(ended: ThreadId) -> Result<Scheduling, PlatformError> {
    let until = Instant::now() + UNLISTED;
    loop {
        let read = ended.scheduling();
        if read.is_err() || Instant::now() >= until {
            return read;
        }
        std::thread::yield_now();
    }
}

#[test]
fn the_calling_threads_own_policy_reads_as_sched_other() {
    assert_eq!(
        ThreadId::current().scheduling(),
        Ok(Scheduling::Other),
        "a test's thread has the default policy: only rtkit or a privilege makes one real-time, \
         and the build guard lowers its nice level alone"
    );
}

/// Every thread a test can make is under `SCHED_OTHER`, so only a thread that is gone tells a read
/// of the given thread from a read of the caller's.
#[test]
fn a_thread_that_has_ended_reads_as_an_io_error() {
    let ended = spawn_named("ended", ThreadId::current).unwrap().join().unwrap();
    assert_ne!(ended, ThreadId::current());
    let read = read_once_unlisted(ended);
    assert!(
        matches!(read, Err(PlatformError::Io { what: "/proc/self/task/<tid>/stat", .. })),
        "the read follows the id it is given, and the thread is gone: {read:?}"
    );
}

#[test]
fn an_id_names_a_living_thread_of_this_process() {
    let other = OtherThread::start();
    let named = ThreadId::of_this_process(other.id).unwrap();
    assert_eq!(named.get(), other.id, "the thread that told it");
    assert_eq!(named.nice(), Ok(other.nice), "whose nice level is its own");
    let this = ThreadId::current();
    assert_ne!(named, this);
    assert_eq!(ThreadId::of_this_process(this.get()), Ok(this), "and the calling thread's own id");
}

#[test]
fn an_id_no_thread_of_this_process_has_is_not_found() {
    let ended = spawn_named("ended", ThreadId::current).unwrap().join().unwrap();
    read_once_unlisted(ended).unwrap_err();
    let parent = rustix::process::getppid().unwrap().as_raw_pid();
    assert!(std::fs::exists(format!("/proc/{parent}")).unwrap(), "another process, which runs");
    let largest = u64::from(i32::MAX.unsigned_abs());
    let cases = [
        ("a thread's that has ended", ended.get()),
        ("another process's", u64::from(parent.unsigned_abs())),
        ("0, which rtkit takes for the main thread", 0),
        ("past the kernel's largest, 4194304", largest),
        ("past any pid_t", largest + 1),
        ("past any pid_t, and all ones", u64::MAX),
    ];
    for (whose, id) in cases {
        assert_eq!(
            ThreadId::of_this_process(id),
            Err(PlatformError::NotFound { what: "a thread of this process" }),
            "{whose}: {id}"
        );
    }
}
