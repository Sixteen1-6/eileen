//! Entry points for the fuzz targets this crate owns (BUILD.md section 4.7): `desktop_entry`, a
//! desktop entry file through `eileen-dbus-linux`'s parser, the index's reading of it and the
//! launch's of its `Exec` line, since apps and users write these files, and `thumbnail_text`, a
//! thumbnail's PNG file through the reader of its text chunks, since any app of the user's writes
//! the thumbnail cache. The seed corpora under `fuzz/corpus/<target>/` replay through them as
//! ordinary tests (`it::fuzz_corpus`). Each returns `Ok` for every input that keeps the
//! invariants it guards and `Err` naming the broken one; it never panics. The tests and the
//! cargo-fuzz targets turn an `Err` into a failure.
//!
//! `desktop_entry` decodes bytes lossily, as `uia_text` decodes them, so every input reaches the
//! parser. An absolute `TryExec` is looked up on the machine the target runs on, which can only
//! move an entry between listed and hidden. The cargo-fuzz targets themselves are
//! `fuzz/fuzz_targets/desktop_entry.rs` and `fuzz/fuzz_targets/thumbnail_text.rs`. This crate
//! builds only on Linux, so the corpora replay only there, which is where fuzzing runs.

use std::path::Path;

use eileen_dbus_linux::keyfile::{KeyFile, Line, exec_args, list, locale_keys, parse, unescape};

use crate::entry::{DesktopEntry, Meaning, interpret};
use crate::launch::Launch;
use crate::thumbnail::png::{self, Text};
use crate::{Session, app_name};

/// The fewest bytes a PNG chunk takes: its length, type and CRC.
const CHUNK_BYTES: usize = 12;

/// A thumbnail's PNG file, through the reader of its text chunks. The walk ends within one item
/// per chunk the input could hold, answers nothing after its first `Err`, and ends cleanly only
/// for a file that starts with PNG's signature and holds `IEND`. Each text lies inside the
/// input, after the one before it, as the whole of a `tEXt` or `iTXt` chunk's data from its
/// keyword on: the chunk's type and length come just before its keyword, a NUL ends the
/// keyword and another comes just before the text (in `tEXt` the same one), and the CRC after
/// the text is the chunk's.
pub fn thumbnail_text(data: &[u8]) -> Result<(), &'static str> {
    let mut texts = png::texts(data);
    let mut done = 0;
    for _ in 0..=data.len() / CHUNK_BYTES {
        match texts.next() {
            None => {
                let png = data.starts_with(b"\x89PNG\r\n\x1a\n");
                return if png && data.windows(4).any(|kind| kind == b"IEND") {
                    Ok(())
                } else {
                    Err("a file without PNG's signature or an IEND ended its text cleanly")
                };
            }
            Some(Err(_)) => {
                return if texts.next().is_none() && texts.next().is_none() {
                    Ok(())
                } else {
                    Err("the text went on after an error")
                };
            }
            Some(Ok(text)) => done = check_text(data, text, done)?,
        }
    }
    Err("the text has more items than the file has chunks")
}

