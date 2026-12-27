use eileen_contracts::ids::Personal;
use eileen_platform::{AppEntry, AppKind};
use proptest::prelude::*;

use super::{MOST, find};

/// An app, with the names that it has.
fn app(names: &[&str]) -> Vec<AppEntry> {
    let name = names.first().unwrap();
    copy(&format!("id of {name}"), &format!("place of {name}"), names)
}

/// A copy of an app.
fn copy(id: &str, path: &str, names: &[&str]) -> Vec<AppEntry> {
    let entry = |name: &&str| AppEntry {
        id: id.to_owned(),
        name: (*name).to_owned(),
        kind: AppKind::Desktop,
        path: Some(Personal::new(path.to_owned())),
    };
    names.iter().map(entry).collect()
}

fn apps(names: &[&str]) -> Vec<AppEntry> {
    names.iter().flat_map(|name| app(&[name])).collect()
}

/// The app that is opened for a name, by the name that it is shown under.
fn opened<'a>(apps: &'a [AppEntry], said: &str) -> Option<&'a str> {
    find(apps, said).one().map(|app| app.name.as_str())
}

/// The names that are suggested, or those that were found.
fn likely<'a>(apps: &'a [AppEntry], said: &str) -> Vec<&'a str> {
    find(apps, said).likely().iter().map(|(app, _)| app.name.as_str()).collect()
}

fn score(name: &str, said: &str) -> u16 {
    find(&app(&[name]), said).likely().first().map_or(0, |&(_, score)| score)
}

#[test]
fn a_name_is_the_same_however_it_is_written() {
    let names = [
        ("DaVinci Resolve", &["da vinci resolve", "Davinci Resolve", "DAVINCI RESOLVE"][..]),
        ("1Password", &["one password", "1 password", "1Password"]),
        ("OneNote", &["one note", "onenote", "1 note"]),
        ("Onedrive", &["one drive", "onedrive"]),
        ("7-Zip", &["seven zip", "7zip", "7-zip"]),
        ("Disk Utility", &["diskutility", "dis kutility"]),
        ("Übersicht", &["ubersicht", "u\u{308}bersicht", "ÜBERSICHT"]),
        ("E\u{301}checs", &["échecs", "echecs"]),
        ("Straße", &["strasse"]),
        ("İpuçları", &["ipuçları", "ipuclari"]),
        ("微信", &["微信"]),
        ("zoom.us", &["zoom us"]),
        ("the Unarchiver", &["the unarchiver", "unarchiver", "the unarchiver app"]),
        ("Cash App", &["cash app", "the cash app"]),
        ("Calculator", &["the calculator", "my calculator app", "calculator program"]),
    ];
    let all = apps(&names.map(|(name, _)| name));
    for (name, said) in names {
        for said in said {
            assert_eq!(opened(&all, said), Some(name), "{said}");
        }
    }
    for nothing in ["", " \t", "...", "\u{301}"] {
        assert_eq!(likely(&all, nothing), <[&str; 0]>::default(), "{nothing:?}");
    }
    assert_eq!(likely(&[], "calculator"), <[&str; 0]>::default());
}

#[test]
fn an_app_is_called_by_the_end_of_its_name() {
    let all = apps(&[
        "Chrome Remote Desktop",
        "Google Chrome Canary",
        "Google Chrome",
        "Google Drive",
        "Microsoft Word",
        "WordPad",
        "Adobe Photoshop 2026",
        "Photos",
        "Photo Booth",
        "Visual Studio Code",
        "CodeEdit",
        "Visual Studio 2022",
        "Calculator",
        "Final Cut Pro",
        "iTerm2",
    ]);
    let meant = [
        ("chrome", "Google Chrome"),
        ("word", "Microsoft Word"),
        ("photoshop", "Adobe Photoshop 2026"),
        ("photo", "Photos"),
        ("photos", "Photos"),
        ("code", "Visual Studio Code"),
        ("vs code", "Visual Studio Code"),
        ("vsc", "Visual Studio Code"),
        ("visual studio", "Visual Studio 2022"),
        ("canary", "Google Chrome Canary"),
        ("chrome remote", "Chrome Remote Desktop"),
        ("fcp", "Final Cut Pro"),
        ("final cut", "Final Cut Pro"),
        ("calc", "Calculator"),
        ("iterm", "iTerm2"),
        ("term", "iTerm2"),
    ];
    for (said, name) in meant {
        assert_eq!(opened(&all, said), Some(name), "{said}");
    }
}

