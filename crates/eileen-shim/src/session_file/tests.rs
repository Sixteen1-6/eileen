//! The session file as it can be found: as a run writes it, missing, and with something else in
//! its place.

use std::env::temp_dir;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::id;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::SessionToken;
use eileen_contracts::tools::{
    DISPATCH_VERSION, SESSION_FILE_FORMAT, SESSION_FILE_MAX_BYTES, SessionFile, SessionFileError,
    ShimHello,
};

use super::{NoFile, read};
use crate::pipe::Core;

/// A folder for one test's session file, removed at the end.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(test: &str) -> Self {
        let folder = temp_dir().join(format!("e-session-file-{}-{test}", id()));
        let _left_by_a_crash = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Where the file is, or would be.
    pub(crate) fn file(&self) -> PathBuf {
        self.0.join("session.json")
    }

    /// Writes what a run says of itself, in place of what was there.
    pub(crate) fn says(&self, pipe: &str, pid: u32, token: &str) {
        let (pipe, token) = (pipe.to_owned(), SessionToken::new(token.to_owned()));
        let file = SessionFile { format: SESSION_FILE_FORMAT, pipe, pid, token };
        fs::write(self.file(), serde_json::to_vec(&file).unwrap()).unwrap();
    }

    /// Removes the file, as a run does at its end.
    pub(crate) fn says_nothing(&self) {
        fs::remove_file(self.file()).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_file_names_the_core_and_what_the_session_role_says_to_it() {
    let folder = Folder::new("whole");
    folder.says("eileen-dispatch-owner", 4242, "a-token");
    let hello = ShimHello {
        v: DISPATCH_VERSION,
        token: SessionToken::new("a-token".to_owned()),
        role: ShimRole::Session,
    };
    let core = Core { pipe: "eileen-dispatch-owner".to_owned(), hello, pid: 4242 };
    assert_eq!(read(&folder.file()), Ok(core));
}

#[test]
fn a_missing_file_is_told_apart_from_one_that_does_not_read() {
    let folder = Folder::new("others");
    let missing = [folder.file(), folder.0.join("no-folder").join("session.json")];
    for path in missing {
        assert_eq!(read(&path), Err(NoFile::Missing), "{}", path.display());
    }
    assert_eq!(read(&folder.0), Err(NoFile::NotAFile), "a folder");
    let over = SESSION_FILE_MAX_BYTES + 1;
    for (holds, refused) in [
        (vec![b'{'; over], SessionFileError::TooLong),
        (b"{\"format\":2}".to_vec(), SessionFileError::Format(2)),
        (b"{\"format\":1,\"token\":\"a-token\"}".to_vec(), SessionFileError::Damaged),
        (Vec::new(), SessionFileError::Damaged),
    ] {
        fs::write(folder.file(), holds).unwrap();
        assert_eq!(read(&folder.file()), Err(NoFile::Refused(refused)));
    }
}

/// A device can be read for ever, and a named pipe can hold its opener for ever.
#[cfg(unix)]
#[test]
fn nothing_but_a_file_is_opened() {
    assert_eq!(read(Path::new("/dev/zero")), Err(NoFile::NotAFile));
}

/// Read whole, one of this length would need more memory than there is. macOS keeps such a file
/// without room for it on the disk.
#[cfg(target_os = "macos")]
#[test]
fn a_file_of_any_length_is_read_no_further_than_the_bound() {
    let folder = Folder::new("long");
    fs::File::create(folder.file()).unwrap().set_len(1 << 50).unwrap();
    assert_eq!(read(&folder.file()), Err(NoFile::Refused(SessionFileError::TooLong)));
}

/// The reason goes to the log, which others may be shown.
#[test]
fn no_reason_shows_the_path_or_what_the_file_says() {
    let folder = Folder::new("secret");
    fs::write(folder.file(), "{\"format\":1,\"pipe\":7,\"token\":\"secret\"}").unwrap();
    let paths = [folder.file(), folder.0.clone(), folder.0.join("missing")];
    for reason in paths.map(|path| read(&path).unwrap_err()) {
        assert!(!format!("{reason} {reason:?}").contains("secret"), "{reason:?}");
    }
}
