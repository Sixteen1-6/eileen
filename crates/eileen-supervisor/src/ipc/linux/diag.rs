//! The owner of a loopback TCP connection on Linux (LINUX.md section 5): one `sock_diag` request
//! (`sock_diag(7)`) for the client's socket, which answers its user and inode, then a walk of the
//! user's `/proc/<pid>/fd` folders for the link `socket:[<inode>]`, as `ss -p` does. The request
//! and the answer are bytes built and read here, in safe code; the answer is read as untrusted
//! input that never panics the parser.
//!
//! No call maps a socket to its process, so the walk reads every descriptor of every process of
//! the user's, once per connection. A socket can be held by more than one process after a
//! `fork`, so a socket that two processes hold names no process.

use std::io;
use std::net::SocketAddrV4;
use std::os::fd::OwnedFd;
use std::time::Duration;

use rustix::fs::{Dir, Mode, OFlags};
use rustix::net::netlink::{self, SocketAddrNetlink};
use rustix::net::sockopt::{Timeout, set_socket_timeout};
use rustix::net::{AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType};

use super::os;
use crate::ipc::IpcError;

/// `SOCK_DIAG_BY_FAMILY`, the request's and the answer's message type.
const SOCK_DIAG_BY_FAMILY: u16 = 20;
/// `NLMSG_ERROR`, the type of an error or an acknowledgement.
const NLMSG_ERROR: u16 = 2;
/// `NLM_F_REQUEST`: no `NLM_F_DUMP`, so the kernel looks up the one socket.
const NLM_F_REQUEST: u16 = 1;
/// `AF_INET` and `IPPROTO_TCP`, as `inet_diag_req_v2` holds them.
const AF_INET: u8 = 2;
const IPPROTO_TCP: u8 = 6;
/// `ENOENT`, the kernel's answer for no such socket.
const ENOENT: i32 = 2;
/// The sequence number of the one request each socket sends.
const SEQUENCE: u32 = 1;

/// `struct nlmsghdr`'s length.
const HEADER: usize = 16;
/// `struct inet_diag_sockid`'s length: two ports, two 16-byte addresses, an interface and a
/// cookie.
const SOCKET_ID: usize = 48;
/// The request's length: the header and `struct inet_diag_req_v2`.
const REQUEST: usize = HEADER + 8 + SOCKET_ID;
/// `struct inet_diag_msg`'s length, and the offsets of its `idiag_uid` and `idiag_inode`.
const MESSAGE: usize = 4 + SOCKET_ID + 20;
const UID_AT: usize = 4 + SOCKET_ID + 12;
const INODE_AT: usize = UID_AT + 4;

/// The longest the kernel's answer takes to arrive: it is written during the send, so this is a
/// bound that is never reached, not a wait.
const ANSWER_WITHIN: Duration = Duration::from_secs(1);

/// What the kernel answered for the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// The socket, with its owner's user id and its inode, both 0 for one in `TIME_WAIT`.
    Socket { uid: u32, inode: u32 },
    /// No socket has these ends.
    NotFound,
    /// The request failed with this errno.
    Failed(i32),
}

/// The process that owns the client end of a loopback connection, whose server end is `local`
/// and client end `peer`: `None` when the kernel has no such socket, when it is not the user's,
/// and when not exactly one process of the user's holds it.
pub(in crate::ipc) fn tcp_client_pid(
    local: SocketAddrV4,
    peer: SocketAddrV4,
) -> Result<Option<u32>, IpcError> {
    let euid = rustix::process::geteuid().as_raw();
    match ask(peer, local)? {
        Answer::Socket { uid, inode } if uid == euid && inode != 0 => {
            Ok(match holders(inode, euid)?.as_slice() {
                [one] => Some(*one),
                _ => None,
            })
        }
        Answer::Socket { .. } | Answer::NotFound => Ok(None),
        Answer::Failed(errno) => {
            Err(IpcError::Os { call: "sock_diag", source: io::Error::from_raw_os_error(errno) })
        }
    }
}

