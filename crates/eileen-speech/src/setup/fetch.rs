//! Fetching one model: into a partial file beside its place, hashed as it is written, and renamed
//! into place only when its size and SHA-256 are the listed ones.
//!
//! The partial file outlives a cut connection and a stopped run, and the next try asks only for
//! the rest. Its bytes are hashed again from the disk first, and when the whole then has another
//! hash, the file is fetched once more from its first byte before the server is blamed. File
//! calls block the thread, which has nothing else to do.

use std::fs::{self, File, TryLockError};
use std::io::{self, Read as _, Seek as _, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_stdx::num;
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::time::{sleep, timeout};

use crate::models::{Model, hex};

/// The most read and written at once.
const PIECE: usize = 64 * 1024;
/// How often a server may send a download on to another address.
const REDIRECTS: u32 = 3;
/// The longest address taken from a redirect; GitHub's signed ones are under 1 KiB.
const MAX_URL: usize = 8 * 1024;
/// Tries in a row that bring less than [`PROGRESS`], before a model is given up.
const TRIES: u32 = 5;
/// What a try has to bring for the count of tries to start again.
const PROGRESS: u64 = 1024 * 1024;
/// The slowest a whole try may be, in bytes a second. Each piece in time is not enough: a server
/// could send one byte a piece for years.
const SLOWEST: u64 = 16 * 1024;

/// How the bytes get here. The product's one is `curl`, the OS's own.
pub(crate) trait Transport {
    /// What every address must start with.
    fn scheme(&self) -> &'static str {
        "https://"
    }

    /// Asks `url` for the file from its byte `from` on, and follows no redirect. Dropping the
    /// future or the answer ends the connection.
    async fn get(&self, url: &str, from: u64) -> Result<Answer, NoAnswer>;
}

/// A server's answer.
pub(crate) struct Answer {
    pub(crate) head: Head,
    pub(crate) body: Box<dyn AsyncRead + Send + Unpin>,
}

/// What is used of an answer's head.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Head {
    pub(crate) status: u16,
    /// The body's length in bytes.
    pub(crate) length: Option<u64>,
    /// Of a part of the file: its first byte, and the whole file's length.
    pub(crate) range: Option<(u64, u64)>,
    pub(crate) location: Option<String>,
}

/// No answer came.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NoAnswer {
    pub(crate) why: String,
    /// Whether asking again can help.
    pub(crate) passes: bool,
}

/// Why a model was not fetched. What a server or `curl` said is shown escaped.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FetchError {
    #[error("another setup is fetching models into this folder: let it finish, then run it again")]
    Busy,
    #[error("{path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("no answer: {}", .0.why.escape_debug())]
    NoAnswer(NoAnswer),
    #[error("the server sent the download on to \"{}\", which the model list does not allow", .0.escape_debug())]
    NotAllowed(String),
    #[error("the server sent the download on more than {REDIRECTS} times")]
    Redirects,
    #[error("the server answered with status {0}")]
    Status(u16),
    #[error("the server sent another part of the file than the one asked for")]
    Range,
    #[error("the server has {0} bytes to send, not the {1} that are missing")]
    WrongSize(u64, u64),
    #[error("the server sent more than the {0} bytes listed")]
    TooLong(u64),
    #[error("the connection was cut after {0} of {1} bytes")]
    Cut(u64, u64),
    #[error("the server went silent")]
    Stalled,
    #[error("the download was too slow to ever end")]
    Slow,
    #[error("the file does not have the SHA-256 listed, so it was deleted")]
    WrongHash,
}

/// How a model came to be in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fetched {
    Now,
    Already,
}

/// How long each wait on the network may last.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Waits {
    /// For an answer's head, from the start of the connection.
    pub(crate) answer: Duration,
    /// For the next piece of the file.
    pub(crate) piece: Duration,
    /// Between two tries, times the tries so far.
    pub(crate) pause: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(30),
            piece: Duration::from_secs(30),
            pause: Duration::from_secs(1),
        }
    }
}

/// Fetches models into one folder.
pub(crate) struct Fetcher<T> {
    pub(crate) transport: T,
    /// The data folder's `models` folder.
    pub(crate) models: PathBuf,
    pub(crate) waits: Waits,
}

/// The right to write in the models folder, which one process holds at a time.
pub(crate) struct Held {
    _lock: File,
}

impl<T: Transport> Fetcher<T> {
    /// Makes the models folder and takes the right to write in it.
    pub(crate) fn hold(&self) -> Result<Held, FetchError> {
        let path = self.models.join(".setup.lock");
        let open = || {
            fs::create_dir_all(&self.models)?;
            File::options().write(true).create(true).truncate(false).open(&path)
        };
        let lock = open().map_err(at(&path))?;
        match lock.try_lock() {
            Ok(()) => Ok(Held { _lock: lock }),
            Err(TryLockError::WouldBlock) => Err(FetchError::Busy),
            Err(TryLockError::Error(source)) => Err(at(&path)(source)),
        }
    }

