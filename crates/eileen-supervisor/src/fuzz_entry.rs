//! Entry points for the fuzz targets of the Linux caller checks (BUILD.md section 4.7; decision
//! D86 gives WP10 the Linux forms of [`crate::ipc`]): `linux_proc_stat` (`/proc/<pid>/stat`,
//! whose second field the process names itself, into the parser [`crate::ipc::Peer`] reads the
//! session and the start with, and the kill of a child's tree the state and the parent) and
//! `linux_sock_diag` (the kernel's `sock_diag` answer into the parser behind
//! [`crate::ipc::tcp_client_pid`]). The seed corpora under `fuzz/corpus/<target>/` replay through
//! these functions as ordinary tests (`it::fuzz_corpus`). Each returns `Ok` for every input that
//! keeps the invariants it guards and `Err` naming the broken one; it never panics. The test and
//! the cargo-fuzz targets turn an `Err` into a failure.
//!
//! The layout of a netlink answer is written here from `netlink(7)` and `sock_diag(7)`, apart
//! from the parser's own constants, so a wrong offset there shows as a broken invariant. The
//! module is built on Linux only, as the parsers are, so the corpora replay only there, which is
//! where fuzzing runs. The cargo-fuzz targets are `fuzz/fuzz_targets/<target>.rs`.

use std::net::{Ipv4Addr, SocketAddrV4};

use crate::ipc::linux::diag::{self, Answer};
use crate::ipc::linux::stat::{self, Stat};

/// `struct nlmsghdr`'s length.
const HEADER: usize = 16;

/// `NLMSG_ERROR` and `SOCK_DIAG_BY_FAMILY`, the two message types an answer holds.
const NLMSG_ERROR: u16 = 2;
const SOCK_DIAG_BY_FAMILY: u16 = 20;

/// `AF_INET`, the family of an IPv4 socket's `inet_diag_msg`.
const AF_INET: u8 = 2;

/// The length of a socket's ends in `struct inet_diag_sockid`: two ports and two 16-byte
/// addresses. Its interface and cookie follow, then `inet_diag_msg`'s expiry and two queues,
/// 24 bytes in all, then its user and inode.
const ENDS: usize = 36;
const ENDS_TO_OWNER: usize = 24;

/// The ends asked of an answer too short to name any.
const OWN: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 40_000);
const OTHER: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8_080);

/// `/proc/<pid>/stat` bytes. What a line gives depends only on what follows its last `)`, which
/// closes the name the process gave itself: the same text after it with another number and name
/// before it gives the same, and a line with no `)` gives nothing. And no name changes what the
/// rest of a line says: the input as a process's name, in a line as the kernel writes one, with
/// a state, a parent, a session and a start taken from the input's first bytes, gives those.
pub fn linux_proc_stat(data: &[u8]) -> Result<(), &'static str> {
    proc_stat_holds(stat::parse, data)
}

/// The kernel's answer to a `sock_diag` request, read for the ends its first message names.
/// Whether it is read, and an error it gives, do not depend on the ends asked, and a socket is
/// named for one pair of ends: asked with the ends swapped, or another port, it is no such
/// socket. A socket named is in the input: the asked ends, with its user and inode where
/// `inet_diag_msg` puts them. Messages for another request, put first, change nothing. And no
/// message is read in part: each prefix of the input gives no answer or the whole input's, and
/// bytes after an answer leave it as it was.
pub fn linux_sock_diag(data: &[u8]) -> Result<(), &'static str> {
    sock_diag_holds(diag::parse, data)
}

/// The invariants of [`linux_proc_stat`], for the parser `parse`.
fn proc_stat_holds(parse: impl Fn(&[u8]) -> Option<Stat>, data: &[u8]) -> Result<(), &'static str> {
    let read = parse(data);
    match data.iter().rposition(|&byte| byte == b')') {
        Some(close) => {
            let mut renamed = b"1 (eileen".to_vec();
            renamed.extend_from_slice(data.get(close..).unwrap_or_default());
            if parse(&renamed) != read {
                return Err("what comes before a stat line's last `)` changed what it gives");
            }
        }
        None if read.is_some() => return Err("a stat line with no `)` gave a process's fields"),
        None => {}
    }
    let [state] = bytes_at(data, 16);
    let told = Stat {
        state: b'A' + state % 26,
        parent: u32::from_le_bytes(bytes_at(data, 12)),
        session: u32::from_le_bytes(bytes_at(data, 0)),
        start: u64::from_le_bytes(bytes_at(data, 4)),
    };
    if parse(&kernel_line(data, &told)) == Some(told) {
        Ok(())
    } else {
        Err("a stat line's fields are not those the kernel wrote, or its name changed them")
    }
}

