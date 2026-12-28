//! Tests of the categories file and the window matcher.

use std::collections::BTreeSet;

use eileen_contracts::desktop::{Rect, WindowInfo};
use eileen_contracts::ids::{Personal, Untrusted};
use proptest::prelude::*;

use super::{AppCategories, CategoriesError, Category, WindowFacts, segments};

fn builtin() -> AppCategories {
    AppCategories::builtin().unwrap()
}

fn app(process: &str) -> WindowFacts<'_> {
    WindowFacts { process, ..WindowFacts::default() }
}

fn page<'a>(title: &'a str, url_host: Option<&'a str>) -> WindowFacts<'a> {
    WindowFacts { process: "chrome.exe", title, url_host, ..WindowFacts::default() }
}

#[test]
fn names_every_app_section_2_6_lists() {
    let categories = builtin();
    let cases = [
        ("OUTLOOK.EXE", Category::Mail),
        ("olk.exe", Category::Mail),
        ("thunderbird", Category::Mail),
        ("slack.exe", Category::Chat),
        ("ms-teams.exe", Category::Chat),
        ("Discord.exe", Category::Chat),
        ("WhatsApp.exe", Category::Chat),
        ("Telegram.exe", Category::Chat),
        ("Signal.exe", Category::Chat),
        ("regedit.exe", Category::System),
        ("Taskmgr.exe", Category::System),
        ("WindowsTerminal.exe", Category::Terminal),
        ("pwsh.exe", Category::Terminal),
        ("obs64.exe", Category::Recorder),
        ("msedge.exe", Category::Browser),
    ];
    for (process, category) in cases {
        assert_eq!(categories.classify(&app(process)), Some(category), "{process}");
    }
    for process in ["notepad.exe", "resolve.exe", "explorer.exe", "", "C:\\Windows\\regedit.exe"] {
        assert_eq!(categories.classify(&app(process)), None, "{process:?} is not listed");
    }
}

#[test]
fn names_every_site_section_2_6_lists_by_host() {
    let categories = builtin();
    let cases = [
        ("mail.google.com", Category::Mail),
        ("outlook.live.com", Category::Mail),
        ("outlook.office.com", Category::Mail),
        ("app.slack.com", Category::Chat),
        ("acme.slack.com", Category::Chat),
        ("web.whatsapp.com", Category::Chat),
        ("www.messenger.com", Category::Chat),
        ("discord.com", Category::Chat),
        ("x.com", Category::Social),
        ("www.linkedin.com", Category::Social),
        ("MAIL.GOOGLE.COM.", Category::Mail),
    ];
    for (host, category) in cases {
        let window = page("Home - Google Chrome", Some(host));
        assert_eq!(categories.classify(&window), Some(category), "{host}");
    }
}

#[test]
fn matches_hosts_only_at_a_label_boundary() {
    let categories = builtin();
    for host in ["evilslack.com", "slack.com.evil.example", "www.google.com", "x.co"] {
        let window = page("Home - Google Chrome", Some(host));
        assert_eq!(categories.classify(&window), Some(Category::Browser), "{host:?}");
    }
}

#[test]
fn reads_the_title_when_the_host_is_on_no_listed_site() {
    let categories = builtin();
    let cases = [
        ("Inbox (3) - me@gmail.com - Gmail - Google Chrome", Category::Mail),
        ("Discord - me@gmail.com - Gmail - Google Chrome", Category::Mail),
        ("(2) Home / X - Google Chrome", Category::Social),
        ("(12) WhatsApp", Category::Chat),
        ("general (Channel) - Acme - Slack - Personal - Microsoft\u{200b} Edge", Category::Chat),
        ("(5) Feed | LinkedIn \u{2014} Mozilla Firefox", Category::Social),
        ("Mail - Ada Lovelace - Outlook - Work - Microsoft Edge", Category::Mail),
        ("Slack and 3 more pages - Personal - Microsoft\u{200b} Edge", Category::Chat),
        ("WhatsApp and 1 more page - Microsoft Edge", Category::Chat),
        ("(20+) Facebook - Google Chrome", Category::Social),
        ("\u{2022} Discord | #general | Acme - Google Chrome", Category::Chat),
        ("Tom and 3 more pages - Microsoft Edge", Category::Browser),
        ("Home - Google Chrome", Category::Browser),
        ("Product X - Shop - Google Chrome", Category::Browser),
        ("", Category::Browser),
    ];
    for (title, category) in cases {
        assert_eq!(categories.classify(&page(title, None)), Some(category), "{title:?}");
    }
    let edited = page("Inbox - Gmail - Google Chrome", Some("example.com"));
    assert_eq!(categories.classify(&edited), Some(Category::Mail), "a host of no site");
    let elsewhere = page("Inbox - Gmail - Google Chrome", Some("chat.example.org"));
    assert_eq!(categories.classify(&elsewhere), Some(Category::Mail), "never looser");
    for host in ["", " ", "."] {
        let window = page("Inbox - Gmail - Google Chrome", Some(host));
        assert_eq!(categories.classify(&window), Some(Category::Mail), "{host:?} is no host");
    }
}

