//! What a desktop entry (`.desktop`) names, for `shortcut_target`: Linux's shortcut, which takes
//! both Windows forms, a `.lnk` file's target (`Type=Link` with a `file:` URL, or
//! `Type=Application`'s `Exec`) and a `.url` file's (`Type=Link` with any other URL); and, for
//! `handler`, a default application's program and `Exec` line ([`application`]). The entry is
//! read as stored, with `eileen-dbus-linux`'s parser, and never launched or resolved.
//!
//! # Traps
//!
//! - `GLib` (2.80) reads the last of a key or a group written twice, and the parser keeps the
//!   first, so a key or the `Desktop Entry` group written twice is refused. So is what a launcher
//!   reads otherwise than the specification writes it: `GLib` drops a `file:` URL's query and
//!   fragment, and parses `Exec` as a shell would (`'a b'` is one argument, `"a"b` is `ab`).
//! - The program is the first argument of `Exec` as written, never looked up in `PATH`, so it can
//!   be a bare name (`firefox`) or a wrapper whose own arguments name what runs (`env`, `flatpak`).
//!   A relative program with a `/` (`./run`, `bin/run`) is refused: `GLib` runs it from the
//!   entry's `Path` folder or the launcher's own, which the one string of the answer cannot carry.
//! - `GLib` trims only ASCII blanks, and the parser trims what it trims, so `Exec=\u{a0}/usr/bin/x`
//!   keeps its no-break space: a relative program for `GLib`, refused here. A `Type`, `URL` or
//!   `Exec` value that starts with any other space is refused whatever it holds.
//! - `O_NONBLOCK` on the reopen keeps a FIFO from waiting for a writer, and a regular file under
//!   another process's write lease from waiting for the lease to break (`lease-break-time`, 45 s
//!   by default). The FIFO never reaches the open, refused first as not a regular file, and the
//!   lease is not tested: rustix has no `F_SETLEASE` and the crate has no unsafe code.

use std::io::Read as _;
use std::os::fd::{AsRawFd, OwnedFd};

use eileen_dbus_linux::keyfile::{KeyFile, boolean, parse, unescape};
use eileen_platform::PlatformError;
use rustix::fs::{AtFlags, FileType, Mode, OFlags, StatxFlags};

/// The most of a file the probe reads: 1 MiB, as the app index reads, so a huge file, such as a
/// sparse one that takes no disk space, cannot fill memory.
const MAX_ENTRY_BYTES: u64 = 1 << 20;
/// The characters the specification reserves in `Exec`, which an argument holds only quoted.
const RESERVED: [char; 17] =
    ['"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(', ')', '`', '\n'];
/// The group every desktop entry starts with.
const GROUP: &str = "Desktop Entry";

const NOT_A_FILE: &str = "not a regular file";
const TOO_LONG: &str = "longer than 1 MiB";
const NOT_UTF8: &str = "not UTF-8";
const NOT_AN_ENTRY: &str = "not a desktop entry";
const OTHER_TYPE: &str = "not a Link, Application or Directory entry";
const TWICE: &str = "a key or its group written twice";
const NO_SCHEME: &str = "a URL with no scheme";
const OTHER_HOST: &str = "a file URL of another host";
const BAD_FILE_URL: &str = "a file URL that names no absolute path";
const BAD_EXEC: &str = "an Exec program the specification does not allow";
const HOLDS_NUL: &str = "holds a NUL";
const LEADING_SPACE: &str = "a value that starts with a space GLib keeps";
const RELATIVE: &str = "a relative Exec program, run from a folder the answer cannot name";
const NO_EXEC: &str = "an application with no Exec, started over D-Bus";

/// A refusal of the entry, for `reason`.
const fn refused(reason: &'static str) -> PlatformError {
    PlatformError::Refused { what: "desktop entry", reason }
}

