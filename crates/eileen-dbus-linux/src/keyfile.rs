//! The desktop entry file format (the XDG Desktop Entry Specification, version 1.5): groups of
//! `Key=Value` lines, keys with an optional `[locale]`, and the escapes of string values.
//!
//! Eileen reads the format itself: the `freedesktop-desktop-entry` crate is MPL-2.0, which
//! `deny.toml` does not allow (docs/LINUX.md section 4). `eileen-apps-linux` reads its app index
//! with it, starts an app from the arguments [`exec_args`] splits its `Exec` line into, and owns
//! its fuzz target, `desktop_entry`; `eileen-shell-linux` reads a desktop entry's target with it,
//! and `mimeapps.list` and `mimeinfo.cache`, whose keys are MIME types ([`Keys::MimeTypes`]).

use std::iter::Peekable;
use std::str::Chars;

/// The characters the specification reserves in `Exec` beside the blanks that end an argument:
/// an argument holds them only quoted.
const RESERVED: [char; 17] =
    ['"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(', ')', '`', '\n'];

/// One `Key[locale]=value` line of a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The key, such as `Name`.
    pub key: String,
    /// The locale in brackets, such as `de_DE@euro`, for a localized key.
    pub locale: Option<String>,
    /// The value as written, escapes unresolved.
    pub raw: String,
}

/// A parsed file: its groups in order, each with its lines in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyFile {
    /// `(group name, lines)`.
    pub groups: Vec<(String, Vec<Line>)>,
}

impl KeyFile {
    /// The lines of the first group called `name`.
    #[must_use]
    pub fn group(&self, name: &str) -> Option<&[Line]> {
        self.groups.iter().find(|(group, _)| group == name).map(|(_, lines)| lines.as_slice())
    }
}

/// Which keys a file's lines may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys {
    /// A desktop entry's, as the specification allows them: ASCII letters, digits and `-`.
    Entry,
    /// MIME types, as `mimeapps.list` and `mimeinfo.cache` key their lines (`image/svg+xml`,
    /// `x-scheme-handler/https`): a desktop entry's characters, `/`, and the rest of RFC 6838's
    /// name characters, `!#$&^_.+`.
    MimeTypes,
}

impl Keys {
    /// Whether `byte` may be part of a key.
    const fn allows(self, byte: u8) -> bool {
        byte.is_ascii_alphanumeric()
            || byte == b'-'
            || (matches!(self, Self::MimeTypes)
                && matches!(byte, b'/' | b'!' | b'#' | b'$' | b'&' | b'^' | b'_' | b'.' | b'+'))
    }
}

/// Parses a desktop entry file. `None` when a line before the first group, a group name the
/// format does not allow, or a line that is neither a group header, a `Key=Value` line, a
/// comment nor blank, makes it malformed.
///
/// Only the blanks `GLib`'s `KeyFile` trims are trimmed (measured on `GLib` 2.80): ASCII
/// whitespace but the vertical tab at a line's start, before the `=` and after it, and a space,
/// tab or carriage return after a group's `]`. Any other space, such as U+00A0 or U+2003, is
/// part of what it is next to, as `GLib` keeps it, so a value never reads as one `GLib` reads
/// otherwise.
#[must_use]
pub fn parse(text: &str) -> Option<KeyFile> {
    parse_keys(text, Keys::Entry)
}

/// [`parse`] for a file whose keys are of the kind `keys` names: a key with any other character
/// makes the file malformed.
#[must_use]
pub fn parse_keys(text: &str, keys: Keys) -> Option<KeyFile> {
    let mut file = KeyFile::default();
    for line in text.lines() {
        let line = line.trim_ascii_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.trim_end_matches([' ', '\t', '\r']).strip_suffix(']'))
        {
            if !is_group_name(name) {
                return None;
            }
            file.groups.push((name.to_owned(), Vec::new()));
            continue;
        }
        let (key, value) = line.split_once('=')?;
        let (_, lines) = file.groups.last_mut()?;
        let key = key.trim_ascii_end();
        let (key, locale) = match key.split_once('[') {
            Some((key, rest)) => (key, Some(rest.strip_suffix(']')?.to_owned())),
            None => (key, None),
        };
        if key.is_empty() || !key.bytes().all(|byte| keys.allows(byte)) {
            return None;
        }
        lines.push(Line { key: key.to_owned(), locale, raw: value.trim_ascii_start().to_owned() });
    }
    Some(file)
}

