//! Keeps every test of `eileen` away from this machine's microphone and speakers, and says which
//! programs stand beside it.

use std::env::{consts::EXE_SUFFIX, var_os};
use std::ffi::OsString;
use std::path::Path;

use clap::Parser as _;
use eileen_cli::{Cli, Command};

/// Whether `eileen` with `args` would open a real device: the speakers in any run without
/// `--audio-sink`, and the microphone in a run with no flag for tests, which has none either.
/// What does not parse starts nothing.
fn opens_them(args: &[OsString]) -> bool {
    let line = std::iter::once(OsString::from("eileen")).chain(args.iter().cloned());
    match Cli::try_parse_from(line) {
        Ok(cli) => matches!(cli.command, Command::Run(run) if run.audio_sink.is_none()),
        Err(_) => false,
    }
}

/// `args` themselves, once it is sure that `eileen` with them opens no real device.
pub(crate) fn no_real_device<A: Into<OsString>>(
    args: impl IntoIterator<Item = A>,
) -> Vec<OsString> {
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    assert!(!opens_them(&args), "a test must not open a real device: eileen {args:?}");
    args
}

/// Whether `programs` stand beside `eileen`. CI always has them.
pub(crate) fn beside_eileen(programs: &[&str]) -> bool {
    let folder = Path::new(env!("CARGO_BIN_EXE_eileen")).parent().unwrap();
    let missing: Vec<&&str> =
        programs.iter().filter(|p| !folder.join(format!("{p}{EXE_SUFFIX}")).is_file()).collect();
    assert!(missing.is_empty() || var_os("CI").is_none(), "not built beside eileen: {missing:?}");
    if !missing.is_empty() {
        eprintln!("skipped: build {missing:?} first, with the tests of their crates");
    }
    missing.is_empty()
}

#[test]
fn only_a_run_with_a_capture_may_start_here() {
    let opens = |line: &str| opens_them(&line.split(' ').map(OsString::from).collect::<Vec<_>>());
    let normal = ["run", "run --muted --console", "run --data-dir d --no-hud"];
    for line in
        normal.into_iter().chain(["run --audio-source wav:f", "run --data-dir d --stub-harness s"])
    {
        assert!(opens(line), "eileen {line}");
    }
    for line in
        ["run --audio-sink capture:f", "run --test-harness --audio-sink capture:f", "status"]
    {
        assert!(!opens(line), "eileen {line}");
    }
}
