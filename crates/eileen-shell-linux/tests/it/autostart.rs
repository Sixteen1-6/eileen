//! Eileen's autostart entry, written, removed and refused in a folder of each test's own.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use eileen_shell_linux::{AutostartError, SIGN_IN_ARGUMENTS, set_run_at_sign_in};

/// A folder of one test's own under Cargo's temporary folder, removed with everything in it when
/// the guard drops, a failing test included.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    /// A fresh, empty folder for the test `test`.
    pub(super) fn new(test: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("autostart").join(test);
        // A run killed while its autostart folder was read-only left it so, and nothing in it
        // could be removed.
        let _ignored =
            fs::set_permissions(dir.join("autostart"), fs::Permissions::from_mode(0o755));
        let _ignored = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The autostart folder the test uses, inside the scratch folder and not yet made.
    pub(super) fn autostart(&self) -> PathBuf {
        self.0.join("autostart")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover folder under the target folder is harmless.
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

/// Makes a folder read-only, so no file in it can be made, replaced or removed, and gives its
/// permissions back when the guard drops, a failing test included, so that the scratch guard can
/// remove it.
struct ReadOnly {
    folder: PathBuf,
    before: fs::Permissions,
}

impl ReadOnly {
    fn new(folder: &Path) -> Self {
        let before = fs::metadata(folder).unwrap().permissions();
        let mut read_only = before.clone();
        read_only.set_readonly(true);
        fs::set_permissions(folder, read_only).unwrap();
        Self { folder: folder.to_owned(), before }
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        // Best effort: a folder left read-only only stops the scratch guard removing it.
        let _ignored = fs::set_permissions(&self.folder, self.before.clone());
    }
}

/// Reads an `Exec` value back as the Desktop Entry Specification says, the string escapes first,
/// then the quoting, into the program and its arguments, each of which Eileen's entry quotes.
fn command_line(value: &str) -> Vec<String> {
    let mut unescaped = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            unescaped.push(match chars.next().unwrap() {
                's' => ' ',
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '\\' => '\\',
                other => panic!("an undefined string escape: \\{other}"),
            });
        } else {
            unescaped.push(c);
        }
    }
    let mut words = Vec::new();
    let mut chars = unescaped.chars();
    loop {
        assert_eq!(chars.next(), Some('"'), "each word is quoted in whole");
        let mut word = String::new();
        loop {
            match chars.next().unwrap() {
                '\\' => {
                    let escaped = chars.next().unwrap();
                    assert!(matches!(escaped, '"' | '`' | '$' | '\\'), "only these are escaped");
                    word.push(escaped);
                }
                '"' => break,
                c @ ('`' | '$') => panic!("{c} unescaped inside the quotes"),
                c => word.push(c),
            }
        }
        words.push(word);
        match chars.next() {
            None => return words,
            Some(' ') => {}
            Some(other) => panic!("{other:?} after a word's closing quote"),
        }
    }
}

/// The `Exec` line of an entry that starts `program` with `arguments`, each word in double quotes,
/// as the entry writes a word that needs no escape.
pub(super) fn exec_line(program: &Path, arguments: &[String]) -> String {
    let words = std::iter::once(program.display().to_string()).chain(arguments.iter().cloned());
    let quoted: Vec<String> = words.map(|word| format!("\"{word}\"")).collect();
    format!("Exec={}", quoted.join(" "))
}

#[test]
fn the_autostart_entry_is_written_and_removed() {
    let scratch = Scratch::new("written_and_removed");
    let dir = scratch.autostart();
    let program = Path::new("/opt/Eileen Apps/eileen");
    set_run_at_sign_in(&dir, "eileen", program, SIGN_IN_ARGUMENTS, true).unwrap();
    let path = dir.join("eileen.desktop");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[Desktop Entry]\nType=Application\nName=Eileen\nExec=\"/opt/Eileen Apps/eileen\" \"run\"\n\
         X-GNOME-Autostart-enabled=true\n",
        "the entry, in a folder made for it, starts `eileen run`"
    );
    let console = ["run", "--console"];
    set_run_at_sign_in(&dir, "eileen", Path::new("/usr/bin/eileen"), &console, true).unwrap();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("\nExec=\"/usr/bin/eileen\" \"run\" \"--console\"\n"),
        "rewritten in place, with the new program and arguments"
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no partial file left beside it");
    set_run_at_sign_in(&dir, "eileen", program, SIGN_IN_ARGUMENTS, false).unwrap();
    assert!(!path.exists(), "removed");
    set_run_at_sign_in(&dir, "eileen", Path::new("relative"), &["~"], false).unwrap();
    assert!(
        !path.exists(),
        "already off, and the program and arguments are not checked to turn it off"
    );
}

#[test]
fn the_program_and_its_arguments_are_quoted_by_the_desktop_entry_rules() {
    let scratch = Scratch::new("quoting");
    let dir = scratch.autostart();
    let program = "/opt/a \"c\" 'e' ~f;g&h|i<j>k*l?m#n(o)/eileen";
    let arguments = ["run", "--data-dir", "/home/a b/\"d\" 'f' g~"];
    set_run_at_sign_in(&dir, "eileen", Path::new(program), &arguments, true).unwrap();
    let text = fs::read_to_string(dir.join("eileen.desktop")).unwrap();
    let exec = text.lines().find_map(|line| line.strip_prefix("Exec=")).unwrap();
    assert_eq!(
        exec,
        r#""/opt/a \\"c\\" 'e' ~f;g&h|i<j>k*l?m#n(o)/eileen" "run" "--data-dir" "/home/a b/\\"d\\" 'f' g~""#,
        "each word in double quotes, a space between them; the escaping backslashes written twice"
    );
    assert_eq!(command_line(exec), [program, "run", "--data-dir", arguments[2]], "it reads back");
}

