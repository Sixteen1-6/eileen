//! What Resolve's own settings file says of External scripting, the preference that lets other
//! programs in (BUILD.md story E7). Resolve gives no reason when it does not answer, and with
//! this Eileen names the preference only when it is the likely one.
//!
//! The file holds a `key = value` on each line. `System.Scripting.Mode = 1` is Local. A fresh
//! Resolve writes no such line and answers no other program, which was measured on macOS; what
//! its absence means elsewhere is not known for certain.

use std::ffi::OsString;
use std::path::PathBuf;

/// The largest settings file read.
pub const MAX_SETTINGS_BYTES: usize = 4 * 1024 * 1024;
/// The key of the preference.
const MODE: &str = "System.Scripting.Mode";
/// Its value for Local.
const LOCAL: &str = "1";
/// What a file without that key says.
const NO_KEY: Scripting =
    if cfg!(target_os = "macos") { Scripting::Off } else { Scripting::NotLocal };

/// What the settings file says of External scripting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scripting {
    /// Local: programs on this computer may control Resolve.
    Local,
    /// Never set, which is off.
    Off,
    /// The file does not say Local. That does not prove it off: it has a value whose meaning was
    /// not measured, or it was never set on a system where that was not measured.
    NotLocal,
    /// No file, or not one that holds settings.
    #[default]
    Unknown,
}

/// Where Resolve keeps its settings file. `var` reads Eileen's own environment.
#[must_use]
pub fn settings_file(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let folder = |name| var(name).filter(|folder| !folder.is_empty()).map(PathBuf::from);
    let below = |name, inside| folder(name).map(|base| base.join(inside));
    // Resolve takes its settings from the folder in this variable first.
    let settings = folder("BMD_RESOLVE_CONFIG_DIR").or_else(|| {
        if cfg!(windows) {
            below("APPDATA", "Blackmagic Design/DaVinci Resolve/Preferences")
        } else if cfg!(target_os = "macos") {
            below("HOME", "Library/Preferences/Blackmagic Design/DaVinci Resolve")
        } else {
            below("HOME", ".local/share/DaVinciResolve/configs")
        }
    });
    Some(settings?.join("config.dat"))
}

/// What a settings file says. The last line for a key counts, as when the file is added to.
#[must_use]
pub fn scripting(file: &[u8]) -> Scripting {
    // Text in another encoding, or no text at all, would look like a file without the key.
    if file.len() > MAX_SETTINGS_BYTES || file.contains(&0) {
        return Scripting::Unknown;
    }
    let text = String::from_utf8_lossy(file);
    let mut settings = text.lines().rev().filter_map(|line| line.split_once('=')).peekable();
    if settings.peek().is_none() {
        return Scripting::Unknown;
    }
    match settings.find(|(key, _)| key.trim() == MODE) {
        None => NO_KEY,
        Some((_, value)) if value.trim() == LOCAL => Scripting::Local,
        Some(_) => Scripting::NotLocal,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use proptest::prelude::*;

    use super::{MAX_SETTINGS_BYTES, NO_KEY, Scripting, scripting, settings_file};

    const FRESH: &str = "Local.UI.Language = English\nSystem.Memory.Limit = 24\n";

    #[test]
    fn local_scripting_is_read_from_its_key_alone() {
        let with = |line: &str| scripting(format!("{FRESH}{line}\n").as_bytes());
        assert_eq!(with("System.Scripting.Mode = 1"), Scripting::Local);
        assert_eq!(with("System.Scripting.Mode=1\r"), Scripting::Local);
        assert_eq!(with(""), NO_KEY, "a fresh Resolve has no such key");
        assert_eq!(with("System.Scripting.ModeX = 1"), NO_KEY);
        assert_eq!(with("System.Scripting.Mode = 2"), Scripting::NotLocal);
        assert_eq!(with("System.Scripting.Mode = 11"), Scripting::NotLocal);
        assert_eq!(with("System.Scripting.Mode ="), Scripting::NotLocal);
        let twice = "System.Scripting.Mode = 0\nSystem.Scripting.Mode = 1";
        assert_eq!(with(twice), Scripting::Local, "the last line counts");
    }

    #[test]
    fn a_missing_key_means_off_only_where_that_was_measured() {
        let said = scripting(FRESH.as_bytes());
        let off = cfg!(target_os = "macos");
        assert_eq!(said, if off { Scripting::Off } else { Scripting::NotLocal });
    }

    #[test]
    fn a_file_without_settings_says_nothing() {
        for file in ["", "\n\n", "SQLite format 3", "[scripting]\nmode: 1"] {
            assert_eq!(scripting(file.as_bytes()), Scripting::Unknown, "{file}");
        }
        let utf16: Vec<u8> = FRESH.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(scripting(&utf16), Scripting::Unknown, "it cannot be read");
        let mut large = FRESH.as_bytes().to_vec();
        large.resize(MAX_SETTINGS_BYTES, b' ');
        assert_eq!(scripting(&large), NO_KEY);
        large.push(b' ');
        assert_eq!(scripting(&large), Scripting::Unknown);
    }

    #[test]
    fn the_file_is_below_the_users_own_folder() {
        let base = if cfg!(windows) { r"C:\Users\me\AppData\Roaming" } else { "/home/me" };
        let name = if cfg!(windows) { "APPDATA" } else { "HOME" };
        let file = settings_file(|asked| (asked == name).then(|| base.into())).unwrap();
        assert!(file.starts_with(base) && file.ends_with("config.dat"), "{}", file.display());
        let folder = if cfg!(windows) {
            "Blackmagic Design/DaVinci Resolve/Preferences"
        } else if cfg!(target_os = "macos") {
            "Library/Preferences/Blackmagic Design/DaVinci Resolve"
        } else {
            ".local/share/DaVinciResolve/configs"
        };
        assert_eq!(file.parent(), Some(Path::new(base).join(folder).as_path()));
        let moved = settings_file(|asked| Some(format!("/{asked}").into())).unwrap();
        assert_eq!(moved, Path::new("/BMD_RESOLVE_CONFIG_DIR/config.dat"), "Resolve's own rule");
        assert_eq!(settings_file(|_| None), None);
        assert_eq!(settings_file(|_| Some("".into())), None);
    }

    proptest! {
        #[test]
        fn any_bytes_are_read(file in proptest::collection::vec(any::<u8>(), 0..400)) {
            let said = scripting(&file);
            let with = [b"a = b\n", file.as_slice(), b"\nSystem.Scripting.Mode = 1"].concat();
            let local = if file.contains(&0) { Scripting::Unknown } else { Scripting::Local };
            prop_assert_eq!(scripting(&with), local);
            let read = file.contains(&b'=') && !file.contains(&0);
            prop_assert_eq!(said == Scripting::Unknown, !read);
        }
    }
}
