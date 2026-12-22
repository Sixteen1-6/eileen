//! What the tests of setup share: a folder of their own, and an entry for made-up bytes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use eileen_contracts::machine::ModelRole;
use eileen_contracts::speech::LanguageSupport;
use sha2::{Digest as _, Sha256};

use crate::models::{Model, Residency, hex};

/// A new folder for one test's models, deleted with it.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new(test: &str) -> Self {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("eileen-setup-{}-{made}-{test}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    pub(super) fn write(&self, file: &str, bytes: &[u8]) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    pub(super) fn read(&self, file: &str) -> Vec<u8> {
        fs::read(self.0.join(file)).unwrap()
    }

    /// Every file under it, with forward slashes, in order.
    pub(super) fn files(&self) -> Vec<String> {
        fn walk(folder: &Path, from: &Path, found: &mut Vec<String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, from, found);
                } else {
                    let file = path.strip_prefix(from).unwrap().to_str().unwrap();
                    found.push(file.replace('\\', "/"));
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.0, &self.0, &mut found);
        found.sort();
        found
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// An entry for a model whose file holds `bytes`.
pub(super) fn entry(bytes: &[u8]) -> Model {
    Model {
        role: ModelRole::Vad,
        file: "test/file.onnx".to_owned(),
        url: "https://models.example/file.onnx".to_owned(),
        redirects: Vec::new(),
        size: bytes.len() as u64,
        sha256: hex(&Sha256::digest(bytes)),
        license: "MIT".to_owned(),
        terms: None,
        languages: LanguageSupport::Any,
        residency: Residency::Always,
    }
}