    /// Whether the model's file is in its place with the size and hash listed.
    pub(crate) fn in_place(&self, model: &Model) -> Result<bool, FetchError> {
        let path = self.models.join(&model.file);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(at(&path)(error)),
        };
        let seen = Seen::read(&mut file, model.size).map_err(at(&path))?;
        Ok(seen.len == model.size && seen.sha256() == model.sha256)
    }

    /// Puts the model's file in its place, unless the right one is there. `progress` hears how
    /// many of its bytes are on the disk.
    pub(crate) async fn fetch(
        &self,
        _held: &Held,
        model: &Model,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Fetched, FetchError> {
        if self.in_place(model)? {
            return Ok(Fetched::Already);
        }
        let mut part = self.part(model)?;
        match self.fill(model, &mut part, progress).await {
            Ok(()) => part.rename(&self.models.join(&model.file)).map(|()| Fetched::Now),
            Err(error) => {
                part.leave();
                Err(error)
            }
        }
    }

    /// The model's partial file, with what an earlier run left in it.
    fn part(&self, model: &Model) -> Result<Part, FetchError> {
        let place = self.models.join(&model.file);
        if let Some(folder) = place.parent() {
            fs::create_dir_all(folder).map_err(at(folder))?;
        }
        let mut path = place.into_os_string();
        path.push(".part");
        Part::open(path.into(), model.size)
    }

    /// Asks until the partial file is the whole model, or until asking again is no use.
    async fn fill(
        &self,
        model: &Model,
        part: &mut Part,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), FetchError> {
        let mut tries = 0;
        loop {
            if part.len() == model.size {
                if part.sha256() == model.sha256 {
                    return Ok(());
                }
                let from_an_earlier_run = part.earlier;
                part.empty()?;
                if !from_an_earlier_run {
                    return Err(FetchError::WrongHash);
                }
            }
            let before = part.len();
            let Err(error) = self.one_try(model, part, progress).await else { continue };
            if !error.passes() {
                return Err(error);
            }
            if part.len() >= before.saturating_add(PROGRESS) {
                tries = 0;
            }
            tries += 1;
            if tries >= TRIES {
                return Err(error);
            }
            sleep(self.waits.pause * tries).await;
        }
    }

    /// One connection, and those it is sent on to, in the time a whole try may take.
    async fn one_try(
        &self,
        model: &Model,
        part: &mut Part,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), FetchError> {
        let whole = self.whole(model.size.saturating_sub(part.len()));
        timeout(whole, self.ask(model, part, progress)).await.unwrap_or(Err(FetchError::Slow))
    }

    /// The most a try for `left` bytes may take.
    fn whole(&self, left: u64) -> Duration {
        self.waits.answer * (REDIRECTS + 1) + Duration::from_secs(left / SLOWEST)
    }

    /// Asks for what is missing, and writes it once the answer is one that fits.
    async fn ask(
        &self,
        model: &Model,
        part: &mut Part,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), FetchError> {
        let mut url = model.url.clone();
        for _ in 0..=REDIRECTS {
            self.allowed(model, &url)?;
            let answer = timeout(self.waits.answer, self.transport.get(&url, part.len()));
            let Answer { head, body } =
                answer.await.map_err(|_| FetchError::Stalled)?.map_err(FetchError::NoAnswer)?;
            let from = match head.status {
                200 => 0,
                206 if head.range == Some((part.len(), model.size)) => part.len(),
                206 | 416 => {
                    part.empty()?;
                    return Err(FetchError::Range);
                }
                301 | 302 | 303 | 307 | 308 => {
                    url = head.location.unwrap_or_default();
                    continue;
                }
                status => return Err(FetchError::Status(status)),
            };
            let missing = model.size - from;
            if let Some(length) = head.length.filter(|length| *length != missing) {
                return Err(FetchError::WrongSize(length, missing));
            }
            if from == 0 {
                part.empty()?;
            }
            return self.write(model, body, part, progress).await;
        }
        Err(FetchError::Redirects)
    }

    /// Whether `url` is one the model may come from: the right scheme, and as its host, written
    /// exactly so, the listed URL's or one of `redirects`. A user name, a port or a backslash
    /// before the host makes it another one.
    fn allowed(&self, model: &Model, url: &str) -> Result<(), FetchError> {
        let host = |url: &'_ str| {
            let rest = url.strip_prefix(self.transport.scheme())?;
            rest.split(['/', '?', '#']).next().map(str::to_owned)
        };
        let plain = url.len() <= MAX_URL && url.bytes().all(|byte| byte.is_ascii_graphic());
        match host(url).filter(|_| plain) {
            Some(to) if host(&model.url).as_ref() == Some(&to) || model.redirects.contains(&to) => {
                Ok(())
            }
            Some(_) | None => Err(FetchError::NotAllowed(url.chars().take(100).collect())),
        }
    }

    /// Writes the body to the partial file until it ends.
    async fn write(
        &self,
        model: &Model,
        mut body: Box<dyn AsyncRead + Send + Unpin>,
        part: &mut Part,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), FetchError> {
        let mut buffer = vec![0; PIECE];
        loop {
            let read = timeout(self.waits.piece, body.read(&mut buffer)).await;
            // An error of the pipe is the end of the answer too, and the count says if it is whole.
            let read = read.map_err(|_| FetchError::Stalled)?.unwrap_or(0);
            let piece = buffer.get(..read).unwrap_or_default();
            let len = part.len().saturating_add(num::saturating_u64_from_usize(read));
            if piece.is_empty() {
                let whole = len == model.size;
                return if whole { Ok(()) } else { Err(FetchError::Cut(len, model.size)) };
            }
            if len > model.size {
                part.empty()?;
                return Err(FetchError::TooLong(model.size));
            }
            part.add(piece)?;
            progress(len);
        }
    }
}