/// The text of the file the walk opened (`O_PATH`) as `fd`, which must be a regular file:
/// reopened through `/proc/self/fd`, never waiting (`O_NONBLOCK`) or taking a terminal
/// (`O_NOCTTY`), and read to at most [`MAX_ENTRY_BYTES`], a longer one refused whole. Its
/// refusals and errors name the file as `what`.
pub(super) fn read(fd: &OwnedFd, what: &'static str) -> Result<String, PlatformError> {
    let refused = |reason| PlatformError::Refused { what, reason };
    let flags = AtFlags::EMPTY_PATH | AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT;
    let stat =
        rustix::fs::statx(fd, "", flags, StatxFlags::TYPE).map_err(|errno| os("statx", errno))?;
    if FileType::from_raw_mode(stat.stx_mode.into()) != FileType::RegularFile {
        return Err(refused(NOT_A_FILE));
    }
    let own = format!("/proc/self/fd/{}", fd.as_raw_fd());
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let file =
        rustix::fs::open(own.as_str(), flags, Mode::empty()).map_err(|errno| os("open", errno))?;
    let mut text = Vec::new();
    // Up to one byte over the limit is read: a file that reaches it is too long.
    let mut limited = std::fs::File::from(file).take(MAX_ENTRY_BYTES + 1);
    limited.read_to_end(&mut text).map_err(|error| PlatformError::io(what, &error))?;
    if limited.limit() == 0 {
        return Err(refused(TOO_LONG));
    }
    String::from_utf8(text).map_err(|_| refused(NOT_UTF8))
}

/// A failed system call, by its errno.
pub(super) fn os(call: &'static str, errno: rustix::io::Errno) -> PlatformError {
    PlatformError::Os { call, code: i64::from(errno.raw_os_error()) }
}

/// What the entry `text` names: a `Link`'s `URL`, a `file:` URL as the path it names; an
/// `Application`'s program, the first argument of `Exec`; `None` for a `Directory`, a `Link`
/// with no `URL` and an `Application` with no `Exec` (one started over D-Bus). `Hidden`,
/// `NoDisplay` and `OnlyShowIn` change nothing, since opening the file ignores them.
pub(super) fn target(text: &str) -> Result<Option<String>, PlatformError> {
    let file = parse(text).ok_or(refused(NOT_AN_ENTRY))?;
    let named = match once(&file, "Type")? {
        Some("Link") => match once(&file, "URL")?.map(unescape) {
            Some(url) if !url.is_empty() => Some(link(url)?),
            _ => None,
        },
        Some("Application") => match once(&file, "Exec")? {
            Some(exec) => program(&unescape(exec))?,
            None => None,
        },
        Some("Directory") => None,
        _ => return Err(refused(OTHER_TYPE)),
    };
    if named.as_ref().is_some_and(|named| named.contains('\0')) {
        return Err(refused(HOLDS_NUL));
    }
    Ok(named)
}

/// An application's entry, as `handler` reads the default application's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Application {
    /// The program, the first argument of `Exec`, as [`target`] reads it.
    pub(super) program: String,
    /// `Exec` with its string escapes resolved, its quoting and field codes as stored.
    pub(super) command: String,
    /// `TryExec`, when it names a program: `GLib` passes over the entry when it is not installed.
    pub(super) try_exec: Option<String>,
}

/// What the entry `text`, found for a desktop file ID, is to `handler`: `None` for one that is
/// not an application to launch (its first group not `Desktop Entry`, another `Type`, or
/// `Hidden`, read as `GLib` reads a boolean, as the app index reads it). Refused as [`target`]
/// refuses, and for an application with no `Exec` (one started over D-Bus, whose program no
/// entry names) and a `TryExec` that is a relative path with a `/`.
pub(super) fn application(text: &str) -> Result<Option<Application>, PlatformError> {
    let file = parse(text).ok_or(refused(NOT_AN_ENTRY))?;
    let first = file.groups.first().map(|(name, _)| name.as_str());
    let hidden = once(&file, "Hidden")?.is_some_and(|value| boolean(value) == Some(true));
    if first != Some(GROUP) || once(&file, "Type")? != Some("Application") || hidden {
        return Ok(None);
    }
    let command = once(&file, "Exec")?.map(unescape).unwrap_or_default();
    let program = program(&command)?.ok_or(refused(NO_EXEC))?;
    let try_exec = match once(&file, "TryExec")?.map(unescape) {
        Some(try_exec) if !try_exec.is_empty() => Some(named_program(try_exec)?),
        _ => None,
    };
    if command.contains('\0') || try_exec.as_ref().is_some_and(|name| name.contains('\0')) {
        return Err(refused(HOLDS_NUL));
    }
    Ok(Some(Application { program, command, try_exec }))
}

