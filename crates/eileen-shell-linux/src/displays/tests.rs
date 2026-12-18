//! The display half in tokio's paused time, told of each uevent through its reader's channel by
//! the test, and the reader on one end of a socket pair whose other end the test sends on as the
//! kernel would. Each count takes the next answer the test sends, waiting for it, so the test
//! says what every count reads and when one may end; a count the test did not expect waits for
//! good, which the state checks show. A count's thread runs in real time while tokio's paused
//! clock jumps to the next timer whenever the test's task waits with nothing awake, the count's
//! deadline among them, so the test lets its task wait only once the half has taken every answer
//! the test has given ([`next`]). The kernel's socket's one rule of its own, the sender, is
//! checked on the addresses a read gives: no unprivileged test can send to a uevent socket.

use std::collections::VecDeque;
use std::os::fd::OwnedFd;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};

use eileen_dbus_linux::{DEFAULT_DEADLINE, Stream as _};
use rustix::io::Errno;
use rustix::net::netlink::SocketAddrNetlink;
use rustix::net::{
    AddressFamily, SendFlags, SocketAddrAny, SocketAddrUnix, SocketFlags, SocketType,
};
use tokio::time::{Instant, timeout};

use super::reader::{self, Read, Reader, from_kernel, read_of};
use super::{Count, DisplayChanges, Listening, SETTLE, SETTLE_MAX};
use crate::uevent::{MAX_MESSAGE, write_uevent};

/// A card's path, as i915 names it.
const CARD: &[u8] = b"/devices/pci0000:00/0000:00:02.0/drm/card1";

/// A uevent of `subsystem`, as the kernel sends one.
fn uevent(action: &[u8], subsystem: &[u8]) -> Vec<u8> {
    let fields: [(&[u8], &[u8]); 4] =
        [(b"ACTION", action), (b"SUBSYSTEM", subsystem), (b"HOTPLUG", b"1"), (b"SEQNUM", b"5122")];
    write_uevent(action, CARD, &fields)
}

/// The kernel's hotplug uevent of a card.
fn hotplug() -> Vec<u8> {
    uevent(b"change", b"drm")
}

/// Two ends of a socket that keeps each message whole, as a netlink socket does, and ends when
/// one end closes, which a netlink socket never does.
fn pair() -> (OwnedFd, OwnedFd) {
    let (flags, kind) = (SocketFlags::CLOEXEC, SocketType::SEQPACKET);
    rustix::net::socketpair(AddressFamily::UNIX, kind, flags, None).unwrap()
}

/// The answers the test gives the counts, one each, in order.
#[derive(Default)]
struct Answers {
    queue: Mutex<Queue>,
    sent: Condvar,
}

#[derive(Default)]
struct Queue {
    answers: VecDeque<u8>,
    /// Whether a count waits for an answer.
    waiting: bool,
    /// Whether the test has ended, which a count waiting meanwhile answers `u8::MAX` to.
    ended: bool,
}

impl Answers {
    /// The next answer, once the test sends it.
    fn take(&self) -> u8 {
        let mut queue = self.queue.lock().unwrap();
        queue.waiting = true;
        while queue.answers.is_empty() && !queue.ended {
            queue = self.sent.wait(queue).unwrap();
        }
        queue.waiting = false;
        queue.answers.pop_front().unwrap_or(u8::MAX)
    }

    /// Whether a count waits for an answer the test has not sent.
    fn held(&self) -> bool {
        let queue = self.queue.lock().unwrap();
        queue.waiting && queue.answers.is_empty()
    }
}

/// The test's end of [`Answers`]: dropped, it releases every count still waiting.
struct Answer(Arc<Answers>);

impl Answer {
    fn send(&self, count: u8) {
        self.0.queue.lock().unwrap().answers.push_back(count);
        self.0.sent.notify_all();
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.0.queue.lock().unwrap().ended = true;
        self.0.sent.notify_all();
    }
}

/// The display half, counted from `first`, whose counts each take the next answer the test
/// sends; where the test tells it of a uevent, as its reader would; and where the answers go.
fn displays(first: u8) -> (DisplayChanges, tokio::sync::mpsc::Sender<()>, Answer) {
    let answers = Arc::new(Answers::default());
    let counting = Arc::clone(&answers);
    let count: Count = Arc::new(move || counting.take());
    let (tell, heard) = tokio::sync::mpsc::channel(1);
    let reader = Reader { heard, _stop: pair().0 };
    (DisplayChanges::new(Listening { reader, count, first }), tell, Answer(answers))
}

