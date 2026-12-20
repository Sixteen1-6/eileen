//! [`ThumbnailCache::find`] over caches in scratch home folders, each thumbnail written as the
//! standard says: `image`'s PNG encoder makes the picture, and its text goes in `tEXt` chunks
//! after the header, where `GdkPixbuf`'s writer puts it. Each size's thumbnail has a colour of its
//! own, so a test sees which one was found.

use std::fs::{self, File, Permissions};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use eileen_contracts::ids::{Personal, WallTime};
use eileen_platform::{self as platform, PlatformError, RecentSources as _};
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder as _, RgbaImage};
use rustix::fs::{CWD, Mode, mkfifoat};

use super::png::crc32;
use super::{ThumbnailCache, md5, order};
use crate::recent::file_uri;
use crate::{FileError, LinuxRecent, RecentlyUsed};

/// When the document was last modified, in seconds since 1970.
const MTIME: u64 = 1_766_000_000;

/// What the document holds.
const DOCUMENT: &str = "a photo of the beach";

/// The standard's sizes, each with its edge and the colour of the tests' thumbnails in it.
const SIZES: [(&str, u32, [u8; 4]); 4] = [
    ("normal", 128, [255, 0, 0, 255]),
    ("large", 256, [0, 255, 0, 255]),
    ("x-large", 512, [0, 0, 255, 255]),
    ("xx-large", 1024, [255, 255, 255, 128]),
];

/// A scratch home folder holding one document and a thumbnail cache, removed when it drops, a
/// failed test included.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("eileen-thumbs-{}-{n}", std::process::id()));
        let _ignored = fs::remove_dir_all(&dir);
        let home = Self(dir);
        fs::create_dir_all(home.0.join("Pictures")).unwrap();
        fs::write(home.document(), DOCUMENT).unwrap();
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(MTIME);
        File::options().write(true).open(home.document()).unwrap().set_modified(modified).unwrap();
        home
    }

    /// The document, whose name its URI escapes.
    fn document(&self) -> String {
        self.0.join("Pictures/beach #1.jpg").into_os_string().into_string().unwrap()
    }

    /// The cache.
    fn cache(&self) -> ThumbnailCache {
        ThumbnailCache::at(self.0.join(".cache/thumbnails"))
    }

    /// Where the document's thumbnail goes in the cache's `folder`, which is made.
    fn slot(&self, folder: &str) -> PathBuf {
        let folder = self.0.join(".cache/thumbnails").join(folder);
        fs::create_dir_all(&folder).unwrap();
        let uri = file_uri(&self.document()).unwrap();
        folder.join(format!("{}.png", md5::hex(uri.as_bytes())))
    }

    /// Writes `file` as the document's thumbnail in `folder`.
    fn put(&self, folder: &str, file: &[u8]) {
        fs::write(self.slot(folder), file).unwrap();
    }

    /// Writes a valid thumbnail of the document in each of `folders`, half as tall as its
    /// size's edge, in its size's colour.
    fn put_valid(&self, folders: &[&str]) {
        for &(folder, edge, colour) in SIZES.iter().filter(|(folder, ..)| folders.contains(folder))
        {
            self.put(folder, &thumbnail(edge, edge / 2, colour, &self.text()));
        }
    }

    /// The text of a thumbnail made from the document as it is.
    fn text(&self) -> Vec<(&'static str, String)> {
        vec![
            ("Thumb::URI", file_uri(&self.document()).unwrap()),
            ("Thumb::MTime", MTIME.to_string()),
            ("Thumb::Size", DOCUMENT.len().to_string()),
            ("Software", "GNOME::ThumbnailFactory".to_owned()),
        ]
    }

    /// [`Self::text`] with `key`'s value replaced by `value`, or removed when it is `None`.
    fn text_with(&self, key: &'static str, value: Option<&str>) -> Vec<(&'static str, String)> {
        let mut text = self.text();
        text.retain(|(name, _)| *name != key);
        text.extend(value.map(|value| (key, value.to_owned())));
        text
    }

    /// The thumbnail found for the document at `edge`, as its size and first pixel.
    fn found(&self, edge: u32) -> Option<((u32, u32), [u8; 4])> {
        let found = self.cache().find(&self.document(), edge).unwrap();
        found.map(|image| (image.dimensions(), image.get_pixel(0, 0).0))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

/// A chunk of `kind` holding `data`, with its CRC.
fn chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    chunk.extend_from_slice(&kind);
    chunk.extend_from_slice(data);
    chunk.extend_from_slice(&crc32(kind, data).to_be_bytes());
    chunk
}

