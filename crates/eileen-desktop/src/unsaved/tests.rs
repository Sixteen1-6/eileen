//! Tests of what an app reports about unsaved work, on windows of both Notepads and of other apps.

use eileen_contracts::desktop::{ElementInfo, Rect, WindowInfo, WindowRef};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Tier;
use eileen_platform::{ElementHandle, ElementNode, ElementTree};

use super::{Report, report};
use crate::tiers::Reason;

const PACKAGED: Option<&str> = Some("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App");

fn window(process: &str, class: &str, title: &str) -> WindowInfo {
    WindowInfo {
        hwnd: 10,
        pid: 500,
        process: process.to_owned(),
        exe_version: None,
        title: Untrusted::new(title.to_owned()),
        class: class.to_owned(),
        monitor_ordinal: Some(1),
        frame_rect: Rect::default(),
        z_order: 0,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: true,
        is_eileen: false,
        is_private: false,
        url_host: None,
    }
}

fn notepad(title: &str, version: &str) -> WindowInfo {
    WindowInfo { exe_version: Some(version.to_owned()), ..window("notepad.exe", "Notepad", title) }
}

/// A window's elements, by control type and name.
fn tree(elements: &[(&str, &str)]) -> ElementTree {
    let node = |(control_type, name): &(&str, &str)| ElementNode {
        handle: ElementHandle { hwnd: 10, runtime_id: Vec::new() },
        parent: None,
        info: ElementInfo {
            control_type: (*control_type).to_owned(),
            name: Untrusted::new((*name).to_owned()),
            automation_id: None,
            rect: Rect::default(),
            patterns: Vec::new(),
            is_password: false,
            window: WindowRef { hwnd: 10, pid: 500 },
        },
    };
    ElementTree { nodes: elements.iter().map(node).collect(), truncated: false }
}

/// The elements of Windows 11's Notepad with these tabs.
fn tabbed(tabs: &[&str]) -> ElementTree {
    let mut elements = vec![("Window", "Untitled - Notepad"), ("Tab", "")];
    elements.extend(tabs.iter().map(|name| ("TabItem", *name)));
    elements.extend([("Button", "Add New Tab"), ("Document", "Text editor. Modified.")]);
    tree(&elements)
}

/// The report of a window whose elements nobody should have to read.
fn at_a_glance(window: &WindowInfo, app_id: Option<&str>) -> Report {
    report(window, app_id, || panic!("read the elements of {window:?}"))
}

#[test]
fn windows_11s_notepad_reports_tab_by_tab() {
    let window = notepad("Untitled - Notepad", "11.2402.22.0");
    let read = |tree: Option<ElementTree>| report(&window, PACKAGED, || tree);
    let cases: [(&[&str], Report); 10] = [
        (&["Untitled. Unmodified."], Report::Saved),
        (&["notes.txt. Unmodified.", "Untitled. Unmodified."], Report::Saved),
        (&["Untitled. Modified."], Report::Unsaved),
        (&["notes.txt. Unmodified.", "Untitled. Modified."], Report::Unsaved),
        (&["notes. Unmodified.. Modified."], Report::Unsaved),
        (&["notes. Modified.. Unmodified."], Report::Saved),
        (&["Unbenannt. In another language."], Report::Silent),
        (&["a. Unmodified.. In another language."], Report::Silent),
        (&["notes.txt. Unmodified.", "Untitled"], Report::Silent),
        (&[], Report::Silent),
    ];
    for (tabs, expected) in cases {
        assert_eq!(read(Some(tabbed(tabs))), expected, "{tabs:?}");
    }
    let cut = |tabs| ElementTree { truncated: true, ..tabbed(tabs) };
    assert_eq!(read(Some(cut(&["a. Unmodified."]))), Report::Silent, "more tabs may follow");
    assert_eq!(read(Some(cut(&["a. Modified."]))), Report::Unsaved);
    assert_eq!(read(None), Report::Silent, "the elements could not be read");
    let as_windows_wrote_it = Some("microsoft.windowsNotepad_8WEKYB3D8BBWE!App");
    let tabs = || Some(tabbed(&["a. Unmodified."]));
    assert_eq!(report(&window, as_windows_wrote_it, tabs), Report::Saved, "any case");
    assert_eq!(at_a_glance(&window, None), Report::Silent, "an unknown package");
}

