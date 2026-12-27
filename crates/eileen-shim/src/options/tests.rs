//! What each session kind starts the shim with, and everything it refuses.

use std::ffi::OsString;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::ids::WorkerSessionId;

use super::{CORE_PID, Options, SHIM_TOKEN, UsageError};

/// The session file's path, absolute as this OS has it.
const FILE: &str = if cfg!(windows) { r"C:\e\run\session.json" } else { "/e/run/session.json" };

fn read(args: &str, token: &str, core: &str) -> Result<Options, UsageError> {
    let var = |name: &str| match name {
        SHIM_TOKEN => Some(token.to_owned()),
        CORE_PID => Some(core.to_owned()),
        _ => None,
    };
    Options::read(args.split_whitespace().map(OsString::from), var)
}

#[test]
fn each_role_is_read_as_the_harness_writes_it() {
    let session = WorkerSessionId::from_parts(1_790_000_000_000, 1);
    for (args, role) in [
        ("--pipe p --role brain".to_owned(), ShimRole::Brain),
        ("--role librarian --pipe p".to_owned(), ShimRole::Librarian),
        ("--pipe p --role dev".to_owned(), ShimRole::Dev),
        (format!("--pipe p --role worker --session {session}"), ShimRole::Worker(session)),
    ] {
        let Ok(Options::Given(core)) = read(&args, "a-token", "42") else { panic!("{args}") };
        assert_eq!(core.pipe, "p", "{args}");
        assert_eq!(core.hello.role, role, "{args}");
        assert_eq!(core.hello.token.expose(), "a-token", "{args}");
        assert_eq!(core.pid, 42, "{args}");
    }
}

/// The CLI starts this shim with the user's environment, which holds nothing of Eileen's.
#[test]
fn the_session_role_is_read_from_its_file_s_path_and_no_variable() {
    for args in [["--role", "session", "--file", FILE], ["--file", FILE, "--role", "session"]] {
        let read = Options::read(args.map(OsString::from), |name| panic!("{name} was read"));
        assert_eq!(read, Ok(Options::SessionFile(FILE.into())), "{args:?}");
    }
}

/// A path the OS can hold is taken as it is, and not as text with its odd bytes replaced.
#[cfg(unix)]
#[test]
fn a_session_file_s_path_need_not_be_text() {
    let path: OsString = std::os::unix::ffi::OsStringExt::from_vec(b"/e/\xff.json".to_vec());
    let args = ["--role".into(), "session".into(), "--file".into(), path.clone()];
    assert_eq!(Options::read(args, |_| None), Ok(Options::SessionFile(path.into())));
}

#[test]
fn the_session_role_takes_its_file_alone_and_no_other_role_takes_one() {
    let worker = WorkerSessionId::from_parts(1_790_000_000_000, 1);
    for (args, expected) in [
        ("--role session".to_owned(), UsageError::Role),
        ("--role session --file".to_owned(), UsageError::Arguments),
        ("--role session --file run/session.json".to_owned(), UsageError::Arguments),
        ("--role session --file ${HOME}/session.json".to_owned(), UsageError::Arguments),
        (format!("--role session --file {FILE} --file {FILE}"), UsageError::Arguments),
        (format!("--role session --file {FILE} --pipe p"), UsageError::Role),
        (format!("--role session --file {FILE} --session {worker}"), UsageError::Role),
        (format!("--file {FILE}"), UsageError::Arguments),
        (format!("--pipe p --role brain --file {FILE}"), UsageError::Role),
        (format!("--pipe p --role librarian --file {FILE}"), UsageError::Role),
        (format!("--pipe p --role dev --file {FILE}"), UsageError::Role),
        (format!("--pipe p --role worker --session {worker} --file {FILE}"), UsageError::Role),
    ] {
        assert_eq!(read(&args, "t", "42"), Err(expected), "{args}");
    }
}

#[test]
fn anything_else_is_refused_and_no_error_shows_a_value() {
    let good = "--pipe p --role brain";
    for (args, token, core, expected) in [
        ("", "t", "42", UsageError::Arguments),
        ("--pipe p", "t", "42", UsageError::Arguments),
        ("--role brain", "t", "42", UsageError::Arguments),
        (r"--pipe \\.\pipe\p --role brain", "t", "42", UsageError::Arguments),
        ("--pipe p --role", "t", "42", UsageError::Arguments),
        ("--pipe p --pipe q --role brain", "t", "42", UsageError::Arguments),
        ("--pipe p --role brain --verbose yes", "t", "42", UsageError::Arguments),
        ("--pipe p --role worker", "t", "42", UsageError::Role),
        ("--pipe p --role worker --session secret", "t", "42", UsageError::Role),
        ("--pipe p --role brain --session secret", "t", "42", UsageError::Role),
        ("--pipe p --role session", "t", "42", UsageError::Role),
        ("--pipe p --role secret", "t", "42", UsageError::Role),
        (good, "", "42", UsageError::Variable(SHIM_TOKEN)),
        (good, "t", "", UsageError::Variable(CORE_PID)),
        (good, "t", "${EILEEN_CORE_PID}", UsageError::Variable(CORE_PID)),
        (good, "t", "-1", UsageError::Variable(CORE_PID)),
    ] {
        let error = read(args, token, core).unwrap_err();
        assert_eq!(error, expected, "{args}");
        assert!(!error.to_string().contains("secret"), "{args}: {error}");
    }
    assert_eq!(
        Options::read(["--pipe", "p", "--role", "brain"].map(OsString::from), |_| None),
        Err(UsageError::Variable(SHIM_TOKEN))
    );
}
