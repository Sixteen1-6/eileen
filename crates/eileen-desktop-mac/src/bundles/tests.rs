use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::{Bundle, entries, find, inside, places, process, real, why};

/// A folder for one test, which goes with it.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let place = std::env::temp_dir().join(format!("eileen-{name}-{}", std::process::id()));
        fs::create_dir_all(&place).unwrap();
        Self(place.canonicalize().unwrap())
    }

    /// Makes these folders in it.
    fn with(self, folders: &[&str]) -> Self {
        for folder in folders {
            fs::create_dir_all(self.0.join(folder)).unwrap();
        }
        self
    }

    /// Where the apps are that are found from these folders of it, and whether anybody can read there.
    fn found(&self, folders: &[&str]) -> Vec<(String, bool)> {
        let own = format!("{}/", self.0.display());
        let found = inside(folders.iter().map(|folder| self.0.join(folder))).into_iter();
        let mut found: Vec<_> =
            found.map(|(app, is_open)| (app.replace(&own, ""), is_open)).collect();
        found.sort();
        found
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

fn open(apps: &[&str]) -> Vec<(String, bool)> {
    apps.iter().map(|app| ((*app).to_owned(), true)).collect()
}

fn bundle(path: &str, id: &str, names: &[&str], version: &str) -> Bundle {
    Bundle {
        path: path.to_owned(),
        id: Some(id.to_owned()),
        names: names.iter().map(|name| (*name).to_owned()).collect(),
        version: Some(version.to_owned()),
        is_background: false,
    }
}

/// What an app is listed as, by its place alone and by what it says of itself.
fn listed(bundle: Bundle) -> Vec<String> {
    entries(vec![bundle]).into_iter().map(|app| app.name).collect()
}

#[test]
fn an_app_is_found_two_folders_deep_and_never_inside_another() {
    let place = Place::new("deep").with(&[
        "all/Mail.app/Contents/Helpers/Mail Helper.app",
        "all/Studio 2026/Studio.APP",
        "all/Maker/Sampler 8/Sampler 8.app",
        "all/Maker/Sampler 8/Content/Player.app",
        "all/.hidden/Old.app",
        "all/.Trashed.app",
        "all/Utilities/Suite/Core/Suite.app",
    ]);
    fs::write(place.0.join("all/Notes.app"), "a file").unwrap();
    let near = ["all/Mail.app", "all/Maker/Sampler 8/Sampler 8.app", "all/Studio 2026/Studio.APP"];
    assert_eq!(place.found(&["all"]), open(&near));
    // Tools have a folder of their own, in which a suite keeps its parts one deeper.
    let all = [&near[..], &["all/Utilities/Suite/Core/Suite.app"]].concat();
    assert_eq!(place.found(&["all", "all/Utilities", "not there"]), open(&all));
}

/// macOS would ask the user about it.
#[test]
fn nobody_looks_where_a_link_leads_into_a_closed_folder() {
    let place =
        Place::new("links").with(&["apps/Real.app", "store/Kept.app", "store/more/Far.app"]);
    let link = |to: &str, name: &str| symlink(to, place.0.join("apps").join(name)).unwrap();
    link("../store/Kept.app", "Linked.app");
    link(place.0.join("store/more").to_str().unwrap(), "More");
    link("/Users/ana/Downloads/Game.app", "Game.app");
    link(&format!("{}Volumes/Big/Film.app", "../".repeat(20)), "Film.app");
    link("/Volumes/Big/Apps", "Big");
    link("/no/such/Gone.app", "Gone.app");
    let found = [
        ("apps/Film.app", false),
        ("apps/Game.app", false),
        ("apps/Real.app", true),
        ("store/Kept.app", true),
        ("store/more/Far.app", true),
    ];
    assert_eq!(place.found(&["apps"]), found.map(|(app, is_open)| (app.to_owned(), is_open)));
    // The process of one that runs has the name that it has there.
    let real = |name: &str| real(place.0.join("apps").join(name).to_str().unwrap());
    assert_eq!(real("Game.app"), "/Users/ana/Downloads/Game.app");
    assert_eq!(real("Film.app"), "/Volumes/Big/Film.app");
}

/// So it is with Safari, which macOS keeps apart from its other apps and links from two places.
#[test]
fn an_app_that_is_reached_by_several_paths_is_there_once() {
    let place = Place::new("paths").with(&["volume/Web.app", "volume/Tool.app", "apps"]);
    symlink("volume", place.0.join("shown")).unwrap();
    symlink("../shown/Web.app", place.0.join("apps/Web.app")).unwrap();
    // It goes by the place that has it, and not by where a link ends.
    assert_eq!(place.found(&["apps", "shown"]), open(&["shown/Tool.app", "shown/Web.app"]));
    assert_eq!(place.found(&["apps"]), open(&["volume/Web.app"]));
    let path = |path: &str| place.0.join(path).to_str().unwrap().to_owned();
    for app in ["apps/Web.app", "shown/Web.app", "volume/Web.app"] {
        assert_eq!(real(&path(app)), path("volume/Web.app"));
    }
    // The last one is there, and nobody knows whether it is in a closed folder.
    for unknown in ["/no/such/Web.app", "/Users/ana/Downloads/Web.app", "src"] {
        assert_eq!(real(unknown), unknown);
    }
}

#[test]
fn the_user_s_own_apps_are_found_where_no_question_comes() {
    let place = Place::new("home").with(&["Applications/Mine.app"]);
    let is_found =
        |home: Option<&Path>| find(home).iter().any(|(app, _)| app.ends_with("/Mine.app"));
    assert!(is_found(Some(&place.0)) && !is_found(None));
    assert!(find(None).contains(&("/System/Library/CoreServices/Finder.app".to_owned(), true)));
    let last = |home: &str| places(Some(Path::new(home))).last().unwrap();
    assert_eq!(last("/Users/ana"), Path::new("/Users/ana/Applications"));
    for home in ["", "ana", "/Volumes/Other/ana", "/Users/ana/Desktop"] {
        assert_eq!(Some(last(home)), places(None).last(), "{home}");
    }
    // It can be on another disk.
    let linked = Place::new("linked").with(&["near", "far", "more/Here.app"]);
    symlink("../more", linked.0.join("near/Applications")).unwrap();
    symlink("/Volumes/Big/Apps", linked.0.join("far/Applications")).unwrap();
    let home = |name: &str| linked.0.join(name);
    assert_eq!(places(Some(&home("near"))).last(), Some(home("near/Applications")));
    assert_eq!(places(Some(&home("far"))).last(), places(None).last());
}

#[test]
fn an_app_goes_by_every_name_that_people_say() {
    let settings = bundle(
        "/System/Applications/System Settings.app",
        "com.apple.systempreferences",
        &[
            // As it is in German, with a character that shows nothing between the words.
            "System\u{ad}einstellungen.app",
            "System Settings",
            "Settings\n ",
            "ALTERNATE_NAME_1",
            "",
            "Settings",
        ],
        "15.0",
    );
    let names = ["Systemeinstellungen", "System Settings", "Settings", "Apple Systemeinstellungen"];
    assert_eq!(listed(settings), names);
    let music = bundle("/System/Applications/Music.app", "com.apple.Music", &["Apple Music"], "1");
    assert_eq!(listed(music), ["Apple Music", "Music"]);
    let books = bundle("/System/Applications/Books.app", "com.apple.iBooksX", &["Books"], "1");
    let books = Bundle { names: vec!["Books".to_owned(), "Apple Books".to_owned()], ..books };
    assert_eq!(listed(books), ["Books", "Apple Books"]);
    let edge = bundle("/Applications/Microsoft Edge.app", "com.microsoft.edgemac", &["Edge"], "1");
    assert_eq!(listed(edge), ["Edge", "Microsoft Edge"]);
    let vlc = bundle("/Applications/VLC Player.app", "org.videolan.vlc", &["VLC"], "3.0.21");
    assert_eq!(listed(vlc), ["VLC", "VLC Player"]);
    // One that nobody may read goes by its file.
    let closed = Bundle { path: "/Applications/SNES_9X.app".to_owned(), ..Bundle::default() };
    let entries = entries(vec![closed.clone(), Bundle { is_background: true, ..closed }]);
    let told: Vec<_> = entries.iter().map(|app| (app.id.as_str(), app.name.as_str())).collect();
    assert_eq!(told, [("/Applications/SNES_9X.app", "SNES_9X")]);
}

#[test]
fn of_copies_the_plain_and_newest_one_counts() {
    let xcode = |file: &str, version: &str| {
        bundle(&format!("/Applications/{file}.app"), "com.apple.dt.Xcode", &[file], version)
    };
    let photos = |year: &str| {
        let path = format!("/Applications/Photo {year}/Photo {year}.app");
        bundle(&path, "com.example.photo", &[&format!("Photo {year}")], year)
    };
    let copies = [
        xcode("Xcode-beta", "27.1"),
        xcode("Xcode_16", "16.4"),
        xcode("Xcode", "26.9"),
        xcode("Xcode_26.10", "26.10"),
    ];
    let same = |place: &str, version: &str| {
        bundle(&format!("{place}/Notes.app"), "com.example.notes", &["Notes"], version)
    };
    let all = copies.into_iter().chain([photos("2025"), photos("2026")]);
    let all = all.chain([same("/a", "26.9"), same("/c", "26.10"), same("/b", "26.10")]);
    let entries = entries(all.collect());
    let paths_of = |id: &str| -> Vec<&str> {
        let of = entries.iter().filter(|app| app.id == id && !app.name.starts_with("Apple"));
        of.filter_map(|app| app.path.as_ref()?.get().rsplit("Applications/").next()).collect()
    };
    let xcodes = ["Xcode.app", "Xcode_26.10.app", "Xcode_16.app", "Xcode-beta.app"];
    assert_eq!(paths_of("com.apple.dt.Xcode"), xcodes);
    let photos = ["Photo 2026/Photo 2026.app", "Photo 2025/Photo 2025.app"];
    assert_eq!(paths_of("com.example.photo"), photos);
    assert_eq!(paths_of("com.example.notes"), ["/b/Notes.app", "/c/Notes.app", "/a/Notes.app"]);
}

#[test]
fn a_process_is_the_app_whose_folder_it_has() {
    let app = "/Applications/Edit.app";
    let moved = "/private/var/folders/x/T/AppTranslocation/1A/d/Edit.app";
    let running = |all: &[(u32, &str)]| -> Vec<(u32, String)> {
        all.iter().map(|&(pid, at)| (pid, at.to_owned())).collect()
    };
    let two = running(&[(4, "/Applications/Edit-beta.app"), (5, app), (6, app)]);
    assert_eq!(process(&two, app, None), Some(5));
    assert_eq!(process(&two, app, Some(6)), Some(6));
    assert_eq!(process(&two, app, Some(4)), Some(5));
    assert_eq!(process(&running(&[(7, moved)]), app, None), Some(7));
    let other = moved.replace("Edit", "Play");
    for nobody in [&[][..], &[(8, "/Users/ana/Edit.app")], &[(9, other.as_str())]] {
        assert_eq!(process(&running(nobody), app, Some(8)), None);
    }
}

#[test]
fn why_an_app_did_not_open_is_told_as_the_system_s_words_and_without_its_place() {
    let places = ["/Users/ana/Applications/My Tool.app", "/Volumes/Big/Apps/My Tool.app"];
    let told = |said: &str| why(said, &places, "My \"Tool\"");
    let missing = "cannot be opened because its executable is missing.";
    for place in places {
        let said = format!("The application {place} {missing}");
        assert_eq!(
            told(&said),
            format!("macOS says \"The application My \\\"Tool\\\" {missing}\"")
        );
    }
    let unexpected = "The application Tool cannot be opened for an unexpected reason";
    let details = "error=Error Domain=NSCocoaErrorDomain Code=260 UserInfo={NSURL=\
                   file:///Users/ana/Applications/My%20Tool.app/}";
    assert_eq!(told(&format!("{unexpected}, {details}")), format!("macOS says {unexpected:?}"));
    assert_eq!(told("exit status: 1"), "macOS says \"exit status: 1\"");
}
