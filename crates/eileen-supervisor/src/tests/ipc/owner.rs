//! Whose a file or a folder is. A test can give nothing to another user, so what is another's is
//! what came with the system.

use std::fs;
use std::io;
use std::path::Path;

use super::super::TempDir;
use crate::ipc::belongs_to_the_user;

/// A folder that belongs to the system, and whether this test runs as the system itself.
fn of_the_system() -> (&'static Path, bool) {
    #[cfg(windows)]
    let found = (Path::new(r"C:\Windows"), false);
    #[cfg(not(windows))]
    let found = (Path::new("/"), rustix::process::geteuid().is_root());
    found
}

#[test]
fn what_this_process_makes_is_the_user_s_and_what_came_with_the_system_is_not() {
    let dir = TempDir::new("owner");
    let file = dir.0.join("file");
    fs::write(&file, "").unwrap();
    for own in [&dir.0, &file] {
        assert!(belongs_to_the_user(own).unwrap(), "{}", own.display());
    }
    let (system, is_ours) = of_the_system();
    assert_eq!(belongs_to_the_user(system).unwrap(), is_ours, "{}", system.display());
    let missing = belongs_to_the_user(&dir.0.join("missing")).map_err(|error| error.kind());
    assert_eq!(missing, Err(io::ErrorKind::NotFound));
}

#[test]
fn of_a_link_it_is_the_link_s_own_owner_that_counts() {
    let dir = TempDir::new("owner-link");
    let (system, link) = (of_the_system().0, dir.0.join("link"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(system, &link).unwrap();
    // Not every user of Windows may make one. On GitHub's computers this test may.
    #[cfg(windows)]
    if let Err(error) = std::os::windows::fs::symlink_dir(system, &link) {
        let not_allowed = windows::Win32::Foundation::ERROR_PRIVILEGE_NOT_HELD.0;
        assert_eq!(error.raw_os_error().map(i32::cast_unsigned), Some(not_allowed), "{error}");
        return;
    }
    assert!(belongs_to_the_user(&link).unwrap(), "the link is this test's");
}