#[test]
fn classifies_packaged_apps_by_family_and_terminals_by_class() {
    let categories = builtin();
    let packaged = WindowFacts {
        process: "ApplicationFrameHost.exe",
        app_id: Some("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"),
        ..WindowFacts::default()
    };
    assert_eq!(categories.classify(&packaged), Some(Category::Chat), "WhatsApp by package");
    let terminal = WindowFacts {
        process: "someshell.exe",
        class: "consolewindowclass",
        ..WindowFacts::default()
    };
    assert_eq!(categories.classify(&terminal), Some(Category::Terminal), "a console by class");
    let cascadia = WindowFacts { class: "CASCADIA_HOSTING_WINDOW_CLASS", ..WindowFacts::default() };
    assert_eq!(categories.classify(&cascadia), Some(Category::Terminal), "Windows Terminal");
}

#[test]
fn names_the_apps_of_a_mac_by_their_bundle_identifiers() {
    let categories = builtin();
    for (process, id, category) in [
        ("Mail", "com.apple.mail", Some(Category::Mail)),
        ("Microsoft Outlook", "com.microsoft.Outlook", Some(Category::Mail)),
        ("Messages", "com.apple.MobileSMS", Some(Category::Chat)),
        ("MSTeams", "com.microsoft.teams2", Some(Category::Chat)),
        ("WhatsApp", "net.whatsapp.WhatsApp", Some(Category::Chat)),
        ("Telegram", "ru.keepcoder.Telegram", Some(Category::Chat)),
        ("Phone", "com.apple.mobilephone", Some(Category::Chat)),
        ("Slack", "com.tinyspeck.slackmacgap", Some(Category::Chat)),
        ("zoom.us", "us.zoom.xos", Some(Category::Chat)),
        ("Terminal", "com.apple.Terminal", Some(Category::Terminal)),
        ("iTerm2", "com.googlecode.iterm2", Some(Category::Terminal)),
        ("Script Editor", "com.apple.ScriptEditor2", Some(Category::System)),
        ("System Settings", "com.apple.systempreferences", Some(Category::System)),
        ("Erase Assistant", "com.apple.EraseAssistant", Some(Category::System)),
        ("UserNotificationCenter", "com.apple.UserNotificationCenter", Some(Category::System)),
        ("Safari", "com.apple.Safari", Some(Category::Browser)),
        ("Google Chrome", "com.google.Chrome", Some(Category::Browser)),
        ("Google Chrome Canary", "com.google.Chrome.canary", Some(Category::Browser)),
        ("remoting_me2me_host", "com.google.ChromeRemoteDesktop", None),
        ("QQMusic", "com.tencent.QQMusicMac", None),
        ("TextEdit", "com.apple.TextEdit", None),
        ("Finder", "com.apple.finder", None),
    ] {
        let window = WindowFacts { app_id: Some(id), ..app(process) };
        assert_eq!(categories.classify(&window), category, "{id}");
        let same = WindowFacts { app_id: Some(id), ..WindowFacts::default() };
        assert_eq!(categories.classify(&same), category, "{id} without its process name");
    }
}

#[test]
fn names_the_apps_of_linux_by_their_programs() {
    let categories = builtin();
    for (category, processes) in [
        (Some(Category::Terminal), &["ptyxis", "gnome-terminal-server", "kgx", "konsole"][..]),
        (Some(Category::Terminal), &["ghostty", "tilix", "xfce4-terminal", "alacritty"]),
        (Some(Category::System), &["gnome-control-center", "gnome-disks", "resources"]),
        (Some(Category::System), &["seahorse", "gpartedbin", "dconf-editor", "snap-store"]),
        (Some(Category::System), &["xdg-desktop-portal-gnome", "prompting_client_ui"]),
        (Some(Category::Mail), &["thunderbird", "evolution", "geary", "kmail"]),
        (Some(Category::Chat), &["telegram-desktop", "Telegram", "signal-desktop", "slack"]),
        (Some(Category::Chat), &["element-desktop", "pidgin", "neochat", "Discord"]),
        (None, &["nautilus", "gnome-text-editor", "zenity", "gnome-shell", "ptyxis-agent"]),
    ] {
        for process in processes {
            assert_eq!(categories.classify(&app(process)), category, "{process}");
        }
    }
    let settings = app("systemsettings");
    assert_eq!(categories.classify(&settings), None, "Windows' own Settings has this name too");
    assert!(categories.is_settings(&settings));
}

