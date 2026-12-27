//! Tests of what a window, a dialog and a question are known by.

use eileen_contracts::desktop::Selector;
use eileen_contracts::ids::Untrusted;
use eileen_platform::ElementTree;

use super::{
    MAX_TEXT, NOT_FOUND, NOTEPAD, Resolution, Spec, TreeWindow, Unrecorded, find, record, resolve,
    selector_for, text, tree,
};

/// A window to fill in, with a button and no text of its own.
fn titled(title: &str) -> ElementTree {
    tree(&[
        (None, "Window", title, None),
        (Some(0), "Button", "Yes", Some("6")),
        (Some(0), "Edit", "", None),
    ])
}

#[test]
fn a_title_names_its_app_whatever_document_is_open() {
    let finds = |was: &str, now: &str, process: &str| {
        let window = TreeWindow { process, class: "Main" };
        let selector = selector_for(&titled(was), 1, window).unwrap();
        resolve(&titled(now), window, &selector)
    };
    for (was, now, process) in [
        ("notes.txt - Notepad", "*Untitled - Notepad", "Notepad.exe"),
        ("Q4 - plan.docx - Word", "Letter.docx - Word", "WINWORD.EXE"),
        (
            "Adobe Premiere Pro 2026 - C:\\premiere pro\\a.prproj",
            "Adobe Premiere Pro 2027 - D:\\b.prproj",
            "Adobe Premiere Pro.exe",
        ),
        (
            "OBS 30.1.2 (64-bit, windows) - Profile: A",
            "OBS 31.0 (64-bit, windows) - Profile: B",
            "obs64.exe",
        ),
        ("Notepad++ v8.6", "a.txt - Notepad++ V9", "notepad++.exe"),
        ("qBittorrent v5.0.3", "qBittorrent v5.0.4", "qbittorrent.exe"),
        ("a.skp - SketchUp Pro 2025", "b.skp - SketchUp Pro 2026", "SketchUp.exe"),
        ("Anna \u{2013} (5)", "(2) Anna", "Telegram.exe"),
        (
            "Cart and 2 more pages - Work - Microsoft\u{200B} Edge",
            "Home - Microsoft\u{200B} Edge",
            "msedge.exe",
        ),
        ("Home - Google Chrome - Anna", "Cart - Google Chrome - Work", "chrome.exe"),
        ("main.rs - eileen - Visual Studio Code", "Visual Studio Code", "Code.exe"),
        ("(2) Chat | Microsoft Teams", "Calendar | Microsoft Teams", "ms-teams.exe"),
        ("Code review.md - Visual Studio Code", "a.rs - Visual Studio Code", "Code.exe"),
        ("64 Zoo Lane - Media Player Classic", "Home - Media Player Classic", "mpc-hc64.exe"),
        ("eileen \u{2013} lib.rs", "eileen \u{2013} main.rs", "idea64.exe"),
        ("a \u{2013} eileen \u{2013} lib.rs", "b \u{2013} eileen \u{2013} main.rs", "idea64.exe"),
        ("Cart - Shop.com", "Checkout - Shop.com", "Shop.exe"),
        ("Settings", "Settings", "SystemSettings.exe"),
        ("(1)*", "(1)*", "Notepad.exe"),
    ] {
        assert_eq!(finds(was, now, process), Resolution::Exact(1), "{was} and {now}");
    }
    for (was, now, process) in [
        ("Overwrite the file?", "Delete the folder?", "Notepad.exe"),
        ("Save As", "Save Print Output As", "Notepad.exe"),
        ("Replace", "", "Notepad.exe"),
        ("1", "2", "Notepad.exe"),
        ("7 - Alpha", "8 - Beta", "Notepad.exe"),
        ("Anna \u{2013} (5)", "Ben \u{2013} (3)", "Telegram.exe"),
        ("Track 1 options", "Track 2 options", "Resolve.exe"),
        ("C++ options", "C# options", "Studio.exe"),
        ("Export", "Export - Studio", "Studio.exe"),
        ("Studio options", "Studio export", "Studio.exe"),
        ("Studio v2 options", "Studio via options", "Studio.exe"),
    ] {
        assert_eq!(finds(was, now, process), NOT_FOUND, "{was:?} and {now:?}");
    }
    let recorded = |title: &str| record(&titled(title), 1);
    assert_eq!(recorded("(3) Notes"), recorded("*Notes"), "a count and a mark are not kept");
    let named = |title: &str, process: &str| {
        let window = TreeWindow { process, class: "Main" };
        let selector = selector_for(&titled(title), 0, window).unwrap();
        text(selector.name.as_ref()).unwrap().to_owned()
    };
    assert_eq!(named("Page - Google Chrome - Anna", "chrome.exe"), "Google Chrome", "no person");
    assert_eq!(named("v8 7", "v8.exe"), "v8 7", "a version that is all there is stays");
    for name in ["Studio V", "Studio 3D"] {
        assert_eq!(named(name, "Studio.exe"), name, "no version");
    }
}