#[test]
fn programs_arguments_and_ids_autostart_cannot_carry_are_refused() {
    let scratch = Scratch::new("refused");
    let dir = scratch.autostart();
    let refused = |id: &str, program: &Path, arguments: &[&str]| {
        set_run_at_sign_in(&dir, id, program, arguments, true).unwrap_err()
    };
    let program_refused = |program: &Path| {
        let error = refused("eileen", program, SIGN_IN_ARGUMENTS);
        matches!(error, AutostartError::Invalid { what: "program path", .. })
    };
    assert!(program_refused(Path::new("eileen")), "a relative path");
    assert!(program_refused(Path::new("/opt/50%/eileen")), "a percent sign");
    assert!(program_refused(Path::new("/opt/a\\b/eileen")), "a backslash");
    assert!(program_refused(Path::new("/opt/$b/eileen")), "a dollar sign");
    assert!(program_refused(Path::new("/opt/a`b/eileen")), "a backtick");
    assert!(program_refused(Path::new("/opt/a\nb/eileen")), "a newline");
    assert!(program_refused(Path::new(OsStr::from_bytes(b"/opt/\xff/eileen"))), "not UTF-8");
    let argument_refused = |argument: &str| {
        let error = refused("eileen", Path::new("/usr/bin/eileen"), &["run", argument]);
        matches!(error, AutostartError::Invalid { what: "program argument", .. })
    };
    assert!(argument_refused("50%"), "a percent sign");
    assert!(argument_refused("%f"), "a field code");
    assert!(argument_refused("a\\b"), "a backslash");
    assert!(argument_refused("$c"), "a dollar sign, which systemd's autostart keeps escaped");
    assert!(argument_refused("a`b"), "a backtick, kept escaped the same way");
    assert!(argument_refused("a\nb"), "a newline");
    assert!(argument_refused("~"), "the home folder, which systemd's autostart expands");
    assert!(argument_refused("~/eileen"), "a path under it");
    for id in ["", ".eileen", "../eileen", "a/b", "ei leen"] {
        let error = refused(id, Path::new("/usr/bin/eileen"), SIGN_IN_ARGUMENTS);
        assert!(matches!(error, AutostartError::Invalid { what: "autostart ID", .. }), "{id:?}");
    }
    assert_eq!(
        refused("eileen", Path::new("eileen"), SIGN_IN_ARGUMENTS).to_string(),
        "invalid program path: not absolute",
        "the message names the argument as a bare noun"
    );
    assert_eq!(
        refused("eileen", Path::new("/usr/bin/eileen"), &["~/data"]).to_string(),
        "invalid program argument: starts with ~, which systemd's autostart expands",
        "the argument named as a bare noun, without its value"
    );
    assert!(!dir.exists(), "nothing was written");
}

#[test]
fn an_io_failure_names_the_entry_and_not_its_path() {
    let scratch = Scratch::new("io_failure");
    let dir = scratch.autostart();
    fs::write(&dir, "a file where the folder belongs").unwrap();
    let error =
        set_run_at_sign_in(&dir, "eileen", Path::new("/usr/bin/eileen"), SIGN_IN_ARGUMENTS, true)
            .unwrap_err();
    assert!(matches!(error, AutostartError::Io { what: "autostart entry", .. }), "{error}");
    assert!(!error.to_string().contains("io_failure"), "no path in the error: {error}");
}

#[test]
fn a_folder_that_may_not_be_changed_refuses_the_entry() {
    let scratch = Scratch::new("read_only");
    // The folder the test made belongs to the user the tests run as, and permissions do not
    // bind root.
    if fs::metadata(&scratch.0).unwrap().uid() == 0 {
        eprintln!("skipped: the tests run as root, and a read-only folder does not stop root");
        return;
    }
    let dir = scratch.autostart();
    let program = Path::new("/usr/bin/eileen");
    let refused: Result<(), _> =
        Err(AutostartError::Refused { what: "autostart entry", reason: "not writable" });

    let config = ReadOnly::new(&scratch.0);
    assert_eq!(
        set_run_at_sign_in(&dir, "eileen", program, SIGN_IN_ARGUMENTS, true),
        refused,
        "the autostart folder cannot be made"
    );
    drop(config);
    assert!(!dir.exists(), "nothing was made");

    set_run_at_sign_in(&dir, "eileen", program, SIGN_IN_ARGUMENTS, true).unwrap();
    let path = dir.join("eileen.desktop");
    let entry = fs::read_to_string(&path).unwrap();
    let autostart = ReadOnly::new(&dir);
    assert_eq!(
        set_run_at_sign_in(&dir, "eileen", Path::new("/opt/eileen"), SIGN_IN_ARGUMENTS, true),
        refused,
        "the entry cannot be replaced"
    );
    assert_eq!(
        set_run_at_sign_in(&dir, "eileen", program, SIGN_IN_ARGUMENTS, false),
        refused,
        "or removed"
    );
    drop(autostart);
    assert_eq!(fs::read_to_string(&path).unwrap(), entry, "the entry is as it was");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no partial file beside it");
}

#[test]
fn the_scratch_folder_goes_with_its_guard() {
    let scratch = Scratch::new("guard");
    let dir = scratch.autostart();
    set_run_at_sign_in(&dir, "eileen", Path::new("/usr/bin/eileen"), SIGN_IN_ARGUMENTS, true)
        .unwrap();
    let root = scratch.0.clone();
    drop(scratch);
    assert!(!root.exists(), "the folder and the entry in it are removed");
}