#[test]
fn a_page_that_a_browser_installed_as_an_app_is_a_page_of_that_browser() {
    let categories = builtin();
    let chrome = "com.google.Chrome.app.cinhimbnkkaeohfgghhklpknlkffjgod";
    let safari = "com.apple.Safari.WebApp.0F1D2C3B-5A69-4788-9FAE-B0C1D2E3F405";
    for (id, title, category) in [
        (chrome, "YouTube Music", Category::Browser),
        (chrome, "Slack | general | Acme", Category::Chat),
        (safari, "Inbox (3) - Gmail", Category::Mail),
    ] {
        let window = WindowFacts { app_id: Some(id), title, ..app("app_mode_loader") };
        assert_eq!(categories.classify(&window), Some(category), "{title}");
    }
}

#[test]
fn a_window_is_a_browser_s_whatever_page_it_shows() {
    let categories = builtin();
    let mail = page("Inbox - Google Chrome", Some("mail.google.com"));
    assert_eq!(categories.classify(&mail), Some(Category::Mail));
    let (news, letter) = (page("News - Google Chrome", None), app("OUTLOOK.EXE"));
    for (window, is_browser) in [(mail, true), (news, true), (letter, false), (app(""), false)] {
        assert_eq!(categories.is_browser(&window), is_browser, "{window:?}");
    }
}

/// The first entry that matches wins, so a name that a later one has too would never count there.
#[test]
fn no_entry_names_what_another_one_does() {
    let categories = builtin();
    let mut seen = BTreeSet::new();
    for app in categories.apps.iter().filter(|app| app.titles.is_empty()) {
        for name in app.processes.iter().chain(&app.packages) {
            assert!(seen.insert(name), "{name} of {:?} is there twice", app.name);
        }
    }
}

#[test]
fn finds_the_run_dialog_by_its_title_among_explorer_windows() {
    let categories = builtin();
    for title in ["Run", "Ausführen", "ファイル名を指定して実行"] {
        let run = WindowFacts { process: "explorer.exe", title, ..WindowFacts::default() };
        assert_eq!(categories.classify(&run), Some(Category::System), "{title}");
    }
    let folder =
        WindowFacts { process: "explorer.exe", title: "Downloads", ..WindowFacts::default() };
    assert_eq!(categories.classify(&folder), None, "a folder window");
    let lower = WindowFacts { process: "explorer.exe", title: "run", ..WindowFacts::default() };
    assert_eq!(categories.classify(&lower), None, "the whole title, as Windows writes it");
}

#[test]
fn reads_the_facts_of_a_desktop_state_window() {
    let window = WindowInfo {
        hwnd: 7,
        pid: 42,
        process: "chrome.exe".to_owned(),
        exe_version: None,
        title: Untrusted::new("Inbox - Gmail - Google Chrome".to_owned()),
        class: "Chrome_WidgetWin_1".to_owned(),
        monitor_ordinal: Some(1),
        frame_rect: Rect::default(),
        z_order: 0,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: true,
        is_eileen: false,
        is_private: false,
        url_host: Some(Personal::new("discord.com".to_owned())),
    };
    let facts = WindowFacts::of(&window, None);
    assert_eq!(facts.url_host, Some("discord.com"), "the host");
    assert_eq!(builtin().classify(&facts), Some(Category::Chat), "by host, not title");
}

#[test]
fn knows_recorders_and_the_settings_security_pages() {
    let categories = builtin();
    assert!(categories.is_recorder("OBS64.EXE"), "OBS");
    assert!(!categories.is_recorder("chrome.exe"), "not a recorder");
    assert!(categories.is_settings(&app("SystemSettings.exe")), "Settings by process");
    let framed = WindowFacts {
        process: "ApplicationFrameHost.exe",
        app_id: Some(
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
        ),
        title: "Settings",
        ..WindowFacts::default()
    };
    assert!(categories.is_settings(&framed), "Settings by package, in its frame");
    assert!(!categories.is_settings(&app("ApplicationFrameHost.exe")), "another framed app");
    let pages =
        |breadcrumb: &[&str]| categories.is_security_settings_page(breadcrumb.iter().copied());
    assert!(pages(&[" Privacy & security "]), "a security page");
    assert!(pages(&["windows security"]), "any case");
    assert!(pages(&["Privacy & security", "Camera"]), "a page below one");
    assert!(pages(&["Datenschutz und Sicherheit", "Kamera"]), "in German");
    assert!(pages(&["Accounts", "サインイン オプション"]), "in Japanese");
    assert!(!pages(&["System", "Display"]), "an ordinary page");
    assert!(!pages(&[]), "no heading read");
}

