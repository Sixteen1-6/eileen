//! The display half in tokio's paused time, told of each uevent through its reader's channel by
//! the test, and the reader on one end of a socket pair whose other end the test sends on as the
//! kernel would. Each count takes the next answer the test sends, waiting for it, so the test
//! says what every count reads and when one may end; a count the test did not expect waits for
//! good, which the state checks show. The kernel's own socket is checked for its one rule, the
//! sender, over a socket of the test's own that the kernel never sends to.

use std::os::fd::OwnedFd;
use std::pin::Pin;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};

use eileen_dbus_linux::Stream as _;
use rustix::io::Errno;
use rustix::net::netlink::{self, SocketAddrNetlink};
use rustix::net::{
    AddressFamily, SendFlags, SocketAddrAny, SocketAddrUnix, SocketFlags, SocketType,
};
use tokio::time::{Instant, timeout};

use super::reader::{self, Read, Reader, from_kernel, read_of, receive};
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

/// The display half, counted from `first`, whose counts each take the next answer the test
/// sends; where the test tells it of a uevent, as its reader would; and where the answers go.
fn displays(first: u8) -> (DisplayChanges, tokio::sync::mpsc::Sender<()>, SyncSender<u8>) {
    let (answer, answers) = mpsc::sync_channel(8);
    let answers = Mutex::new(answers);
    let count: Count = Arc::new(move || answers.lock().unwrap().recv().unwrap_or(u8::MAX));
    let (tell, heard) = tokio::sync::mpsc::channel(1);
    let reader = Reader { heard, _stop: pair().0 };
    (DisplayChanges::new(Listening { reader, count, first }), tell, answer)
}

/// The next change, with no timer: a wait for one that never comes ends at nextest's
/// slow-timeout.
async fn next(displays: &mut DisplayChanges) -> Option<u8> {
    std::future::poll_fn(|cx| Pin::new(&mut *displays).poll_next(cx)).await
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
    assert!(timeout(SETTLE / 2, next(&mut displays)).await.is_err(), "not while the burst goes on");
    heard.try_send(()).unwrap();
    answer.send(3).unwrap();
    assert_eq!(next(&mut displays).await, Some(3), "one count, of the burst's end");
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
        assert!(timeout(SETTLE / 2, next(&mut displays)).await.is_err(), "no count yet");
    }
    answer.send(2).unwrap();
    assert_eq!(next(&mut displays).await, Some(2), "the count, at last");
    assert_eq!(start.elapsed(), SETTLE_MAX, "SETTLE_MAX after the first");
}

#[tokio::test(start_paused = true)]
async fn a_count_that_finds_the_same_number_is_no_change() {
    let (mut displays, heard, answer) = displays(1);
    heard.try_send(()).unwrap();
    answer.send(1).unwrap();
    // The count runs and finds 1, which this poll or the next one takes.
    assert!(timeout(SETTLE * 2, next(&mut displays)).await.is_err(), "no change");
    heard.try_send(()).unwrap();
    answer.send(2).unwrap();
    assert_eq!(next(&mut displays).await, Some(2), "the next change, not the count of 1");
}

#[tokio::test(start_paused = true)]
async fn a_drm_uevent_during_a_count_starts_a_burst_after_it() {
    let (mut displays, heard, answer) = displays(1);
    heard.try_send(()).unwrap();
    // The burst's count starts at SETTLE and waits for its answer.
    assert!(timeout(SETTLE * 2, next(&mut displays)).await.is_err(), "the count waits");
    heard.try_send(()).unwrap();
    assert!(timeout(SETTLE, next(&mut displays)).await.is_err(), "heard during the count");
    assert!(displays.again && displays.burst.is_none(), "kept for after the count");
    answer.send(2).unwrap();
    assert_eq!(next(&mut displays).await, Some(2), "the count under way");
    assert!(displays.burst.is_some(), "and a burst for the uevent heard during it");
    answer.send(3).unwrap();
    assert_eq!(next(&mut displays).await, Some(3), "whose count follows");
}

#[tokio::test(start_paused = true)]
async fn the_half_ends_with_its_reader_after_its_last_count() {
    let (mut displays, heard, answer) = displays(1);
    heard.try_send(()).unwrap();
    drop(heard);
    answer.send(2).unwrap();
    assert_eq!(next(&mut displays).await, Some(2), "the last burst's count");
    assert_eq!(next(&mut displays).await, None, "then the end");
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

#[test]
fn a_drm_uevent_a_process_sends_to_the_kernels_socket_is_not_taken() {
    // A uevent socket on no group, so only the test's own message reaches it.
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let uevents = Some(netlink::KOBJECT_UEVENT);
    let open = || rustix::net::socket_with(AddressFamily::NETLINK, SocketType::RAW, flags, uevents);
    let socket = open().unwrap();
    rustix::net::bind(&socket, &SocketAddrNetlink::new(0, 0)).unwrap();
    let address = rustix::net::getsockname(&socket).unwrap();
    let port = SocketAddrNetlink::try_from(address).unwrap().pid();
    let process = open().unwrap();
    let to = SocketAddrNetlink::new(port, 0);
    rustix::net::sendto(&process, &hotplug(), SendFlags::empty(), &to).unwrap();
    let mut buffer = vec![0; MAX_MESSAGE];
    let read = receive(&socket, &mut buffer, true).map_err(|error| error.kind());
    assert_eq!(read, Ok(Read::Other), "from the process's port id, not the kernel's");
    let read = receive(&socket, &mut buffer, true).map_err(|error| error.kind());
    assert_eq!(read, Err(std::io::ErrorKind::WouldBlock), "and nothing else");
}
