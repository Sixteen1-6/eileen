//! Starting Eileen at sign-in on Linux: [`set_run_at_sign_in`] writes or removes Eileen's XDG
//! autostart entry, as `ShellHost::set_run_at_sign_in` adds or removes the `HKCU` Run entry on
//! Windows (BUILD.md sections 2.1 and 3.4; docs/LINUX.md section 4).
//!
//! The entry is `<id>.desktop` in the user's autostart folder, `$XDG_CONFIG_HOME/autostart`
//! ([the autostart specification]), where `XDG_CONFIG_HOME` falls back to `~/.config` when it is
//! unset, empty or relative ([the base directory specification]); [`default_autostart_dir`]
//! finds it. Eileen's own executable takes [`SIGN_IN_ARGUMENTS`], since `eileen run` starts
//! everything and a bare `eileen` is a usage error (BUILD.md section 3.5), so its entry reads:
//!
//! ```text
//! [Desktop Entry]
//! Type=Application
//! Name=Eileen
//! Exec="/usr/bin/eileen" "run"
//! X-GNOME-Autostart-enabled=true
//! ```
//!
//! `Exec` is the program's path and then each argument, a space between them, each quoted by
//! the Desktop Entry Specification's rules ([the Exec key]): in double quotes, with `"`,
//! `` ` ``, `$` and `\` escaped by a backslash and `%` written `%%`, and then the string escapes
//! every value takes, so that a backslash in a path is four in the file and a dollar sign `\\$`.
//! Quoting always is allowed ("Arguments may be quoted in whole") and needs no list of reserved
//! characters.
//!
//! Turning it off removes the file, and an entry that is already absent is off. The program and
//! its arguments are checked only when the entry is written, so any can turn it off. A folder the
//! user may not change refuses the write and the removal alike ([`AutostartError::Refused`]), and
//! the entry stays as it was.
//!
//! # Traps
//!
//! - The program must be an absolute path in UTF-8, and neither it nor an argument may hold `%`,
//!   a backslash, `$`, `` ` `` or a control character, or start with `~`. systemd's autostart
//!   generator, which starts the entries of KDE Plasma's sessions (`plasma-workspace.target` wants
//!   `xdg-desktop-autostart.target`), reads those differently from the specification: it keeps
//!   `%%` in the program's path, unescapes each word a second time as a C string, expands an
//!   argument `~` or `~/...` to the home folder, quoted or not ([xdg-autostart-service.c]), and
//!   writes `$` and `` ` `` into its unit's `ExecStart` behind a backslash that the unit's parser
//!   keeps. Such an entry would be written correctly and then fail at the next sign-in, so it is
//!   refused when it is written.
//! - A sign-in must never read half an entry: the file is written beside its place, as a hidden
//!   `.partial` file no desktop reads, and renamed into it.
//!
//! [the autostart specification]: https://specifications.freedesktop.org/autostart/latest/
//! [the base directory specification]: https://specifications.freedesktop.org/basedir/latest/
//! [the Exec key]: https://specifications.freedesktop.org/desktop-entry/latest/exec-variables.html
//! [xdg-autostart-service.c]: https://github.com/systemd/systemd/blob/main/src/xdg-autostart-generator/xdg-autostart-service.c

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::AutostartError;

/// What the errors name.
const ENTRY: &str = "autostart entry";
const ID: &str = "autostart ID";
const PROGRAM: &str = "program path";
const ARGUMENT: &str = "program argument";

/// The arguments Eileen's own executable takes in its entry, which the composition root gives
/// as [`LinuxShellSettings::arguments`](crate::LinuxShellSettings::arguments): `eileen run`
/// starts everything (BUILD.md section 3.5), and a bare `eileen` is a usage error, which would
/// exit at every sign-in.
pub const SIGN_IN_ARGUMENTS: &[&str] = &["run"];

/// Where the user's autostart entries live: `$XDG_CONFIG_HOME/autostart`, or
/// `~/.config/autostart` when `XDG_CONFIG_HOME` is unset, empty or relative (the XDG base
/// directory rules). `None` without a home folder.
#[must_use]
pub fn default_autostart_dir() -> Option<PathBuf> {
    autostart_dir_from(std::env::var_os("XDG_CONFIG_HOME"), std::env::var_os("HOME"))
}

/// [`default_autostart_dir`] from the two variables' values.
fn autostart_dir_from(
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    let absolute =
        |value: Option<OsString>| value.map(PathBuf::from).filter(|path| path.is_absolute());
    absolute(xdg_config_home)
        .or_else(|| absolute(home).map(|home| home.join(".config")))
        .map(|config| config.join("autostart"))
}

