//! Reading a small file at a path where any program of the user can put something else, as it can
//! where the session file is.

use std::fs;

use super::super::TempDir;
use crate::ipc::{NotRead, read_at_most};

#[test]
fn a_file_is_read_whole_up_to_its_bound() {
    let dir = TempDir::new("read-bound");
    let path = dir.0.join("file");
    for holds in ["", "1234567", "12345678"] {
        fs::write(&path, holds).unwrap();
        assert_eq!(read_at_most(&path, 8), Ok(holds.as_bytes().to_vec()));
    }
    assert_eq!(read_at_most(&path, usize::MAX), Ok(b"12345678".to_vec()), "with no bound");
    fs::write(&path, "123456789").unwrap();
    assert_eq!(read_at_most(&path, 8), Err(NotRead::TooLong), "one byte more");
}

#[test]
fn a_missing_file_and_a_folder_are_told_apart_from_one_that_cannot_be_read() {
    let dir = TempDir::new("read-none");
    for missing in [dir.0.join("file"), dir.0.join("no-folder").join("file")] {
        assert_eq!(read_at_most(&missing, 8), Err(NotRead::Missing), "{}", missing.display());
    }
    assert_eq!(read_at_most(&dir.0, 8), Err(NotRead::NotAFile), "a folder");
}

/// Opening a named pipe waits for its other end, and a device can be read for ever.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_named_pipe_or_a_device_in_the_file_s_place_holds_no_reader() {
    use std::path::PathBuf;
    use std::sync::mpsc::sync_channel;

    use tokio::time::timeout;

    use super::super::{EXITS_WITHIN, current_thread};
    use crate::{ChildSpec, spawn};

    let dir = TempDir::new("read-pipe");
    let pipe = dir.0.join("file");
    current_thread().block_on(async {
        let mkfifo = ChildSpec::new("test.mkfifo", "/usr/bin/mkfifo").args([&pipe]);
        let mut mkfifo = spawn(&mkfifo).unwrap();
        assert!(timeout(EXITS_WITHIN, mkfifo.wait()).await.unwrap().unwrap().success());
    });
    let (says, said) = sync_channel(1);
    let read = move || says.send([pipe, PathBuf::from("/dev/zero")].map(|p| read_at_most(&p, 8)));
    let _reads = eileen_stdx::thread::spawn_named("test.reads", read).unwrap();
    let said = said.recv_timeout(EXITS_WITHIN).expect("a hang");
    assert_eq!(said, [Err(NotRead::NotAFile), Err(NotRead::NotAFile)]);
}

/// Read whole, a file of this length would need more memory than there is. Both systems keep such
/// a file without room for it on the disk.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_file_of_any_length_costs_its_reader_no_more_than_the_bound() {
    let dir = TempDir::new("read-long");
    let path = dir.0.join("file");
    fs::File::create(&path).unwrap().set_len(1 << 43).unwrap();
    assert_eq!(read_at_most(&path, 8), Err(NotRead::TooLong));
}