#[test]
fn what_can_mean_several_is_asked() {
    let all = apps(&[
        "Adobe Premiere Rush",
        "Adobe Premiere Pro 2026",
        "DaVinci Resolve",
        "DaVinci Control Panels",
        "WeChat",
        "ChatGPT",
        "Android Studio",
        "OBS Studio",
        "Calendar",
        "Calculator",
    ]);
    let could_be = [
        ("premiere", ["Adobe Premiere Pro 2026", "Adobe Premiere Rush"]),
        ("davinci", ["DaVinci Resolve", "DaVinci Control Panels"]),
        ("chat", ["WeChat", "ChatGPT"]),
        ("studio", ["OBS Studio", "Android Studio"]),
        ("cal", ["Calendar", "Calculator"]),
    ];
    for (said, names) in could_be {
        let found = find(&all, said);
        assert_eq!(found.one(), None, "{said}");
        assert_eq!(likely(&all, said), names, "{said}");
    }
    let one_of_them = apps(&["Adobe Premiere Pro 2026", "DaVinci Resolve"]);
    assert_eq!(opened(&one_of_them, "premiere"), Some("Adobe Premiere Pro 2026"));
    // 980 against 880 is just enough.
    assert_eq!(opened(&apps(&["A Notebooks", "Notebooks 2"]), "notebooks"), Some("Notebooks 2"));
}

/// Nobody has an app opened that they have not named.
#[test]
fn what_only_resembles_a_name_is_a_suggestion() {
    let all = apps(&["Disk Utility", "Calendar", "Adobe Photoshop", "TV", "Notes"]);
    let near = [
        ("disc utility", "Disk Utility"),
        ("disk utilty", "Disk Utility"),
        ("photoshoop", "Adobe Photoshop"),
        ("phtoshop", "Adobe Photoshop"),
        ("phtshp", "Adobe Photoshop"),
        ("google calendar", "Calendar"),
        ("calendar of the family", "Calendar"),
        // Speech is full of such short words.
        ("ca", "Calendar"),
        ("n", "Notes"),
    ];
    for (said, name) in near {
        assert_eq!((opened(&all, said), likely(&all, said)), (None, vec![name]), "{said}");
    }
    for far in ["blender", "note taker", "apple tv", "tes", "ntes", "utilities of a disk"] {
        assert_eq!(likely(&all, far), <[&str; 0]>::default(), "{far}");
    }
}

#[test]
fn what_takes_an_app_away_is_meant_only_when_somebody_says_so() {
    let remover = app(&["Uninstall Resolve", "Resolve"]);
    let all = [apps(&["Blender", "DaVinci Resolve"]), remover.clone()].concat();
    for said in ["resolve", "res", "davinci resolve", "the resolve app"] {
        assert_eq!(opened(&all, said), Some("DaVinci Resolve"), "{said}");
    }
    assert_eq!(opened(&all, "uninstall resolve"), Some("Uninstall Resolve"));
    let alone = (opened(&remover, "resolve"), likely(&remover, "resolve"));
    assert_eq!(alone, (None, vec!["Uninstall Resolve"]), "without the app itself");
    let in_others = [
        "Resolve Uninstaller",
        "UnInstall Resolve",
        "Remove Resolve",
        "Resolve Removal Tool",
        "ResolveRemover",
        "Removing Resolve",
        "Resolve deinstallieren",
        "Deïnstalleren Resolve",
        "Désinstaller Resolve",
        "Desinstalar Resolve",
        "Disinstalla Resolve",
        "Avinstaller Resolve",
        "Afinstaller Resolve",
        "Odinštalovať Resolve",
    ];
    for name in in_others {
        let all = apps(&[name, "Blender"]);
        assert_eq!((opened(&all, "resolve"), opened(&all, name)), (None, Some(name)));
    }
}