/// When `on`, writes `<dir>/<id>.desktop`, an entry that starts `program` with `arguments` when
/// the user signs in, creating `dir` if needed; otherwise removes it. `dir` is the autostart
/// folder, [`default_autostart_dir`] on a real session; `id` is the desktop file ID without
/// `.desktop`; `program` and `arguments`, [`SIGN_IN_ARGUMENTS`] for Eileen's own executable,
/// are checked only when the entry is written. The file is written beside its place and renamed
/// into it, so a sign-in never reads half an entry.
pub fn set_run_at_sign_in(
    dir: &Path,
    id: &str,
    program: &Path,
    arguments: &[impl AsRef<str>],
    on: bool,
) -> Result<(), AutostartError> {
    check_id(id)?;
    let path = dir.join(format!("{id}.desktop"));
    if !on {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(AutostartError::io(ENTRY)(error)),
        };
    }
    let text = entry(program, arguments)?;
    std::fs::create_dir_all(dir).map_err(AutostartError::io(ENTRY))?;
    let partial = dir.join(format!(".{id}.desktop.partial"));
    std::fs::write(&partial, text).map_err(AutostartError::io(ENTRY))?;
    std::fs::rename(&partial, &path).map_err(|error| {
        // Best effort: a leftover partial file is not a `.desktop` file, so nothing reads it.
        let _ignored = std::fs::remove_file(&partial);
        AutostartError::io(ENTRY)(error)
    })
}

/// The entry's text for `program` and its `arguments`.
fn entry(program: &Path, arguments: &[impl AsRef<str>]) -> Result<String, AutostartError> {
    let invalid =
        |detail: &str| AutostartError::Invalid { what: PROGRAM, detail: detail.to_owned() };
    if !program.is_absolute() {
        return Err(invalid("not absolute"));
    }
    let program = program.to_str().ok_or_else(|| invalid("not UTF-8"))?;
    check_word(PROGRAM, program)?;
    let mut words = vec![program];
    for argument in arguments {
        check_word(ARGUMENT, argument.as_ref())?;
        words.push(argument.as_ref());
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Eileen\nExec={}\nX-GNOME-Autostart-enabled=true\n",
        exec_value(&words)
    ))
}

/// Checks that `word`, the program's path or an argument as `what` names it, holds nothing that
/// systemd's autostart generator reads differently from the specification (the module's Traps).
fn check_word(what: &'static str, word: &str) -> Result<(), AutostartError> {
    let invalid = |detail: &str| AutostartError::Invalid { what, detail: detail.to_owned() };
    if word.contains(['%', '\\', '$', '`']) {
        return Err(invalid(
            "holds %, $, ` or a backslash, which systemd's autostart reads differently",
        ));
    }
    if word.chars().any(char::is_control) {
        return Err(invalid("holds a control character"));
    }
    if word.starts_with('~') {
        return Err(invalid("starts with ~, which systemd's autostart expands"));
    }
    Ok(())
}

/// The `Exec` value that runs `words`, the program's path and then its arguments: each quoted by
/// the Desktop Entry Specification's rules, a space between them, then the string escapes applied
/// over the quoting (`\\` for a backslash, `\n`, `\t` and `\r` for the control characters that
/// have one).
fn exec_value(words: &[&str]) -> String {
    let mut quoted = String::new();
    for (index, word) in words.iter().enumerate() {
        if index > 0 {
            quoted.push(' ');
        }
        quoted.push('"');
        for c in word.chars() {
            match c {
                '"' | '`' | '$' | '\\' => {
                    quoted.push('\\');
                    quoted.push(c);
                }
                '%' => quoted.push_str("%%"),
                _ => quoted.push(c),
            }
        }
        quoted.push('"');
    }
    let mut value = String::with_capacity(quoted.len());
    for c in quoted.chars() {
        match c {
            '\\' => value.push_str("\\\\"),
            '\n' => value.push_str("\\n"),
            '\t' => value.push_str("\\t"),
            '\r' => value.push_str("\\r"),
            _ => value.push(c),
        }
    }
    value
}

