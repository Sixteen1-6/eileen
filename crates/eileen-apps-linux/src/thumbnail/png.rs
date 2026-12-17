//! A thumbnail's text: the uncompressed text chunks of a PNG file (the PNG Specification, third
//! edition, sections 5 and 11.3.3, <https://www.w3.org/TR/png-3/>), which the cache's writer
//! fills with what the thumbnail was made from. Another app wrote the file, so every length is
//! checked against the bytes left before it is used, and every chunk's CRC is checked, as far
//! as `IEND`. `tEXt` is read, and `iTXt` when it is not compressed; `zTXt` and a compressed
//! `iTXt`, which need inflating, are left unread, as `GLib`'s own check of a thumbnail leaves
//! everything but `tEXt`.

/// What every PNG file starts with.
const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// The longest chunk the PNG Specification allows, `2^31 - 1` bytes.
const MAX_CHUNK_BYTES: u32 = (1 << 31) - 1;

/// The CRC-32 polynomial of ISO 3309 and ITU-T V.42, which PNG uses, reversed.
const POLYNOMIAL: u32 = 0xedb8_8320;

/// One text chunk: its keyword and its text, as bytes, in Latin-1 for `tEXt`, UTF-8 for `iTXt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Text<'a> {
    /// The keyword, such as `Thumb::URI`.
    pub(super) keyword: &'a [u8],
    /// The text.
    pub(super) text: &'a [u8],
}

/// Why a file is not a PNG file whose text can be read.
pub(super) type Broken = &'static str;

/// The file's `tEXt` chunks and uncompressed `iTXt` chunks, in the file's order, up to its
/// `IEND`. An item is `Err` and the last when the file is not a PNG file, a chunk claims more
/// bytes than PNG allows or than the file has left, a chunk's CRC does not match, a text
/// chunk's layout is broken, or the file ends before `IEND`.
pub(super) fn texts(file: &[u8]) -> impl Iterator<Item = Result<Text<'_>, Broken>> {
    // The chunks left, or why there are none; `None` once the walk has ended.
    let mut walk = Some(file.strip_prefix(SIGNATURE).ok_or("not a PNG file"));
    std::iter::from_fn(move || {
        loop {
            let Chunk { kind, data, after } = match walk.take()?.and_then(chunk) {
                Ok(chunk) => chunk,
                Err(broken) => return Some(Err(broken)),
            };
            let text = match &kind {
                b"IEND" => return None,
                b"tEXt" => latin1(data).map(Some),
                b"iTXt" => international(data),
                _ => Ok(None),
            };
            match text {
                Ok(None) => walk = Some(Ok(after)),
                Ok(Some(text)) => {
                    walk = Some(Ok(after));
                    return Some(Ok(text));
                }
                Err(broken) => return Some(Err(broken)),
            }
        }
    })
}

/// A chunk's type and data, and the bytes after it.
struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
    after: &'a [u8],
}

/// The chunk at the start of `chunks`, its length and CRC checked.
fn chunk(chunks: &[u8]) -> Result<Chunk<'_>, Broken> {
    const CUT: Broken = "a chunk cut short";
    if chunks.is_empty() {
        return Err("no IEND chunk");
    }
    let (length, rest) = chunks.split_first_chunk::<4>().ok_or(CUT)?;
    let length = u32::from_be_bytes(*length);
    if length > MAX_CHUNK_BYTES {
        return Err("a chunk longer than PNG allows");
    }
    let (kind, rest) = rest.split_first_chunk::<4>().ok_or(CUT)?;
    let length = usize::try_from(length).map_err(|_| CUT)?;
    let (data, rest) = rest.split_at_checked(length).ok_or(CUT)?;
    let (crc, after) = rest.split_first_chunk::<4>().ok_or(CUT)?;
    if crc32(*kind, data) != u32::from_be_bytes(*crc) {
        return Err("a chunk whose CRC does not match");
    }
    Ok(Chunk { kind: *kind, data, after })
}

/// A `tEXt` chunk's keyword and text, split at the first NUL.
fn latin1(data: &[u8]) -> Result<Text<'_>, Broken> {
    let (keyword, text) = until_nul(data)?;
    Ok(Text { keyword, text })
}

/// An `iTXt` chunk's keyword and text, when its text is not compressed: the keyword, the
/// compression flag and method, the language tag and the translated keyword come first.
fn international(data: &[u8]) -> Result<Option<Text<'_>>, Broken> {
    let (keyword, rest) = until_nul(data)?;
    let [flag, _method, rest @ ..] = rest else {
        return Err("a text chunk whose layout is broken");
    };
    let (_language, rest) = until_nul(rest)?;
    let (_translated, text) = until_nul(rest)?;
    Ok((*flag == 0).then_some(Text { keyword, text }))
}

/// What comes before `bytes`' first NUL, and what comes after it.
fn until_nul(bytes: &[u8]) -> Result<(&[u8], &[u8]), Broken> {
    let nul =
        bytes.iter().position(|&byte| byte == 0).ok_or("a text chunk whose layout is broken")?;
    let (before, after) = bytes.split_at(nul);
    Ok((before, after.get(1..).unwrap_or_default()))
}