/// Whether `name` may name a group: not empty, and none of the `[`, `]` and control characters
/// the specification excludes. Characters beyond ASCII are allowed, as `GLib` allows them.
fn is_group_name(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(|c| matches!(c, '[' | ']') || c.is_ascii_control())
}

/// Resolves a string value's escapes: `\s`, `\n`, `\t`, `\r` and `\\`. An unknown escape is
/// kept as written.
#[must_use]
pub fn unescape(raw: &str) -> String {
    unescaped(raw).collect()
}

/// [`unescape`]'s characters one at a time, so that a reader that needs only the first few, as
/// the app index's name cleaner, stops there.
pub fn unescaped(raw: &str) -> impl Iterator<Item = char> + '_ {
    let mut chars = raw.chars();
    // The character after a backslash whose escape is unknown, kept after the backslash.
    let mut pending = None;
    std::iter::from_fn(move || {
        if let Some(c) = pending.take() {
            return Some(c);
        }
        let c = chars.next()?;
        if c != '\\' {
            return Some(c);
        }
        Some(match chars.next() {
            Some('s') => ' ',
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            // An escaped backslash, or a lone one at the end, is one backslash.
            Some('\\') | None => '\\',
            Some(other) => {
                pending = Some(other);
                '\\'
            }
        })
    })
}

/// Splits a list value at its unescaped semicolons (`\;` is a semicolon inside an item),
/// resolving each item's escapes and dropping empty items.
#[must_use]
pub fn list(raw: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut item = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(';') => item.push(';'),
                Some(other) => {
                    item.push('\\');
                    item.push(other);
                }
                None => item.push('\\'),
            },
            ';' => items.push(std::mem::take(&mut item)),
            other => item.push(other),
        }
    }
    items.push(item);
    items.into_iter().map(|item| unescape(&item)).filter(|item| !item.is_empty()).collect()
}

/// A boolean value as `GLib` reads it (`g_key_file_parse_value_as_boolean`, `GLib` 2.80), which
/// GNOME's menu reads `Hidden`, `NoDisplay`, `Terminal` and `DBusActivatable` with: `true` or `1`
/// is true and `false` or `0` false, with any ASCII blanks after it, which the parser keeps;
/// `None` for anything else, which `GLib` reads as false. The specification allows only `true`
/// and `false`.
#[must_use]
pub fn boolean(raw: &str) -> Option<bool> {
    match raw.trim_ascii_end() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// The user's locale for messages, as the C library chooses it: `LC_ALL`, then `LC_MESSAGES`,
/// then `LANG`; `None` for `C`, `POSIX` or nothing set.
#[must_use]
pub fn messages_locale(
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
) -> Option<String> {
    let value =
        [lc_all, lc_messages, lang].into_iter().flatten().find(|value| !value.is_empty())?;
    (value != "C" && value != "POSIX" && !value.starts_with("C.")).then(|| value.to_owned())
}

/// The keys to try for `locale` (`lang_COUNTRY.ENCODING@MODIFIER`), most specific first, as the
/// specification orders them: `lang_COUNTRY@MODIFIER`, `lang_COUNTRY`, `lang@MODIFIER`,
/// `lang`. The encoding is ignored.
#[must_use]
pub fn locale_keys(locale: &str) -> Vec<String> {
    let (rest, modifier) = match locale.split_once('@') {
        Some((rest, modifier)) => (rest, Some(modifier)),
        None => (locale, None),
    };
    let rest = rest.split_once('.').map_or(rest, |(before, _)| before);
    let (lang, country) = match rest.split_once('_') {
        Some((lang, country)) => (lang, Some(country)),
        None => (rest, None),
    };
    let mut keys = Vec::new();
    if let (Some(country), Some(modifier)) = (country, modifier) {
        keys.push(format!("{lang}_{country}@{modifier}"));
    }
    if let Some(country) = country {
        keys.push(format!("{lang}_{country}"));
    }
    if let Some(modifier) = modifier {
        keys.push(format!("{lang}@{modifier}"));
    }
    keys.push(lang.to_owned());
    keys
}

/// The raw value of `key` in `lines` for the first matching locale key, else the unlocalized
/// one.
#[must_use]
pub fn localized<'l>(lines: &'l [Line], key: &str, locales: &[String]) -> Option<&'l str> {
    locales
        .iter()
        .find_map(|locale| {
            lines.iter().find(|line| line.key == key && line.locale.as_deref() == Some(locale))
        })
        .or_else(|| lines.iter().find(|line| line.key == key && line.locale.is_none()))
        .map(|line| line.raw.as_str())
}