/// Checks that `id` names a file in the autostart folder: ASCII letters, digits, `.`, `_` and
/// `-`, not starting with a dot (the shape of a desktop file ID).
fn check_id(id: &str) -> Result<(), AutostartError> {
    let invalid = |detail: &str| AutostartError::Invalid { what: ID, detail: detail.to_owned() };
    if id.is_empty() {
        return Err(invalid("empty"));
    }
    if id.starts_with('.') {
        return Err(invalid("starts with a dot"));
    }
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        return Err(invalid("not letters, digits, '.', '_' and '-'"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::path::{Path, PathBuf};

    use eileen_dbus_linux::keyfile::{self, ExecArg};
    use proptest::prelude::*;

    use super::{ARGUMENT, PROGRAM, SIGN_IN_ARGUMENTS, autostart_dir_from, entry, exec_value};
    use crate::AutostartError;

    #[test]
    fn the_autostart_folder_follows_the_xdg_rules() {
        let some = |text: &str| Some(text.into());
        assert_eq!(
            autostart_dir_from(some("/data/config"), some("/home/sam")),
            Some(PathBuf::from("/data/config/autostart")),
            "XDG_CONFIG_HOME first"
        );
        assert_eq!(
            autostart_dir_from(None, some("/home/sam")),
            Some(PathBuf::from("/home/sam/.config/autostart")),
            "the default under HOME"
        );
        assert_eq!(
            autostart_dir_from(some("relative/config"), some("/home/sam")),
            Some(PathBuf::from("/home/sam/.config/autostart")),
            "a relative XDG_CONFIG_HOME is ignored"
        );
        assert_eq!(
            autostart_dir_from(some(""), some("/home/sam")),
            Some(PathBuf::from("/home/sam/.config/autostart")),
            "an empty XDG_CONFIG_HOME is ignored"
        );
        assert_eq!(autostart_dir_from(None, some("relative")), None, "a relative HOME");
        assert_eq!(autostart_dir_from(None, None), None, "no home");
    }

    #[test]
    fn the_entry_starts_eileen_run() {
        // A bare `eileen` is a usage error (BUILD.md section 3.5), which would exit at every
        // sign-in.
        assert_eq!(SIGN_IN_ARGUMENTS, ["run"], "`eileen run` starts everything");
        assert_eq!(
            entry(Path::new("/usr/bin/eileen"), SIGN_IN_ARGUMENTS).unwrap(),
            "[Desktop Entry]\nType=Application\nName=Eileen\nExec=\"/usr/bin/eileen\" \"run\"\n\
             X-GNOME-Autostart-enabled=true\n",
            "the program, then `run`"
        );
    }

    #[test]
    fn the_exec_value_follows_the_specifications_quoting() {
        assert_eq!(exec_value(&["/usr/bin/eileen"]), "\"/usr/bin/eileen\"", "quoted in whole");
        assert_eq!(
            exec_value(&["/opt/My Apps/eileen"]),
            "\"/opt/My Apps/eileen\"",
            "a space needs only the quotes"
        );
        // The specification's own examples: a literal backslash is four in the file, a literal
        // dollar sign `\\$`.
        assert_eq!(exec_value(&["/a\\b"]), "\"/a\\\\\\\\b\"", "a backslash");
        assert_eq!(exec_value(&["/a$b"]), "\"/a\\\\$b\"", "a dollar sign");
        assert_eq!(
            exec_value(&["/a\"b`c"]),
            "\"/a\\\\\"b\\\\`c\"",
            "a double quote and a backtick"
        );
        assert_eq!(
            exec_value(&["/a'b;c&d|e"]),
            "\"/a'b;c&d|e\"",
            "reserved, but literal in quotes"
        );
        assert_eq!(exec_value(&["/50%/eileen"]), "\"/50%%/eileen\"", "a literal percent");
        assert_eq!(exec_value(&["/a\tb\nc"]), "\"/a\\tb\\nc\"", "string escapes");
        assert_eq!(
            exec_value(&["/usr/bin/eileen", "run", "a b", "$c"]),
            "\"/usr/bin/eileen\" \"run\" \"a b\" \"\\\\$c\"",
            "each argument quoted on its own, a space between them"
        );
    }

    /// A word: most often one the entry takes, with what its quoting must carry (a double quote,
    /// a space, characters the specification reserves, a `~` that does not lead, characters
    /// beyond ASCII), sometimes one with a character the Traps refuse, sometimes any text.
    fn word() -> impl Strategy<Value = String> {
        prop_oneof![
            6 => "[a/ \"'~;#&|<>*?()=\u{e9}\u{a0}\u{2028}]{0,8}",
            2 => "[a/ \"~%$`\\\\\\t\\n\\r\\x00\\x7f\\x{85}]{0,4}",
            1 => any::<String>(),
        ]
    }

    /// A program path: most often absolute, sometimes relative, sometimes bytes that need not be
    /// UTF-8.
    fn program() -> impl Strategy<Value = PathBuf> {
        prop_oneof![
            8 => word().prop_map(|word| PathBuf::from(format!("/{word}"))),
            1 => word().prop_map(PathBuf::from),
            1 => prop::collection::vec(any::<u8>(), 0..8).prop_map(|bytes| {
                PathBuf::from(OsString::from_vec([b"/".as_slice(), &bytes].concat()))
            }),
        ]
    }

    /// Whether the module's Traps refuse `word`, a program path or an argument: a `%`, a
    /// backslash, `$`, `` ` `` or a control character in it, or a leading `~`.
    fn trapped(word: &str) -> bool {
        word.starts_with('~')
            || word.chars().any(|c| matches!(c, '%' | '\\' | '$' | '`') || c.is_control())
    }

    /// The words a desktop reads from the `Exec` line of the entry `text`: the file parsed, the
    /// value's string escapes resolved, and the value split by `exec_args`, from which
    /// `eileen-apps-linux`'s launcher starts an app. A string escape the specification does not
    /// define is refused too, since `unescape` keeps one as written and would not show it, and so
    /// is a raw tab or carriage return, which `parse` keeps but the specification escapes.
    fn read_back(text: &str) -> Result<Vec<ExecArg>, &'static str> {
        let file = keyfile::parse(text).ok_or("not a desktop entry")?;
        let lines = file.group("Desktop Entry").ok_or("no Desktop Entry group")?;
        let exec = lines.iter().find(|line| line.key == "Exec").ok_or("no Exec line")?;
        if exec.raw.contains(['\t', '\r']) {
            return Err("a tab or carriage return not escaped");
        }
        let mut chars = exec.raw.chars();
        while let Some(c) = chars.next() {
            if c == '\\' && !matches!(chars.next(), Some('s' | 'n' | 't' | 'r' | '\\')) {
                return Err("a string escape the specification does not define");
            }
        }
        keyfile::exec_args(&keyfile::unescape(&exec.raw))
    }

    proptest! {
        #[test]
        fn the_exec_line_reads_back_to_its_words_and_every_trap_is_refused(
            program in program(),
            arguments in prop::collection::vec(word(), 0..4),
        ) {
            // The program is checked first, then each argument.
            let path = program.to_str();
            let refused = if path.is_none_or(|path| !path.starts_with('/') || trapped(path)) {
                Some(PROGRAM)
            } else if arguments.iter().any(|argument| trapped(argument)) {
                Some(ARGUMENT)
            } else {
                None
            };
            let written = entry(&program, &arguments).map_err(|error| {
                let AutostartError::Invalid { what, .. } = error else {
                    panic!("only a word is refused: {error}");
                };
                what
            });
            if let Some(what) = refused {
                prop_assert_eq!(written, Err(what));
            } else {
                // Every word comes back in double quotes, where a launcher expands no field code.
                let words = path.into_iter().chain(arguments.iter().map(String::as_str));
                let quoted: Vec<ExecArg> =
                    words.map(|text| ExecArg { text: text.to_owned(), quoted: true }).collect();
                prop_assert_eq!(written.map(|text| read_back(&text)), Ok(Ok(quoted)));
            }
        }

        /// `exec_value` alone, past the Traps, so that every quoting and string escape it has
        /// is read back, whichever the Traps let through. No `%`, which `exec_args` refuses in
        /// quotes, nor NUL, which no desktop entry can hold.
        #[test]
        fn the_exec_value_reads_back_to_its_words_past_the_traps(
            program in quotable(),
            arguments in prop::collection::vec(quotable(), 0..4),
        ) {
            let program = format!("/{program}");
            let words: Vec<&str> =
                std::iter::once(program.as_str()).chain(arguments.iter().map(String::as_str)).collect();
            let text = format!("[Desktop Entry]\nExec={}\n", exec_value(&words));
            let quoted: Vec<ExecArg> =
                words.iter().map(|&text| ExecArg { text: text.to_owned(), quoted: true }).collect();
            prop_assert_eq!(read_back(&text), Ok(quoted));
        }
    }

    /// A word for `exec_value` alone: most often one with what its quoting escapes (`"`, `` ` ``,
    /// `$`, a backslash) and the control characters the string escapes name, sometimes any text,
    /// with `%` and NUL taken out.
    fn quotable() -> impl Strategy<Value = String> {
        prop_oneof![
            3 => "[a \"`$\\\\\\t\\n\\r\\x7f\\x{85}]{0,6}",
            1 => any::<String>(),
        ]
        .prop_map(|word| word.replace(['%', '\0'], ""))
    }
}
