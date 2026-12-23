//! The model list of BUILD.md section 4.2 (`models.toml`), and the check every model file passes
//! before an engine sees it.
//!
//! A checked model is handed over as the bytes that were hashed ([`Model::read`]), so a file changed
//! after the check is never what runs. ONNX Runtime copies those bytes while it loads them, which
//! suits the small models. One of hundreds of megabytes would be in memory twice, so its file is
//! hashed as a stream and handed over as a path ([`Model::check`]); [`CheckedFile`] says what that
//! leaves open.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read as _, Write};
use std::path::{Path, PathBuf};

use eileen_contracts::machine::ModelRole;
use eileen_contracts::speech::LanguageSupport;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

const LIST: &str = include_str!("../models.toml");

/// The voice activity model's name in the list.
pub(crate) const SILERO_VAD: &str = "silero-vad";

/// The end-of-turn model's name in the list.
pub(crate) const SMART_TURN: &str = "smart-turn";

/// One model of the list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Model {
    pub(crate) role: ModelRole,
    /// Its path under the `models` folder, with forward slashes.
    pub(crate) file: String,
    pub(crate) url: String,
    /// The hosts, besides the URL's own, that the URL may send a download on to.
    #[serde(default)]
    pub(crate) redirects: Vec<String>,
    /// Bytes.
    pub(crate) size: u64,
    /// Lower-case hex.
    pub(crate) sha256: String,
    pub(crate) license: String,
    /// Where the license can be read, when it asks for the user's acceptance.
    #[serde(default)]
    pub(crate) terms: Option<String>,
    pub(crate) languages: LanguageSupport,
    pub(crate) residency: Residency,
}

/// When a model is in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Residency {
    /// From the process's start to its end.
    Always,
}

/// A model file's bytes, once their number and hash were the listed ones. Only [`Model::read`]
/// makes one, so an engine that takes this never runs a file nobody checked.
#[derive(Debug)]
pub(crate) struct Checked(Vec<u8>);

impl Checked {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// A model file whose bytes, read once from the disk, had the listed number and hash, for an engine
/// that opens it by its path. Only [`Model::check`] makes one. The file stays open for as long as
/// this lives, so keep it until the engine has read the file.
///
/// # What this leaves open
///
/// The engine reads the file a second time, and nothing hashes what it reads then. On Windows no
/// program can write, replace or delete the file while this holds it open. On macOS and Linux a
/// program that runs as the same user could, in the moment between the two. It was judged the
/// smaller harm next to holding the recognizer's 653 MB twice: such a program can change Eileen's
/// data already, and a download that went wrong, or a disk, is caught all the same.
#[derive(Debug)]
pub(crate) struct CheckedFile {
    path: PathBuf,
    _open: File,
}

impl CheckedFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// Why a model cannot be used.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ModelError {
    #[error("the model list does not read: {0}")]
    List(#[from] toml::de::Error),
    #[error("the model list has no `{0}`")]
    Unlisted(String),
    #[error("the model file {path} could not be read: {source}")]
    Unreadable { path: PathBuf, source: io::Error },
    #[error("the model file {path} is not the {size} bytes listed")]
    WrongSize { path: PathBuf, size: u64 },
    #[error("the model file {path} does not have the SHA-256 listed")]
    WrongHash { path: PathBuf },
}

/// The list built into this binary, by name.
pub(crate) fn list() -> Result<BTreeMap<String, Model>, ModelError> {
    Ok(toml::from_str(LIST)?)
}

/// The model `name` of the list.
pub(crate) fn listed(name: &str) -> Result<Model, ModelError> {
    list()?.remove(name).ok_or_else(|| ModelError::Unlisted(name.to_owned()))
}

impl Model {
    /// Reads the model's file under `models`, the data folder's model folder, and returns its
    /// bytes once their number and hash are the listed ones. At most one byte more than the
    /// listed size is read, however large the file is.
    pub(crate) fn read(&self, models: &Path) -> Result<Checked, ModelError> {
        let path = models.join(&self.file);
        let mut bytes = Vec::new();
        let read = File::open(&path)
            .and_then(|file| file.take(self.size.saturating_add(1)).read_to_end(&mut bytes));
        match read {
            Ok(read) if u64::try_from(read) == Ok(self.size) => {}
            Ok(_) => return Err(ModelError::WrongSize { path, size: self.size }),
            Err(source) => return Err(ModelError::Unreadable { path, source }),
        }
        if hex(&Sha256::digest(&bytes)) == self.sha256 {
            Ok(Checked(bytes))
        } else {
            Err(ModelError::WrongHash { path })
        }
    }

    /// [`Model::read`] without keeping the bytes: hashes the model's file a piece at a time and
    /// returns its path once their number and hash are the listed ones.
    pub(crate) fn check(&self, models: &Path) -> Result<CheckedFile, ModelError> {
        let path = models.join(&self.file);
        let mut seen = Hashed(Sha256::new());
        let hashed = open_to_read(&path).and_then(|file| {
            let read = io::copy(&mut (&file).take(self.size.saturating_add(1)), &mut seen)?;
            Ok((file, read))
        });
        match hashed {
            Err(source) => Err(ModelError::Unreadable { path, source }),
            Ok((_, read)) if read != self.size => {
                Err(ModelError::WrongSize { path, size: self.size })
            }
            Ok(_) if hex(&seen.0.finalize()) != self.sha256 => Err(ModelError::WrongHash { path }),
            Ok((file, _)) => Ok(CheckedFile { path, _open: file }),
        }
    }
}

/// Opens a file that, on Windows, no other program can change until it is closed.
fn open_to_read(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        /// `FILE_SHARE_READ` alone: others may read the file, and not write or delete it.
        const SHARE_READ: u32 = 1;
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, SHARE_READ);
    }
    options.open(path)
}

/// Hashes what is written to it.
struct Hashed(Sha256);

impl Write for Hashed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Model {
    /// Checks the model's file under `models` as [`Self::read`] does, hashed as it streams and
    /// never held whole, for a runtime that opens its own files, and returns its path. A program
    /// of the same user could change the file between this check and the open; holding a model
    /// of tens of megabytes twice was judged worse (the engines' design, "Risks").
    pub(crate) fn check_file(&self, models: &Path) -> Result<PathBuf, ModelError> {
        let path = models.join(&self.file);
        let mut hash = Hashing(Sha256::new());
        let read = File::open(&path)
            .and_then(|file| io::copy(&mut file.take(self.size.saturating_add(1)), &mut hash));
        match read {
            Ok(read) if read == self.size => {}
            Ok(_) => return Err(ModelError::WrongSize { path, size: self.size }),
            Err(source) => return Err(ModelError::Unreadable { path, source }),
        }
        if hex(&hash.0.finalize()) == self.sha256 {
            Ok(path)
        } else {
            Err(ModelError::WrongHash { path })
        }
    }
}

/// A hash that bytes are copied into (`sha2` 0.11 has no `io::Write` of its own).
struct Hashing(Sha256);

impl io::Write for Hashing {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let digits = bytes.iter().flat_map(|byte| [byte >> 4, byte & 0xf]);
    digits.filter_map(|digit| char::from_digit(digit.into(), 16)).collect()
}

#[cfg(test)]
pub(crate) mod tests;
