//! Entry points for the fuzz targets this crate owns (BUILD.md section 4.7): `desktop_entry`, a
//! desktop entry file through `eileen-dbus-linux`'s parser, the index's reading of it and the
//! start's of its `Exec` line, with no file and with one, since apps and users write these files;
//! `thumbnail_text`, a thumbnail's PNG file through the reader of its text chunks, since any app
//! of the user's writes the thumbnail cache; and `recent_xbel`, a `recently-used.xbel` file
//! through the reader of its bookmarks, since any app of the user's writes that list too. The seed
//! corpora under `fuzz/corpus/<target>/` replay through them as ordinary tests
//! (`it::fuzz_corpus`). Each returns `Ok` for every input that keeps the invariants it guards and
//! `Err` naming the broken one; it never panics. The tests and the cargo-fuzz targets turn an
//! `Err` into a failure.
//!
//! `desktop_entry` decodes bytes lossily, as `uia_text` decodes them, so every input reaches the
//! parser. An absolute `TryExec` is looked up on the machine the target runs on, which can only
//! move an entry between listed and hidden. The cargo-fuzz targets themselves are
//! `fuzz/fuzz_targets/<target>.rs`, one for each entry here. This crate builds only on Linux, so
//! the corpora replay only there, which is where fuzzing runs.

use std::io::BufReader;
use std::path::Path;

use eileen_dbus_linux::keyfile::{
    ExecArg, KeyFile, Line, boolean, exec_args, list, locale_keys, parse, unescape,
};

use crate::entry::{DesktopEntry, Meaning, interpret};
use crate::launch::Launch;
use crate::recent::{RecentItem, read_bookmarks};
use crate::thumbnail::png::{self, Text};
use crate::{FileError, Session, app_name};

/// The file the bookmark reader's errors name.
const XBEL_FILE: &str = "recently-used.xbel";

/// The problems the bookmark reader describes a file that does not read by, as it writes them:
/// fixed texts, so that an error quotes none of the file. A new problem joins this list once it
/// is checked to quote nothing.
const XBEL_PROBLEMS: [&str; 5] = [
    "not well-formed XML",
    "not UTF-8",
    "a bad entity or character reference",
    "a bad namespace declaration",
    "not an XBEL bookmark file",
];

/// A `recently-used.xbel` file, through the reader of its bookmarks. Read, it gives no more
/// items than the input has `<bookmark` start tags, each a path that is absolute and holds no
/// NUL, with an app name that is not empty when it has one, and the paths and names together
/// hold no more bytes than the input. A file that does not read is `FileError::Invalid` naming
/// the file, its detail one of the reader's fixed problems near a byte within the input, and
/// never an I/O error, since bytes in memory read without one. Read again a byte at a time, as
/// through a buffer that every event straddles, it gives the same answer: the reader streams
/// the file through a buffer, which the fixtures, read whole, never cut.
pub fn recent_xbel(data: &[u8]) -> Result<(), &'static str> {
    let read = read_bookmarks(data);
    if read_bookmarks(BufReader::with_capacity(1, data)) != read {
        return Err("the bookmarks read a byte at a time differ from those read whole");
    }
    match read {
        Ok(items) => check_bookmarks(data, &items),
        Err(error) => check_xbel_error(data, &error),
    }
}

/// `items`, read from `data`, are no more than its `<bookmark` start tags, and each is an
/// absolute path without a NUL and, when it has one, an app name that is not empty; together
/// they hold no more text than `data`. A start tag's name ends at XML's whitespace, `/` or `>`,
/// as quick-xml reads it, so metadata tags such as `<bookmark:application` do not count.
fn check_bookmarks(data: &[u8], items: &[RecentItem]) -> Result<(), &'static str> {
    const TAG: &[u8] = b"<bookmark";
    let tags = data
        .windows(TAG.len() + 1)
        .filter(|window| {
            matches!(window.split_last(), Some((end, name))
                if name == TAG && matches!(end, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'))
        })
        .count();
    if items.len() > tags {
        return Err("more bookmarks than the input has bookmark start tags");
    }
    let mut text = 0_usize;
    for item in items {
        let path = item.path.get();
        if !path.starts_with('/') || path.contains('\0') {
            return Err("a bookmark's path is not absolute or holds a NUL");
        }
        let app = item.app.as_ref().map(|app| app.get().as_str());
        if app.is_some_and(str::is_empty) {
            return Err("a bookmark's app has an empty name");
        }
        text = text.saturating_add(path.len()).saturating_add(app.map_or(0, str::len));
    }
    if text > data.len() {
        return Err("the bookmarks' paths and app names hold more text than the input");
    }
    Ok(())
}

/// `error`, from reading `data`, says the file is invalid, by its name, with one of the reader's
/// fixed problems near a byte within `data`.
fn check_xbel_error(data: &[u8], error: &FileError) -> Result<(), &'static str> {
    let FileError::Invalid { what: XBEL_FILE, detail } = error else {
        return Err("a bookmark file in memory failed other than as invalid");
    };
    let Some((problem, offset)) = detail.rsplit_once(" near byte ") else {
        return Err("an invalid bookmark file's detail does not say near which byte");
    };
    if !XBEL_PROBLEMS.contains(&problem) {
        return Err("an invalid bookmark file's problem is not one of the reader's fixed texts");
    }
    let within = offset.parse::<usize>().is_ok_and(|offset| offset <= data.len());
    if !within {
        return Err("an invalid bookmark file's offset is not a byte within the input");
    }
    Ok(())
}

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