/// Asks the kernel for the TCP socket whose own end is `src` and whose other end is `dst`.
fn ask(src: SocketAddrV4, dst: SocketAddrV4) -> Result<Answer, IpcError> {
    let flags = SocketFlags::CLOEXEC;
    let socket = rustix::net::socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        flags,
        Some(netlink::SOCK_DIAG),
    )
    .map_err(os("socket"))?;
    set_socket_timeout(&socket, Timeout::Recv, Some(ANSWER_WITHIN)).map_err(os("setsockopt"))?;
    let kernel = SocketAddrNetlink::new(0, 0);
    rustix::net::sendto(&socket, &request(src, dst), SendFlags::empty(), &kernel)
        .map_err(os("sendto"))?;
    let mut answer = vec![0_u8; 8192];
    let (len, _whole) =
        rustix::net::recv(&socket, &mut answer[..], RecvFlags::empty()).map_err(os("recv"))?;
    parse(answer.get(..len).unwrap_or_default(), src, dst).ok_or_else(|| IpcError::Os {
        call: "sock_diag",
        source: io::Error::new(io::ErrorKind::InvalidData, "the kernel's answer was not read"),
    })
}

/// The request for the one TCP socket whose own end is `src` and other end `dst`.
fn request(src: SocketAddrV4, dst: SocketAddrV4) -> Vec<u8> {
    let mut out = Vec::with_capacity(REQUEST);
    out.extend_from_slice(&u32::try_from(REQUEST).unwrap_or(0).to_ne_bytes());
    out.extend_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    out.extend_from_slice(&NLM_F_REQUEST.to_ne_bytes());
    out.extend_from_slice(&SEQUENCE.to_ne_bytes());
    out.extend_from_slice(&0_u32.to_ne_bytes());
    // Family, protocol, no extensions, padding, and every state.
    out.extend_from_slice(&[AF_INET, IPPROTO_TCP, 0, 0]);
    out.extend_from_slice(&u32::MAX.to_ne_bytes());
    out.extend_from_slice(&socket_id(src, dst));
    out
}

/// `struct inet_diag_sockid` for the two ends, with any interface and no cookie.
fn socket_id(src: SocketAddrV4, dst: SocketAddrV4) -> [u8; SOCKET_ID] {
    let mut id = [0_u8; SOCKET_ID];
    let parts: [(usize, &[u8]); 6] = [
        (0, &src.port().to_be_bytes()),
        (2, &dst.port().to_be_bytes()),
        (4, &src.ip().octets()),
        (20, &dst.ip().octets()),
        (40, &u32::MAX.to_ne_bytes()),
        (44, &u32::MAX.to_ne_bytes()),
    ];
    for (at, bytes) in parts {
        if let Some(place) = id.get_mut(at..at.saturating_add(bytes.len())) {
            place.copy_from_slice(bytes);
        }
    }
    id
}

/// The answer in `bytes` to [`request`] for `src` and `dst`, or `None` when no message in it
/// answers that request.
fn parse(mut bytes: &[u8], src: SocketAddrV4, dst: SocketAddrV4) -> Option<Answer> {
    let want = socket_id(src, dst);
    while bytes.len() >= HEADER {
        let len = usize::try_from(u32::from_ne_bytes(word(bytes, 0)?)).ok()?;
        let body = bytes.get(HEADER..len)?;
        let kind = u16::from_ne_bytes(bytes.get(4..6)?.try_into().ok()?);
        let sequence = u32::from_ne_bytes(word(bytes, 8)?);
        if sequence == SEQUENCE {
            match kind {
                NLMSG_ERROR => match i32::from_ne_bytes(word(body, 0)?).checked_neg()? {
                    0 => {}
                    ENOENT => return Some(Answer::NotFound),
                    errno => return Some(Answer::Failed(errno)),
                },
                SOCK_DIAG_BY_FAMILY if body.len() >= MESSAGE => {
                    // The same family and the same ports and addresses.
                    let ends = |id: &[u8]| id.get(..36).map(<[u8]>::to_vec);
                    if body.first() == Some(&AF_INET) && ends(body.get(4..)?) == ends(&want) {
                        let uid = u32::from_ne_bytes(word(body, UID_AT)?);
                        let inode = u32::from_ne_bytes(word(body, INODE_AT)?);
                        return Some(Answer::Socket { uid, inode });
                    }
                }
                _ => {}
            }
        }
        // Messages are aligned to 4 bytes.
        bytes = bytes.get(len.checked_add(3)? & !3..).unwrap_or_default();
    }
    None
}