/// `N` bytes of `data` from `at`, with zeros past its end.
fn bytes_at<const N: usize>(data: &[u8], at: usize) -> [u8; N] {
    let mut out = [0; N];
    for (place, byte) in out.iter_mut().zip(data.iter().skip(at)) {
        *place = *byte;
    }
    out
}

/// A `stat` line as the kernel writes one for a process named `name` with the fields `told`
/// gives; its other fields are a `cat`'s on Ubuntu 24.04.
fn kernel_line(name: &[u8], told: &Stat) -> Vec<u8> {
    let mut line = b"4242 (".to_vec();
    line.extend_from_slice(name);
    let Stat { state, parent, session, start } = *told;
    let state = char::from(state);
    let rest = format!(
        ") {state} {parent} 4242 {session} 0 -1 4194304 103 0 0 0 0 0 0 0 20 0 1 0 {start} 3358720 417 \
         18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 11 0 0 0 0 0 0 0 0 0 0 0 0 0\n"
    );
    line.extend_from_slice(rest.as_bytes());
    line
}

/// The invariants of [`linux_sock_diag`], for the parser `parse`.
fn sock_diag_holds(
    parse: impl Fn(&[u8], SocketAddrV4, SocketAddrV4) -> Option<Answer>,
    data: &[u8],
) -> Result<(), &'static str> {
    let (own, other) = named_ends(data);
    let read = parse(data, own, other);
    let next_port = SocketAddrV4::new(*own.ip(), own.port().wrapping_add(1));
    for asked in [(other, own), (next_port, other)] {
        let again = parse(data, asked.0, asked.1);
        if !same_reading(read, again) {
            return Err("the ends asked changed whether a sock_diag answer is read, or its error");
        }
        let both = (read, again);
        let two = matches!(both, (Some(Answer::Socket { .. }), Some(Answer::Socket { .. })));
        if two && asked != (own, other) {
            return Err("a sock_diag answer named a socket for two pairs of ends");
        }
    }
    if let Some(Answer::Socket { uid, inode }) = read
        && !holds_socket(data, own, other, uid, inode)
    {
        return Err("a sock_diag answer named a socket its bytes do not hold");
    }
    let mut ahead = other_request(own, other);
    ahead.extend_from_slice(data);
    if parse(&ahead, own, other) != read {
        return Err("a message for another request changed the sock_diag answer");
    }
    for cut in 0..data.len() {
        let part = parse(data.get(..cut).unwrap_or_default(), own, other);
        if part.is_some() && part != read {
            return Err("a sock_diag message cut short was read");
        }
    }
    if read.is_some() && parse(&[data, data].concat(), own, other) != read {
        return Err("bytes after a sock_diag answer changed it");
    }
    Ok(())
}

/// The ends the first message of `data` names, when it is long enough to name any: the socket's
/// own port and address, then the other end's, from the `inet_diag_msg` after the header, read
/// as IPv4 from an `AF_INET` one and as IPv4-mapped IPv6 from any other. So the kernel's answer
/// for a socket is read for that socket's ends.
fn named_ends(data: &[u8]) -> (SocketAddrV4, SocketAddrV4) {
    let body = data.get(HEADER..).unwrap_or_default();
    // An IPv4 address is the first 4 of its 16 bytes, an IPv4-mapped one the last 4.
    let within = if body.first() == Some(&AF_INET) { 0 } else { 12 };
    let end = |port: usize, address: usize| {
        let port = u16::from_be_bytes(body.get(port..port + 2)?.try_into().ok()?);
        let at = address + within;
        let octets: [u8; 4] = body.get(at..at + 4)?.try_into().ok()?;
        Some(SocketAddrV4::new(Ipv4Addr::from(octets), port))
    };
    match (end(4, 8), end(6, 24)) {
        (Some(own), Some(other)) => (own, other),
        _ => (OWN, OTHER),
    }
}

