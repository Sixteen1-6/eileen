//! What this computer keeps for Mesh: the folder `mesh` in Eileen's data folder (BUILD.md section
//! 2.15). It holds who the computer is and whom it is paired with (`eileen_mesh::roster`), and it
//! is the data folder of `eileen mesh serve`, with that one's logs and runs.
//!
//! - **One at a time.** Whoever changes the roster, or serves with it, holds the folder until the
//!   program ends, however it ends. So `pair`, `join` and `forget` say that `eileen mesh serve`
//!   runs, instead of writing what it would write over.
//! - **A look needs no hold**, since the roster is replaced whole.
//! - **A roster that does not read stays as it is.** Only a computer that has none gets a new one,
//!   since a new one would lose every pairing without a word.
//!
//! # Prior art
//!
//! Syncthing (3875bc4, `cmd/syncthing/main.go`) holds its folder by a lock on a file too, and asks
//! "is another Syncthing instance already running?". Here the message says what to do.

use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf, absolute};

use eileen_mesh::link::KEY_BYTES;
use eileen_mesh::roster::{MAX_FILE_BYTES, Roster, RosterError};
use eileen_mesh::serve::Keep;
use eileen_runtime::cli::data_dir;
use eileen_runtime::sessions::{OsRandom, TOKEN_BYTES, TokenSource as _};
use eileen_supervisor::ipc::{IpcError, NotRead, read_at_most, write_user_only};

use super::{KEEP, MeshError, cannot};

/// The folder, in Eileen's data folder.
const FOLDER: &str = "mesh";
/// This computer's secret key, and the computers it is paired with.
const ROSTER: &str = "roster.json";
/// Whoever has it locked holds the folder.
const LOCK: &str = "mesh.lock";
/// What a node's runs keep, and by which file of it the person's own sessions find the node.
const RUNS: &str = "run";
const SESSION_FILE: &str = "session.json";

/// Where Mesh keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder(PathBuf);

impl Folder {
    /// The one in Eileen's data folder.
    ///
    /// # Errors
    ///
    /// When nothing says where that is.
    pub fn usual() -> Result<Self, MeshError> {
        Self::of(&data_dir()?)
    }

    /// The one in the data folder `eileens`, by its whole path.
    ///
    /// # Errors
    ///
    /// When the current folder has no path to take a relative one from.
    pub fn of(eileens: &Path) -> Result<Self, MeshError> {
        let whole = absolute(eileens).map_err(cannot("find Eileen's data folder"))?;
        Ok(Self(whole.join(FOLDER)))
    }

    /// Its path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Eileen's data folder, which holds it.
    #[must_use]
    pub fn eileens(&self) -> &Path {
        self.0.parent().unwrap_or(&self.0)
    }

    /// The file by which a session of the person's finds the node.
    #[must_use]
    pub fn session_file(&self) -> PathBuf {
        self.0.join(RUNS).join(SESSION_FILE)
    }

    /// This computer and those it is paired with, or `None` when it has never used Mesh.
    ///
    /// # Errors
    ///
    /// When there is something that does not read.
    pub fn roster(&self) -> Result<Option<Roster>, MeshError> {
        let why = match read_at_most(&self.0.join(ROSTER), MAX_FILE_BYTES) {
            Ok(bytes) => return Ok(Some(Roster::read(&bytes)?)),
            Err(NotRead::Missing) => return Ok(None),
            Err(NotRead::TooLong) => return Err(RosterError::Damaged("it is too long").into()),
            Err(NotRead::NotAFile) => io::ErrorKind::InvalidInput,
            Err(NotRead::Os(why)) => why,
        };
        Err(MeshError::Cannot { doing: "read its Mesh file", why })
    }