/// Chromium gives its own windows, and so every Electron app's, the control type of a pane.
#[test]
fn the_first_node_is_the_window_whatever_its_type() {
    let chrome = |title: &str| {
        tree(&[(None, "Pane", title, None), (Some(0), "Edit", "Address", Some("view_1012"))])
    };
    let window = TreeWindow { process: "chrome.exe", class: "Chrome_WidgetWin_1" };
    let selector = selector_for(&chrome("Cart - Google Chrome"), 1, window).unwrap();
    let found = resolve(&chrome("Home - Google Chrome"), window, &selector);
    assert_eq!(found, Resolution::Exact(1), "whatever page is open");
    let untitled = tree(&[
        (None, "Pane", "", None),
        (Some(0), "Window", "", None),
        (Some(1), "Window", "", None),
        (Some(1), "Edit", "Name", None),
    ]);
    for index in 0..4 {
        let selector = record(&untitled, index);
        assert_eq!(find(&untitled, &selector), Resolution::Exact(index), "no title: {index}");
    }
}

/// A selector written by hand can give a whole title. It then asks for all of it.
#[test]
fn a_selector_that_gives_a_whole_title_matches_that_title_only() {
    let mut selector = record(&titled("Inbox - Mail"), 1);
    selector.ancestors[0].name = Some(Untrusted::new("Inbox - Mail".to_owned()));
    let found = |now: &str| find(&titled(now), &selector);
    assert_eq!(found("(3) Inbox - Mail"), Resolution::Exact(1), "with a count");
    assert_eq!(found("Drafts - Mail"), NOT_FOUND, "another folder");
    assert_eq!(found("Inbox - Work - Mail"), NOT_FOUND, "another account");
}

/// Some apps end every dialog's title in their own name, so that end tells two dialogs apart no
/// more than the window class they share.
#[test]
fn a_dialog_is_known_by_all_of_its_title_but_the_paths_in_it() {
    let dialog = TreeWindow { process: "TortoiseGitProc.exe", class: "#32770" };
    let commit = "C:\\my code\\app - Commit - TortoiseGit";
    let selector = selector_for(&titled(commit), 1, dialog).unwrap();
    let title = selector.ancestors[0].name.as_ref();
    assert_eq!(text(title), Some("Commit - TortoiseGit"), "the folder's name is not kept");
    for (now, found) in [
        ("D:/other - Commit - TortoiseGit", Resolution::Exact(1)),
        ("/home/me/app - Commit - TortoiseGit", Resolution::Exact(1)),
        ("~/app - Commit - TortoiseGit", Resolution::Exact(1)),
        ("\\\\server\\my code - Commit - TortoiseGit", Resolution::Exact(1)),
        ("notes.txt - Commit - TortoiseGit", NOT_FOUND),
        ("C:\\my code\\app - Revert - TortoiseGit", NOT_FOUND),
        ("Overwrite notes.txt - Commit - TortoiseGit", NOT_FOUND),
        ("TortoiseGit", NOT_FOUND),
        ("Working... - Commit - TortoiseGit", NOT_FOUND),
    ] {
        assert_eq!(resolve(&titled(now), dialog, &selector), found, "{now}");
    }
    let adapter = |title| selector_for(&titled(title), 1, dialog).unwrap();
    let found = resolve(&titled("Ethernet 3 Status"), dialog, &adapter("Ethernet 2 Status"));
    assert_eq!(found, NOT_FOUND, "another adapter");
    let found = resolve(&titled("Git 3 Status"), dialog, &adapter("Git 2 Status"));
    assert_eq!(found, NOT_FOUND, "a number beside the app's name");
    for (was, now) in [
        ("C:\\a.txt", "C:\\b.txt"),
        ("Remove account - anna@example.com", "Remove account - ben@example.com"),
        ("test.example.com - Restart server", "prod.example.com - Restart server"),
        ("Shut down - 10.0.0.5", "Shut down - 10.0.0.9"),
    ] {
        assert_eq!(resolve(&titled(now), dialog, &adapter(was)), NOT_FOUND, "{was} and {now}");
    }
}