#[test]
fn the_classic_notepad_reports_in_its_title() {
    for (title, expected) in [
        ("Untitled - Notepad", Report::Saved),
        ("*Untitled - Notepad", Report::Unsaved),
        ("*notes.txt - Notepad", Report::Unsaved),
        ("*Unbenannt - Editor", Report::Unsaved),
        ("Sans titre - Bloc-notes", Report::Saved),
        ("my *starred* notes.txt - Notepad", Report::Saved),
    ] {
        assert_eq!(at_a_glance(&notepad(title, "10.0.20348.1"), None), expected, "{title}");
    }
    for (version, expected) in [
        ("10.0.18362.1", Report::Saved),
        ("10.0.19041.1 (WinBuild.160101.0800)", Report::Saved),
        ("10.0.26100", Report::Saved),
        ("10.0.17763.1", Report::Silent),
        ("6.3.9600.17415", Report::Silent),
        ("11.2402.22.0", Report::Silent),
        ("10.2102.13.0", Report::Silent),
        ("10.0.x", Report::Silent),
        ("20348.1", Report::Silent),
        ("", Report::Silent),
    ] {
        let window = notepad("Untitled - Notepad", version);
        assert_eq!(at_a_glance(&window, None), expected, "{version}");
    }
    let start_menu = Some("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\notepad.exe");
    let window = notepad("Untitled - Notepad", "10.0.20348.1");
    assert_eq!(at_a_glance(&window, start_menu), Report::Saved, "the id of a Win32 app");
    let upper = WindowInfo { process: "NOTEPAD.EXE".to_owned(), ..window.clone() };
    assert_eq!(at_a_glance(&upper, None), Report::Saved, "any case");
    let dialog = WindowInfo { class: "#32770".to_owned(), ..window.clone() };
    assert_eq!(at_a_glance(&dialog, None), Report::Silent, "its Save as dialog");
    let other = WindowInfo { process: "notepad2.exe".to_owned(), ..window.clone() };
    assert_eq!(at_a_glance(&other, None), Report::Silent, "another editor");
    let unread = WindowInfo { exe_version: None, ..window };
    assert_eq!(at_a_glance(&unread, None), Report::Silent, "no version");
}

#[test]
fn some_windows_hold_no_documents() {
    let folder = window("explorer.exe", "CabinetWClass", "Downloads");
    assert_eq!(at_a_glance(&folder, None), Report::NoDocuments);
    let frame = window("ApplicationFrameHost.exe", "ApplicationFrameWindow", "Settings");
    for aumid in [
        "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        "Microsoft.WindowsStore_8wekyb3d8bbwe!App",
    ] {
        assert_eq!(at_a_glance(&frame, Some(aumid)), Report::NoDocuments, "{aumid}");
    }
    assert_eq!(at_a_glance(&frame, None), Report::Silent, "a frame of an unknown app");
    for (process, id, expected) in [
        ("System Settings", "com.apple.systempreferences", Report::NoDocuments),
        ("Calculator", "com.apple.calculator", Report::NoDocuments),
        ("App Store", "com.apple.AppStore", Report::NoDocuments),
        ("Activity Monitor", "com.apple.ActivityMonitor", Report::NoDocuments),
        ("Dictionary", "com.apple.Dictionary", Report::NoDocuments),
        ("TextEdit", "com.apple.TextEdit", Report::Silent),
        ("Notes", "com.apple.Notes", Report::Silent),
    ] {
        let window = window(process, "", process);
        assert_eq!(at_a_glance(&window, Some(id)), expected, "{id}");
    }
}

#[test]
fn every_other_window_is_silent() {
    for (process, class, title) in [
        ("explorer.exe", "#32770", "Budget.xlsx Properties"),
        ("explorer.exe", "Progman", "Program Manager"),
        ("files.exe", "CabinetWClass", "Downloads"),
        ("Code.exe", "Chrome_WidgetWin_1", "\u{25cf} main.rs - eileen - Visual Studio Code"),
        ("slack.exe", "Chrome_WidgetWin_1", "* general (Channel) - Team - Slack"),
        ("WINWORD.EXE", "OpusApp", "Report.docx - Word"),
        ("Adobe Premiere Pro.exe", "Premiere Pro", "Adobe Premiere Pro 2026 - C:\\film.prproj *"),
    ] {
        assert_eq!(at_a_glance(&window(process, class, title), None), Report::Silent, "{title}");
    }
    let photos = Some("Microsoft.Windows.Photos_8wekyb3d8bbwe!App");
    let editor = window("Photos.exe", "WinUIDesktopWin32WindowClass", "beach.jpg");
    assert_eq!(at_a_glance(&editor, photos), Report::Silent, "it can hold an edit");
}

#[test]
fn a_window_closes_without_asking_only_when_nothing_can_be_lost() {
    let (known, maybe) = (Some(Reason::UnsavedWork), Some(Reason::MaybeUnsavedWork));
    for (report, unmarked, marked) in [
        (Report::NoDocuments, None, None),
        (Report::Saved, None, maybe),
        (Report::Unsaved, known, known),
        (Report::Silent, maybe, maybe),
    ] {
        assert_eq!(report.risk(false), unmarked, "{report:?}");
        assert_eq!(report.risk(true), marked, "{report:?} with text that Eileen set");
    }
    for risk in [Reason::UnsavedWork, Reason::MaybeUnsavedWork] {
        assert_eq!(risk.tier(), Tier::Consequential, "{risk:?}");
    }
}

#[test]
fn the_mark_comes_off_only_when_the_apps_report_turns_with_the_text() {
    let all = [Report::NoDocuments, Report::Saved, Report::Unsaved, Report::Silent];
    let pairs = || all.iter().flat_map(|before| all.iter().map(move |after| (*before, *after)));
    let lifted = |was_marked| -> Vec<_> {
        pairs().filter(|(before, after)| before.lifts_mark(*after, was_marked)).collect()
    };
    assert_eq!(lifted(false), [(Report::Saved, Report::Unsaved)]);
    assert_eq!(lifted(true), [], "an earlier text may stand in another tab");
}
