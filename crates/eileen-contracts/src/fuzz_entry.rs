//! Entry points for the fuzz targets this crate owns (BUILD.md section 4.7): `uia_text` (UI
//! Automation strings through [`sanitize`]), `desktop_state` (`DesktopState` snapshots) and
//! `session_file` (the file that tells the user's own sessions where Eileen is).
//! The seed corpora under `fuzz/corpus/<target>/` replay through these functions as ordinary
//! tests (`it::fuzz_corpus`). Each returns `Ok` for every input that keeps the invariant it
//! guards and `Err` naming the broken one; it never panics, because every Eileen binary links
//! this crate. The test and the cargo-fuzz targets turn an `Err` into a failure.

use crate::desktop::{DesktopState, is_bidi_control, is_invisible_format, sanitize};
use crate::harness::SessionToken;
use crate::tools::{SESSION_FILE_FORMAT, SESSION_FILE_MAX_BYTES, SessionFile, SessionFileError};

/// UI Automation text: the first byte picks the bound, the rest is the text, decoded lossily
/// the way the desktop server decodes a UTF-16 string it could not read whole.
pub fn uia_text(data: &[u8]) -> Result<(), &'static str> {
    let (max, text) = match data.split_first() {
        Some((first, rest)) => (usize::from(*first), String::from_utf8_lossy(rest)),
        None => (0, String::from_utf8_lossy(data)),
    };
    let out = sanitize(&text, max).into_inner();
    if out.chars().count() > max {
        return Err("sanitize kept more characters than its bound");
    }
    if !out.chars().all(|c| c == '\n' || c == '\t' || !c.is_control()) {
        return Err("sanitize kept a control character");
    }
    if out.contains(['\r', '\u{2028}', '\u{2029}']) {
        return Err("sanitize kept a line break other than \\n");
    }
    if out.chars().any(|c| is_bidi_control(c) || is_invisible_format(c)) {
        return Err("sanitize kept a bidirectional or invisible formatting character");
    }
    // How many more could follow: none at the start, after a space or in a word of ASCII letters.
    let mut room = 0;
    for c in out.chars() {
        let shows = !matches!(
            c,
            '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200D}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{E0100}'..='\u{E01EF}'
        );
        room = match (shows, room) {
            (true, _) if c.is_whitespace() || c.is_ascii_alphabetic() => 0,
            (true, _) => 2,
            (false, 0) => {
                return Err("sanitize kept a character that shows nothing and joins nothing");
            }
            (false, more) => more - 1,
        };
    }
    if sanitize(&out, max).into_inner() != out {
        return Err("sanitize is not idempotent");
    }
    Ok(())
}

/// A `DesktopState` snapshot from bytes: when it parses, it must write back and parse again to
/// an equal value.
pub fn desktop_state(data: &[u8]) -> Result<(), &'static str> {
    let Ok(state) = serde_json::from_slice::<DesktopState>(data) else { return Ok(()) };
    let value =
        serde_json::to_value(&state).map_err(|_| "a parsed DesktopState did not serialize")?;
    let again = serde_json::from_value::<DesktopState>(value)
        .map_err(|_| "a written DesktopState did not parse back")?;
    if again != state {
        return Err("a written DesktopState parsed back to a different value");
    }
    let text = serde_json::to_vec(&state).map_err(|_| "a parsed DesktopState did not write")?;
    serde_json::from_slice::<DesktopState>(&text)
        .map(drop)
        .map_err(|_| "a written DesktopState did not parse back from its text")
}

/// A session file, which any program of the user can write: one that reads keeps to the bound and
/// to this build's format, writes back to a file that reads the same, and hides its token from
/// `Debug`.
pub fn session_file(data: &[u8]) -> Result<(), &'static str> {
    let file = match SessionFile::read(data) {
        Ok(file) => file,
        Err(SessionFileError::Format(format)) if format == u64::from(SESSION_FILE_FORMAT) => {
            return Err("a session file of this build's own format was refused for its format");
        }
        Err(_) => return Ok(()),
    };
    if data.len() > SESSION_FILE_MAX_BYTES {
        return Err("a session file over the bound was read");
    }
    if file.format != SESSION_FILE_FORMAT {
        return Err("a session file of another format was read");
    }
    let text = serde_json::to_vec(&file).map_err(|_| "a read session file did not write")?;
    match SessionFile::read(&text) {
        Ok(again) if again == file => {}
        Ok(_) => return Err("a written session file read back as another"),
        Err(_) => return Err("a written session file did not read back"),
    }
    let shown = format!("{file:?}");
    let other = SessionFile { token: SessionToken::new(String::new()), ..file };
    if shown != format!("{other:?}") {
        return Err("a session file's Debug depends on its token");
    }
    Ok(())
}
