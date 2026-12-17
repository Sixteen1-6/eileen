//! A thumbnail cache written as the Thumbnail Managing Standard 0.9.0 says, the way GNOME's
//! thumbnail factory saves one, for the `RecentSources` conformance stage: a thumbnail is a PNG
//! named after the MD5 of its file's URI, in the smallest size folder whose edge its longer side
//! fits, with the file's `Thumb::URI`, `Thumb::MTime` and `Thumb::Size` in `tEXt` chunks after
//! the header. The MD5 and the chunks' CRC are written here, apart from the crate's reader, so the
//! stage does not check the reader against its own code. The URI keeps the same bytes as the
//! crate's `file_uri`, `GLib`'s set, so it is checked against `GLib`'s own output instead, for
//! paths with reserved and non-ASCII bytes. `image`'s encoder makes the picture, one colour.

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder as _};

/// The standard's sizes, smallest first: each one's folder, and the edge of the square its
/// thumbnails fit.
const SIZES: [(&str, u32); 4] =
    [("normal", 128), ("large", 256), ("x-large", 512), ("xx-large", 1024)];

/// Each MD5 step's left rotation, four to a round (RFC 1321 section 3.4).
const SHIFTS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];

/// Each MD5 step's constant, the integer part of `2^32 * |sin(step + 1)|`, four to a row.
const SINES: [u32; 64] = [
    0xd76a_a478,
    0xe8c7_b756,
    0x2420_70db,
    0xc1bd_ceee,
    0xf57c_0faf,
    0x4787_c62a,
    0xa830_4613,
    0xfd46_9501,
    0x6980_98d8,
    0x8b44_f7af,
    0xffff_5bb1,
    0x895c_d7be,
    0x6b90_1122,
    0xfd98_7193,
    0xa679_438e,
    0x49b4_0821,
    0xf61e_2562,
    0xc040_b340,
    0x265e_5a51,
    0xe9b6_c7aa,
    0xd62f_105d,
    0x0244_1453,
    0xd8a1_e681,
    0xe7d3_fbc8,
    0x21e1_cde6,
    0xc337_07d6,
    0xf4d5_0d87,
    0x455a_14ed,
    0xa9e3_e905,
    0xfcef_a3f8,
    0x676f_02d9,
    0x8d2a_4c8a,
    0xfffa_3942,
    0x8771_f681,
    0x6d9d_6122,
    0xfde5_380c,
    0xa4be_ea44,
    0x4bde_cfa9,
    0xf6bb_4b60,
    0xbebf_bc70,
    0x289b_7ec6,
    0xeaa1_27fa,
    0xd4ef_3085,
    0x0488_1d05,
    0xd9d4_d039,
    0xe6db_99e5,
    0x1fa2_7cf8,
    0xc4ac_5665,
    0xf429_2244,
    0x432a_ff97,
    0xab94_23a7,
    0xfc93_a039,
    0x655b_59c3,
    0x8f0c_cc92,
    0xffef_f47d,
    0x8584_5dd1,
    0x6fa8_7e4f,
    0xfe2c_e6e0,
    0xa301_4314,
    0x4e08_11a1,
    0xf753_7e82,
    0xbd3a_f235,
    0x2ad7_d2bb,
    0xeb86_d391,
];

/// Writes into the cache at `cache` a valid thumbnail, `width` by `height` pixels, of the file at
/// `path` as it is now, in the smallest size folder that holds it.
pub(crate) fn keep(cache: &Path, path: &str, width: u32, height: u32) {
    let size = SIZES.iter().find(|(_, edge)| width.max(height) <= *edge);
    let (folder, _) = size.unwrap_or_else(|| panic!("{width}x{height} fits no size's folder"));
    let uri = file_uri(path);
    let meta = fs::metadata(path).unwrap();
    let text = [
        ("Thumb::URI", uri.clone()),
        ("Thumb::MTime", meta.mtime().to_string()),
        ("Thumb::Size", meta.size().to_string()),
        ("Software", "GNOME::ThumbnailFactory".to_owned()),
    ];
    let folder = cache.join(folder);
    fs::create_dir_all(&folder).unwrap();
    let name = format!("{}.png", md5_hex(uri.as_bytes()));
    fs::write(folder.join(name), thumbnail(width, height, &text)).unwrap();
}

/// The `file:` URI of the absolute path `path` as `GLib` writes it: every byte but ASCII letters,
/// digits and `!$&'()*+,-./:=@_~` percent-encoded in uppercase hexadecimal.
fn file_uri(path: &str) -> String {
    assert!(path.starts_with('/'), "{path} is absolute");
    let mut uri = String::from("file://");
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"!$&'()*+,-./:=@_~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            write!(uri, "%{byte:02X}").unwrap();
        }
    }
    uri
}