#[test]
fn any_of_its_names_finds_an_app_and_it_is_shown_under_the_first() {
    let settings = app(&["System Settings", "System Preferences", "Preferences", "Settings"]);
    let books = app(&["Bücher", "Books", "iBooks"]);
    let all = [settings, books, app(&["Font Book"])].concat();
    for said in ["system preferences", "settings", "system settings", "preferences"] {
        assert_eq!(opened(&all, said), Some("System Settings"), "{said}");
    }
    for said in ["bucher", "ibooks", "books", "book"] {
        assert_eq!(opened(&all, said), Some("Bücher"), "{said}");
    }
    assert_eq!(find(&all, "settings").likely().len(), 1);
}

#[test]
fn of_copies_the_first_counts_unless_a_name_tells_them_apart() {
    let one = copy("com.apple.dt.Xcode", "/Applications/Xcode_26.3.app", &["Xcode", "Xcode_26.3"]);
    let other =
        copy("com.apple.dt.Xcode", "/Applications/Xcode_16.4.app", &["Xcode", "Xcode_16.4"]);
    let all = [one, other].concat();
    let path = |said| find(&all, said).one().unwrap().path.as_ref().unwrap().get().clone();
    assert_eq!(path("xcode"), "/Applications/Xcode_26.3.app");
    assert_eq!(path("xcode 26.3"), "/Applications/Xcode_26.3.app");
    assert_eq!(path("xcode 16.4"), "/Applications/Xcode_16.4.app");
    assert_eq!(find(&all, "xcode").likely().len(), 1);
    // Who was told of one by its path means that one.
    assert_eq!(path("com.apple.dt.Xcode"), "/Applications/Xcode_26.3.app");
    assert_eq!(path("/Applications/Xcode_16.4.app"), "/Applications/Xcode_16.4.app");
    assert_eq!(find(&all, "/Applications/Xcode_16.4.app").likely().len(), 1);
}

/// Two apps with one name leave open which of them is meant, and only an identifier says it.
#[test]
fn an_identifier_names_its_app_and_no_other() {
    let ids = ["com.example.siri", "com.example.siri.helper"];
    let twins = ids.map(|id| copy(id, id, &["Siri", "Assistant"])).concat();
    assert_eq!((opened(&twins, "siri"), likely(&twins, "siri").len()), (None, 2));
    for id in ids {
        let found = find(&twins, id);
        assert_eq!(found.one().map(|app| (app.id.as_str(), app.name.as_str())), Some((id, "Siri")));
        assert_eq!(found.likely().iter().map(|&(_, score)| score).collect::<Vec<_>>(), [1000]);
    }
    assert_eq!(opened(&twins, "com.example"), None);
}