/// The CRC of a chunk's type and data, as PNG computes it (its section 5.5).
pub(super) fn crc32(kind: [u8; 4], data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in kind.iter().chain(data) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ POLYNOMIAL } else { crc >> 1 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::{SIGNATURE, Text, crc32, texts};

    /// A chunk of `kind` holding `data`, with its CRC.
    fn chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
        let mut chunk = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
        chunk.extend_from_slice(&kind);
        chunk.extend_from_slice(data);
        chunk.extend_from_slice(&crc32(kind, data).to_be_bytes());
        chunk
    }

    /// A file of the signature and `chunks`, then `IEND`.
    fn file(chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut file = SIGNATURE.to_vec();
        for chunk in chunks {
            file.extend_from_slice(chunk);
        }
        file.extend_from_slice(&chunk(*b"IEND", b""));
        file
    }

    /// What `texts` reads, keywords and texts as strings.
    fn read(file: &[u8]) -> Vec<Result<(String, String), &'static str>> {
        let string = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        texts(file)
            .map(|text| text.map(|Text { keyword, text }| (string(keyword), string(text))))
            .collect()
    }

    fn text(keyword: &str, text: &str) -> (String, String) {
        (keyword.to_owned(), text.to_owned())
    }

    #[test]
    fn the_crc_is_pngs() {
        // The CRC-32 check value of "123456789", and the CRC every PNG file ends with.
        assert_eq!(crc32(*b"1234", b"56789"), 0xcbf4_3926, "the check value");
        assert_eq!(crc32(*b"IEND", b""), 0xae42_6082, "IEND's");
    }

    #[test]
    fn text_chunks_are_read_in_order_up_to_iend() {
        let international = |flag: u8, text: &str| {
            let mut data = b"Thumb::URI\0".to_vec();
            data.extend_from_slice(&[flag, 0]);
            data.extend_from_slice(b"en\0URI\0");
            data.extend_from_slice(text.as_bytes());
            chunk(*b"iTXt", &data)
        };
        let mut after_iend = file(&[
            chunk(*b"IHDR", &[0; 13]),
            chunk(*b"tEXt", b"Thumb::MTime\x001766000000"),
            international(0, "file:///home/sam/R%C3%A9sum%C3%A9.pdf"),
            international(1, "compressed, so never read"),
            chunk(*b"zTXt", b"Thumb::Size\0\0compressed"),
            chunk(*b"IDAT", b"image data"),
            chunk(*b"tEXt", b"Software\0GNOME::ThumbnailFactory"),
        ]);
        after_iend.extend_from_slice(&chunk(*b"tEXt", b"After\0the end"));
        assert_eq!(
            read(&after_iend),
            [
                Ok(text("Thumb::MTime", "1766000000")),
                Ok(text("Thumb::URI", "file:///home/sam/R%C3%A9sum%C3%A9.pdf")),
                Ok(text("Software", "GNOME::ThumbnailFactory")),
            ],
            "tEXt and uncompressed iTXt, wherever they are before IEND"
        );
        assert_eq!(read(&file(&[chunk(*b"tEXt", b"Empty\0")])), [Ok(text("Empty", ""))], "no text");
    }

    #[test]
    fn a_broken_file_ends_the_text_with_why() {
        let one = |file: &[u8]| read(file).into_iter().last();
        let good = file(&[chunk(*b"tEXt", b"Thumb::URI\0file:///x")]);
        assert_eq!(one(b"GIF89a"), Some(Err("not a PNG file")), "another format");
        let mut bad_crc = good.clone();
        bad_crc[8 + 8 + 3] ^= 1;
        assert_eq!(one(&bad_crc), Some(Err("a chunk whose CRC does not match")), "a bit flipped");
        for cut in [9, 12, 16, 20, good.len() - 13, good.len() - 1] {
            let read = read(&good[..cut]);
            assert_eq!(read.last(), Some(&Err("a chunk cut short")), "cut at {cut}: {read:?}");
        }
        for length in [u32::MAX, 1 << 31] {
            let mut huge = SIGNATURE.to_vec();
            huge.extend_from_slice(&length.to_be_bytes());
            huge.extend_from_slice(b"tEXt");
            assert_eq!(one(&huge), Some(Err("a chunk longer than PNG allows")), "{length}");
        }
        let mut longer = SIGNATURE.to_vec();
        longer.extend_from_slice(&((1_u32 << 31) - 1).to_be_bytes());
        longer.extend_from_slice(b"tEXtThumb::URI\0");
        assert_eq!(one(&longer), Some(Err("a chunk cut short")), "longer than the file");
        for broken in [&b"no NUL"[..], b"Thumb::URI\0\0", b"Thumb::URI\0\0\0en\0no NUL"] {
            let kind = if broken.starts_with(b"Thumb") { b"iTXt" } else { b"tEXt" };
            assert_eq!(
                one(&file(&[chunk(*kind, broken)])),
                Some(Err("a text chunk whose layout is broken")),
                "{broken:?}"
            );
        }
        assert_eq!(
            read(&good[..good.len() - 12]),
            [Ok(text("Thumb::URI", "file:///x")), Err("no IEND chunk")],
            "the file ends after a whole chunk: its text, then why"
        );
    }

    #[test]
    fn a_broken_file_answers_nothing_after_why() {
        let mut texts = texts(b"\x89PNG\r\n\x1a\n\0\0\0\x04tEXt");
        assert_eq!(texts.next(), Some(Err("a chunk cut short")), "why");
        assert_eq!(texts.next(), None, "then nothing");
        assert_eq!(texts.next(), None, "and nothing again");
    }
}