/// A `width` by `height` PNG of one colour with `text` in `tEXt` chunks after its header, the
/// signature's 8 bytes and the `IHDR` chunk's 25, where `GdkPixbuf`'s writer puts it.
fn thumbnail(width: u32, height: u32, text: &[(&str, String)]) -> Vec<u8> {
    let pixels = usize::try_from(width * height).unwrap();
    let rgba: Vec<u8> = [32, 96, 160, 255].into_iter().cycle().take(pixels * 4).collect();
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(&rgba, width, height, ExtendedColorType::Rgba8).unwrap();
    let chunks = text.iter().flat_map(|(key, value)| text_chunk(&format!("{key}\0{value}")));
    png.splice(33..33, chunks.collect::<Vec<u8>>());
    png
}

/// A `tEXt` chunk holding `data`: its length, its type, its data and the CRC of the last two.
fn text_chunk(data: &str) -> Vec<u8> {
    let mut chunk = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    chunk.extend_from_slice(b"tEXt");
    chunk.extend_from_slice(data.as_bytes());
    let crc = crc32(b"tEXt".iter().chain(data.as_bytes()).copied());
    chunk.extend_from_slice(&crc.to_be_bytes());
    chunk
}

/// The CRC-32 PNG gives a chunk's type and data (ISO 3309): reflected, with the polynomial
/// `0xEDB88320`, starting from and ending with every bit inverted.
fn crc32(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let crc = bytes.into_iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 }
        })
    });
    !crc
}

/// The MD5 digest of `message` (RFC 1321) in lowercase hexadecimal.
fn md5_hex(message: &[u8]) -> String {
    let mut padded = message.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&(u64::try_from(message.len()).unwrap() * 8).to_le_bytes());
    let mut state = [0x6745_2301_u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for block in padded.as_chunks::<64>().0 {
        let words: Vec<u32> =
            block.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
        let [mut a, mut b, mut c, mut d] = state;
        for step in 0..64 {
            let (mixed, word) = match step / 16 {
                0 => ((b & c) | (!b & d), step),
                1 => ((d & b) | (!d & c), 5 * step + 1),
                2 => (b ^ c ^ d, 3 * step + 5),
                _ => (c ^ (b | !d), 7 * step),
            };
            let sum =
                a.wrapping_add(mixed).wrapping_add(SINES[step]).wrapping_add(words[word % 16]);
            let rotated = sum.rotate_left(SHIFTS[step / 16][step % 4]);
            (a, b, c, d) = (d, b.wrapping_add(rotated), b, c);
        }
        for (word, step) in state.iter_mut().zip([a, b, c, d]) {
            *word = word.wrapping_add(step);
        }
    }
    let bytes = state.iter().flat_map(|word| word.to_le_bytes());
    bytes.fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").unwrap();
        hex
    })
}

#[test]
fn the_digest_and_the_uri_are_the_standards() {
    assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e", "RFC 1321's empty message");
    let long = "1234567890".repeat(8);
    assert_eq!(md5_hex(long.as_bytes()), "57edf4a22be3c955ac49da2e2107b67a", "two blocks");
    let uri = file_uri("/home/jens/photos/me.png");
    assert_eq!(md5_hex(uri.as_bytes()), "c6ee772d9e49320e97ec29a7eb5b1697", "the standard's");
    assert_eq!(file_uri("/home/sam/a b#1.png"), "file:///home/sam/a%20b%231.png", "escaped");
    assert_eq!(crc32(*b"IEND"), 0xAE42_6082, "the CRC every PNG's last chunk carries");
}

/// Paths and their URIs as `GLib` 2.80.0 writes them, from `gio info -a standard::uri` on files of
/// these names on Ubuntu 24.04 (the folder they were in replaced by `/home/sam`, since `GLib`
/// escapes each byte alone): a byte outside `GLib`'s set is escaped, one inside it kept.
const GLIB_URIS: [(&str, &str); 10] = [
    ("/home/sam/semi;colon", "file:///home/sam/semi%3Bcolon"),
    ("/home/sam/q?mark", "file:///home/sam/q%3Fmark"),
    ("/home/sam/br[ack]et", "file:///home/sam/br%5Back%5Det"),
    ("/home/sam/pct%25", "file:///home/sam/pct%2525"),
    ("/home/sam/caf\u{e9}", "file:///home/sam/caf%C3%A9"),
    ("/home/sam/h#a s", "file:///home/sam/h%23a%20s"),
    ("/home/sam/keep!$&'()*+,-.:=@_~", "file:///home/sam/keep!$&'()*+,-.:=@_~"),
    ("/home/sam/lt<gt>\"q", "file:///home/sam/lt%3Cgt%3E%22q"),
    ("/home/sam/back\\slash", "file:///home/sam/back%5Cslash"),
    ("/home/sam/cur{ly}|^`", "file:///home/sam/cur%7Bly%7D%7C%5E%60"),
];

#[test]
fn the_uri_is_glibs() {
    for (path, uri) in GLIB_URIS {
        assert_eq!(file_uri(path), uri, "GLib's URI of {path:?}");
    }
}