#[test]
fn the_score_says_how_well_a_name_fits() {
    for (name, said, points) in [
        ("Final Cut Pro", "final cut pro", 1000),
        ("Visual Studio 2022", "visual studio", 980),
        ("iTerm2", "iterm", 980),
        ("2048", "2048", 1000),
        ("2048", "204", 312),
        ("2048", "20", 125),
        ("Photos", "photo", 950),
        ("Photo", "photos", 950),
        ("Visual Studio Code", "vs code", 800),
        ("Visual Studio", "vs", 0),
        ("Final Cut Pro 10", "fcp", 800),
        ("Calendar App Launcher", "cal", 223),
        ("Google Chrome", "chrome", 800),
        ("Adobe Photoshop 2026", "photoshop", 828),
        ("Adobe Photoshop 2026", "photoshop 2026", 885),
        ("Visual Studio Code", "visual studio", 550),
        ("Adobe Premiere Pro", "premiere", 500),
        ("WeChat", "chat", 533),
        ("VSCode", "code", 533),
        ("ChatGPT", "pt", 0),
        ("Re\u{301}sume\u{301}", "sume", 0),
        ("Code Blocks Code", "code", 757),
        ("Calculator", "calc", 260),
        ("Xcode", "xco", 290),
        ("Xcode", "xc", 120),
        ("Xcode", "x", 110),
        // The first word, and the last.
        ("iTerm2", "i", 110),
        ("Logic Pro X", "x", 105),
        ("Adobe XD", "xd", 757),
        ("AdobeXD", "xd", 114),
        ("X", "x", 1000),
        ("Disk Utility", "disc utility", 150),
        ("Calendar", "google calendar", 128),
        ("Photo", "phoot", 150),
        ("Photoshop", "phtooshop", 150),
        ("Photoshop", "phxxoshop", 0),
        ("Photos", "phoxxtos", 0),
        ("Photos", "photoshop", 0),
        ("Photoshop", "phtshp", 33),
        ("Photoshop", "shop", 0),
        ("Photoshop", "xphotoshopx", 0),
    ] {
        assert_eq!(score(name, said), points, "{said} for {name}");
    }
}

#[test]
fn there_is_an_end_to_the_suggestions_and_to_a_name() {
    let many: Vec<_> = (10..30).map(|nth| format!("Studio Room {nth}")).collect();
    let many = apps(&many.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(likely(&many, "studio"), likely(&many[..MOST], "studio"));
    assert_eq!(likely(&many, "studio").len(), MOST);
    let long = "very ".repeat(1_000);
    assert_eq!(opened(&apps(&[&long]), &long), Some(long.as_str()));
    let far = |words| score(&["very ".repeat(words).as_str(), "far"].concat(), "far");
    assert_eq!((far(1), far(14), far(20)), (785, 710, 0));
}

fn a_name() -> impl Strategy<Value = String> {
    let word = prop::sample::select(vec![
        "Adobe", "Pro", "one", "1", "2026", "Studio", "DaVinci", "é", "Code", "iTerm2", "the",
        "app",
    ]);
    prop::collection::vec(word, 1..5).prop_map(|words| words.join(" "))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    /// Whatever else is installed, an app opens by its very name, or one of the same name is there.
    #[test]
    fn an_app_opens_by_its_own_name(names in prop::collection::vec(a_name(), 1..6)) {
        let mut names = names;
        names.sort();
        names.dedup();
        let all = apps(&names.iter().map(String::as_str).collect::<Vec<_>>());
        for name in &names {
            let found = find(&all, name);
            prop_assert_eq!(found.likely()[0].1, 1000);
            let has_twin = found.likely().iter().filter(|(_, score)| *score > 900).count() > 1;
            prop_assert!(has_twin || found.one().is_some_and(|app| app.name == *name));
        }
    }

    /// The order of the index settles nothing between two apps.
    #[test]
    fn the_order_of_the_apps_opens_no_other(
        names in prop::collection::vec(a_name(), 1..6), said in a_name(),
    ) {
        let mut names = names;
        names.sort();
        names.dedup();
        let one = apps(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let other: Vec<_> = one.iter().rev().cloned().collect();
        prop_assert_eq!(opened(&one, &said), opened(&other, &said));
    }

    #[test]
    fn anything_can_be_said(name in ".{0,30}", said in ".{0,30}") {
        let all = apps(&[&name, "Calendar"]);
        let found = find(&all, &said);
        let scores: Vec<_> = found.likely().iter().map(|&(_, score)| score).collect();
        prop_assert!(scores.is_sorted_by(|one, next| one >= next));
        prop_assert!(scores.iter().all(|score| (1..=1000).contains(score)));
    }
}