/// `text` is the whole of a text chunk's data in `data` from its keyword on, and starts at or
/// after `done`, where the text before it ended: the offset where it ends.
fn check_text(data: &[u8], text: Text<'_>, done: usize) -> Result<usize, &'static str> {
    const OUTSIDE: &str = "a text is not inside the input";
    let at = |part: &[u8]| part.as_ptr().addr().checked_sub(data.as_ptr().addr());
    let start = at(text.keyword).ok_or(OUTSIDE)?;
    let text_start = at(text.text).ok_or(OUTSIDE)?;
    let end = text_start.checked_add(text.text.len()).ok_or(OUTSIDE)?;
    if start < done || text_start < start + text.keyword.len() || end > data.len() {
        return Err("a text is out of order or not inside the input");
    }
    if text.keyword.contains(&0) {
        return Err("a keyword holds a NUL");
    }
    let header = start.checked_sub(8).and_then(|from| data.get(from..start));
    let Some(&[l0, l1, l2, l3, k0, k1, k2, k3]) = header else {
        return Err("a text has no chunk header before its keyword");
    };
    let kind = [k0, k1, k2, k3];
    if &kind != b"tEXt" && &kind != b"iTXt" {
        return Err("a text came from a chunk that is not tEXt or iTXt");
    }
    // A NUL ends the keyword, and another comes just before the text: in `tEXt` the same one.
    let nul = start + text.keyword.len();
    let split = text_start > nul
        && data.get(nul) == Some(&0)
        && data.get(text_start - 1) == Some(&0)
        && (&kind != b"tEXt" || text_start == nul + 1);
    if !split {
        return Err("a keyword and its text are not split where the chunk's NULs are");
    }
    let length = usize::try_from(u32::from_be_bytes([l0, l1, l2, l3])).map_err(|_| OUTSIDE)?;
    if start.checked_add(length) != Some(end) {
        return Err("a text does not run to its chunk's end");
    }
    let crc = data.get(end..end + 4).ok_or("a text's chunk has no CRC")?;
    let chunk = data.get(start..end).ok_or(OUTSIDE)?;
    if crc != png::crc32(kind, chunk).to_be_bytes() {
        return Err("a text came from a chunk whose CRC does not match");
    }
    Ok(end + 4)
}

/// The desktop file ID the target reads its file as.
const ID: &str = "org.example.Fuzzed.desktop";

/// Where the target says the file is.
const PATH: &str = "/usr/share/applications/org.example.Fuzzed.desktop";

/// The escapes of a string value, as written.
const STRING_ESCAPES: [&str; 4] = [r"\s", r"\n", r"\t", r"\r"];

/// The characters the Desktop Entry Specification reserves in `Exec` beside its blanks, as its
/// text lists them, which an unquoted argument never holds.
const RESERVED: [char; 17] =
    ['"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(', ')', '`', '\n'];

/// A desktop entry file. Its text as a string value, and its lines as a list, written with the
/// format's escapes, read back as written. Parsed, it is bounded by the input, its keys and
/// group names stay in the format's alphabet, its values resolve their escapes without growing,
/// and written back it parses to the same file. Read by the index, an app it lists is what the
/// file says: the ID it was found at, the `Name` line its locales pick, cleaned, and a clean name
/// (one line of 1 to 256 characters, no control, format or default ignorable character but a
/// joiner with a job or a variation selector after a character outside ASCII),
/// `Type=Application`, not `Hidden`, and an `Exec` line or D-Bus activation to start it, which
/// splits and starts as [`check_launch`] says. An entry whose `Name` cleans to nothing is not
/// listed.
pub fn desktop_entry(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data).into_owned();
    round_trips(&text)?;
    let Some(file) = parse(&text) else {
        return Ok(());
    };
    check_parsed(&file, &text)?;
    reads_back(&file)?;
    let session = Session {
        data_home: None,
        cache_home: None,
        data_dirs: Vec::new(),
        locales: locale_keys("de_DE.UTF-8@euro"),
        desktops: vec!["GNOME".to_owned()],
        path: Vec::new(),
    };
    match interpret(&file, ID, Path::new(PATH), false, &session) {
        Some(Meaning::App(app)) => {
            check_app(&file, &app, &session.locales)?;
            check_launch(&app)
        }
        Some(Meaning::Masked) | None => Ok(()),
    }
}