/// Whether two answers to one input, asked for different ends, agree on what the ends cannot
/// change: whether an answer was read, and an error it gave.
const fn same_reading(one: Option<Answer>, other: Option<Answer>) -> bool {
    match (one, other) {
        (None, None) => true,
        (Some(Answer::Failed(one)), Some(Answer::Failed(other))) => one == other,
        (Some(one), Some(other)) => {
            !matches!(one, Answer::Failed(_)) && !matches!(other, Answer::Failed(_))
        }
        _ => false,
    }
}

/// Whether `data` holds the ends `own` and `other`, as IPv4 or IPv4-mapped addresses, with
/// `uid` and `inode` after them where `inet_diag_msg` has `idiag_uid` and `idiag_inode`.
fn holds_socket(data: &[u8], own: SocketAddrV4, other: SocketAddrV4, uid: u32, inode: u32) -> bool {
    let owner = [uid.to_ne_bytes(), inode.to_ne_bytes()].concat();
    [false, true].into_iter().any(|mapped| {
        let ends = ends(own, other, mapped);
        data.windows(ENDS + ENDS_TO_OWNER + owner.len())
            .any(|window| window.starts_with(&ends) && window.ends_with(&owner))
    })
}

/// The ends as `struct inet_diag_sockid` starts: the two ports in network order, then the two
/// addresses, as IPv4 in the first 4 of 16 bytes or as IPv4-mapped IPv6 when `mapped`.
fn ends(own: SocketAddrV4, other: SocketAddrV4, mapped: bool) -> Vec<u8> {
    let address = |end: SocketAddrV4| {
        if mapped {
            end.ip().to_ipv6_mapped().octets()
        } else {
            let mut sixteen = [0; 16];
            for (place, byte) in sixteen.iter_mut().zip(end.ip().octets()) {
                *place = byte;
            }
            sixteen
        }
    };
    [&own.port().to_be_bytes()[..], &other.port().to_be_bytes(), &address(own), &address(other)]
        .concat()
}

/// Two messages for a request other than the one each check sends: an `EACCES` error, then
/// the IPv4 socket of the ends `own` and `other` with every bit of its user and inode set.
fn other_request(own: SocketAddrV4, other: SocketAddrV4) -> Vec<u8> {
    let sequence = diag::SEQUENCE.wrapping_add(1);
    let mut out = framed(NLMSG_ERROR, sequence, &(-13_i32).to_ne_bytes());
    // Family, state, timer and retransmits; the ends; any interface and no cookie; the expiry
    // and the two queues; the user and the inode.
    let mut body = vec![AF_INET, 1, 0, 0];
    body.extend_from_slice(&ends(own, other, false));
    body.extend_from_slice(&[0xff; 12]);
    body.extend_from_slice(&[0; 12]);
    body.extend_from_slice(&[0xff; 8]);
    out.extend_from_slice(&framed(SOCK_DIAG_BY_FAMILY, sequence, &body));
    out
}

