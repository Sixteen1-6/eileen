//! What each session kind starts the shim with, and everything it refuses.

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::ids::WorkerSessionId;

use super::{CORE_PID, Options, SHIM_TOKEN, UsageError};

fn read(args: &str, token: &str, core: &str) -> Result<Options, UsageError> {
    let var = |name: &str| match name {
        SHIM_TOKEN => Some(token.to_owned()),
        CORE_PID => Some(core.to_owned()),
        _ => None,
    };
    Options::read(args.split_whitespace().map(str::to_owned), var)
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
        let options = read(&args, "a-token", "42").unwrap();
        assert_eq!(options.pipe, "p", "{args}");
        assert_eq!(options.hello.role, role, "{args}");
        assert_eq!(options.hello.token.expose(), "a-token", "{args}");
        assert_eq!(options.core, 42, "{args}");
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
        Options::read(["--pipe", "p", "--role", "brain"].map(str::to_owned), |_| None),
        Err(UsageError::Variable(SHIM_TOKEN))
    );
}