/// An app's `Exec` line splits into arguments that keep the specification's quoting: a program
/// that is not empty, no NUL, no field code in quotes, and no blank or reserved character outside
/// them. Its start without D-Bus, when it has one, runs an absolute program, the first of its
/// arguments, with every `$` doubled, as a unit whose name systemd takes. The session has no
/// `PATH`, so no program is looked up on the machine the target runs on.
fn check_launch(app: &DesktopEntry) -> Result<(), &'static str> {
    let exec = app.exec.as_ref().map_or("", |exec| exec.get().as_str());
    let unquoted =
        |text: &str| !text.contains(|c: char| " \t".contains(c) || RESERVED.contains(&c));
    for (at, arg) in exec_args(exec).unwrap_or_default().iter().enumerate() {
        let kept = if arg.quoted { !arg.text.contains('%') } else { unquoted(&arg.text) };
        if !kept || arg.text.contains('\0') || (at == 0 && arg.text.is_empty()) {
            return Err("an Exec argument broke the specification's quoting");
        }
    }
    let Ok(launch) = Launch::new(app, &[]) else {
        return Ok(());
    };
    let undoubled = |arg: &String| arg.replace("$$", "").contains('$');
    if !launch.program.starts_with('/')
        || launch.argv.first() != Some(&launch.program.replace('$', "$$"))
        || launch.argv.iter().any(undoubled)
    {
        return Err("a start's program is not absolute and first, or a $ is not doubled");
    }
    let unit = launch.unit.as_str();
    let named = unit.starts_with("app-") && unit.ends_with(".service") && unit.len() <= 255;
    if !named || !unit.bytes().all(|b| b.is_ascii_alphanumeric() || b":_.\\@-".contains(&b)) {
        return Err("a start's unit name is not one systemd takes");
    }
    Ok(())
}

/// `text` as a string value, and its lines as the items of a list, written with the format's
/// escapes by this module's own writer, resolve back to what was written: no escape is left
/// unresolved or resolved twice. A wrong `unescape` or `list` cannot agree with the writer the
/// way it agrees with itself.
fn round_trips(text: &str) -> Result<(), &'static str> {
    if unescape(&escape(text)) != text {
        return Err("a string written with its escapes did not resolve back to itself");
    }
    let items: Vec<&str> = text.lines().filter(|item| !item.is_empty()).collect();
    let written: Vec<String> = items.iter().map(|item| escape(item).replace(';', r"\;")).collect();
    if list(&written.join(";")) != items {
        return Err("a list written with its escapes did not split back into its items");
    }
    Ok(())
}

/// The parsed file holds no more groups and keys than the input has lines and no more text
/// than the input, and its keys, group names and values are well formed.
fn check_parsed(file: &KeyFile, text: &str) -> Result<(), &'static str> {
    let items: usize = file.groups.iter().map(|(_, lines)| 1 + lines.len()).sum();
    if items > text.lines().count() {
        return Err("a desktop entry gave more groups and keys than it has lines");
    }
    let kept: usize = file
        .groups
        .iter()
        .map(|(name, lines)| name.len() + lines.iter().map(line_len).sum::<usize>())
        .sum();
    if kept > text.len() {
        return Err("a desktop entry's groups and keys hold more text than the input");
    }
    for (name, lines) in &file.groups {
        if !is_group_name(name) {
            return Err("a group name is outside the format's alphabet");
        }
        for line in lines {
            if !is_key(&line.key) {
                return Err("a key is outside the format's alphabet");
            }
            check_value(&line.raw)?;
        }
    }
    Ok(())
}

/// The text a line keeps.
fn line_len(line: &Line) -> usize {
    line.key.len() + line.locale.as_ref().map_or(0, String::len) + line.raw.len()
}

/// A key as the specification allows it: `A-Za-z0-9-`, and not empty.
fn is_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// A group name as the specification allows it, read as `GLib` reads it: not empty, and no
/// `[`, `]` or control character.
fn is_group_name(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(|c| matches!(c, '[' | ']') || c.is_ascii_control())
}

/// A value's escapes resolve: as a string and as a list it is no longer than written, and when
/// it holds no escaped backslash, none of the escapes the format resolves is left in it. An
/// escaped backslash can rightly leave `\s` behind, so `round_trips` covers those values.
fn check_value(raw: &str) -> Result<(), &'static str> {
    let value = unescape(raw);
    let items = list(raw);
    if value.len() > raw.len() || items.iter().map(String::len).sum::<usize>() > raw.len() {
        return Err("resolving a value's escapes made it longer");
    }
    if raw.contains(r"\\") {
        return Ok(());
    }
    if STRING_ESCAPES.iter().any(|escape| value.contains(escape)) {
        return Err("a string value kept an escape the format resolves");
    }
    let kept = |item: &String| {
        item.contains(r"\;") || STRING_ESCAPES.iter().any(|escape| item.contains(escape))
    };
    if items.iter().any(kept) {
        return Err("a list item kept an escape the format resolves");
    }
    Ok(())
}