#[test]
fn a_window_in_the_window_is_a_dialog_and_never_the_window() {
    let over = |title: &str| {
        tree(&[
            (None, "Window", "a.txt - Studio", None),
            (Some(0), "Window", title, None),
            (Some(1), "Button", "Yes", None),
            (Some(1), "Edit", "", None),
        ])
    };
    let selector = record(&over("Delete track - Studio"), 2);
    let found = find(&over("Delete project - Studio"), &selector);
    assert_eq!(found, NOT_FOUND, "known by all of its title");
    assert_eq!(find(&over("Delete track - Studio"), &selector), Resolution::Exact(2), "the same");
    let named = record(&over("C:\\a.txt - Delete - Studio"), 2);
    let found = find(&over("C:\\b.txt - Delete - Studio"), &named);
    assert_eq!(found, Resolution::Exact(2), "but for the path in it");
    let main = record(&titled("a.txt - Studio"), 1);
    assert_eq!(find(&over("Studio"), &main), NOT_FOUND, "a dialog with the app's name on it");
    let title = selector.ancestors[0].clone();
    let by_hand = Selector { ancestors: vec![title], ..selector };
    let inside = find(&over("Delete track - Studio"), &by_hand);
    assert_eq!(inside, NOT_FOUND, "a window that ends the ancestors is the whole one");
}

/// A message box: its title, what it says, and its answers.
fn asked(title: &str, says: &str, answers: usize, also: &str) -> ElementTree {
    let mut specs: Vec<Spec<'_>> = vec![
        (None, "Window", title, None),
        (Some(0), "TitleBar", "", None),
        (Some(1), "MenuBar", "System", None),
        (Some(1), "Button", "Close", None),
        (Some(0), "Text", says, None),
        (Some(0), also, "More", None),
        (Some(0), "Button", "Yes", None),
    ];
    let more = ["No", "Cancel", "Yes to all", "No to all", "Help", "Details"];
    specs.extend(more.iter().take(answers - 1).map(|name| (Some(0), "Button", *name, None)));
    tree(&specs)
}