    /// Holds the folder until the [`Held`] is dropped, and makes it first where there is none.
    ///
    /// # Errors
    ///
    /// [`MeshError::Busy`] when another program holds it.
    pub fn hold(self) -> Result<Held, MeshError> {
        make(&self.0.join(RUNS)).map_err(cannot("make its Mesh folder"))?;
        let lock = self.0.join(LOCK);
        let lock = OpenOptions::new().create(true).write(true).truncate(false).open(lock);
        let lock = lock.map_err(cannot("open its Mesh folder's lock"))?;
        match lock.try_lock() {
            Ok(()) => Ok(Held { folder: self, _lock: lock }),
            Err(TryLockError::WouldBlock) => Err(MeshError::Busy),
            Err(TryLockError::Error(error)) => Err(cannot("lock its Mesh folder")(error)),
        }
    }
}

/// The folder, held by this program alone.
#[derive(Debug)]
pub struct Held {
    folder: Folder,
    _lock: File,
}

impl Held {
    /// The folder.
    #[must_use]
    pub const fn folder(&self) -> &Folder {
        &self.folder
    }

    /// This computer and those it is paired with. One that has never used Mesh gets its id and its
    /// key now.
    ///
    /// # Errors
    ///
    /// When what is there does not read, or a new one cannot be made or stored.
    pub fn roster(&self) -> Result<Roster, MeshError> {
        if let Some(roster) = self.folder.roster()? {
            return Ok(roster);
        }
        let (mut machine, mut secret) = ([0; 16], [0; KEY_BYTES]);
        draw(&mut machine).and_then(|()| draw(&mut secret)).map_err(cannot("draw a key"))?;
        let roster = Roster::new(machine, secret).map_err(|_| RosterError::Damaged("no key"))?;
        self.keep()(&roster.write()).map_err(cannot(KEEP))?;
        Ok(roster)
    }

    /// Stores the bytes of a roster, where only this user can read them.
    pub fn keep(&self) -> Keep {
        let path = self.folder.0.join(ROSTER);
        Box::new(move |bytes| write_user_only(&path, bytes).map_err(what_the_system_said))
    }
}

/// The system's own error, by whose kind a person is told why.
fn what_the_system_said(error: IpcError) -> io::Error {
    if let IpcError::Os { source, .. } = error { source } else { io::Error::other(error) }
}

/// Fills `bytes` from the OS's generator.
pub(super) fn draw(bytes: &mut [u8]) -> io::Result<()> {
    for some in bytes.chunks_mut(TOKEN_BYTES) {
        let mut drawn = [0; TOKEN_BYTES];
        OsRandom.fill(&mut drawn).map_err(io::Error::other)?;
        for (byte, drawn) in some.iter_mut().zip(drawn) {
            *byte = drawn;
        }
    }
    Ok(())
}

/// Makes a folder, and those above it that are missing, for this user alone.
fn make(folder: &Path) -> io::Result<()> {
    let mut maker = DirBuilder::new();
    maker.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    maker.create(folder)
}

#[cfg(test)]
mod tests {
    use std::env::temp_dir;
    use std::fs;
    use std::process::id;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A data folder of one test, which is gone after it.
    struct Data(PathBuf);

    impl Data {
        fn new() -> Self {
            static LAST: AtomicU32 = AtomicU32::new(0);
            let number = LAST.fetch_add(1, Ordering::Relaxed);
            let folder = temp_dir().join(format!("eileen-mesh-folder-{}-{number}", id()));
            drop(fs::remove_dir_all(&folder));
            Self(folder)
        }