impl FetchError {
    /// Whether asking again can help.
    const fn passes(&self) -> bool {
        match self {
            Self::NoAnswer(no) => no.passes,
            Self::Status(status) => matches!(status, 408 | 429 | 500..=599),
            Self::Range | Self::Cut(..) | Self::Stalled | Self::Slow => true,
            Self::Busy
            | Self::File { .. }
            | Self::NotAllowed(_)
            | Self::Redirects
            | Self::WrongSize(..)
            | Self::TooLong(_)
            | Self::WrongHash => false,
        }
    }
}

/// Names the file an error is about.
fn at(path: &Path) -> impl Fn(io::Error) -> FetchError {
    move |source| FetchError::File { path: path.to_owned(), source }
}

/// The hash and the number of the bytes written to it.
#[derive(Default)]
struct Seen {
    hash: Sha256,
    len: u64,
}

impl Seen {
    /// Of a file, read from where it stands to its end, or to one byte over `most`.
    fn read(file: &mut File, most: u64) -> io::Result<Self> {
        let mut seen = Self::default();
        io::copy(&mut file.take(most.saturating_add(1)), &mut seen)?;
        Ok(seen)
    }

    fn sha256(&self) -> String {
        hex(&self.hash.clone().finalize())
    }
}

impl Write for Seen {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.hash.update(buf);
        self.len = self.len.saturating_add(num::saturating_u64_from_usize(buf.len()));
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A model's file while it is not whole and checked, open at its end.
struct Part {
    path: PathBuf,
    file: File,
    seen: Seen,
    /// Whether its first bytes were there when this run began.
    earlier: bool,
}

impl Part {
    /// Opens or makes the file, and hashes what is in it. One over `most` bytes is emptied.
    fn open(path: PathBuf, most: u64) -> Result<Self, FetchError> {
        let mut options = File::options();
        let options = options.read(true).write(true).create(true).truncate(false);
        let mut file = options.open(&path).map_err(at(&path))?;
        let seen = Seen::read(&mut file, most).map_err(at(&path))?;
        let mut part = Self { path, file, earlier: seen.len > 0, seen };
        if part.len() > most {
            part.empty()?;
        }
        Ok(part)
    }

    const fn len(&self) -> u64 {
        self.seen.len
    }

    fn sha256(&self) -> String {
        self.seen.sha256()
    }

    fn add(&mut self, bytes: &[u8]) -> Result<(), FetchError> {
        self.file.write_all(bytes).and_then(|()| self.seen.write_all(bytes)).map_err(at(&self.path))
    }

    fn empty(&mut self) -> Result<(), FetchError> {
        self.file.set_len(0).and_then(|()| self.file.rewind()).map_err(at(&self.path))?;
        self.seen = Seen::default();
        self.earlier = false;
        Ok(())
    }

    /// Moves the file, whole on the disk, to its place, over what is there.
    fn rename(self, place: &Path) -> Result<(), FetchError> {
        let Self { path, file, .. } = self;
        file.sync_all().map_err(at(&path))?;
        drop(file);
        fs::rename(&path, place).map_err(at(place))
    }

    /// Leaves the file for the next run, unless it is empty.
    fn leave(self) {
        let Self { path, file, seen, .. } = self;
        drop(file);
        if seen.len == 0 {
            // An empty file left behind does no harm.
            drop(fs::remove_file(path));
        }
    }
}

#[cfg(test)]
mod tests;