/// So many questions are titled with the app's name or `Confirm` that a title alone would let a
/// step that keeps a track delete a project.
#[test]
fn a_window_that_only_asks_is_known_by_its_question() {
    let selector = record(&asked("Studio", "Delete this track?", 2, "CheckBox"), 6);
    let window = selector.ancestors[0].name.as_ref();
    assert_eq!(text(window), Some("Studio: Delete this track?"), "the title and the question");
    let found = |title, says| find(&asked(title, says, 2, "CheckBox"), &selector);
    assert_eq!(found("Studio", "Delete this track?"), Resolution::Exact(6), "the same question");
    assert_eq!(found("Studio", "Delete the project?"), NOT_FOUND, "another question");
    assert_eq!(found("Confirm", "Delete this track?"), NOT_FOUND, "another title");
    assert_eq!(found("Studio", "DELETE this track?"), NOT_FOUND, "nor is it respelled");
    let title = |answers, also| {
        let selector = record(&asked("Studio", "00:12", answers, also), 6);
        text(selector.ancestors[0].name.as_ref()).unwrap().to_owned()
    };
    assert_eq!(title(6, "Edit"), "Studio: 00:12", "six answers and a field to fill in");
    assert_eq!(title(7, "Edit"), "Studio", "more buttons are a panel to work with");
    for kind in ["MenuBar", "Menu", "ToolBar", "StatusBar", "Tab", "Tree"] {
        assert_eq!(title(2, kind), "Studio", "a window with a {kind} is there to work in");
    }
    for kind in ["Document", "List", "Table", "DataGrid"] {
        assert_eq!(title(2, kind), "Studio: 00:12", "a question can show a {kind}");
    }
    let splash =
        tree(&[(None, "Window", "Studio", None), (Some(0), "Text", "Loading 3 of 9", None)]);
    let name = record(&splash, 0).name;
    assert_eq!(text(name.as_ref()), Some("Studio"), "nothing to answer");
    let untitled = record(&asked("", "Delete this track?", 2, "Image"), 0).name;
    assert_eq!(text(untitled.as_ref()), Some("Delete this track? More"), "the question alone");
}

/// The same answer to another question may delete what it was not asked to.
#[test]
fn a_question_that_cannot_be_read_whole_is_not_recorded() {
    let ask = |says: &str, also: &str| {
        let mut specs: Vec<Spec<'_>> = vec![
            (None, "Pane", "Confirm", None),
            (Some(0), "Document", "Confirm", None),
            (Some(1), "Button", "Yes", None),
            (Some(1), "Button", "No", None),
            (Some(1), also, "", None),
        ];
        specs.push((Some(1), "Text", says, None));
        tree(&specs)
    };
    let selector = record(&ask("Delete this track?", "Image"), 2);
    let other = find(&ask("Delete the project?", "Image"), &selector);
    assert_eq!(other, NOT_FOUND, "a question on a page in a window of its own");
    let import = |file: &str| {
        let folder = "C:\\Users\\me\\Downloads\\registry\\".repeat(8);
        ask(&format!("Add what is in {folder}{file} to the registry?"), "Image")
    };
    let other = find(&import("disable-updates.reg"), &record(&import("show-seconds.reg"), 2));
    assert_eq!(other, NOT_FOUND, "a long question");
    let unread = |says: &str, also: &str| selector_for(&ask(says, also), 2, NOTEPAD);
    let refused = Err(Unrecorded::ByPlace);
    assert_eq!(unread(&"a".repeat(MAX_TEXT + 1), "Edit"), refused, "more than is kept");
    for kind in ["Document", "CheckBox", "Image"] {
        assert_eq!(unread("", kind), refused, "nothing but the answers and a {kind}");
    }
    for kind in ["Edit", "ComboBox", "Slider", "List", "Table", "DataGrid"] {
        assert!(unread("", kind).is_ok(), "a {kind} to work with says what the title means");
    }
}

/// What a question is about changes with every use of it; what it asks does not.
#[test]
fn the_rows_a_question_shows_are_not_part_of_it() {
    let delete = |rows: &[&str]| {
        let mut specs: Vec<Spec<'_>> = vec![
            (None, "Pane", "Studio", None),
            (Some(0), "Window", "Remove", None),
            (Some(1), "Text", "Remove these clips?", None),
            (Some(1), "Button", "Yes", None),
            (Some(1), "List", "", None),
        ];
        for (at, row) in (0_u32..).zip(rows) {
            specs.push((Some(4), "ListItem", "", None));
            specs.push((Some(5 + 2 * at), "Text", row, None));
        }
        tree(&specs)
    };
    let selector = record(&delete(&["beach"]), 3);
    let names: Vec<_> = selector.ancestors.iter().map(|step| text(step.name.as_ref())).collect();
    let asked = [Some("Remove: Remove these clips?"), Some("Studio: Remove these clips?")];
    assert_eq!(names, asked, "the question");
    assert_eq!(find(&delete(&["city", "hill"]), &selector), Resolution::Exact(3), "other clips");
}