        fn folder(&self) -> Folder {
            Folder::of(&self.0).unwrap()
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    #[test]
    fn a_computer_stays_the_one_it_was_first() {
        let data = Data::new();
        assert!(data.folder().roster().unwrap().is_none(), "it has never used Mesh");
        assert!(!data.0.exists(), "a look makes nothing");
        let first = data.folder().hold().unwrap().roster().unwrap();
        let again = data.folder().hold().unwrap().roster().unwrap();
        let looked = data.folder().roster().unwrap().unwrap();
        for later in [again, looked] {
            assert_eq!(later.machine(), first.machine());
            assert_eq!(later.keys().public(), first.keys().public());
        }
        let other = Data::new();
        let other = other.folder().hold().unwrap().roster().unwrap();
        assert_ne!(other.machine(), first.machine());
        assert_ne!(other.keys().public(), first.keys().public());
    }

    #[test]
    fn one_program_at_a_time_holds_it_and_anybody_may_look() {
        let data = Data::new();
        let held = data.folder().hold().unwrap();
        let machine = held.roster().unwrap().machine().clone();
        assert_eq!(data.folder().hold().unwrap_err(), MeshError::Busy);
        assert_eq!(data.folder().roster().unwrap().unwrap().machine(), &machine);
        drop(held);
        drop(data.folder().hold().unwrap());
    }

    #[test]
    fn a_roster_that_does_not_read_is_never_replaced() {
        let data = Data::new();
        let held = data.folder().hold().unwrap();
        let path = held.folder().path().join(ROSTER);
        assert!(path.ends_with("mesh/roster.json"), "as the error calls it");
        let where_it_is = "The file is `mesh/roster.json` in Eileen's data folder. If you move it \
                           away, this computer begins anew, and every pairing has to be made again.";
        let large = vec![b' '; MAX_FILE_BYTES + 1];
        for (bytes, damaged) in [
            (&b""[..], true),
            (b"{\"format\":1", true),
            (&large, true),
            // Whoever updates Eileen can use it as it is.
            (b"{\"format\":2}", false),
        ] {
            fs::write(&path, bytes).unwrap();
            for why in [held.roster().unwrap_err(), data.folder().roster().unwrap_err()] {
                assert!(matches!(why, MeshError::Roster(_)));
                assert_eq!(why.to_string().ends_with(where_it_is), damaged, "{why}");
            }
            assert_eq!(fs::read(&path).unwrap(), bytes, "it is as it was");
        }
    }

    #[test]
    fn why_it_was_not_written_is_what_the_system_said() {
        let data = Data::new();
        let held = data.folder().hold().unwrap();
        // No system puts a file in the place of a folder.
        fs::create_dir_all(held.folder().path().join(ROSTER)).unwrap();
        let why = held.keep()(b"{}").unwrap_err();
        assert!(why.raw_os_error().is_some(), "{why:?}");
        assert_ne!(why.kind(), io::ErrorKind::Other);
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_look_into_it() {
        use std::os::unix::fs::PermissionsExt as _;

        let data = Data::new();
        let held = data.folder().hold().unwrap();
        drop(held.roster().unwrap());
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let folder = held.folder().path();
        assert_eq!((mode(folder), mode(&folder.join(ROSTER))), (0o700, 0o600));
        assert_eq!(mode(held.folder().session_file().parent().unwrap()), 0o700);
    }

    #[test]
    fn it_draws_as_many_random_bytes_as_there_is_room_for() {
        let mut drawn = [0; 2 * TOKEN_BYTES + 5];
        draw(&mut drawn).unwrap();
        // One in 2^64 is all zero where none was drawn.
        for some in drawn.chunks(8).filter(|some| some.len() == 8) {
            assert_ne!(some, [0; 8]);
        }
        assert_ne!(drawn.get(..TOKEN_BYTES), drawn.get(TOKEN_BYTES..2 * TOKEN_BYTES));
        assert_ne!(drawn.get(2 * TOKEN_BYTES..), Some(&[0; 5][..]));
    }

    #[test]
    fn a_data_folder_named_from_the_current_one_gets_its_whole_path() {
        let folder = Folder::of(Path::new("some/data")).unwrap();
        assert!(folder.path().is_absolute());
        assert!(folder.path().ends_with("some/data/mesh"));
        assert!(folder.session_file().ends_with("some/data/mesh/run/session.json"));
    }
}
