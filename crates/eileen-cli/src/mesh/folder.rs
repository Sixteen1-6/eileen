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
use std::io::{self, Read as _};
use std::path::{Path, PathBuf, absolute};

use eileen_mesh::link::KEY_BYTES;
use eileen_mesh::roster::{MAX_FILE_BYTES, Roster, RosterError};
use eileen_mesh::serve::Keep;
use eileen_runtime::cli::data_dir;
use eileen_runtime::sessions::{OsRandom, TOKEN_BYTES, TokenSource as _};
use eileen_supervisor::ipc::write_user_only;

use super::MeshError;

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
        let whole = absolute(eileens).map_err(file("find Eileen's data folder"))?;
        Ok(Self(whole.join(FOLDER)))
    }

    /// Its path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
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
        let file = match File::open(self.0.join(ROSTER)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(unread(error)),
        };
        // One byte more than there may be, so that a longer one is refused and not cut.
        let most = u64::try_from(MAX_FILE_BYTES).unwrap_or(u64::MAX).saturating_add(1);
        let mut bytes = Vec::new();
        file.take(most).read_to_end(&mut bytes).map_err(unread)?;
        Ok(Some(Roster::read(&bytes)?))
    }

    /// Holds the folder until the [`Held`] is dropped, and makes it first where there is none.
    ///
    /// # Errors
    ///
    /// [`MeshError::Busy`] when another program holds it.
    pub fn hold(self) -> Result<Held, MeshError> {
        make(&self.0.join(RUNS)).map_err(file("make its Mesh folder"))?;
        let lock = self.0.join(LOCK);
        let lock = OpenOptions::new().create(true).write(true).truncate(false).open(lock);
        let lock = lock.map_err(file("open its Mesh folder's lock"))?;
        match lock.try_lock() {
            Ok(()) => Ok(Held { folder: self, _lock: lock }),
            Err(TryLockError::WouldBlock) => Err(MeshError::Busy),
            Err(TryLockError::Error(error)) => Err(file("lock its Mesh folder")(error)),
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
        draw(&mut machine).and_then(|()| draw(&mut secret)).map_err(file("draw a key"))?;
        let roster = Roster::new(machine, secret).map_err(|_| RosterError::Damaged("no key"))?;
        self.keep()(&roster.write()).map_err(file("write its Mesh file"))?;
        Ok(roster)
    }

    /// Stores the bytes of a roster, where only this user can read them.
    #[must_use]
    pub fn keep(&self) -> Keep {
        let path = self.folder.0.join(ROSTER);
        Box::new(move |bytes| write_user_only(&path, bytes).map_err(io::Error::other))
    }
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

fn unread(error: io::Error) -> MeshError {
    file("read its Mesh file")(error)
}

/// What could not be done with a file, without its path, which can name the person.
fn file(doing: &'static str) -> impl Fn(io::Error) -> MeshError {
    move |error| MeshError::File { doing, why: error.kind() }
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
        let large = vec![b' '; MAX_FILE_BYTES + 1];
        for bytes in [&b""[..], b"{\"format\":1", b"{\"format\":2}", &large] {
            fs::write(&path, bytes).unwrap();
            assert!(matches!(held.roster(), Err(MeshError::Roster(_))));
            assert!(matches!(data.folder().roster(), Err(MeshError::Roster(_))));
            assert_eq!(fs::read(&path).unwrap(), bytes, "it is as it was");
        }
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
