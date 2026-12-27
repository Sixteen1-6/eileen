//! What a window's app says about unsaved work, and from that why closing it needs the user's yes:
//! `desktop_window` `Close` is tier 1 when the app reports nothing unsaved, else 2 (BUILD.md
//! section 3.3.9; WP5 acceptance 1).
//!
//! Only a few windows say it in a way that can be trusted, each known by its app:
//!
//! - Windows 11's Notepad ends the name of each tab with the state of its text: `notes.txt.
//!   Unmodified.` Those words follow the display language and only the English ones are known, so
//!   in another language it says nothing here.
//! - The classic Notepad of Windows build 18362 (version 1903) and later puts `*` before its title.
//! - File Explorer's folder windows, Settings, Calculator and the Store hold no documents, and
//!   neither do some of macOS' own apps.
//!
//! Every other window is [`Report::Silent`], which closes at tier 2 like one with unsaved work.
//! A sign in another app's title is no report: `*` and a bullet also stand for unread messages,
//! and a title names the active document of several.
//!
//! # Text that Eileen set
//!
//! An app can miss a change made through UI Automation. `WM_SETTEXT`, which sets the text of a
//! Win32 edit field, clears the field's modified flag, so the classic Notepad takes that text for
//! saved. The packaged one closed without a prompt on the hosted lane after its text was only set.
//! So the backend marks a window before it sets text in it, and a marked window closes at tier 2
//! whatever its app reports. The mark is a property of the window itself (`SetPropW`): it lasts as
//! long as the window and outlives a restart of the server. A tab can be dragged out into a window
//! of its own, so a window that opens in a process with a marked window is marked too. The mark
//! comes off when the app is seen to take note of the text ([`Report::lifts_mark`]), because the
//! app's own report covers it from then on. Typed and pasted text needs no mark: it reaches the app
//! the way the user's own does.

use eileen_contracts::desktop::WindowInfo;
use eileen_platform::ElementTree;

use crate::categories::{package_key, process_key};
use crate::tiers::Reason;

/// The first Windows build whose classic Notepad marks unsaved work in its title (version 1903).
const FIRST_MARKING_BUILD: u32 = 18_362;

/// The package family of Windows 11's Notepad, in the lower case [`package_key`] gives.
const PACKAGED_NOTEPAD: &str = "microsoft.windowsnotepad_8wekyb3d8bbwe";

/// How that Notepad ends the name of a tab, in English.
const SAVED_TAB: &str = ". Unmodified.";
const UNSAVED_TAB: &str = ". Modified.";

/// The apps that come with Windows and with macOS and hold no documents, by package family or
/// bundle identifier in the same lower case: Settings, Calculator, the Store, and on macOS Activity
/// Monitor and Dictionary too.
const WITHOUT_DOCUMENTS: [&str; 8] = [
    "windows.immersivecontrolpanel_cw5n1h2txyewy",
    "microsoft.windowscalculator_8wekyb3d8bbwe",
    "microsoft.windowsstore_8wekyb3d8bbwe",
    "com.apple.systempreferences",
    "com.apple.calculator",
    "com.apple.appstore",
    "com.apple.activitymonitor",
    "com.apple.dictionary",
];

/// What a window's app says about its documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    /// The window holds none, so closing it loses no work.
    NoDocuments,
    /// Every one of them is saved.
    Saved,
    /// One of them is not.
    Unsaved,
    /// Nothing that can be trusted.
    Silent,
}

impl Report {
    /// Why closing the window needs the user's yes, or `None` when it does not. `marked` says that
    /// it carries the mark of text that Eileen set and that its app has not taken note of.
    #[must_use]
    pub const fn risk(self, marked: bool) -> Option<Reason> {
        match self {
            Self::NoDocuments => None,
            Self::Saved if !marked => None,
            Self::Unsaved => Some(Reason::UnsavedWork),
            Self::Saved | Self::Silent => Some(Reason::MaybeUnsavedWork),
        }
    }

    /// Whether the mark comes off again because the app took note of the text that Eileen set: its
    /// report turned from all saved to unsaved with it. A window that carried the mark before
    /// (`was_marked`) keeps it, since an earlier text may stand in another of its tabs.
    #[must_use]
    pub const fn lifts_mark(self, after: Self, was_marked: bool) -> bool {
        !was_marked && matches!((self, after), (Self::Saved, Self::Unsaved))
    }
}

/// What a window's app reports, from the window, what its system knows the app by when it does, and
/// the window's elements, which `tree` reads and only an app that reports there needs.
#[must_use]
pub fn report(
    window: &WindowInfo,
    app_id: Option<&str>,
    tree: impl FnOnce() -> Option<ElementTree>,
) -> Report {
    let package = package_key(app_id);
    if package.as_deref() == Some(PACKAGED_NOTEPAD) {
        return tree().map_or(Report::Silent, |tree| tabs(&tree));
    }
    let process = process_key(&window.process);
    if (process == "explorer" && window.class == "CabinetWClass")
        || package.is_some_and(|package| WITHOUT_DOCUMENTS.contains(&package.as_str()))
    {
        return Report::NoDocuments;
    }
    let build = window.exe_version.as_deref().and_then(windows_build);
    if process == "notepad"
        && window.class == "Notepad"
        && build.is_some_and(|build| build >= FIRST_MARKING_BUILD)
    {
        let unsaved = window.title.get().starts_with('*');
        return if unsaved { Report::Unsaved } else { Report::Saved };
    }
    Report::Silent
}

/// What the names of a Notepad window's tabs report.
fn tabs(tree: &ElementTree) -> Report {
    let names: Vec<&str> = tree
        .nodes
        .iter()
        .filter(|node| node.info.control_type == "TabItem")
        .map(|node| node.info.name.get().as_str())
        .collect();
    if names.iter().any(|name| name.ends_with(UNSAVED_TAB)) {
        Report::Unsaved
    } else if !tree.truncated
        && !names.is_empty()
        && names.iter().all(|name| name.ends_with(SAVED_TAB))
    {
        Report::Saved
    } else {
        Report::Silent
    }
}

/// The build of a file version that is Windows' own (`10.0.<build>.<revision>`). The packaged
/// Notepad has an app version instead (`11.2402.22.0`).
fn windows_build(version: &str) -> Option<u32> {
    version.strip_prefix("10.0.")?.split('.').next()?.parse().ok()
}

#[cfg(test)]
mod tests;
