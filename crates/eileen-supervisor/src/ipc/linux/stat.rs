//! The two fields of `/proc/<pid>/stat` that the caller checks read (`proc_pid_stat(5)`): the
//! process's session, field 6, and its start in clock ticks since boot, field 22. The second
//! field is the process's name in parentheses, which the process sets itself and which can hold
//! spaces and `)`, so the fields are counted after the last `)`. The parser takes any bytes and
//! answers `None` for text it cannot read, never a panic. Its fuzz target is `linux_proc_stat`
//! (`crate::fuzz_entry`).

/// What a caller check reads of a process's `stat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stat {
    /// The id of the process's session, which is the process id of its leader: 0 when the
    /// leader is in another PID namespace.
    pub(crate) session: u32,
    /// When the process started, in clock ticks since boot.
    pub(crate) start: u64,
}

/// The index of field 6, the session, among the fields after the name, which start at field 3.
const SESSION: usize = 6 - 3;

/// The index of field 22, the start, among the fields after the name.
const START: usize = 22 - 3;

/// The session and start in `text`, a process's `stat`, or `None` when `text` does not hold
/// them as the kernel writes them.
pub(crate) fn parse(text: &[u8]) -> Option<Stat> {
    let close = text.iter().rposition(|&byte| byte == b')')?;
    let rest = std::str::from_utf8(text.get(close.checked_add(1)?..)?).ok()?;
    let fields: Vec<&str> = rest.split_ascii_whitespace().take(START.checked_add(1)?).collect();
    let field = |at: usize| fields.get(at).filter(|f| f.bytes().all(|b| b.is_ascii_digit()));
    Some(Stat { session: field(SESSION)?.parse().ok()?, start: field(START)?.parse().ok()? })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{Stat, parse};

    /// A `stat` line as the kernel writes it, with `name` in its parentheses.
    fn line(name: &str, session: &str, start: &str) -> String {
        format!(
            "4242 ({name}) S 1 4242 {session} 0 -1 4194560 120 0 0 0 0 0 0 0 20 0 1 0 {start} \
             12345678 400 18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 17 3 0 0 0 0 0\n"
        )
    }

    #[test]
    fn the_session_and_start_are_read_after_the_last_parenthesis() {
        let read = parse(line("eileen", "4242", "987654").as_bytes());
        assert_eq!(read, Some(Stat { session: 4242, start: 987_654 }), "fields 6 and 22");
        let hostile = line("a) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 (b", "77", "55");
        assert_eq!(
            parse(hostile.as_bytes()),
            Some(Stat { session: 77, start: 55 }),
            "a name that holds `)`, spaces and numbers is skipped whole"
        );
    }

    #[test]
    fn text_that_is_not_a_stat_line_is_refused() {
        let cut = line("eileen", "4242", "987654");
        let cut = cut.split(" 987654").next().unwrap();
        for bad in [
            String::new(),
            "no parenthesis at all".to_owned(),
            "1 (name)".to_owned(),
            cut.to_owned(),
            line("eileen", "-1", "5"),
            line("eileen", "+7", "5"),
            line("eileen", "7", "99999999999999999999999"),
            line("eileen", "4294967296", "5"),
        ] {
            assert_eq!(parse(bad.as_bytes()), None, "{bad:?} gives no session and start");
        }
        let mut not_utf8 = line("eileen", "1", "2").into_bytes();
        not_utf8.insert(20, 0xff);
        assert_eq!(parse(&not_utf8), None, "the fields after the name are ASCII");
    }

    /// The kernel's own lines, the `stat` of every process this machine shows: each gives a
    /// session and a start, and keeps `linux_proc_stat`'s invariants.
    #[test]
    fn every_stat_line_of_this_machine_reads_and_keeps_the_fuzz_invariants() {
        let mut lines = 0;
        for entry in std::fs::read_dir("/proc").unwrap() {
            let folder = entry.unwrap().path();
            let numbered = folder
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.bytes().all(|byte| byte.is_ascii_digit()));
            if !numbered {
                continue;
            }
            // A process can end between the listing and the read.
            let Ok(line) = std::fs::read(folder.join("stat")) else { continue };
            let shown = String::from_utf8_lossy(&line);
            assert!(parse(&line).is_some(), "{}: {shown:?}", folder.display());
            assert_eq!(crate::fuzz_entry::linux_proc_stat(&line), Ok(()), "{shown:?}");
            lines += 1;
        }
        assert!(lines > 0, "this process at least has a stat line");
    }

    proptest! {
        #[test]
        fn any_bytes_parse_without_a_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _read = parse(&bytes);
        }

        #[test]
        fn any_name_is_skipped(
            name in proptest::collection::vec(any::<u8>(), 0..64),
            session: u32,
            start: u64,
        ) {
            let after = line("", &session.to_string(), &start.to_string());
            let mut text = b"9 (".to_vec();
            text.extend_from_slice(&name);
            text.extend_from_slice(after.split_once('(').unwrap().1.as_bytes());
            prop_assert_eq!(parse(&text), Some(Stat { session, start }));
        }
    }
}