/// One argument of an `Exec` value, as [`exec_args`] splits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecArg {
    /// The argument: a quoted one without its quotes, its escapes resolved; an unquoted one as
    /// written, its field codes (`%U`, `%%`) still in it.
    pub text: String,
    /// Whether it was written in double quotes, where the specification allows no field code.
    pub quoted: bool,
}

/// Splits `exec`, an `Exec` value with its string escapes resolved ([`unescape`]), into its
/// arguments as the specification quotes them: spaces or tabs between them, each either quoted
/// whole in `"..."` (with `\"`, `` \` ``, `\$` and `\\`) or unquoted, field codes kept as written.
/// The first is the program. A blank value has none. Refused, with the reason: a NUL anywhere, an
/// unclosed quote, any other escape, an unescaped `$` or `` ` `` in quotes, a `%` in quotes (the
/// specification leaves a field code there undefined), a quote that does not end its argument, a
/// reserved character outside quotes, and an empty program. It reads the program as
/// `eileen-shell-linux`'s `paths::entry` reads it, which a property test there checks.
pub fn exec_args(exec: &str) -> Result<Vec<ExecArg>, &'static str> {
    if exec.contains('\0') {
        return Err("a NUL in Exec");
    }
    let mut args = Vec::new();
    let mut chars = exec.chars().peekable();
    loop {
        while chars.next_if(|&c| c == ' ' || c == '\t').is_some() {}
        let arg = match chars.peek() {
            None => return Ok(args),
            Some('"') => quoted(&mut chars)?,
            Some(_) => unquoted(&mut chars)?,
        };
        if args.is_empty() && arg.text.is_empty() {
            return Err("an empty Exec program");
        }
        args.push(arg);
    }
}