/// Writes `file` back, each value escaped as a writer escapes a string, and parses it again:
/// the groups, keys, locales and values must come back unchanged.
fn reads_back(file: &KeyFile) -> Result<(), &'static str> {
    let mut text = String::new();
    for (name, lines) in &file.groups {
        text.push('[');
        text.push_str(name);
        text.push_str("]\n");
        for line in lines {
            text.push_str(&write_line(line));
        }
    }
    let again = parse(&text).ok_or("a desktop entry written back does not parse")?;
    let same = again.groups.len() == file.groups.len()
        && again.groups.iter().zip(&file.groups).all(|((name, lines), (was_name, was_lines))| {
            name == was_name
                && lines.len() == was_lines.len()
                && lines.iter().zip(was_lines).all(|(line, was)| {
                    line.key == was.key
                        && line.locale == was.locale
                        && unescape(&line.raw) == unescape(&was.raw)
                })
        });
    if same { Ok(()) } else { Err("a desktop entry written back parses to a different file") }
}

/// One `Key[locale]=value` line, its value escaped.
fn write_line(line: &Line) -> String {
    let locale = line.locale.as_ref().map(|locale| format!("[{locale}]")).unwrap_or_default();
    format!("{}{locale}={}\n", line.key, escape(&unescape(&line.raw)))
}

/// `value` as a writer escapes a string: a backslash, space, tab, newline and carriage return
/// as `\\`, `\s`, `\t`, `\n` and `\r`.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            ' ' => out.push_str(r"\s"),
            '\t' => out.push_str(r"\t"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            _ => out.push(c),
        }
    }
    out
}

/// An app the index lists is what its file says.
fn check_app(file: &KeyFile, app: &DesktopEntry, locales: &[String]) -> Result<(), &'static str> {
    if app.id != ID || app.path.get() != Path::new(PATH) {
        return Err("an app does not carry the ID and path it was found at");
    }
    let lines =
        file.group("Desktop Entry").ok_or("an app came from a file with no Desktop Entry group")?;
    // The specification's order: the first `Name` line of the most specific locale that has
    // one, else the first unlocalized one.
    let name_line = |locale: Option<&String>| {
        lines.iter().find(|line| line.key == "Name" && line.locale.as_ref() == locale)
    };
    let picked =
        locales.iter().find_map(|locale| name_line(Some(locale))).or_else(|| name_line(None));
    // A `Name` that cleans to nothing cleans to `None`, which no listed app's name equals. The
    // whole value unescaped first, as the index does not, checks that its lazy reading agrees.
    let cleaned = picked.and_then(|line| app_name::clean(unescape(&line.raw).chars()));
    if cleaned.as_ref() != Some(&app.name) {
        return Err("an app's name is not the Name line its locales pick, cleaned");
    }
    if !app_name::is_clean(&app.name) {
        return Err("an app's name is not one line of 1 to 256 characters without control or \
                    format characters but joiners with a job");
    }
    // The first unlocalized line of a key decides, as the index reads every key.
    let says = |key: &str, value: &str| {
        lines
            .iter()
            .find(|line| line.key == key && line.locale.is_none())
            .is_some_and(|line| line.raw.trim() == value)
    };
    if !says("Type", "Application") {
        return Err("an app's file does not say Type=Application");
    }
    if says("Hidden", "true") {
        return Err("a Hidden entry is listed");
    }
    let startable = app.exec.as_ref().map_or(app.dbus_activatable, |exec| !exec.get().is_empty());
    if !startable {
        return Err("an app has no Exec line and is not started over D-Bus");
    }
    Ok(())
}
