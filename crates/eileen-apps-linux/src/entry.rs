//! What one desktop entry file means for the app index: a visible app, an app this desktop does
//! not show, or a deletion that hides the same app in lower-precedence folders.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use eileen_contracts::ids::Personal;
use eileen_dbus_linux::keyfile::{KeyFile, Line, boolean, list, localized, unescape, unescaped};
use zbus::names::WellKnownName;

use crate::{AppKind, Session, app_name};

/// An application's desktop entry, as the index keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    /// The desktop file ID: the file's path under `applications/` with `/` as `-`, such as
    /// `org.gnome.Calculator.desktop` or `kde4-kate.desktop`.
    pub id: String,
    /// `Name`, localized and cleaned (the `app_name` module's rule): one line of at most 256
    /// characters, with no control, format or default ignorable character but a joiner with a
    /// job or a variation selector after a character outside ASCII.
    pub name: String,
    /// `GenericName`, localized: what kind of app it is, such as "Web Browser".
    pub generic_name: Option<String>,
    /// `Keywords`, localized.
    pub keywords: Vec<String>,
    /// `Exec` as written, field codes (`%U`) included; `None` for an app started over D-Bus.
    /// A user's own entry can name their files, so it is personal.
    pub exec: Option<Personal<String>>,
    /// `Icon`, which `Exec`'s `%i` passes to the app.
    pub icon: Option<String>,
    /// `Path`: the folder the app runs in, which may be under the user's home folder.
    pub working_dir: Option<Personal<String>>,
    /// `Terminal`: the app runs in a terminal.
    pub terminal: bool,
    /// The well-known name the app is started at over D-Bus (`org.freedesktop.Application`), for
    /// an entry that says `DBusActivatable=true`: its file's own name less `.desktop`, as the
    /// specification's D-Bus Activation section and `GLib` name it, so an entry in a subfolder
    /// answers at its file's name, not its desktop file ID. `None` when that is not a well-known
    /// name, and the app is not D-Bus activatable: `GLib` starts it from `Exec`.
    pub bus_name: Option<String>,
    /// `StartupWMClass`: the class of the app's windows, which ties a window to its entry.
    pub startup_wm_class: Option<String>,
    /// Packaged (Flatpak, Snap) or a classic desktop app.
    pub kind: AppKind,
    /// The file, which may be under the user's home folder.
    pub path: Personal<PathBuf>,
}

/// What a file means for its desktop file ID.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "one lives at a time, for the file just read, and its entry moves into the index"
)]
pub(crate) enum Meaning {
    /// An app to list.
    App(DesktopEntry),
    /// The ID exists here, so it hides the same ID further down, but nothing is listed: a
    /// `Hidden` entry, one this desktop does not show, one whose `TryExec` is missing, or one
    /// that says `DBusActivatable=true` with neither `Exec` nor a bus name to start it.
    Masked,
}

/// Interprets a parsed file found at `path` with the desktop file ID `id`; `None` for a file
/// that is not a valid application entry, which leaves lower folders' entries visible. A `Name`
/// that nothing is left of once cleaned is no `Name`, and `Type` must be `Application` exactly,
/// as `GLib` compares it. An entry with no `Exec` needs a bus name: one that says
/// `DBusActivatable=true` from a file whose name is no well-known name, which `GLib` lists but
/// cannot start ("didn't specify Exec field"), is masked, so its ID hides the copies below it,
/// as `GLib`'s does, and no copy the user shadowed is started.
pub(crate) fn interpret(
    file: &KeyFile,
    id: &str,
    path: &Path,
    packaged: bool,
    session: &Session,
) -> Option<Meaning> {
    let lines = file.group("Desktop Entry")?;
    let raw = |key: &str| lines.iter().find(|line| line.key == key && line.locale.is_none());
    // A boolean reads as `GLib` reads it, `1` as true too, as GNOME's menu reads these keys.
    let flag = |key: &str| raw(key).is_some_and(|line| boolean(&line.raw) == Some(true));
    let text = |key: &str| raw(key).map(|line| unescape(&line.raw)).filter(|text| !text.is_empty());
    if flag("Hidden") {
        return Some(Meaning::Masked);
    }
    // The parser trims the blanks before a value that `GLib` trims; `GLib` keeps those after it.
    if raw("Type").map(|line| line.raw.as_str()) != Some("Application") {
        return None;
    }
    let name = localized(lines, "Name", &session.locales)
        .and_then(|value| app_name::clean(unescaped(value)))?;
    let exec = text("Exec");
    let activatable = flag("DBusActivatable");
    let bus_name = if activatable { bus_name(path) } else { None };
    if exec.is_none() && bus_name.is_none() {
        return activatable.then_some(Meaning::Masked);
    }
    if flag("NoDisplay") || !shown_here(lines, session) || !try_exec_found(raw("TryExec"), session)
    {
        return Some(Meaning::Masked);
    }
    let packaged = packaged || raw("X-Flatpak").is_some() || raw("X-SnapInstanceName").is_some();
    Some(Meaning::App(DesktopEntry {
        id: id.to_owned(),
        name,
        generic_name: localized(lines, "GenericName", &session.locales).map(unescape),
        keywords: localized(lines, "Keywords", &session.locales).map(list).unwrap_or_default(),
        exec: exec.map(Personal::new),
        icon: text("Icon"),
        working_dir: text("Path").map(Personal::new),
        terminal: flag("Terminal"),
        bus_name,
        startup_wm_class: raw("StartupWMClass").map(|line| unescape(&line.raw)),
        kind: if packaged { AppKind::Packaged } else { AppKind::Desktop },
        path: Personal::new(path.to_path_buf()),
    }))
}

/// The well-known name of a D-Bus-activatable app whose entry is the file `path`: the file's
/// name less `.desktop`, when that is a well-known name, as `GLib` 2.80 takes it
/// (`g_desktop_app_info_load_from_keyfile`: `g_dbus_is_name`, and not a unique name).
fn bus_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?.strip_suffix(".desktop")?;
    WellKnownName::try_from(name).is_ok().then(|| name.to_owned())
}

/// `OnlyShowIn` and `NotShowIn` against the session's desktops (`XDG_CURRENT_DESKTOP`).
fn shown_here(lines: &[Line], session: &Session) -> bool {
    let names = |key: &str| {
        lines
            .iter()
            .find(|line| line.key == key && line.locale.is_none())
            .map(|line| list(&line.raw))
    };
    let current = |names: &[String]| names.iter().any(|name| session.desktops.contains(name));
    names("OnlyShowIn").is_none_or(|names| current(&names))
        && !names("NotShowIn").is_some_and(|names| current(&names))
}

/// Whether `TryExec`, when the entry has a non-empty one, names an executable file: a path, or
/// a name looked up in the session's `PATH`.
fn try_exec_found(line: Option<&Line>, session: &Session) -> bool {
    let program = line.map(|line| unescape(line.raw.trim())).unwrap_or_default();
    if program.is_empty() {
        return true;
    }
    let program = Path::new(&program);
    if program.is_absolute() {
        return is_executable(program);
    }
    session.path.iter().any(|dir| is_executable(&dir.join(program)))
}

/// A regular file with an execute bit.
pub(crate) fn is_executable(path: &Path) -> bool {
    path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}