/// The `tEXt` chunks of `text`.
fn texts(text: &[(&str, String)]) -> Vec<u8> {
    text.iter()
        .flat_map(|(key, value)| chunk(*b"tEXt", format!("{key}\0{value}").as_bytes()))
        .collect()
}

/// `png` with `chunks` after its header, the signature's 8 bytes and the `IHDR` chunk's 25.
fn after_header(mut png: Vec<u8>, chunks: &[u8]) -> Vec<u8> {
    png.splice(33..33, chunks.iter().copied());
    png
}

/// A `width` by `height` PNG of one `colour`, as `image`'s encoder writes it.
fn picture(width: u32, height: u32, colour: [u8; 4]) -> Vec<u8> {
    let pixels = usize::try_from(width * height).unwrap();
    let rgba: Vec<u8> = colour.iter().copied().cycle().take(pixels * 4).collect();
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(&rgba, width, height, ExtendedColorType::Rgba8).unwrap();
    png
}

/// [`picture`] with `text` in `tEXt` chunks after its header.
fn thumbnail(width: u32, height: u32, colour: [u8; 4], text: &[(&str, String)]) -> Vec<u8> {
    after_header(picture(width, height, colour), &texts(text))
}

/// The offset of the first chunk of `kind` in `png`.
fn offset(png: &[u8], kind: [u8; 4]) -> usize {
    png.windows(4).position(|window| window == kind).unwrap() - 4
}

#[test]
fn the_smallest_size_that_reaches_the_edge_comes_first_then_the_largest() {
    let all = ["normal", "large", "x-large", "xx-large"];
    let tried = |edge| order(edge).collect::<Vec<_>>();
    assert_eq!(tried(1), all, "every size reaches a pixel");
    assert_eq!(tried(128), all, "normal reaches its own edge");
    assert_eq!(tried(129), ["large", "x-large", "xx-large", "normal"], "one past it");
    assert_eq!(tried(600), ["xx-large", "x-large", "large", "normal"], "only the largest");
    assert_eq!(tried(u32::MAX), ["xx-large", "x-large", "large", "normal"], "none reaches it");
}

#[test]
fn each_size_serves_its_valid_thumbnail() {
    for (folder, edge, colour) in SIZES {
        let home = Home::new();
        home.put_valid(&[folder]);
        assert_eq!(home.found(edge), Some(((edge, edge / 2), colour)), "{folder}, at its edge");
        assert_eq!(home.found(1), Some(((1, 1), colour)), "{folder}, scaled to a pixel");
    }
}

#[test]
fn the_smallest_size_that_reaches_the_edge_is_scaled_to_it() {
    let home = Home::new();
    home.put_valid(&["normal", "large", "x-large", "xx-large"]);
    let [red, green, blue, white] = SIZES.map(|(.., colour)| colour);
    assert_eq!(home.found(100), Some(((100, 50), red)), "normal, scaled down");
    assert_eq!(home.found(128), Some(((128, 64), red)), "normal, as it is");
    assert_eq!(home.found(129), Some(((129, 65), green)), "large: normal falls short");
    assert_eq!(home.found(300), Some(((300, 150), blue)), "x-large");
    assert_eq!(home.found(600), Some(((600, 300), white)), "xx-large");
    assert_eq!(home.found(4000), Some(((1024, 512), white)), "the largest, never scaled up");
}

#[test]
fn without_one_that_reaches_the_edge_the_largest_is_taken() {
    let home = Home::new();
    home.put_valid(&["normal", "large"]);
    let green = SIZES[1].2;
    assert_eq!(home.found(600), Some(((256, 128), green)), "large, as it is");
    let thin = Home::new();
    thin.put("xx-large", &thumbnail(1024, 1, SIZES[3].2, &thin.text()));
    assert_eq!(thin.found(100), Some(((100, 1), SIZES[3].2)), "a line keeps its pixel");
}