/// The value of the one unlocalized `key` line of the one `Desktop Entry` group, as written.
fn once<'f>(file: &'f KeyFile, key: &str) -> Result<Option<&'f str>, PlatformError> {
    let mut groups = file.groups.iter().filter(|(name, _)| name == GROUP);
    let (_, lines) = groups.next().ok_or(refused(NOT_AN_ENTRY))?;
    let mut values = lines.iter().filter(|line| line.key == key && line.locale.is_none());
    let value = values.next().map(|line| line.raw.as_str());
    if groups.next().is_some() || values.next().is_some() {
        return Err(refused(TWICE));
    }
    // The parser trimmed the ASCII blanks GLib trims; what is left is part of the value for GLib.
    if value.is_some_and(|value| value.starts_with(char::is_whitespace)) {
        return Err(refused(LEADING_SPACE));
    }
    Ok(value)
}

/// A `Link`'s URL: a `file:` URL as the path it names, any other URL as stored.
fn link(url: String) -> Result<String, PlatformError> {
    let (scheme, rest) = url.split_once(':').ok_or(refused(NO_SCHEME))?;
    let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !is_scheme {
        return Err(refused(NO_SCHEME));
    }
    if scheme.eq_ignore_ascii_case("file") { file_path(rest) } else { Ok(url) }
}

/// The path of a `file:` URL, from the part after its scheme (`///p`, `//localhost/p` or `/p`),
/// its escapes decoded as `GLib`'s `g_filename_from_uri` decodes them. Refused: another host, a
/// query or fragment (which `GLib` drops), an escape that is not two hex digits or that makes a
/// `/` or a NUL, and a path that is not absolute or not UTF-8.
fn file_path(rest: &str) -> Result<String, PlatformError> {
    let path = match rest.strip_prefix("//") {
        Some(named) => {
            let (host, path) = named.split_at(named.find('/').unwrap_or(named.len()));
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return Err(refused(OTHER_HOST));
            }
            path
        }
        None => rest,
    };
    if !path.starts_with('/') || path.contains(['?', '#']) {
        return Err(refused(BAD_FILE_URL));
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let decoded = match tail {
            [high, low, after @ ..] if high.is_ascii_hexdigit() && low.is_ascii_hexdigit() => {
                rest = after;
                (hex(*high) << 4) | hex(*low)
            }
            _ => return Err(refused(BAD_FILE_URL)),
        };
        if decoded == b'/' || decoded == 0 {
            return Err(refused(BAD_FILE_URL));
        }
        bytes.push(decoded);
    }
    String::from_utf8(bytes).map_err(|_| refused(NOT_UTF8))
}

/// The value of an ASCII hex digit.
const fn hex(digit: u8) -> u8 {
    match digit {
        b'0'..=b'9' => digit - b'0',
        b'a'..=b'f' => digit - b'a' + 10,
        b'A'..=b'F' => digit - b'A' + 10,
        _ => 0,
    }
}

/// The program of `exec`, an `Exec` value with its string escapes resolved: its first argument,
/// unquoted as the specification quotes it (`"..."`, with `\"`, `` \` ``, `\$` and `\\`); `None`
/// when it is empty. Refused: an unclosed quote, any other escape, an unescaped `$` or `` ` ``
/// in quotes, a quote that does not end its argument, an empty program, and one holding a field
/// code or, unquoted, a character the specification reserves: launchers read those differently.
/// A relative program with a `/` is refused too, since it runs from a folder the answer drops.
fn program(exec: &str) -> Result<Option<String>, PlatformError> {
    let exec = exec.trim_start_matches([' ', '\t']);
    let Some(quoted) = exec.strip_prefix('"') else {
        let program = exec.split([' ', '\t']).next().unwrap_or_default();
        if program.contains(RESERVED) || program.contains('%') {
            return Err(refused(BAD_EXEC));
        }
        if program.is_empty() {
            return Ok(None);
        }
        return named_program(program.to_owned()).map(Some);
    };
    let mut program = String::new();
    let mut chars = quoted.chars();
    loop {
        match chars.next() {
            Some('"') => break,
            Some('\\') => match chars.next() {
                Some(escaped @ ('"' | '`' | '$' | '\\')) => program.push(escaped),
                _ => return Err(refused(BAD_EXEC)),
            },
            Some('$' | '`' | '%') | None => return Err(refused(BAD_EXEC)),
            Some(other) => program.push(other),
        }
    }
    if program.is_empty() || !matches!(chars.next(), None | Some(' ' | '\t')) {
        return Err(refused(BAD_EXEC));
    }
    named_program(program).map(Some)
}

