//! The owner of a loopback TCP connection on Linux (LINUX.md section 5): one `sock_diag` request
//! (`sock_diag(7)`) for the client's socket, which answers its user and inode, then a walk of the
//! user's `/proc/<pid>/fd` folders for the link `socket:[<inode>]`, as `ss -p` does. The request
//! and the answer are bytes built and read here, in safe code; the answer is read as untrusted
//! input that never panics the parser, whose fuzz target is `linux_sock_diag`
//! (`crate::fuzz_entry`).
//!
//! A request without `NLM_F_DUMP` gets one answer, and the kernel's lookup behind it can find a
//! socket other than the one asked for: a listener bound at the client end's address and port,
//! when no connection has these ends, whose answer then names other ends. An IPv6 socket that
//! connected through IPv4-mapped addresses is found too, and answered as IPv6 with the mapped
//! addresses: it is the client, and is named.
//!
//! No call maps a socket to its process, so the walk reads every descriptor of every process of
//! the user's, once per connection. A socket can be held by more than one process after a
//! `fork`, so a socket that two processes hold names no process. The walk counts only the
//! processes whose descriptors it can read: one of the user's that is not dumpable holds a
//! socket it does not see.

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
/// `AF_INET` and `IPPROTO_TCP`, as `inet_diag_req_v2` holds them, and `AF_INET6`, the family
/// of a dual-stack socket's answer.
const AF_INET: u8 = 2;
const AF_INET6: u8 = 10;
const IPPROTO_TCP: u8 = 6;
/// `ENOENT`, the kernel's answer for no such socket.
const ENOENT: i32 = 2;
/// The sequence number of the one request each socket sends.
pub(crate) const SEQUENCE: u32 = 1;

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
pub(crate) enum Answer {
    /// The socket, with its owner's user id and its inode, both 0 for one in `TIME_WAIT`.
    Socket { uid: u32, inode: u32 },
    /// No socket has these ends.
    NotFound,
    /// The request failed with this errno.
    Failed(i32),
}

/// The process that owns the client end of a loopback connection, whose server end is `local`
/// and client end `peer`: `None` when the kernel has no such socket, when it is not the user's,
/// and when not exactly one process of the user's whose descriptors can be read holds it.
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
    parse(&exchange(src, dst)?, src, dst).ok_or_else(|| IpcError::Os {
        call: "sock_diag",
        source: io::Error::new(io::ErrorKind::InvalidData, "the kernel's answer was not read"),
    })
}

/// Sends the kernel [`request`] for `src` and `dst`, and answers its reply as it came.
fn exchange(src: SocketAddrV4, dst: SocketAddrV4) -> Result<Vec<u8>, IpcError> {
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
    answer.truncate(len);
    Ok(answer)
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
/// answers that request. The one socket in the answer is [`Answer::NotFound`] unless it has the
/// asked ends, as IPv4 or as their IPv4-mapped IPv6 forms.
pub(crate) fn parse(mut bytes: &[u8], src: SocketAddrV4, dst: SocketAddrV4) -> Option<Answer> {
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
                    if !has_ends(body, src, dst) {
                        return Some(Answer::NotFound);
                    }
                    let uid = u32::from_ne_bytes(word(body, UID_AT)?);
                    let inode = u32::from_ne_bytes(word(body, INODE_AT)?);
                    return Some(Answer::Socket { uid, inode });
                }
                _ => {}
            }
        }
        // Messages are aligned to 4 bytes.
        bytes = bytes.get(len.checked_add(3)? & !3..).unwrap_or_default();
    }
    None
}