/// The four bytes of `bytes` at `at`.
fn word(bytes: &[u8], at: usize) -> Option<[u8; 4]> {
    bytes.get(at..at.checked_add(4)?)?.try_into().ok()
}

/// The processes of user `euid` that hold the socket `inode`, stopping at the second.
fn holders(inode: u32, euid: u32) -> Result<Vec<u32>, IpcError> {
    let link = format!("socket:[{inode}]");
    let proc = open_folder(rustix::fs::CWD, "/proc").map_err(os("open"))?;
    let mut found = Vec::new();
    for entry in Dir::read_from(&proc).map_err(os("getdents64"))?.flatten() {
        let Some(pid) = entry.file_name().to_str().ok().and_then(|name| name.parse().ok()) else {
            continue;
        };
        if holds(&proc, pid, euid, link.as_bytes()) {
            found.push(pid);
            if found.len() > 1 {
                break;
            }
        }
    }
    Ok(found)
}

/// Whether process `pid`, when it is the user's, has a descriptor whose link reads `link`.
/// A process that ends during the walk, or whose folder is not the user's, holds nothing.
fn holds(proc: &OwnedFd, pid: u32, euid: u32, link: &[u8]) -> bool {
    let Ok(folder) = open_folder(proc, pid.to_string().as_str()) else { return false };
    if !rustix::fs::fstat(&folder).is_ok_and(|stat| stat.st_uid == euid) {
        return false;
    }
    let Ok(fds) = open_folder(&folder, "fd") else { return false };
    let Ok(entries) = Dir::read_from(&fds) else { return false };
    entries.flatten().any(|entry| {
        rustix::fs::readlinkat(&fds, entry.file_name(), Vec::new())
            .is_ok_and(|target| target.as_bytes() == link)
    })
}