/// A netlink message of `kind` and `sequence` around `body`, padded to 4 bytes as the kernel
/// aligns its messages.
fn framed(kind: u16, sequence: u32, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(HEADER + body.len()).unwrap_or(u32::MAX);
    let mut out = length.to_ne_bytes().to_vec();
    out.extend_from_slice(&kind.to_ne_bytes());
    // No flags; the sequence number; the kernel's port id.
    out.extend_from_slice(&0_u16.to_ne_bytes());
    out.extend_from_slice(&sequence.to_ne_bytes());
    out.extend_from_slice(&0_u32.to_ne_bytes());
    out.extend_from_slice(body);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddrV4;

    use proptest::prelude::*;

    use super::{
        Answer, Stat, diag, framed, kernel_line, linux_proc_stat, linux_sock_diag, named_ends,
        proc_stat_holds, sock_diag_holds,
    };

    /// The kernel's answer for a loopback client as `sock_diag` wrote it on Ubuntu 24.04, the
    /// seed `loopback-client`, and a stat line with a name that holds `)`, the seed
    /// `relay-parentheses-in-name`.
    const ANSWER: &[u8] = include_bytes!("../../../fuzz/corpus/linux_sock_diag/loopback-client");
    const STAT: &[u8] =
        include_bytes!("../../../fuzz/corpus/linux_proc_stat/relay-parentheses-in-name");

    /// A `stat` parser that reads the fields after the first `)`, not the last.
    fn after_the_first_parenthesis(text: &[u8]) -> Option<Stat> {
        let close = text.iter().position(|&byte| byte == b')')?;
        let rest = std::str::from_utf8(text.get(close + 1..)?).ok()?;
        let fields: Vec<&str> = rest.split_ascii_whitespace().collect();
        Some(Stat {
            state: *fields.first()?.as_bytes().first()?,
            parent: fields.get(1)?.parse().ok()?,
            session: fields.get(3)?.parse().ok()?,
            start: fields.get(19)?.parse().ok()?,
        })
    }

    /// `bytes` with every message given the sequence number of the request, so the parser
    /// reads it as though it never checked one.
    fn every_sequence_the_requests(bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        let mut at = 0;
        while let Some(length) = out.get(at..at + 4) {
            let length = usize::try_from(u32::from_ne_bytes(length.try_into().unwrap())).unwrap();
            if let Some(sequence) = out.get_mut(at + 8..at + 12) {
                sequence.copy_from_slice(&diag::SEQUENCE.to_ne_bytes());
            }
            if length < 16 {
                break;
            }
            at += length.next_multiple_of(4);
        }
        out
    }

    #[test]
    fn the_seeds_keep_the_invariants() {
        assert_eq!(linux_proc_stat(STAT), Ok(()));
        assert_eq!(linux_sock_diag(ANSWER), Ok(()));
        let (own, other) = named_ends(ANSWER);
        assert!(
            matches!(diag::parse(ANSWER, own, other), Some(Answer::Socket { inode, .. }) if inode != 0),
            "the kernel's answer is read for the ends it names"
        );
    }

    #[test]
    fn a_parser_that_counts_from_the_first_parenthesis_breaks_linux_proc_stat() {
        assert_eq!(
            proc_stat_holds(after_the_first_parenthesis, STAT),
            Err("what comes before a stat line's last `)` changed what it gives"),
            "a name that holds `)` moves its fields"
        );
        assert_eq!(
            proc_stat_holds(after_the_first_parenthesis, b"x) 1 2 3 4 5 6 7 8 9 (y"),
            Err("a stat line's fields are not those the kernel wrote, or its name changed them"),
            "and a name that holds `)` and numbers forges them"
        );
    }

    #[test]
    fn a_parser_that_takes_the_process_group_for_the_parent_breaks_linux_proc_stat() {
        let group = |text: &[u8]| {
            let read = super::stat::parse(text)?;
            let close = text.iter().rposition(|&byte| byte == b')')?;
            let rest = std::str::from_utf8(text.get(close + 1..)?).ok()?;
            Some(Stat { parent: rest.split_ascii_whitespace().nth(2)?.parse().ok()?, ..read })
        };
        assert_eq!(
            proc_stat_holds(group, STAT),
            Err("a stat line's fields are not those the kernel wrote, or its name changed them"),
            "the fields after the name are not where it counts them"
        );
    }

    #[test]
    fn a_parser_that_reads_another_requests_answer_breaks_linux_sock_diag() {
        let ignores_sequences =
            |bytes: &[u8], own, other| diag::parse(&every_sequence_the_requests(bytes), own, other);
        assert_eq!(
            sock_diag_holds(ignores_sequences, ANSWER),
            Err("a message for another request changed the sock_diag answer")
        );
    }

    #[test]
    fn a_parser_that_ignores_the_ends_breaks_linux_sock_diag() {
        let any_ends = |bytes: &[u8], _own, _other| {
            let (own, other) = named_ends(bytes);
            diag::parse(bytes, own, other)
        };
        assert_eq!(
            sock_diag_holds(any_ends, ANSWER),
            Err("a sock_diag answer named a socket for two pairs of ends")
        );
    }

    #[test]
    fn a_parser_that_reads_the_wrong_bytes_breaks_linux_sock_diag() {
        let swapped = |bytes: &[u8], own, other| match diag::parse(bytes, own, other) {
            Some(Answer::Socket { uid, inode }) => Some(Answer::Socket { uid: inode, inode: uid }),
            answer => answer,
        };
        assert_eq!(
            sock_diag_holds(swapped, ANSWER),
            Err("a sock_diag answer named a socket its bytes do not hold")
        );
    }

    #[test]
    fn a_parser_that_reads_a_message_cut_short_breaks_linux_sock_diag() {
        let padded = |bytes: &[u8], own, other| {
            let mut whole = bytes.to_vec();
            whole.resize(bytes.len().max(4096), 0);
            diag::parse(&whole, own, other)
        };
        assert_eq!(sock_diag_holds(padded, ANSWER), Err("a sock_diag message cut short was read"));
    }

    /// A message of an answer: its type, its sequence number and its body.
    fn message() -> impl Strategy<Value = Vec<u8>> {
        let kind = prop_oneof![Just(2_u16), Just(20), any::<u16>()];
        let sequence = prop_oneof![Just(diag::SEQUENCE), any::<u32>()];
        (kind, sequence, proptest::collection::vec(any::<u8>(), 0..96))
            .prop_map(|(kind, sequence, body)| framed(kind, sequence, &body))
    }

    /// The kernel's `inet_diag_msg` for a socket of these ends, IPv4 or IPv4-mapped, with its
    /// user and inode and `extra` bytes of attributes after it.
    fn socket() -> impl Strategy<Value = Vec<u8>> {
        let ends = (any::<bool>(), any::<[u8; 4]>(), any::<u16>(), any::<[u8; 4]>(), any::<u16>());
        let sequence = prop_oneof![Just(diag::SEQUENCE), any::<u32>()];
        let extra = proptest::collection::vec(any::<u8>(), 0..24);
        (ends, any::<u32>(), any::<u32>(), sequence, extra).prop_map(
            |((mapped, own, own_port, other, other_port), uid, inode, sequence, extra)| {
                let own = SocketAddrV4::new(own.into(), own_port);
                let other = SocketAddrV4::new(other.into(), other_port);
                let mut body = vec![if mapped { 10 } else { 2 }, 1, 0, 0];
                body.extend_from_slice(&super::ends(own, other, mapped));
                body.extend_from_slice(&[0xff; 12]);
                body.extend_from_slice(&[0; 12]);
                body.extend_from_slice(&uid.to_ne_bytes());
                body.extend_from_slice(&inode.to_ne_bytes());
                body.extend_from_slice(&extra);
                framed(20, sequence, &body)
            },
        )
    }

    proptest! {
        #[test]
        fn linux_proc_stat_holds_for_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            prop_assert_eq!(linux_proc_stat(&bytes), Ok(()));
        }

        #[test]
        fn linux_proc_stat_holds_for_any_line(
            name in proptest::collection::vec(any::<u8>(), 0..80),
            state in proptest::char::range('A', 'Z'),
            ids: (u32, u32),
            start: u64,
            tail in proptest::collection::vec(any::<u8>(), 0..40),
        ) {
            let (parent, session) = ids;
            let told = Stat { state: u8::try_from(state).unwrap(), parent, session, start };
            let mut line = kernel_line(&name, &told);
            line.extend_from_slice(&tail);
            prop_assert_eq!(linux_proc_stat(&line), Ok(()));
        }

        #[test]
        fn linux_sock_diag_holds_for_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            prop_assert_eq!(linux_sock_diag(&bytes), Ok(()));
        }

        #[test]
        fn linux_sock_diag_holds_for_any_answer(
            before in proptest::collection::vec(message(), 0..3),
            socket in socket(),
            after in proptest::collection::vec(message(), 0..3),
            cut in any::<prop::sample::Index>(),
        ) {
            let answer = [before.concat(), socket, after.concat()].concat();
            prop_assert_eq!(linux_sock_diag(&answer), Ok(()));
            let cut = cut.index(answer.len() + 1);
            prop_assert_eq!(linux_sock_diag(&answer[..cut]), Ok(()));
        }
    }
}