/// The next change, with no timer: a wait for one that never comes ends at nextest's
/// slow-timeout. While a count is under way and not held for an answer the test has yet to send,
/// it polls again until the half has taken the count's answer, so the clock moves only when no
/// thread of the test's can change what the half does next. An answer in the channel is not
/// enough: its sender wakes the task only after it puts the answer there, and the paused clock
/// jumps on in between. Unconstrained, so tokio's task budget never holds back the poll that
/// takes it.
async fn next(displays: &mut DisplayChanges, answer: &Answer) -> Option<u8> {
    tokio::task::coop::unconstrained(std::future::poll_fn(|cx| {
        loop {
            let poll = Pin::new(&mut *displays).poll_next(cx);
            if poll.is_ready() || displays.counting.is_none() || answer.0.held() {
                return poll;
            }
            std::thread::yield_now();
        }
    }))
    .await
}

/// Whether the half waits for nothing: no burst, no count under way and none to come.
fn idle(displays: &DisplayChanges) -> bool {
    displays.burst.is_none() && displays.counting.is_none() && !displays.again
}

#[tokio::test(start_paused = true)]
async fn a_burst_of_drm_uevents_is_one_count_once_it_is_quiet() {
    let (mut displays, heard, answer) = displays(1);
    let start = Instant::now();
    heard.try_send(()).unwrap();
    assert!(
        timeout(SETTLE / 2, next(&mut displays, &answer)).await.is_err(),
        "not while the burst goes on"
    );
    heard.try_send(()).unwrap();
    answer.send(3);
    assert_eq!(next(&mut displays, &answer).await, Some(3), "one count, of the burst's end");
    assert_eq!(start.elapsed(), SETTLE / 2 + SETTLE, "SETTLE after the burst's last uevent");
    assert!(idle(&displays), "no second count");
}

#[tokio::test(start_paused = true)]
async fn uevents_that_keep_coming_are_counted_settle_max_after_the_first() {
    let (mut displays, heard, answer) = displays(1);
    let start = Instant::now();
    // The last comes SETTLE / 2 before SETTLE_MAX, which is earlier than SETTLE after it.
    while start.elapsed() < SETTLE_MAX {
        heard.try_send(()).unwrap();
        assert!(timeout(SETTLE / 2, next(&mut displays, &answer)).await.is_err(), "no count yet");
    }
    answer.send(2);
    assert_eq!(next(&mut displays, &answer).await, Some(2), "the count, at last");
    assert_eq!(start.elapsed(), SETTLE_MAX, "SETTLE_MAX after the first");
}

#[tokio::test(start_paused = true)]
async fn a_count_that_finds_the_same_number_is_no_change() {
    let (mut displays, heard, answer) = displays(1);
    heard.try_send(()).unwrap();
    answer.send(1);
    // The count runs and finds 1, which this poll or the next one takes.
    assert!(timeout(SETTLE * 2, next(&mut displays, &answer)).await.is_err(), "no change");
    heard.try_send(()).unwrap();
    answer.send(2);
    assert_eq!(next(&mut displays, &answer).await, Some(2), "the next change, not the count of 1");
}

#[tokio::test(start_paused = true)]
async fn a_drm_uevent_during_a_count_starts_a_burst_after_it() {
    let (mut displays, heard, answer) = displays(1);
    heard.try_send(()).unwrap();
    // The burst's count starts at SETTLE and waits for its answer.
    assert!(timeout(SETTLE * 2, next(&mut displays, &answer)).await.is_err(), "the count waits");
    heard.try_send(()).unwrap();
    assert!(timeout(SETTLE, next(&mut displays, &answer)).await.is_err(), "heard during the count");
    assert!(displays.again && displays.burst.is_none(), "kept for after the count");
    answer.send(2);
    assert_eq!(next(&mut displays, &answer).await, Some(2), "the count under way");
    assert!(displays.burst.is_some(), "and a burst for the uevent heard during it");
    answer.send(3);
    assert_eq!(next(&mut displays, &answer).await, Some(3), "whose count follows");
}

#[tokio::test(start_paused = true)]
async fn the_half_ends_with_its_reader_after_its_last_count() {
    let (mut displays, heard, answer) = displays(1);
    heard.try_send(()).unwrap();
    drop(heard);
    answer.send(2);
    assert_eq!(next(&mut displays, &answer).await, Some(2), "the last burst's count");
    assert_eq!(next(&mut displays, &answer).await, None, "then the end");
}

#[tokio::test(start_paused = true)]
async fn a_count_past_its_deadline_is_given_up_and_the_half_ends_with_its_reader() {
    // The count waits for an answer the test never sends, until `answer` drops at the end.
    let (mut displays, heard, answer) = displays(1);
    let start = Instant::now();
    heard.try_send(()).unwrap();
    drop(heard);
    assert_eq!(next(&mut displays, &answer).await, None, "given up, then the end");
    assert_eq!(start.elapsed(), SETTLE + DEFAULT_DEADLINE.budget(), "at the count's deadline");
    assert!(displays.logged, "and logged");
}