/// The quoted argument `chars` starts with, from its opening quote.
fn quoted(chars: &mut Peekable<Chars<'_>>) -> Result<ExecArg, &'static str> {
    let _quote = chars.next();
    let mut text = String::new();
    loop {
        match chars.next() {
            Some('"') => break,
            Some('\\') => match chars.next() {
                Some(escaped @ ('"' | '`' | '$' | '\\')) => text.push(escaped),
                _ => return Err("an escape Exec does not allow"),
            },
            Some('$' | '`') => return Err("an unescaped $ or ` in Exec quotes"),
            Some('%') => return Err("a field code in Exec quotes"),
            Some(other) => text.push(other),
            None => return Err("an unclosed quote in Exec"),
        }
    }
    if !matches!(chars.peek(), None | Some(' ' | '\t')) {
        return Err("an Exec quote that does not end its argument");
    }
    Ok(ExecArg { text, quoted: true })
}

/// The unquoted argument `chars` starts with, to the next blank.
fn unquoted(chars: &mut Peekable<Chars<'_>>) -> Result<ExecArg, &'static str> {
    let mut text = String::new();
    while let Some(c) = chars.next_if(|&c| c != ' ' && c != '\t') {
        if RESERVED.contains(&c) {
            return Err("a reserved character outside Exec quotes");
        }
        text.push(c);
    }
    Ok(ExecArg { text, quoted: false })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{
        ExecArg, Keys, boolean, exec_args, list, locale_keys, localized, messages_locale, parse,
        parse_keys, unescape, unescaped,
    };

    const FILE: &str = "# A comment\n[Desktop Entry]\nType=Application\nName=Calculator\n\
                        Name[de]=Taschenrechner\nName[pt_BR]=Calculadora\n  Exec = gnome-calculator\n\
                        \n[Desktop Action new]\nName=New\n";

    #[test]
    fn groups_keys_and_locales_parse() {
        let file = parse(FILE).unwrap();
        assert_eq!(file.groups.len(), 2, "two groups");
        let entry = file.group("Desktop Entry").unwrap();
        assert_eq!(entry.len(), 5, "five lines");
        assert_eq!(entry[2].locale.as_deref(), Some("de"), "a localized key");
        assert_eq!(entry[4].key, "Exec", "spaces around = are ignored");
        assert_eq!(entry[4].raw, "gnome-calculator", "and so is the space after it");
        assert!(file.group("Desktop Action new").is_some(), "an action group");
    }

    #[test]
    fn malformed_files_are_refused() {
        assert!(parse("Name=Orphan\n[Desktop Entry]\n").is_none(), "a key before any group");
        assert!(parse("[Desktop Entry]\nnot a key line\n").is_none(), "no equals sign");
        assert!(parse("[Desktop Entry]\nName[de=Broken\n").is_none(), "an unclosed locale");
        assert!(parse("[Desktop Entry]\nBad Key=1\n").is_none(), "a space in a key");
        assert!(parse("[Desktop]Entry]\nName=x\n").is_none(), "a bracket in a group name");
        assert!(parse("[]\nName=x\n").is_none(), "an empty group name");
        assert!(parse("[Desktop\u{1}Entry]\n").is_none(), "a control character in a group name");
        assert!(parse("[Desktop Action \u{d6}ffnen]\n").is_some(), "beyond ASCII, as GLib allows");
    }

    #[test]
    fn mime_type_keys_parse_only_in_their_own_mode() {
        let text = "[Default Applications]\nimage/svg+xml=a.desktop;\n\
                    application/vnd.ms-excel.sheet.macroEnabled.12=b.desktop\n\
                    x-scheme-handler/https=c.desktop\napplication/x-zip_compressed=d.desktop\n";
        let file = parse_keys(text, Keys::MimeTypes).unwrap();
        let keys: Vec<&str> =
            file.group("Default Applications").unwrap().iter().map(|l| l.key.as_str()).collect();
        let expected = [
            "image/svg+xml",
            "application/vnd.ms-excel.sheet.macroEnabled.12",
            "x-scheme-handler/https",
            "application/x-zip_compressed",
        ];
        assert_eq!(keys, expected, "every MIME type, in order");
        assert!(parse(text).is_none(), "a desktop entry's keys take none of them");
        for key in ["text/pl ain", "text/plain;x", "text/pl\u{e4}in", "text\\plain", "a/b@c"] {
            let line = format!("[Added Associations]\n{key}=a.desktop\n");
            assert!(parse_keys(&line, Keys::MimeTypes).is_none(), "{key:?} is no MIME type");
        }
        let entry = parse_keys("[Desktop Entry]\nName[de]=x\n", Keys::MimeTypes).unwrap();
        assert_eq!(entry.groups[0].1[0].locale.as_deref(), Some("de"), "a locale still parses");
    }

    #[test]
    fn only_the_blanks_glib_trims_are_trimmed() {
        let value = |text: &str| parse(text).and_then(|file| Some(file.group("A")?[0].raw.clone()));
        assert_eq!(value("[A]\nExec=\u{a0}/usr/bin/x\n").as_deref(), Some("\u{a0}/usr/bin/x"));
        assert_eq!(value("[A]\nURL=\u{2003}file:///x\n").as_deref(), Some("\u{2003}file:///x"));
        assert_eq!(value("[A]\nExec=\u{b}/x\n").as_deref(), Some("\u{b}/x"), "a vertical tab");
        assert_eq!(value("[A]\nExec= \t\u{c}\r/x\n").as_deref(), Some("/x"), "ASCII blanks");
        assert_eq!(value("[A]\n \t\u{c}Exec \t\u{c}=/x\n").as_deref(), Some("/x"), "the key's");
        for line in ["\u{a0}Exec=/x", "\u{b}Exec=/x", "Exec\u{a0}=/x", "Exec\u{2003}=/x"] {
            assert!(parse(&format!("[A]\n{line}\n")).is_none(), "a key GLib reads as another");
        }
        assert!(parse("[A] \t\r\nK=v\n").is_some(), "a space, tab or CR after the group");
        for after in ["\u{a0}", "\u{b}", "\u{c}"] {
            assert!(parse(&format!("[A]{after}\nK=v\n")).is_none(), "GLib refuses {after:?}");
        }
    }

    #[test]
    fn escapes_and_lists_resolve() {
        assert_eq!(unescape(r"Foo\sBar\\Baz\tTab"), "Foo Bar\\Baz\tTab", "escapes");
        assert_eq!(unescape(r"keep\x"), r"keep\x", "an unknown escape is kept");
        assert_eq!(unescape(r"end\"), r"end\", "a lone backslash at the end is kept");
        let first: String = unescaped(r"a\sb\qc").take(4).collect();
        assert_eq!(first, r"a b\", "one character at a time");
        assert_eq!(
            list(r"calc;math\;sums;;arithmetic;"),
            ["calc", "math;sums", "arithmetic"],
            "a list"
        );
        assert_eq!(list(""), Vec::<String>::new(), "an empty list");
    }

    #[test]
    fn a_boolean_reads_as_glib_reads_it() {
        // GLib 2.80.0's `g_desktop_app_info_get_boolean` read each as true or false, as here, on
        // 2026-12-18; it reads no boolean as false, which its source (`glib_boolean`) tells apart.
        for raw in ["true", "1", "true \t", "1\u{c}\r\n"] {
            assert_eq!(boolean(raw), Some(true), "{raw:?}");
        }
        for raw in ["false", "0", "0 "] {
            assert_eq!(boolean(raw), Some(false), "{raw:?}");
        }
        for raw in ["", "t", "True", "yes", "on", "2", "true\u{a0}", "true\u{b}", "1 x", "\u{b}1"] {
            assert_eq!(boolean(raw), None, "{raw:?}: GLib reads it as false");
        }
    }

    /// `GLib` 2.80's `g_key_file_parse_value_as_boolean` (`gkeyfile.c`) as it is written, for a
    /// value without a NUL: the value up to its last byte that `g_ascii_isspace` does not take,
    /// compared with each word by `strcmp_sized`, a `strncmp` over the longer of the two.
    fn glib_boolean(raw: &str) -> Option<bool> {
        let bytes = raw.as_bytes();
        let space = |byte: u8| matches!(byte, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ');
        let length = bytes.iter().rposition(|byte| !space(*byte)).map_or(0, |at| at + 1);
        let byte = |text: &[u8], at: usize| text.get(at).copied().unwrap_or(0);
        let same = |word: &str| {
            (0..length.max(word.len())).all(|at| byte(bytes, at) == byte(word.as_bytes(), at))
        };
        if same("true") || same("1") {
            Some(true)
        } else if same("false") || same("0") {
            Some(false)
        } else {
            None
        }
    }

    /// One list item as a writer escapes it: a backslash, semicolon, newline, tab and carriage
    /// return as `\\`, `\;`, `\n`, `\t` and `\r`.
    fn escape_item(item: &str) -> String {
        let mut out = String::with_capacity(item.len());
        for c in item.chars() {
            match c {
                '\\' => out.push_str(r"\\"),
                ';' => out.push_str(r"\;"),
                '\n' => out.push_str(r"\n"),
                '\t' => out.push_str(r"\t"),
                '\r' => out.push_str(r"\r"),
                _ => out.push(c),
            }
        }
        out
    }

    /// A list item, never empty, often made of the characters a list escapes.
    fn item() -> impl Strategy<Value = String> {
        prop_oneof![
            "[a-z;\\\\ \t\n\r]{1,8}",
            any::<String>().prop_filter("an item is never empty", |item| !item.is_empty()),
        ]
    }

    proptest! {
        #[test]
        fn parsing_any_text_in_either_mode_never_panics(text in any::<String>()) {
            let entry = parse(&text);
            let mime = parse_keys(&text, Keys::MimeTypes);
            // Every key a desktop entry may have is a MIME type key too.
            prop_assert!(entry.is_none() || mime.is_some());
        }

        #[test]
        fn a_list_splits_what_an_escaping_join_wrote(
            items in prop::collection::vec(item(), 0..6),
            terminated in any::<bool>(),
        ) {
            let escaped: Vec<String> = items.iter().map(|item| escape_item(item)).collect();
            let mut raw = escaped.join(";");
            if terminated {
                raw.push(';');
            }
            prop_assert_eq!(list(&raw), items);
        }

        #[test]
        fn a_boolean_reads_as_glibs_source_reads_it(
            raw in prop_oneof![
                concat!(
                    "[ \t\u{b}\u{c}\r\n\u{a0}]{0,2}",
                    "(true|false|1|0|tru|t|10|yes)?",
                    "[ \t\u{b}\u{c}\r\n\u{a0}x]{0,3}",
                ),
                any::<String>().prop_map(|raw| raw.replace('\0', "")),
            ],
        ) {
            prop_assert_eq!(boolean(&raw), glib_boolean(&raw), "{:?}", raw);
        }

        #[test]
        fn locale_keys_end_with_the_bare_language(
            locale in prop_oneof!["[a-zA-Z_.@-]{0,16}", any::<String>()],
        ) {
            let keys = locale_keys(&locale);
            let language = locale.split(['_', '.', '@']).next().unwrap_or_default();
            prop_assert!(keys.len() <= 4, "{:?}", keys);
            prop_assert_eq!(keys.last().map(String::as_str), Some(language));
        }
    }

    /// An unquoted argument.
    fn plain(text: &str) -> ExecArg {
        ExecArg { text: text.to_owned(), quoted: false }
    }

    /// A quoted argument, as it reads without its quotes.
    fn quoted(text: &str) -> ExecArg {
        ExecArg { text: text.to_owned(), quoted: true }
    }

    #[test]
    fn an_exec_line_splits_into_its_arguments_with_field_codes_kept() {
        assert_eq!(exec_args("firefox %u"), Ok(vec![plain("firefox"), plain("%u")]), "a code kept");
        assert_eq!(
            exec_args(" \"/opt/My App/run\"\t--name=%c \"a \\\"b\\\" \\` \\$ \\\\ c\" \"\" 100%%"),
            Ok(vec![
                quoted("/opt/My App/run"),
                plain("--name=%c"),
                quoted(r#"a "b" ` $ \ c"#),
                quoted(""),
                plain("100%%"),
            ]),
            "blanks between, quotes removed and their escapes resolved, an empty argument kept"
        );
        assert_eq!(
            exec_args("flatpak run --file-forwarding org.videolan.VLC @@u %U @@").map(|a| a.len()),
            Ok(7),
            "Flatpak's markers are arguments"
        );
        assert_eq!(exec_args(" \t "), Ok(Vec::new()), "a blank line has none");
        assert_eq!(exec_args(""), Ok(Vec::new()), "nor an empty one");
    }

    #[test]
    fn an_exec_line_a_launcher_could_read_otherwise_is_refused() {
        for (exec, reason) in [
            ("x\0y", "a NUL in Exec"),
            (r#""/opt/x"#, "an unclosed quote in Exec"),
            (r#""/opt/\x""#, "an escape Exec does not allow"),
            (r#""$HOME/x""#, "an unescaped $ or ` in Exec quotes"),
            ("\"/opt/`id`\"", "an unescaped $ or ` in Exec quotes"),
            (r#"x "%f""#, "a field code in Exec quotes"),
            (r#""/opt/x"y"#, "an Exec quote that does not end its argument"),
            (r#"x a"b""#, "a reserved character outside Exec quotes"),
            ("x ~/notes", "a reserved character outside Exec quotes"),
            ("sh -c 'echo hi'", "a reserved character outside Exec quotes"),
            ("x a;b", "a reserved character outside Exec quotes"),
            ("x\ny", "a reserved character outside Exec quotes"),
            (r#""" --flag"#, "an empty Exec program"),
        ] {
            assert_eq!(exec_args(exec), Err(reason), "{exec:?}");
        }
    }

    /// `text` quoted as the specification quotes an argument.
    fn quote(text: &str) -> String {
        let mut out = "\"".to_owned();
        for c in text.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
        out
    }

    proptest! {
        #[test]
        fn splitting_any_exec_line_never_panics_and_keeps_its_rules(
            exec in prop_oneof!["[ \t\"\\\\$`%a~;\n\0]{0,10}", any::<String>()],
        ) {
            if let Ok(args) = exec_args(&exec) {
                prop_assert!(args.first().is_none_or(|program| !program.text.is_empty()));
                for arg in &args {
                    prop_assert!(!arg.text.contains('\0'), "{:?}", arg);
                    let reserved = |c: char| c == ' ' || c == '\t' || super::RESERVED.contains(&c);
                    prop_assert!(!arg.quoted || !arg.text.contains('%'), "{:?}", arg);
                    prop_assert!(arg.quoted || !arg.text.contains(reserved), "{:?}", arg);
                }
            }
        }

        #[test]
        fn an_exec_line_gives_back_the_arguments_it_was_written_from(
            program in "[^%\0]{1,8}",
            rest in prop::collection::vec("[^%\0]{0,8}", 0..4),
        ) {
            let texts: Vec<String> = std::iter::once(program).chain(rest).collect();
            let exec: Vec<String> = texts.iter().map(|text| quote(text)).collect();
            let expected: Vec<ExecArg> = texts.iter().map(|text| quoted(text)).collect();
            prop_assert_eq!(exec_args(&exec.join(" ")), Ok(expected));
        }
    }

    #[test]
    fn locales_are_tried_most_specific_first() {
        assert_eq!(
            locale_keys("sr_YU.UTF-8@Latn"),
            ["sr_YU@Latn", "sr_YU", "sr@Latn", "sr"],
            "the specification's order, encoding dropped"
        );
        assert_eq!(locale_keys("de"), ["de"], "a bare language");
        let file = parse(FILE).unwrap();
        let entry = file.group("Desktop Entry").unwrap();
        assert_eq!(
            localized(entry, "Name", &locale_keys("de_AT.UTF-8")),
            Some("Taschenrechner"),
            "de"
        );
        assert_eq!(localized(entry, "Name", &locale_keys("pt_BR")), Some("Calculadora"), "pt_BR");
        assert_eq!(
            localized(entry, "Name", &locale_keys("fr_FR")),
            Some("Calculator"),
            "the default"
        );
    }

    #[test]
    fn the_messages_locale_follows_the_c_library() {
        assert_eq!(
            messages_locale(None, None, Some("de_DE.UTF-8")).as_deref(),
            Some("de_DE.UTF-8"),
            "LANG"
        );
        assert_eq!(
            messages_locale(Some("fr_FR"), None, Some("de_DE")).as_deref(),
            Some("fr_FR"),
            "LC_ALL wins"
        );
        assert_eq!(
            messages_locale(Some(""), Some("es_ES"), None).as_deref(),
            Some("es_ES"),
            "empty is unset"
        );
        assert_eq!(messages_locale(None, None, Some("C.UTF-8")), None, "C");
        assert_eq!(messages_locale(None, None, None), None, "nothing set");
    }
}
