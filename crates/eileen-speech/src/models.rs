//! The model list of BUILD.md section 4.2 (`models.toml`), and the check every model file passes
//! before an engine sees it.
//!
//! A checked model is handed over as the bytes that were hashed, so a file changed after the
//! check is never what runs. That suits the small ONNX models; a recognizer of hundreds of
//! megabytes, whose library opens its own files, needs a check of its own.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read as _};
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