/// Whether the `inet_diag_msg` in `body` is the socket whose own end is `src` and other end
/// `dst`: IPv4 with those ports and addresses, or IPv6 with those ports and the addresses'
/// IPv4-mapped forms (`::ffff:a.b.c.d`).
fn has_ends(body: &[u8], src: SocketAddrV4, dst: SocketAddrV4) -> bool {
    let address = |of: SocketAddrV4| match body.first() {
        Some(&AF_INET) => Some([of.ip().octets().as_slice(), &[0; 12]].concat()),
        Some(&AF_INET6) => Some(of.ip().to_ipv6_mapped().octets().to_vec()),
        _ => None,
    };
    let (Some(own), Some(other)) = (address(src), address(dst)) else { return false };
    let ends = [&src.port().to_be_bytes()[..], &dst.port().to_be_bytes(), &own, &other].concat();
    // The two ports and the two 16-byte addresses after the family, state, timer and retries.
    body.get(4..40) == Some(ends.as_slice())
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
/// A process that ends during the walk, whose folder is not the user's, or whose `fd` folder
/// cannot be read, as a process that is not dumpable gives it to root, holds nothing.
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
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
    use std::path::PathBuf;

    use proptest::prelude::*;

    use super::{
        Answer, HEADER, INODE_AT, MESSAGE, NLMSG_ERROR, REQUEST, SEQUENCE, SOCK_DIAG_BY_FAMILY,
        UID_AT, exchange, parse, request,
    };
    use crate::fuzz_entry::linux_sock_diag;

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

    /// The kernel's `inet_diag_msg` for the IPv4 socket of these ends.
    fn socket(src: SocketAddrV4, dst: SocketAddrV4, uid: u32, inode: u32) -> Vec<u8> {
        let v4 = |end: SocketAddrV4| {
            let mut address = [0_u8; 16];
            address[..4].copy_from_slice(&end.ip().octets());
            address
        };
        answer(2, [src.port(), dst.port()], [v4(src), v4(dst)], uid, inode)
    }

    /// The kernel's `inet_diag_msg` for a socket of `family` with these ports and addresses.
    fn answer(
        family: u8,
        ports: [u16; 2],
        addresses: [[u8; 16]; 2],
        uid: u32,
        inode: u32,
    ) -> Vec<u8> {
        let mut body = vec![0_u8; MESSAGE];
        body[0] = family;
        body[4..6].copy_from_slice(&ports[0].to_be_bytes());
        body[6..8].copy_from_slice(&ports[1].to_be_bytes());
        body[8..24].copy_from_slice(&addresses[0]);
        body[24..40].copy_from_slice(&addresses[1]);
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
    fn a_socket_with_other_ends_is_no_such_socket() {
        // The kernel answers a lookup with no match by a listener at the client end, if any.
        let other = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 40_001);
        let other = socket(other, SERVER, 1000, 1);
        assert_eq!(parse(&other, CLIENT, SERVER), Some(Answer::NotFound), "another port");
        let anywhere = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0);
        let listener = socket(CLIENT, anywhere, 1000, 1);
        assert_eq!(parse(&listener, CLIENT, SERVER), Some(Answer::NotFound), "a listener");
        let loopback6 = std::net::Ipv6Addr::LOCALHOST.octets();
        let six = answer(10, [40_000, 8_080], [loopback6, loopback6], 1000, 1);
        assert_eq!(parse(&six, CLIENT, SERVER), Some(Answer::NotFound), "IPv6 addresses");
        let mapped = Ipv4Addr::LOCALHOST.to_ipv6_mapped().octets();
        let unknown = answer(1, [40_000, 8_080], [mapped, mapped], 1000, 1);
        assert_eq!(parse(&unknown, CLIENT, SERVER), Some(Answer::NotFound), "another family");
        let mut v4 = [0_u8; 16];
        v4[..4].copy_from_slice(&[127, 0, 0, 1]);
        let mixed = answer(10, [40_000, 8_080], [v4, v4], 1000, 1);
        assert_eq!(parse(&mixed, CLIENT, SERVER), Some(Answer::NotFound), "IPv4 bytes as IPv6");
    }

    #[test]
    fn a_dual_stack_socket_is_named_by_its_mapped_ends() {
        let mapped = Ipv4Addr::LOCALHOST.to_ipv6_mapped().octets();
        let found = answer(10, [40_000, 8_080], [mapped, mapped], 1000, 4242);
        assert_eq!(
            parse(&found, CLIENT, SERVER),
            Some(Answer::Socket { uid: 1000, inode: 4242 }),
            "an IPv6 socket connected through ::ffff:127.0.0.1"
        );
        let swapped = answer(10, [8_080, 40_000], [mapped, mapped], 1000, 4242);
        assert_eq!(
            parse(&swapped, CLIENT, SERVER),
            Some(Answer::NotFound),
            "with its ends in order"
        );
    }

    #[test]
    fn an_answer_for_another_request_is_passed_over() {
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

    /// An end of a loopback socket as IPv4, an IPv4-mapped IPv6 one as the IPv4 it maps.
    fn v4(end: SocketAddr) -> SocketAddrV4 {
        match end {
            SocketAddr::V4(end) => end,
            SocketAddr::V6(end) => {
                SocketAddrV4::new(end.ip().to_ipv4_mapped().unwrap(), end.port())
            }
        }
    }

    /// The kernel's answers, as it sent them, for a loopback client, a dual-stack client, a
    /// listener at the client end, a client that closed, and a port no socket holds: each is
    /// read as the caller checks need and keeps `linux_sock_diag`'s invariants. With
    /// `EILEEN_SV_SEEDS` naming a folder, each is written there under its name: the kernel's
    /// answers in `fuzz/corpus/linux_sock_diag/` are this test's, on Ubuntu 24.04 under WSL2.
    #[test]
    fn the_kernels_answers_are_read_and_keep_the_fuzz_invariants() {
        let euid = rustix::process::geteuid().as_raw();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let server = v4(listener.local_addr().unwrap());
        let ask = |client: SocketAddrV4| (exchange(client, server).unwrap(), client);
        let _client = TcpStream::connect(server).unwrap();
        let loopback = ask(v4(listener.accept().unwrap().1));
        let dual = (Ipv4Addr::LOCALHOST.to_ipv6_mapped(), server.port());
        let _dual = TcpStream::connect(dual).unwrap();
        let dual_stack = ask(v4(listener.accept().unwrap().1));
        let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let listening = ask(v4(other.local_addr().unwrap()));
        let closing = TcpStream::connect(server).unwrap();
        let (server_end, peer) = listener.accept().unwrap();
        drop(closing);
        drop(server_end);
        let closed = ask(v4(peer));
        let free = v4(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap());
        let nothing = ask(free);
        let named = |(answer, client): &(Vec<u8>, SocketAddrV4)| parse(answer, *client, server);
        for client in [&loopback, &dual_stack] {
            let answer = named(client);
            assert!(
                matches!(answer, Some(Answer::Socket { uid, inode }) if uid == euid && inode != 0),
                "a client of this test's own is its socket: {answer:?}"
            );
        }
        assert_eq!(named(&listening), Some(Answer::NotFound), "a listener is no client");
        let answer = named(&closed);
        assert!(matches!(answer, Some(Answer::Socket { inode: 0, .. })), "orphaned: {answer:?}");
        assert_eq!(named(&nothing), Some(Answer::NotFound), "and a free port holds none");
        let seeds = std::env::var_os("EILEEN_SV_SEEDS").map(PathBuf::from);
        for (name, (answer, _client)) in [
            ("loopback-client", loopback),
            ("dual-stack-client", dual_stack),
            ("listener-at-the-client-end", listening),
            ("closed-client", closed),
            ("no-such-socket", nothing),
        ] {
            assert_eq!(linux_sock_diag(&answer), Ok(()), "{name}");
            if let Some(seeds) = &seeds {
                std::fs::write(seeds.join(name), &answer).unwrap();
            }
        }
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
