//! Thumbnails from the freedesktop thumbnail cache, for `RecentSources::thumbnail` (BUILD.md
//! section 3.4; docs/LINUX.md section 4): the Thumbnail Managing Standard, version 0.9.0
//! (<https://specifications.freedesktop.org/thumbnail-spec/latest/>), whose cache GNOME's Files,
//! GTK's file chooser and other apps fill under `$XDG_CACHE_HOME/thumbnails`.
//!
//! # Finding one
//!
//! Each of the standard's sizes is a folder whose thumbnails fit a square of its edge: `normal`
//! 128 pixels, `large` 256, `x-large` 512 and `xx-large` 1024. A thumbnail's name is the MD5 of
//! its file's URI as `GLib` writes it (the `md5` submodule, and the `recent` module's
//! `file_uri`), in lowercase hexadecimal, then `.png`. The smallest size whose edge reaches the
//! edge asked for is tried first, then the larger sizes, then the smaller ones from the largest
//! down, so the answer is the smallest valid thumbnail that reaches the edge, else the largest
//! there is. It is scaled down to fit that edge, keeping its shape, and never scaled up.
//!
//! # Which are valid
//!
//! A thumbnail is valid while its text (the `png` submodule) says it was made from the file as
//! the file is now: `Thumb::URI` is the file's URI and `Thumb::MTime`
//! its modification time in whole seconds or, for tumbler, seconds with six fractional digits.
//! Both are required. `Thumb::Size`, when there, must match its
//! size in bytes; each time a key appears it must agree. One that is stale, missing, not a file,
//! over 8 MiB, broken, or wider or taller than 1024 pixels is passed over for the next size, and
//! when no size holds a valid one there is none. A file the user cannot read, or that is gone,
//! has none either: the standard reads no thumbnail of a file its reader cannot read. The `fail`
//! folder, where a thumbnailer notes the files it could not thumbnail, is never read.
//!
//! Text in `zTXt`, or in a compressed `iTXt`, is not read. `GdkPixbuf` writes the keys in `tEXt`,
//! but Qt's PNG writer compresses any text of 40 characters or more (`qpnghandler.cpp`), which
//! nearly every `Thumb::URI` is, so a thumbnail written through Qt is none here, as it is for
//! `GLib`'s check, which reads `tEXt` alone.
//!
//! # Another app's file
//!
//! A thumbnail is opened without waiting, where a FIFO's open would wait for a writer, and what is
//! not a file is refused unread. The decoder is held to 1024 pixels a side and 32 MiB, so a file
//! whose header claims a bigger picture than that is refused before its image data is inflated,
//! and image data beyond what the header claims does not make the picture bigger.

mod md5;
pub(crate) mod png;

use std::fs::{self, File};
use std::io::{Cursor, Read as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use eileen_contracts::ids::Personal;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage};
use rustix::fs::Access;

use crate::open::OPEN_FLAGS;
use crate::recent::file_uri;
use crate::{FileError, Session};

/// What a thumbnail's errors and its deadline name.
pub(crate) const THUMBNAIL: &str = "a recent file's thumbnail";

/// The standard's sizes, smallest first: each one's folder, and the edge of the square its
/// thumbnails fit.
const SIZES: [(&str, u32); 4] =
    [("normal", 128), ("large", 256), ("x-large", 512), ("xx-large", 1024)];

/// The most of a thumbnail's file that is read: 8 MiB. The standard's largest thumbnail, 1024
/// pixels square in 8-bit RGBA, takes 4 MiB with no compression at all.
const MAX_FILE_BYTES: u64 = 8 << 20;

/// The widest and tallest picture decoded: the edge of the standard's largest size.
const MAX_EDGE: u32 = 1024;

/// The most memory the decoder may take: four times the 8 MiB of a picture [`MAX_EDGE`] square
/// with 16-bit samples.
const MAX_DECODE_BYTES: u64 = 32 << 20;

/// The user's thumbnail cache, the folder that holds the standard's size folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailCache {
    /// The folder, under the user's home folder.
    folder: Personal<PathBuf>,
}

impl ThumbnailCache {
    /// The cache in `folder`.
    #[must_use]
    pub fn at(folder: impl Into<PathBuf>) -> Self {
        Self { folder: Personal::new(folder.into()) }
    }

    /// The session's cache, `thumbnails` in its cache home ([`Session::cache_home`]):
    /// `$XDG_CACHE_HOME`, else `$HOME/.cache`. `None` when the session has no cache home.
    #[must_use]
    pub fn for_session(session: &Session) -> Option<Self> {
        session.cache_home.as_ref().map(|home| Self::at(home.join("thumbnails")))
    }