/// Opens the folder `name` in `at` for reading its entries.
fn open_folder(at: impl std::os::fd::AsFd, name: &str) -> rustix::io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    rustix::fs::openat(at, name, flags, Mode::empty())
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddrV4};

    use proptest::prelude::*;

    use super::{
        Answer, HEADER, INODE_AT, MESSAGE, NLMSG_ERROR, REQUEST, SEQUENCE, SOCK_DIAG_BY_FAMILY,
        UID_AT, parse, request,
    };

    const CLIENT: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 40_000);
    const SERVER: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8_080);

    /// A message of `kind` with `body`, as the kernel frames it.
    fn message(kind: u16, sequence: u32, body: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(HEADER + body.len()).unwrap().to_ne_bytes().to_vec();
        out.extend_from_slice(&kind.to_ne_bytes());
        out.extend_from_slice(&0_u16.to_ne_bytes());
        out.extend_from_slice(&sequence.to_ne_bytes());
        out.extend_from_slice(&0_u32.to_ne_bytes());
        out.extend_from_slice(body);
        out.resize(out.len().next_multiple_of(4), 0);
        out
    }

    /// The kernel's `inet_diag_msg` for the socket of these ends.
    fn socket(src: SocketAddrV4, dst: SocketAddrV4, uid: u32, inode: u32) -> Vec<u8> {
        let asked = request(src, dst);
        let mut body = vec![0_u8; MESSAGE];
        body[0] = 2;
        body[4..52].copy_from_slice(&asked[24..72]);
        body[UID_AT..UID_AT + 4].copy_from_slice(&uid.to_ne_bytes());
        body[INODE_AT..INODE_AT + 4].copy_from_slice(&inode.to_ne_bytes());
        message(SOCK_DIAG_BY_FAMILY, SEQUENCE, &body)
    }

    #[test]
    fn the_request_asks_for_one_socket_by_its_ends() {
        let asked = request(CLIENT, SERVER);
        assert_eq!(asked.len(), REQUEST, "the header and inet_diag_req_v2");
        assert_eq!(asked[..4], 72_u32.to_ne_bytes(), "its length");
        assert_eq!(asked[4..6], SOCK_DIAG_BY_FAMILY.to_ne_bytes(), "a sock_diag request");
        assert_eq!(asked[6..8], 1_u16.to_ne_bytes(), "NLM_F_REQUEST without NLM_F_DUMP");
        assert_eq!(asked[16..18], [2, 6], "for IPv4 TCP");
        assert_eq!(asked[24..26], 40_000_u16.to_be_bytes(), "the socket's own port first");
        assert_eq!(asked[26..28], 8_080_u16.to_be_bytes(), "then its other end's");
        assert_eq!(asked[28..32], [127, 0, 0, 1], "and the addresses in network order");
        assert_eq!(asked[64..72], [0xff; 8], "with no cookie");
    }

    #[test]
    fn the_answer_names_the_socket_or_says_why_not() {
        let found = socket(CLIENT, SERVER, 1000, 4242);
        assert_eq!(
            parse(&found, CLIENT, SERVER),
            Some(Answer::Socket { uid: 1000, inode: 4242 }),
            "its user and inode"
        );
        let missing = message(NLMSG_ERROR, SEQUENCE, &(-2_i32).to_ne_bytes());
        assert_eq!(parse(&missing, CLIENT, SERVER), Some(Answer::NotFound), "ENOENT");
        let refused = message(NLMSG_ERROR, SEQUENCE, &(-13_i32).to_ne_bytes());
        assert_eq!(parse(&refused, CLIENT, SERVER), Some(Answer::Failed(13)), "another errno");
        let mut acked = message(NLMSG_ERROR, SEQUENCE, &0_i32.to_ne_bytes());
        acked.extend_from_slice(&found);
        assert_eq!(
            parse(&acked, CLIENT, SERVER),
            Some(Answer::Socket { uid: 1000, inode: 4242 }),
            "an acknowledgement is passed over"
        );
    }

    #[test]
    fn an_answer_for_another_request_or_socket_is_passed_over() {
        let other = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 40_001);
        assert_eq!(parse(&socket(other, SERVER, 1000, 1), CLIENT, SERVER), None, "other ends");
        let mut late = socket(CLIENT, SERVER, 1000, 1);
        late[8..12].copy_from_slice(&7_u32.to_ne_bytes());
        assert_eq!(parse(&late, CLIENT, SERVER), None, "another sequence number");
        let mut short = socket(CLIENT, SERVER, 1000, 1);
        short[..4].copy_from_slice(&u32::try_from(HEADER + 8).unwrap().to_ne_bytes());
        assert_eq!(parse(&short, CLIENT, SERVER), None, "a body too short for inet_diag_msg");
        let mut long = socket(CLIENT, SERVER, 1000, 1);
        long[..4].copy_from_slice(&4096_u32.to_ne_bytes());
        assert_eq!(parse(&long, CLIENT, SERVER), None, "a length past the bytes");
        long[..4].copy_from_slice(&3_u32.to_ne_bytes());
        assert_eq!(parse(&long, CLIENT, SERVER), None, "a length shorter than its header");
    }

    proptest! {
        #[test]
        fn any_bytes_parse_without_a_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _read = parse(&bytes, CLIENT, SERVER);
        }

        #[test]
        fn a_socket_after_other_messages_is_found(
            noise in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..40), 0..4),
            uid: u32,
            inode: u32,
        ) {
            let mut bytes = Vec::new();
            for body in &noise {
                bytes.extend_from_slice(&message(SOCK_DIAG_BY_FAMILY, SEQUENCE + 1, body));
            }
            bytes.extend_from_slice(&socket(CLIENT, SERVER, uid, inode));
            prop_assert_eq!(parse(&bytes, CLIENT, SERVER), Some(Answer::Socket { uid, inode }));
        }
    }
}