#[test]
fn a_stale_thumbnail_at_each_size_is_none() {
    let mtime = MTIME.to_string();
    for (folder, edge, colour) in SIZES {
        let home = Home::new();
        let other = file_uri("/home/sam/Pictures/another.jpg").unwrap();
        let stale = [
            home.text_with("Thumb::MTime", Some(&(MTIME + 1).to_string())),
            home.text_with("Thumb::MTime", Some(&format!("0{mtime}"))),
            home.text_with("Thumb::MTime", None),
            home.text_with("Thumb::URI", Some(&other)),
            home.text_with("Thumb::URI", None),
            home.text_with("Thumb::Size", Some("21")),
            [home.text(), home.text_with("Thumb::URI", Some(&other))].concat(),
        ];
        for text in stale {
            home.put(folder, &thumbnail(edge, edge, colour, &text));
            assert_eq!(home.found(edge), None, "{folder}: {text:?}");
        }
        home.put(folder, &thumbnail(edge, edge, colour, &home.text_with("Thumb::Size", None)));
        assert_eq!(home.found(edge), Some(((edge, edge), colour)), "{folder}: no size is fine");
    }
}

#[test]
fn a_thumbnail_goes_stale_when_its_file_changes() {
    let home = Home::new();
    home.put_valid(&["large"]);
    assert!(home.found(256).is_some(), "valid while the document is as it was");
    let later = SystemTime::UNIX_EPOCH + Duration::from_secs(MTIME + 1);
    File::options().write(true).open(home.document()).unwrap().set_modified(later).unwrap();
    assert_eq!(home.found(256), None, "stale once the document is modified");
}

#[test]
fn a_size_without_a_valid_thumbnail_gives_way_to_the_next() {
    let home = Home::new();
    home.put("normal", &thumbnail(128, 64, SIZES[0].2, &home.text_with("Thumb::MTime", None)));
    home.put("large", b"not a PNG file");
    home.put_valid(&["xx-large"]);
    assert_eq!(home.found(100), Some(((100, 50), SIZES[3].2)), "xx-large, scaled down");
}

#[test]
fn the_text_may_be_international_but_not_compressed() {
    let home = Home::new();
    let international = |flag: u8, uri: &str| {
        let mut data = b"Thumb::URI\0".to_vec();
        data.extend_from_slice(&[flag, 0]);
        data.extend_from_slice(b"\0\0");
        data.extend_from_slice(uri.as_bytes());
        chunk(*b"iTXt", &data)
    };
    let uri = file_uri(&home.document()).unwrap();
    let rest = texts(&home.text_with("Thumb::URI", None));
    let with =
        |text: Vec<u8>| after_header(picture(128, 128, SIZES[0].2), &[text, rest.clone()].concat());
    home.put("normal", &with(international(0, &uri)));
    assert_eq!(home.found(128), Some(((128, 128), SIZES[0].2)), "an uncompressed iTXt");
    home.put("normal", &with(international(1, &uri)));
    assert_eq!(home.found(128), None, "a compressed iTXt is not read, so there is no URI");
    home.put("normal", &with(chunk(*b"zTXt", format!("Thumb::URI\0\0{uri}").as_bytes())));
    assert_eq!(home.found(128), None, "nor is a zTXt");
}

#[test]
fn a_failure_noted_in_fail_is_no_thumbnail() {
    let home = Home::new();
    let failed = home.slot("fail/gnome-thumbnail-factory");
    fs::write(failed, thumbnail(1, 1, [0; 4], &home.text())).unwrap();
    assert_eq!(home.found(128), None, "a thumbnailer's failure, not a thumbnail");
}

#[test]
fn a_file_the_user_cannot_read_or_that_is_gone_has_none() {
    let home = Home::new();
    home.put_valid(&["normal"]);
    let document = home.document();
    // Permissions do not bind root, so a test run as root cannot take the read away.
    if fs::metadata(&document).unwrap().uid() != 0 {
        fs::set_permissions(&document, Permissions::from_mode(0o000)).unwrap();
        assert_eq!(home.found(128), None, "the standard reads no thumbnail of an unreadable file");
        fs::set_permissions(&document, Permissions::from_mode(0o644)).unwrap();
    }
    assert!(home.found(128).is_some(), "readable again");
    fs::remove_file(&document).unwrap();
    assert_eq!(home.found(128), None, "gone");
}