/// The file's own name less `.desktop`, a well-known name: the bus name of an app that says
/// `DBusActivatable`.
const BUS_NAME: &str = "org.example.Fuzzed";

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
/// `Type=Application`, neither `Hidden` nor `NoDisplay`, `Terminal` as written, the file's own
/// name as its bus name exactly when it says `DBusActivatable`, each boolean read as `GLib` reads
/// it, and an `Exec` line or that bus name to start it, which splits and starts as `check_launch`
/// says. An entry whose `Name` cleans to nothing is not listed.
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
/// arguments, with every `$` doubled, as a unit whose name systemd takes, and opens [`FILE`] and
/// [`OTHER_FILE`] as `check_opening` says. The session has no `PATH`, so no program is looked up
/// on the machine the target runs on, and the starts skip the check of the entry's file, which no
/// machine has.
fn check_launch(app: &DesktopEntry) -> Result<(), &'static str> {
    let exec = app.exec.as_ref().map_or("", |exec| exec.get().as_str());
    let unquoted =
        |text: &str| !text.contains(|c: char| " \t".contains(c) || RESERVED.contains(&c));
    let args = exec_args(exec).unwrap_or_default();
    for (at, arg) in args.iter().enumerate() {
        let kept = if arg.quoted { !arg.text.contains('%') } else { unquoted(&arg.text) };
        if !kept || arg.text.contains('\0') || (at == 0 && arg.text.is_empty()) {
            return Err("an Exec argument broke the specification's quoting");
        }
    }
    let opening = [FILE, OTHER_FILE].map(|file| Launch::from_entry(app, &[], Some(file)).ok());
    let Ok(launch) = Launch::from_entry(app, &[], None) else {
        return if opening.iter().all(Option::is_none) {
            Ok(())
        } else {
            Err("a file started a start refused without")
        };
    };
    check_started(&launch)?;
    check_opening(&args, &launch, opening)
}

/// The start runs an absolute program, the first of its arguments, with every `$` doubled, as a
/// unit whose name systemd takes.
fn check_started(launch: &Launch) -> Result<(), &'static str> {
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

/// The file the target opens with each app: spaces, a `$` that systemd would expand, a `%c` that
/// a second expansion would read as a field code, and a character outside ASCII.
const FILE: &str = "/home/sam/Notes 100%c $HOME caf\u{e9}.txt";

/// [`FILE`]'s `file:` URI, every byte outside RFC 3986's unreserved characters and `/`
/// percent-encoded.
const FILE_URI: &str = "file:///home/sam/Notes%20100%25c%20%24HOME%20caf%C3%A9.txt";

/// Another file, whose start tells where the start of [`FILE`] put it, and its URI.
const OTHER_FILE: &str = "/tmp/b";
const OTHER_URI: &str = "file:///tmp/b";

/// Flatpak's markers around the files `flatpak run` forwards.
const MARKERS: [&str; 2] = ["@@u", "@@"];