    /// The thumbnail of the file at `path`, at most `edge` pixels on its longer side, in 8-bit
    /// RGBA: the module's doc gives the rules. `None` when the cache holds no valid one.
    pub(crate) fn find(&self, path: &str, edge: u32) -> Result<Option<RgbaImage>, FileError> {
        let invalid = |detail: &str| FileError::Invalid { what: THUMBNAIL, detail: detail.into() };
        if edge == 0 {
            return Err(invalid("an edge of 0 pixels"));
        }
        let uri = file_uri(path).ok_or_else(|| invalid("not an absolute path"))?;
        let Some(original) = Original::of(path, uri) else {
            return Ok(None);
        };
        let name = format!("{}.png", md5::hex(original.uri.as_bytes()));
        for folder in order(edge) {
            let found = read(&self.folder.get().join(folder).join(&name))
                .filter(|file| original.made(file))
                .and_then(|file| decode(&file));
            if let Some(picture) = found {
                return Ok(Some(fit(picture, edge)));
            }
        }
        Ok(None)
    }
}

/// What a valid thumbnail's text says of the file it was made from.
struct Original {
    /// `Thumb::URI`.
    uri: String,
    /// `Thumb::MTime`, in decimal.
    mtime: String,
    /// Tumbler uses GIO's modification time in seconds and microseconds.
    tumbler_mtime: String,
    /// `Thumb::Size`, in decimal.
    size: String,
}

impl Original {
    /// The file at `path`, whose URI is `uri`, as it is now: `None` when the user cannot read it.
    fn of(path: &str, uri: String) -> Option<Self> {
        rustix::fs::access(path, Access::READ_OK).ok()?;
        let meta = fs::metadata(path).ok()?;
        let mtime = meta.mtime().to_string();
        let tumbler_mtime = format!("{mtime}.{:06}", meta.mtime_nsec() / 1_000);
        Some(Self { uri, mtime, tumbler_mtime, size: meta.size().to_string() })
    }

    /// Whether `file` is a PNG file whose text says it was made from this file as it is now:
    /// whole through `IEND`, its `Thumb::URI` and `Thumb::MTime` there and agreeing, and its
    /// `Thumb::Size` agreeing if there, each time any of them appears.
    fn made(&self, file: &[u8]) -> bool {
        let (mut uri, mut mtime) = (false, false);
        for text in png::texts(file) {
            let Ok(text) = text else {
                return false;
            };
            let said = match text.keyword {
                b"Thumb::URI" => {
                    uri = true;
                    &self.uri
                }
                b"Thumb::MTime" => {
                    mtime = true;
                    if text.text == self.tumbler_mtime.as_bytes() {
                        continue;
                    }
                    &self.mtime
                }
                b"Thumb::Size" => &self.size,
                _ => continue,
            };
            if text.text != said.as_bytes() {
                return false;
            }
        }
        uri && mtime
    }
}

/// The size folders in the order they are tried for an edge of `edge` pixels: the smallest that
/// reaches it, then the larger ones, then the smaller ones from the largest down.
fn order(edge: u32) -> impl Iterator<Item = &'static str> {
    let reaching = SIZES.iter().filter(move |(_, side)| *side >= edge);
    let smaller = SIZES.iter().rev().filter(move |(_, side)| *side < edge);
    reaching.chain(smaller).map(|(folder, _)| *folder)
}

/// The file at `path`, opened without waiting: `None` when it is missing or cannot be read, is
/// not a file, or holds more than [`MAX_FILE_BYTES`], of which one byte more is read.
fn read(path: &Path) -> Option<Vec<u8>> {
    let file = File::options().read(true).custom_flags(OPEN_FLAGS).open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    // A file that grew since is cut one byte past the limit, and refused.
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    u64::try_from(bytes.len()).is_ok_and(|read| read <= MAX_FILE_BYTES).then_some(bytes)
}

/// `file`'s picture, decoded as PNG within [`MAX_EDGE`] and [`MAX_DECODE_BYTES`]: `None` when
/// it is broken or bigger.
fn decode(file: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::with_format(Cursor::new(file), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    reader.decode().ok()
}

/// `picture` in 8-bit RGBA, scaled down to fit a square of `edge` pixels, keeping its shape,
/// when it does not fit already.
fn fit(picture: DynamicImage, edge: u32) -> RgbaImage {
    if picture.width().max(picture.height()) <= edge {
        return picture.into_rgba8();
    }
    picture.resize(edge, edge, FilterType::Triangle).into_rgba8()
}

#[cfg(test)]
mod tests;