#[test]
fn a_broken_or_hostile_thumbnail_is_passed_over() {
    let home = Home::new();
    let valid = thumbnail(128, 128, SIZES[0].2, &home.text());
    let text = offset(&valid, *b"tEXt");
    let data = offset(&valid, *b"IDAT");
    let mut broken: Vec<(&str, Vec<u8>)> = Vec::new();
    let mut flipped = valid.clone();
    flipped[text + 9] ^= 1;
    broken.push(("a text chunk's CRC", flipped));
    let mut flipped = valid.clone();
    flipped[data + 9] ^= 1;
    broken.push(("the image data's CRC", flipped));
    for length in [u32::MAX, 1 << 31, (1 << 31) - 1] {
        let mut huge = valid.clone();
        huge[text..text + 4].copy_from_slice(&length.to_be_bytes());
        broken.push(("a chunk's length", huge));
    }
    broken.push(("cut in its image data", valid[..data + 20].to_vec()));
    broken.push(("cut before IEND", valid[..valid.len() - 12].to_vec()));
    broken.push(("not a PNG file", b"\xff\xd8\xff\xe0 a JPEG's start".to_vec()));
    broken.push(("empty", Vec::new()));
    broken.push(("wider than 1024 pixels", thumbnail(1025, 1, SIZES[0].2, &home.text())));
    broken.push(("taller than 1024 pixels", thumbnail(1, 1025, SIZES[0].2, &home.text())));
    broken.push(("a decompression bomb", bomb(&home)));
    home.put("normal", &valid);
    assert_eq!(home.found(128), Some(((128, 128), SIZES[0].2)), "whole, each is valid");
    for (what, file) in broken {
        let _ignored = fs::remove_file(home.slot("large"));
        home.put("normal", &file);
        assert_eq!(home.found(128), None, "{what}, alone");
        home.put_valid(&["large"]);
        assert_eq!(home.found(128), Some(((128, 64), SIZES[1].2)), "{what}, then large");
    }
}

/// A thumbnail whose header claims 60000 pixels square, 13.4 GiB in RGBA, in under a kilobyte:
/// a valid one's header changed, with its CRC made right again.
fn bomb(home: &Home) -> Vec<u8> {
    let mut bomb = thumbnail(1, 1, [0; 4], &home.text());
    let mut header = [0; 13];
    header.copy_from_slice(&bomb[16..29]);
    header[..4].copy_from_slice(&60_000_u32.to_be_bytes());
    header[4..8].copy_from_slice(&60_000_u32.to_be_bytes());
    bomb.splice(8..33, chunk(*b"IHDR", &header));
    assert!(bomb.len() < 1024, "{} bytes", bomb.len());
    bomb
}

#[test]
fn image_data_beyond_the_header_is_not_inflated_into_the_picture() {
    // The image data of 4096 rows of 1024 pixels, 16 MiB, under a header that says 128 rows.
    let home = Home::new();
    let mut tall = thumbnail(1024, 4096, SIZES[0].2, &home.text());
    let mut header = [0; 13];
    header.copy_from_slice(&tall[16..29]);
    header[4..8].copy_from_slice(&128_u32.to_be_bytes());
    tall.splice(8..33, chunk(*b"IHDR", &header));
    home.put("xx-large", &tall);
    let found = home.cache().find(&home.document(), 1024).unwrap();
    assert_eq!(found.map(|image| image.dimensions()), Some((1024, 128)), "the header's rows");
}

#[test]
fn a_thumbnail_over_8_mib_is_refused_unread() {
    let home = Home::new();
    let valid = thumbnail(128, 128, SIZES[0].2, &home.text());
    home.put("normal", &valid);
    // Zeros after IEND, which no reader reads: sparse, so they take no disk space.
    let padded = File::options().write(true).open(home.slot("normal")).unwrap();
    padded.set_len(8 << 20).unwrap();
    assert_eq!(home.found(128), Some(((128, 128), SIZES[0].2)), "8 MiB, the most that is read");
    padded.set_len((8 << 20) + 1).unwrap();
    assert_eq!(home.found(128), None, "a byte more");
}