#[tokio::test(start_paused = true)]
async fn while_a_count_given_up_runs_no_other_starts_and_the_first_uevent_after_it_counts() {
    let (mut displays, heard, answer) = displays(1);
    heard.try_send(()).unwrap();
    let given_up = SETTLE + DEFAULT_DEADLINE.budget();
    assert!(timeout(given_up + SETTLE, next(&mut displays, &answer)).await.is_err(), "no answer");
    assert!(displays.counting.is_none(), "given up at its deadline");
    assert!(displays.busy.load(Ordering::Acquire), "while its thread still runs");
    heard.try_send(()).unwrap();
    assert!(timeout(SETTLE * 2, next(&mut displays, &answer)).await.is_err(), "no change");
    assert!(idle(&displays), "and no count beside the one given up");
    // The count given up returns, with an answer no one waits for.
    answer.send(5);
    while displays.busy.load(Ordering::Acquire) {
        std::thread::yield_now();
    }
    heard.try_send(()).unwrap();
    answer.send(2);
    assert_eq!(
        next(&mut displays, &answer).await,
        Some(2),
        "the first uevent after it counts anew"
    );
}

/// The reader of one end of a socket pair, its messages counting as the kernel's, and the
/// other end.
fn reading() -> (Reader, OwnedFd) {
    let (socket, kernel) = pair();
    (reader::start(socket, false).unwrap(), kernel)
}

fn send(kernel: &OwnedFd, message: &[u8]) {
    rustix::net::send(kernel, message, SendFlags::NOSIGNAL).unwrap();
}

#[test]
fn the_reader_tells_only_of_drm_uevents_and_ends_with_its_socket() {
    let (mut reader, kernel) = reading();
    send(&kernel, &hotplug());
    assert_eq!(reader.heard.blocking_recv(), Some(()), "a drm uevent");
    send(&kernel, &uevent(b"add", b"usb"));
    send(&kernel, &uevent(b"change", b"power_supply"));
    send(&kernel, b"libudev\0\xfe\xed\xca\xfeSUBSYSTEM=drm\0");
    send(&kernel, b"change /devices/x\0SUBSYSTEM=drm\0");
    send(&kernel, &[&hotplug()[..], &vec![b'x'; MAX_MESSAGE]].concat());
    drop(kernel);
    assert_eq!(reader.heard.blocking_recv(), None, "nothing of the others, then the end");
}

#[test]
fn the_reader_ends_when_its_stop_drops() {
    let (Reader { mut heard, _stop: stop }, _kernel) = reading();
    drop(stop);
    assert_eq!(heard.blocking_recv(), None, "the reader ended, dropping its end of the channel");
}

/// A netlink sender at port id `pid`.
fn netlink(pid: u32) -> SocketAddrAny {
    SocketAddrNetlink::new(pid, 1).into()
}

#[test]
fn the_kernel_is_the_sender_at_port_id_0() {
    assert!(from_kernel(Some(netlink(0))), "the kernel");
    assert!(
        !from_kernel(Some(netlink(4242))),
        "a process's socket, which the kernel numbers from 1"
    );
    assert!(!from_kernel(Some(SocketAddrUnix::new_unnamed().into())), "a Unix socket");
    assert!(!from_kernel(None), "no sender");
}

#[test]
fn each_read_is_a_drm_uevent_or_not_and_an_overflow_counts_as_one() {
    let message = hotplug();
    let length = message.len();
    let read = |received, kernel| read_of(received, &message, kernel).map_err(|e| e.kind());
    assert_eq!(read(Ok((length, length, Some(netlink(0)))), true), Ok(Read::Drm), "the kernel's");
    assert_eq!(
        read(Ok((length, length, Some(netlink(4242)))), true),
        Ok(Read::Other),
        "a process's"
    );
    assert_eq!(read(Ok((length, length, None)), false), Ok(Read::Drm), "a test's socket's");
    assert_eq!(
        read(Ok((length, length + 1, Some(netlink(0)))), true),
        Ok(Read::Other),
        "cut short"
    );
    assert_eq!(read(Ok((0, 0, None)), false), Ok(Read::End), "a test's socket's end");
    assert_eq!(
        read(Ok((0, 0, Some(netlink(4242)))), true),
        Ok(Read::Other),
        "the kernel's has none"
    );
    assert_eq!(read(Err(Errno::NOBUFS), true), Ok(Read::Lost), "the kernel dropped some");
    assert_eq!(read(Err(Errno::INTR), true), Ok(Read::Other), "interrupted");
    let would_block = Err(std::io::ErrorKind::WouldBlock);
    assert_eq!(read(Err(Errno::AGAIN), true), would_block, "nothing waits");
    assert!(read(Err(Errno::BADF), true).is_err(), "the socket failed");
}