#[test]
fn only_mail_chat_and_social_send_messages() {
    let senders = [Category::Mail, Category::Chat, Category::Social];
    for category in [
        Category::Mail,
        Category::Chat,
        Category::Social,
        Category::Terminal,
        Category::System,
        Category::Recorder,
        Category::Browser,
    ] {
        assert_eq!(category.sends_messages(), senders.contains(&category), "{category:?}");
    }
}

#[test]
fn refuses_a_file_that_breaks_the_format() {
    let settings = "[settings]\nprocesses = []\nsecurity_pages = []\n";
    let cases = [
        ("[[app]]\nname = \"a\"\ncategory = \"mail\"\n", "names no process, package or class"),
        (
            "[[app]]\nname = \"a\"\ncategory = \"mail\"\nprocesses = [\"C:/x.exe\"]\n",
            "a process name is a path or empty",
        ),
        (
            "[[site]]\nname = \"s\"\ncategory = \"terminal\"\nhosts = [\"a.com\"]\n",
            "a site is mail, chat or social",
        ),
        (
            "[[site]]\nname = \"s\"\ncategory = \"chat\"\nhosts = [\"https://a.com\"]\n",
            "a host is not a bare host name",
        ),
        (
            "[[site]]\nname = \"s\"\ncategory = \"chat\"\nhosts = [\"a..com\"]\n",
            "a host is not a bare host name",
        ),
        ("[[site]]\nname = \"s\"\ncategory = \"chat\"\ntitles = [\"S\"]\n", "a site names no host"),
    ];
    let more = [
        (
            "[[app]]\nname = \"a\"\ncategory = \"mail\"\nprocesses = [\"a\"]\ntitles = [\" \"]\n",
            "a package, class or title is empty",
        ),
        (
            "[[site]]\nname = \"s\"\ncategory = \"chat\"\nhosts = [\"a.com\"]\ntitles = [\"\"]\n",
            "a title is empty",
        ),
    ];
    for (text, reason) in cases.into_iter().chain(more) {
        match AppCategories::from_toml(&format!("{text}{settings}")) {
            Err(CategoriesError::Invalid { reason: got, .. }) => assert_eq!(got, reason, "{text}"),
            other => panic!("{text}: {other:?}"),
        }
    }
    for text in [
        "[[app]]\nname = \"a\"\ncategory = \"games\"\nprocesses = [\"a\"]\n",
        "[[app]]\nname = \"a\"\ncategory = \"mail\"\nprocess = [\"a\"]\n",
    ] {
        let parsed = AppCategories::from_toml(&format!("{text}{settings}"));
        assert!(matches!(parsed, Err(CategoriesError::Parse(_))), "{text}: {parsed:?}");
    }
    assert!(
        matches!(AppCategories::from_toml(""), Err(CategoriesError::Parse(_))),
        "[settings] is required"
    );
}

#[test]
fn splits_titles_at_every_separator() {
    assert_eq!(
        segments("a - b | c / d \u{b7} e \u{2022} f \u{2013} g \u{2014} h"),
        ["a", "b", "c", "d", "e", "f", "g", "h"],
        "every separator"
    );
    assert_eq!(segments("well-known a-b"), ["well-known a-b"], "a hyphen inside a word");
    assert_eq!(segments(" - "), ["", ""], "a separator alone");
}

proptest! {
    #[test]
    fn no_window_makes_the_matcher_panic(
        process in any::<String>(),
        app_id in proptest::option::of(any::<String>()),
        class in any::<String>(),
        title in any::<String>(),
        host in proptest::option::of(any::<String>()),
    ) {
        let categories = builtin();
        let window = WindowFacts {
            process: &process,
            app_id: app_id.as_deref(),
            class: &class,
            title: &title,
            url_host: host.as_deref(),
        };
        let category = categories.classify(&window);
        if host.is_none() && process == "chrome.exe" {
            prop_assert!(category.is_some(), "a browser window always has a category");
        }
    }
}