#[test]
fn a_fifo_in_a_thumbnails_place_is_refused_without_waiting() {
    let home = Home::new();
    // It has no writer, so an open that waited for one would never return.
    mkfifoat(CWD, home.slot("normal"), Mode::RUSR | Mode::WUSR).unwrap();
    home.put_valid(&["large"]);
    assert_eq!(home.found(128), Some(((128, 64), SIZES[1].2)), "passed over for large");
}

#[test]
fn a_thumbnail_needs_an_absolute_path_and_an_edge() {
    let home = Home::new();
    home.put_valid(&["normal"]);
    let invalid = |detail: &str| FileError::Invalid {
        what: "a recent file's thumbnail",
        detail: detail.to_owned(),
    };
    let cache = home.cache();
    assert_eq!(cache.find("Pictures/beach #1.jpg", 128), Err(invalid("not an absolute path")));
    assert_eq!(cache.find(&home.document(), 0), Err(invalid("an edge of 0 pixels")));
}

#[test]
fn the_trait_answers_the_thumbnail_as_its_image() {
    let home = Home::new();
    home.put_valid(&["large"]);
    let list = RecentlyUsed::at(home.0.join("recently-used.xbel"));
    let recent = LinuxRecent::new(list.clone()).with_thumbnails(home.cache());
    let item = platform::RecentItem {
        path: Personal::new(home.document()),
        app: None,
        kind: None,
        opened_at: WallTime(0),
    };
    let expected: RgbaImage = home.cache().find(&home.document(), 200).unwrap().unwrap();
    let image = recent.thumbnail(&item, 200).unwrap().unwrap();
    assert_eq!((image.width(), image.height()), (200, 100), "large, scaled");
    assert_eq!(image.pixels(), expected.as_raw().as_slice(), "the pixels, row by row");
    assert_eq!(
        LinuxRecent::new(list).thumbnail(&item, 200),
        Err(PlatformError::Unavailable { what: "a recent file's thumbnail" }),
        "without a cache"
    );
    let gone = platform::RecentItem { path: Personal::new("/no/such/file".to_owned()), ..item };
    assert_eq!(recent.thumbnail(&gone, 200), Ok(None), "no thumbnail");
}

/// A synchronous thumbnailer. The cache entry is complete before Queue returns its handle.
struct Tumbler(std::sync::Arc<Home>);

#[zbus::interface(name = "org.freedesktop.thumbnails.Thumbnailer1")]
impl Tumbler {
    fn queue(
        &self,
        uris: Vec<String>,
        types: Vec<String>,
        flavor: &str,
        scheduler: &str,
        cancel: u32,
    ) -> u32 {
        assert!(uris.into_iter().eq([file_uri(&self.0.document()).unwrap()]));
        assert!(types.into_iter().eq(["image/png"]));
        assert_eq!((scheduler, cancel), ("default", 0));
        let text = self.0.text_with("Thumb::MTime", Some("1766000000.002841"));
        self.0.put(flavor, &thumbnail(128, 72, SIZES[0].2, &text));
        1
    }
}

#[tokio::test]
async fn tumbler_thumbnails_must_match_to_the_microsecond() {
    use eileen_dbus_linux::testing::{PrivateBus, serve};

    const NAME: &str = "org.freedesktop.thumbnails.Thumbnailer1";
    const PATH: &str = "/org/freedesktop/thumbnails/Thumbnailer1";
    let home = std::sync::Arc::new(Home::new());
    let file = File::options().write(true).open(home.document()).unwrap();
    let modified = SystemTime::UNIX_EPOCH + Duration::new(MTIME, 2_841_999);
    file.set_modified(modified).unwrap();
    let bus = PrivateBus::start();
    let _service = serve(&bus, NAME, PATH, Tumbler(std::sync::Arc::clone(&home))).await;
    let client = bus.connect_within(Duration::from_secs(5)).await;
    let uri = file_uri(&home.document()).unwrap();
    let request = (vec![uri], vec!["image/png"], "normal", "default", 0_u32);
    client.call_method(Some(NAME), PATH, Some(NAME), "Queue", &request).await.unwrap();

    assert_eq!(home.found(96), Some(((96, 54), SIZES[0].2)));
    file.set_modified(modified + Duration::from_micros(1)).unwrap();
    assert_eq!(home.found(96), None);
}