/// `opening`, the starts that open [`FILE`] and [`OTHER_FILE`], beside `launch`, the start with
/// none, of the `Exec` line `args`: refused for a line with more than one file field code, which
/// the specification allows once; else starts of the same program and app. For a line with no
/// file code they pass no file, so their arguments are the launch's. For a line with one, the
/// file goes in once, as its path (each `$` doubled) for `%f` and `%F` and its URI for `%u` and
/// `%U`, in the one argument where the two starts differ, and Flatpak's markers written outside
/// quotes stay, which the launch drops: taking the file and those markers out gives the launch's.
fn check_opening(
    args: &[ExecArg],
    launch: &Launch,
    opening: [Option<Launch>; 2],
) -> Result<(), &'static str> {
    let codes = file_codes(args);
    if codes.len() > 1 {
        let refused = opening.iter().all(Option::is_none);
        return if refused { Ok(()) } else { Err("a file opened with two file codes") };
    }
    let [Some(opening), Some(other)] = opening else {
        return Err("a start with a file was refused where one with none was not");
    };
    check_started(&opening)?;
    let app = |unit: &str| unit.rsplit_once('@').map(|(app, _random)| app.to_owned());
    if opening.program != launch.program || app(&opening.unit) != app(&launch.unit) {
        return Err("a start with a file runs another program or app");
    }
    let Some(&code) = codes.first() else {
        return if opening.argv == launch.argv && other.argv == launch.argv {
            Ok(())
        } else {
            Err("a file went into an Exec line with no file field code")
        };
    };
    let forms = if code.eq_ignore_ascii_case(&'f') {
        [FILE.replace('$', "$$"), OTHER_FILE.to_owned()]
    } else {
        [FILE_URI.to_owned(), OTHER_URI.to_owned()]
    };
    let taken = taken_out(&forms, &opening.argv, &other.argv)
        .ok_or("a start with a file does not hold it once, in its code's form")?;
    let marker = |text: &str| MARKERS.contains(&text);
    let markers = |argv: &[String]| argv.iter().filter(|arg| marker(arg)).count();
    let written = args.iter().skip(1).filter(|arg| !arg.quoted && marker(&arg.text)).count();
    let unmarked = |argv: &[String]| -> Vec<String> {
        argv.iter().filter(|arg| !marker(arg)).cloned().collect()
    };
    if markers(&taken) != markers(&launch.argv) + written
        || unmarked(&taken) != unmarked(&launch.argv)
    {
        return Err("a start with a file differs from one with none but for the file and markers");
    }
    Ok(())
}

/// `opening` with the file taken out of the argument it went in, which goes if left empty: the
/// one argument where `opening` and `other`, the same start with another file, differ, and where
/// putting `forms[1]` for one `forms[0]` gives `other`'s.
fn taken_out(forms: &[String; 2], opening: &[String], other: &[String]) -> Option<Vec<String>> {
    let [form, other_form] = forms;
    let mut differ = opening.iter().zip(other).enumerate().filter(|(_at, (arg, its))| arg != its);
    let (at, (arg, its)) = differ.next()?;
    if differ.next().is_some() || opening.len() != other.len() {
        return None;
    }
    let swapped = |&(start, _form): &(usize, &str)| {
        let mut swapped = arg.clone();
        swapped.replace_range(start..start + form.len(), other_form);
        swapped == *its
    };
    let (start, _form) = arg.match_indices(form.as_str()).find(swapped)?;
    let mut rest = arg.clone();
    rest.replace_range(start..start + form.len(), "");
    let mut argv = opening.to_vec();
    if rest.is_empty() {
        argv.remove(at);
    } else if let Some(slot) = argv.get_mut(at) {
        *slot = rest;
    }
    Some(argv)
}

/// The file field codes the arguments after the program hold outside quotes, the specification's
/// `f`, `F`, `u` and `U`, each `%%` read as the `%` it gives: within the text between two, each
/// `%` is a code's.
fn file_codes(args: &[ExecArg]) -> Vec<char> {
    let codes = |part: &str| -> Vec<char> {
        let after = |(at, _percent): (usize, &str)| part.get(at + 1..)?.chars().next();
        part.match_indices('%').filter_map(after).filter(|code| "fFuU".contains(*code)).collect()
    };
    let unquoted = args.iter().skip(1).filter(|arg| !arg.quoted);
    unquoted.flat_map(|arg| arg.text.split("%%").flat_map(codes).collect::<Vec<_>>()).collect()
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
    // The first unlocalized line of a key decides, as the index reads every key, `Type` is
    // compared exactly and a boolean reads as `GLib` reads it.
    let line = |key: &str| lines.iter().find(|line| line.key == key && line.locale.is_none());
    let flag = |key: &str| line(key).is_some_and(|line| boolean(&line.raw) == Some(true));
    if line("Type").is_none_or(|line| line.raw != "Application") {
        return Err("an app's file does not say Type=Application");
    }
    if flag("Hidden") || flag("NoDisplay") {
        return Err("a Hidden or NoDisplay entry is listed");
    }
    if app.terminal != flag("Terminal") {
        return Err("an app's terminal is not what its Terminal line says");
    }
    if app.bus_name.as_deref() != flag("DBusActivatable").then_some(BUS_NAME) {
        return Err(
            "an app's bus name is not its file's name exactly when it says DBusActivatable",
        );
    }
    let startable =
        app.exec.as_ref().is_some_and(|exec| !exec.get().is_empty()) || app.bus_name.is_some();
    if !startable {
        return Err("an app has no Exec line and is not started over D-Bus");
    }
    Ok(())
}