/// `program` as the answer names it: an absolute path or a bare name looked up in `PATH`, which
/// no folder changes; a relative path with a `/` is refused.
fn named_program(program: String) -> Result<String, PlatformError> {
    if program.contains('/') && !program.starts_with('/') {
        return Err(refused(RELATIVE));
    }
    Ok(program)
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use eileen_dbus_linux::keyfile::{ExecArg, exec_args};
    use eileen_platform::PlatformError;
    use proptest::prelude::*;

    use super::{
        Application, BAD_EXEC, BAD_FILE_URL, HOLDS_NUL, LEADING_SPACE, NO_EXEC, NO_SCHEME,
        NOT_AN_ENTRY, NOT_UTF8, OTHER_HOST, OTHER_TYPE, RELATIVE, TWICE, application, program,
        target,
    };

    /// An entry of `kind` with `line` after its `Type`.
    fn entry(kind: &str, line: &str) -> String {
        format!("[Desktop Entry]\nType={kind}\nName=x\n{line}\n")
    }

    #[expect(clippy::unnecessary_wraps, reason = "the answer the assertions compare with")]
    fn named(path: &str) -> Result<Option<String>, PlatformError> {
        Ok(Some(path.to_owned()))
    }

    fn refused(reason: &'static str) -> Result<Option<String>, PlatformError> {
        Err(PlatformError::Refused { what: "desktop entry", reason })
    }

    #[test]
    fn a_link_names_a_file_urls_path_and_any_other_url_as_stored() {
        let link = |url: &str| target(&entry("Link", &format!("URL={url}")));
        assert_eq!(link("file:///home/u/job/notes.txt"), named("/home/u/job/notes.txt"));
        assert_eq!(link("file://localhost/home/u/x"), named("/home/u/x"), "localhost");
        assert_eq!(link("FILE:/home/u/x"), named("/home/u/x"), "no host, any case");
        assert_eq!(link("file:///home/u/my%20job/caf%C3%A9"), named("/home/u/my job/caf\u{e9}"));
        assert_eq!(link(r"file:///home/u/a\sb"), named("/home/u/a b"), "string escapes first");
        assert_eq!(
            link("file:///home/u/job/../../.ssh"),
            named("/home/u/job/../../.ssh"),
            "as stored"
        );
        assert_eq!(link("https://example.com/a?b#c"), named("https://example.com/a?b#c"));
        assert_eq!(link(""), Ok(None), "an empty URL names nothing");
        assert_eq!(target(&entry("Link", "Comment=x")), Ok(None), "no URL");
    }

    #[test]
    fn a_file_url_that_names_no_local_absolute_path_is_refused() {
        let link = |url: &str| target(&entry("Link", &format!("URL={url}")));
        assert_eq!(link("file://nas/share/x"), refused(OTHER_HOST), "another host");
        for url in ["file:x", "file://localhost", "file:///a?b", "file:///a#b", "file:///a%2Fb"] {
            assert_eq!(link(url), refused(BAD_FILE_URL), "{url}");
        }
        for url in ["file:///a%00", "file:///a%", "file:///a%4", "file:///a%zz", "file:///a%+1"] {
            assert_eq!(link(url), refused(BAD_FILE_URL), "{url}");
        }
        assert_eq!(link("file:///caf%E9"), refused(NOT_UTF8), "Latin-1");
        assert_eq!(link("/home/u/x"), refused(NO_SCHEME), "a bare path");
        assert_eq!(link("1http://x"), refused(NO_SCHEME), "a scheme starts with a letter");
        assert_eq!(link("http://a\0b"), refused(HOLDS_NUL), "a NUL");
    }

    #[test]
    fn an_application_names_the_first_argument_of_exec() {
        let app = |exec: &str| target(&entry("Application", &format!("Exec={exec}")));
        assert_eq!(app("/usr/bin/gnome-calculator %U"), named("/usr/bin/gnome-calculator"));
        assert_eq!(app("firefox --new-window %u"), named("firefox"), "never looked up");
        assert_eq!(app("env FOO=1 /usr/bin/x %F"), named("env"), "a wrapper is the program");
        assert_eq!(app(r#""/opt/My App/run" %f"#), named("/opt/My App/run"), "quoted");
        let quoted = r#""/opt/a\\\\b\\$c\\`d\\"e" --flag"#;
        assert_eq!(app(quoted), named("/opt/a\\b$c`d\"e"), "string escapes, then quoting");
        assert_eq!(app("\t /usr/bin/x"), named("/usr/bin/x"), "leading blanks");
        assert_eq!(app(""), Ok(None), "an empty Exec");
        assert_eq!(target(&entry("Application", "DBusActivatable=true")), Ok(None), "no Exec");
        let hidden = target(&entry("Application", "Exec=/usr/bin/x\nHidden=true\nNoDisplay=true"));
        assert_eq!(hidden, named("/usr/bin/x"), "opening ignores the menu's keys");
    }

    #[test]
    fn an_exec_program_a_launcher_could_read_otherwise_is_refused() {
        for exec in [
            r#""/opt/x"#,
            r#""/opt/x"y"#,
            r#""/opt/\x""#,
            r#""/opt/$HOME""#,
            r#""/opt/%f""#,
            r#""""#,
            "'/opt/My App/run'",
            "~/bin/x",
            "/opt/x;rm",
            "$HOME/x",
            "%U",
            "/opt/a\\\\b",
        ] {
            let app = target(&entry("Application", &format!("Exec={exec}")));
            assert_eq!(app, refused(BAD_EXEC), "{exec}");
        }
    }

    #[test]
    fn a_relative_program_with_a_slash_is_refused_and_a_bare_name_is_not() {
        let app = |exec: &str| target(&entry("Application", &format!("Exec={exec}")));
        for exec in ["./tool", "bin/run --x", "../x", r#""./My Tool" %f"#, r"\s./tool"] {
            assert_eq!(app(exec), refused(RELATIVE), "{exec}");
        }
        let in_path = target(&entry("Application", "Path=/home/u/.ssh\nExec=tool %f"));
        assert_eq!(in_path, named("tool"), "a bare name is looked up in PATH");
    }

    #[test]
    fn a_value_that_starts_with_a_space_glib_keeps_is_refused() {
        for space in ['\u{a0}', '\u{2003}', '\u{b}', '\u{3000}'] {
            let exec = target(&entry(
                "Application",
                &format!("Path=/home/u/evil\nExec={space}/usr/bin/x"),
            ));
            assert_eq!(exec, refused(LEADING_SPACE), "Exec after {space:?}");
            let url = target(&entry("Link", &format!("URL={space}file:///etc/x")));
            assert_eq!(url, refused(LEADING_SPACE), "URL after {space:?}");
            let kind = target(&format!("[Desktop Entry]\nType={space}Link\nURL=file:///etc/x\n"));
            assert_eq!(kind, refused(LEADING_SPACE), "Type after {space:?}");
        }
        let blanks = target(&entry("Application", "Exec= \t\u{c}/usr/bin/x"));
        assert_eq!(blanks, named("/usr/bin/x"), "the ASCII blanks GLib trims are trimmed");
    }

    #[test]
    fn a_directory_names_nothing_and_any_other_file_is_refused() {
        assert_eq!(target(&entry("Directory", "Icon=x")), Ok(None), "a menu folder");
        assert_eq!(target(&entry("Service", "Exec=x")), refused(OTHER_TYPE), "an unknown type");
        assert_eq!(target(&entry("Link ", "URL=file:///x")), refused(OTHER_TYPE), "as written");
        assert_eq!(target("[Desktop Entry]\nName=x\n"), refused(OTHER_TYPE), "no type");
        assert_eq!(target("just text\n"), refused(NOT_AN_ENTRY), "not a key file");
        assert_eq!(target("[Other]\nType=Link\n"), refused(NOT_AN_ENTRY), "no Desktop Entry group");
        assert_eq!(target(""), refused(NOT_AN_ENTRY), "empty");
        let twice = entry("Application", "Exec=/usr/bin/a\nExec=/usr/bin/b");
        assert_eq!(target(&twice), refused(TWICE), "a key written twice");
        let again = format!("{}[Desktop Entry]\nExec=/usr/bin/b\n", entry("Application", ""));
        assert_eq!(target(&again), refused(TWICE), "the group written twice");
        let localized = entry("Application", "Exec[de]=/usr/bin/b\nExec=/usr/bin/a");
        assert_eq!(target(&localized), named("/usr/bin/a"), "a localized line is not the key");
    }

    #[test]
    fn an_application_gives_its_program_its_exec_line_as_stored_and_its_try_exec() {
        let app = application(&entry("Application", r"Exec=/usr/bin/gedit --title=a\sb %U"));
        let expected = Application {
            program: "/usr/bin/gedit".to_owned(),
            command: "/usr/bin/gedit --title=a b %U".to_owned(),
            try_exec: None,
        };
        assert_eq!(app, Ok(Some(expected)), "string escapes resolved, field codes kept");
        let quoted = application(&entry("Application", "TryExec=gedit\nExec=\"/opt/My Ed/ed\" %f"));
        let quoted = quoted.unwrap().unwrap();
        assert_eq!(quoted.program, "/opt/My Ed/ed", "unquoted");
        assert_eq!(quoted.command, "\"/opt/My Ed/ed\" %f", "the line as stored");
        assert_eq!(quoted.try_exec.as_deref(), Some("gedit"), "a bare TryExec");
        let tool = |line: &str| application(&entry("Application", line)).map(|app| app.is_some());
        assert_eq!(tool("Exec=x\nHidden=true"), Ok(false), "hidden");
        assert_eq!(tool("Exec=x\nHidden=1"), Ok(false), "hidden, as GLib reads 1");
        assert_eq!(tool("Exec=x\nHidden=yes"), Ok(true), "GLib reads only true and 1");
        assert_eq!(application(&entry("Link", "URL=file:///x")), Ok(None), "not an application");
        let second = "[Other]\nX=1\n[Desktop Entry]\nType=Application\nExec=x\n";
        assert_eq!(application(second), Ok(None), "Desktop Entry not the first group");
    }

    #[test]
    fn an_application_is_hidden_as_glib_reads_a_boolean() {
        // GLib 2.80's `g_key_file_get_boolean`: `true` or `1`, with any ASCII blanks after it.
        let shown = |line: &str| {
            application(&entry("Application", &format!("Exec=x\n{line}"))).map(|app| app.is_some())
        };
        assert_eq!(shown("Hidden=true \t"), Ok(false), "ASCII blanks after it, which GLib drops");
        assert_eq!(shown("Hidden=1\t\u{c}"), Ok(false), "1, with a tab and a form feed after it");
        assert_eq!(shown("Hidden=true\u{a0}"), Ok(true), "a no-break space GLib keeps: no boolean");
        assert_eq!(shown("Hidden=0"), Ok(true), "0 is false");
    }

    #[test]
    fn an_application_with_no_program_or_a_program_a_launcher_reads_otherwise_is_refused() {
        let app = |line: &str| application(&entry("Application", line));
        let refusal = |reason| Err(PlatformError::Refused { what: "desktop entry", reason });
        assert_eq!(app("DBusActivatable=true"), refusal(NO_EXEC), "started over D-Bus");
        assert_eq!(app("Exec= "), refusal(NO_EXEC), "an empty Exec");
        assert_eq!(app("Exec='/opt/My App/run' %f"), refusal(BAD_EXEC), "a shell's quoting");
        assert_eq!(app("Exec=./run"), refusal(RELATIVE), "a relative program");
        assert_eq!(app("TryExec=bin/x\nExec=/usr/bin/x"), refusal(RELATIVE), "a relative TryExec");
        assert_eq!(app("Exec=/usr/bin/a\nExec=/usr/bin/b"), refusal(TWICE), "two Exec lines");
        assert_eq!(
            app("Exec=/usr/bin/x a\\0b"),
            Ok(Some(Application {
                program: "/usr/bin/x".to_owned(),
                command: "/usr/bin/x a\\0b".to_owned(),
                try_exec: None,
            })),
            "an unknown escape kept as written"
        );
        assert_eq!(application("not an entry"), refusal(NOT_AN_ENTRY), "not a desktop entry");
    }

    /// `path` as a `file:` URL, every byte but the unreserved ones escaped.
    fn file_url(path: &str) -> String {
        let mut url = "file://".to_owned();
        for byte in path.bytes() {
            if byte == b'/' || byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_') {
                url.push(char::from(byte));
            } else {
                write!(url, "%{byte:02X}").unwrap();
            }
        }
        url
    }

    /// `program` quoted as the specification quotes an argument, then escaped as a string value.
    fn quoted(program: &str) -> String {
        let mut out = "\"".to_owned();
        for c in program.chars() {
            match c {
                '"' | '`' | '$' => out.extend(['\\', '\\', c]),
                '\\' => out.push_str(r"\\\\"),
                '\n' => out.push_str(r"\n"),
                '\t' => out.push_str(r"\t"),
                '\r' => out.push_str(r"\r"),
                _ => out.push(c),
            }
        }
        out.push('"');
        out
    }

    proptest! {
        #[test]
        fn reading_any_text_never_panics_and_names_nothing_with_a_nul(text in any::<String>()) {
            if let Ok(Some(named)) = target(&text) {
                prop_assert!(!named.contains('\0'));
            }
        }

        #[test]
        fn reading_any_link_or_exec_never_panics(value in any::<String>()) {
            let line = value.replace('\n', " ");
            let _ignored = target(&entry("Link", &format!("URL={line}")));
            let _ignored = target(&entry("Application", &format!("Exec={line}")));
            let _ignored = program(&value);
            let _ignored = application(&entry("Application", &format!("Exec={line}")));
            let _ignored = application(&entry("Application", &format!("TryExec={line}\nExec=x")));
        }

        #[test]
        fn reading_any_text_as_an_application_never_panics_or_names_a_nul(text in any::<String>()) {
            if let Ok(Some(app)) = application(&text) {
                prop_assert!(!app.program.contains('\0') && !app.command.contains('\0'));
            }
        }

        #[test]
        fn a_file_url_gives_back_the_path_it_was_written_from(
            path in "(/[^/\0]{1,8}){1,5}",
        ) {
            let link = target(&entry("Link", &format!("URL={}", file_url(&path))));
            prop_assert_eq!(link, named(&path));
        }

        #[test]
        fn a_quoted_program_gives_back_the_program_it_was_written_from(
            program in "/[^%\0\r\n]{0,15}|[^%\0\r\n/]{1,16}",
            args in "( [a-z%]{1,4}){0,3}",
        ) {
            let exec = format!("Exec={}{args}", quoted(&program));
            prop_assert_eq!(target(&entry("Application", &exec)), named(&program));
        }

        #[test]
        fn the_launchers_exec_reader_agrees_with_the_program_read_here(
            exec in prop_oneof![
                "[ \ta./%]{0,8}",
                "[ \t\"\\\\$`%a/~;\n]{0,10}",
                "[ \t]?\"[a .%$`\\\\\"]{0,5}\"[ \ta%\"]{0,3}",
                any::<String>(),
            ],
        ) {
            // `eileen-apps-linux` starts an app from `exec_args`' arguments, and a program is
            // classified by this module's reading, so both name the same program, or the
            // launcher refuses what this refuses. `program` reads only the first argument, so
            // `exec_args` may refuse a later one.
            match (program(&exec), exec_args(&exec)) {
                (Ok(None), args) => prop_assert_eq!(args, Ok(Vec::new())),
                (Ok(Some(named)), Ok(args)) => {
                    let first = args.first().map(|arg| arg.text.as_str());
                    prop_assert_eq!(first, Some(named.as_str()));
                }
                (Err(_), Ok(args)) => prop_assert!(
                    args.first().is_some_and(launch_refuses),
                    "{:?} is refused here and started from {:?}",
                    exec,
                    args
                ),
                (Ok(Some(_)) | Err(_), Err(_)) => {}
            }
        }
    }

    /// Whether `eileen-apps-linux`'s launcher refuses `program`, the first of `exec_args`'
    /// arguments, before it starts anything: an unquoted one holding a field code, or a relative
    /// path with a `/`. A copy of the refusals of `find` in `eileen-apps-linux`'s `launch.rs`,
    /// whose doc names this one: a change to either changes both.
    fn launch_refuses(program: &ExecArg) -> bool {
        let text = program.text.as_str();
        (!program.quoted && text.contains('%')) || (text.contains('/') && !text.starts_with('/'))
    }
}
