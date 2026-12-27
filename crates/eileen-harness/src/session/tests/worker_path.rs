//! Where the toolchain folders go on a coding worker's `PATH`.

use eileen_contracts::harness::SessionSpec;

use super::{coding_worker, computer_use_worker, config, host};
use crate::session::session_files;

/// The separator the harness joins `PATH` with on this OS.
const SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

#[test]
fn a_coding_session_gets_missing_toolchain_folders_first() {
    let mut host = host();
    host.toolchain_dirs = vec!["/home/someone/.cargo/bin".to_owned(), "/usr/bin".to_owned()];
    let coding = session_files(&coding_worker(), &config(), &host).unwrap();
    assert_eq!(
        coding.env.get("PATH"),
        Some(format!("/home/someone/.cargo/bin{SEPARATOR}/usr/bin").as_str()),
        "the missing folder goes first and a present one is not repeated"
    );
    let other = session_files(&computer_use_worker(), &config(), &host).unwrap();
    assert_eq!(other.env.get("PATH"), Some("/usr/bin"), "only coding sessions get them");
}

/// In front of the system's folders, a `git` one job planted in `~/.cargo/bin` would run in every
/// later one.
#[test]
fn off_windows_a_coding_session_gets_missing_toolchain_folders_last() {
    let mut host = host();
    host.names_ignore_case = false;
    host.toolchain_dirs =
        ["/home/someone/.cargo/bin", "/usr/bin", "/home/someone/.local/bin"].map(Into::into).into();
    let path = |spec: &SessionSpec, path: Option<&str>| {
        let mut host = host.clone();
        host.vars.retain(|(name, _)| !name.eq_ignore_ascii_case("PATH"));
        host.vars.extend(path.map(|path| ("PATH".to_owned(), path.to_owned())));
        session_files(spec, &config(), &host).unwrap().env.get("PATH").map(str::to_owned)
    };

    let expected =
        ["/usr/sbin", "/usr/bin", "/home/someone/.cargo/bin", "/home/someone/.local/bin"]
            .join(&SEPARATOR.to_string());
    let own = format!("/usr/sbin{SEPARATOR}/usr/bin");
    assert_eq!(path(&coding_worker(), Some(&own)), Some(expected), "in order, one left out");
    assert_eq!(path(&computer_use_worker(), Some(&own)), Some(own), "only coding sessions");
    assert_eq!(path(&coding_worker(), None), None, "a shell's own default is not replaced");
    assert_eq!(path(&coding_worker(), Some("")).as_deref(), Some(""), "nor for an empty PATH");
}
