//! Linux's entries in the open rules (BUILD.md section 2.7): the files that run code when opened,
//! the apps that run what they are given, and the URI schemes no setting can approve. They count
//! on every OS, beside Windows' in [`super`], since an entry can only raise a tier.
//!
//! # Where the entries come from
//!
//! - Extensions: shared-mime-info 2.4 gives each its type, and GNOME's defaults on Ubuntu 24.04
//!   (`gnome-mimeapps.list`, and the desktop entries of `gnome-software`, `libreoffice-common`,
//!   `yelp`, `apturl` and `icedtea-netx`) the program that takes the type. `.bash`, `.zsh`,
//!   `.ksh`, `.run` and `.bin` have no type there and are listed by name.
//! - Schemes: those desktop entries, snapd's, GNOME Software 48's, and `GVfs` 1.54's `*.mount`
//!   files.
//! - Apps: WP10's own choice of names, not a list Ubuntu keeps.
//!
//! # Left out
//!
//! - Files that only an editor opens: other languages' sources (`.pl`, `.rb`, `.lua`, `.php`),
//!   `.service` and `.theme`. A shell script opens in GNOME's editor too, and stays listed for
//!   being a script, as `.ps1` is.
//! - Archives (`.tar.gz`, `.gem`) and disk images (`.iso`, `.img`), which open as a folder.
//! - `appstream:`, which shows an app's page in the software centre and installs nothing by itself,
//!   as `ms-windows-store:` does, and `LibreOffice`'s `ms-word:` and its siblings, which are
//!   Office's own on Windows. A setting has to approve each first.
//! - The execute bit, which no name shows (`docs/wp/WP10-linux.md`, Findings, point 9).

/// Extensions that install or run something when opened, and shell scripts.
pub(super) const RUNS_CODE_EXTENSIONS: &[&str] = &[
    // Shell scripts.
    "sh",
    "bash",
    "zsh",
    "ksh",
    "csh",
    "fish",
    // Desktop entries, Linux's `.lnk`: a command line of their own, or a link.
    "desktop",
    "kdelnk",
    // Programs. `.run` and `.bin` have no type of their own; self-extracting installers use them.
    "appimage",
    "run",
    "bin",
    // Packages, which the software centre installs.
    "deb",
    "udeb",
    "rpm",
    "flatpak",
    "xdgapp",
    "flatpakref",
    "flatpakrepo",
    "snap",
    // Firmware for GNOME Software, and extensions for LibreOffice and Firefox.
    "cab",
    "oxt",
    "xpi",
    // Java Web Start, which downloads a program and runs it.
    "jnlp",
];

/// Apps that start a shell, an interpreter or whatever file they are given, by name without a
/// version.
pub(super) const INTERPRETERS: &[&str] = &[
    // Shells.
    "dash",
    "ash",
    "rbash",
    "ksh",
    "mksh",
    "csh",
    "tcsh",
    "fish",
    "busybox",
    // Languages.
    "perl",
    "ruby",
    "irb",
    "lua",
    "luajit",
    "php",
    "tclsh",
    "wish",
    "expect",
    "gjs",
    "awk",
    "gawk",
    "mawk",
    "nodejs",
    "deno",
    "bun",
    "java",
    "javaws",
    "mono",
    "wine",
    "wineconsole",
    // Programs that run another program.
    "env",
    "sudo",
    "su",
    "doas",
    "pkexec",
    "run0",
    "runuser",
    "setsid",
    "nohup",
    "nice",
    "timeout",
    "xargs",
    "systemd-run",
    "dbus-run-session",
    "flatpak",
    "snap",
    "bwrap",
    // Openers, which pick the program themselves. `open` and `browse` are `xdg-open` on Ubuntu.
    "xdg-open",
    "open",
    "browse",
    "gio",
    "gtk-launch",
    "kde-open",
    "exo-open",
    // Terminals whose argument is the program to run.
    "x-terminal-emulator",
    "xterm",
    "uxterm",
    "lxterm",
    "koi8rxterm",
    "kitty",
    "foot",
    "footclient",
];

/// Schemes no setting can approve, beside those that are every OS's.
pub(super) const NEVER_ALLOWED: &[&str] = &[
    // GVfs, which reaches files as `smb:` does: `admin:` as root, the rest on other machines,
    // devices and accounts, in archives and in the desktop's own lists.
    "admin",
    "afc",
    "afp",
    "archive",
    "burn",
    "cdda",
    "computer",
    "dav",
    "davs",
    "dav+sd",
    "davs+sd",
    "dns-sd",
    "ftps",
    "ftpis",
    "google-drive",
    "gphoto2",
    "localtest",
    "mtp",
    "network",
    "nfs",
    "onedrive",
    "recent",
    "sftp",
    "ssh",
    "trash",
    "wsdd",
    // Yelp, which reads the file a help address names.
    "ghelp",
    "help",
    "info",
    "man",
    // LibreOffice, which opens files on other machines and runs its own commands.
    "vnd.libreoffice.cmis",
    "vnd.libreoffice.command",
    "vnd.sun.star.webdav",
    "vnd.sun.star.webdavs",
    // Installers and Java Web Start. `snap:` installs the snap store to open the link in.
    "apt",
    "apt+http",
    "flatpak+https",
    "snap",
    "jnlp",
    "jnlps",
];

/// The app a lowercase `with_app` file name stands for. An app's id on Linux is its desktop
/// entry's file name (`org.gnome.TextEditor.desktop`), so on a bare name the suffix says nothing,
/// even twice (Telegram's is `org.telegram.desktop.desktop`); in a path it names the file, which
/// is a launcher and stays one.
pub(super) fn app_name(name: &str, in_a_path: bool) -> &str {
    if in_a_path { name } else { name.trim_end_matches(".desktop") }
}

/// The names a table may list a lowercase program name or app id under:
///
/// - the program without `.exe` or `.com`, and without the `-stable` of Ubuntu's Wine;
/// - what stands before its version: `perl5.38-x86_64-linux-gnu` and `lua54` are `perl` and `lua`;
/// - an id's last part, after `.` or a snap's `_`: `org.codeberg.dnkl.foot` is `foot`;
/// - that part's last word: `debian-xterm` and `openjdk-21-java` are `xterm` and `java`.
pub(super) fn listed_names(name: &str) -> [&str; 4] {
    let program = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".com")).unwrap_or(name);
    let program = program.strip_suffix("-stable").unwrap_or(program);
    let version = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-');
    let unversioned = program
        .split_once(|c: char| c.is_ascii_digit())
        .map_or(program, |(before, _)| before.trim_end_matches(version));
    let id = program.trim_end_matches(version);
    let part = id.rsplit(['.', '_']).next().unwrap_or(id);
    let word = part.rsplit('-').next().unwrap_or(part);
    [program, unversioned, part, word]
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::{PathAccess, PathClass, PathFact};
    use eileen_contracts::ids::Personal;
    use eileen_contracts::jobs::Tier;
    use eileen_contracts::tools::apps::AppsOpenPath;
    use proptest::prelude::*;

    use super::super::{
        INTERPRETERS as WINDOWS_INTERPRETERS, NEVER_ALLOWED as WINDOWS_NEVER_ALLOWED,
        OpenPathReason, OpenPathTier, RUNS_CODE_EXTENSIONS as WINDOWS_EXTENSIONS, UriRefusal,
        check_uri, extension, file_name, open_path_tier,
    };
    use super::{INTERPRETERS, NEVER_ALLOWED, RUNS_CODE_EXTENSIONS};

    /// Every extension, written out, so an entry that goes missing fails here.
    const EXTENSIONS: &str = "sh bash zsh ksh csh fish desktop kdelnk appimage run bin deb udeb \
        rpm flatpak xdgapp flatpakref flatpakrepo snap cab oxt xpi jnlp";
    /// Every app.
    const APPS: &str = "dash ash rbash ksh mksh csh tcsh fish busybox perl ruby irb lua luajit \
        php tclsh wish expect gjs awk gawk mawk nodejs deno bun java javaws mono wine \
        wineconsole env sudo su doas pkexec run0 runuser setsid nohup nice timeout xargs \
        systemd-run dbus-run-session flatpak snap bwrap xdg-open open browse gio gtk-launch \
        kde-open exo-open x-terminal-emulator xterm uxterm lxterm koi8rxterm kitty foot footclient";
    /// Every scheme.
    const SCHEMES: &str = "admin afc afp archive burn cdda computer dav davs dav+sd davs+sd \
        dns-sd ftps ftpis google-drive gphoto2 localtest mtp network nfs onedrive recent sftp ssh \
        trash wsdd ghelp help info man vnd.libreoffice.cmis vnd.libreoffice.command \
        vnd.sun.star.webdav vnd.sun.star.webdavs apt apt+http flatpak+https snap jnlp jnlps";

    const DOC: &str = "/home/me/notes.txt";

    fn words(list: &str) -> Vec<&str> {
        list.split_whitespace().collect()
    }

    fn fact(class: PathClass, canonical: &str) -> PathFact {
        PathFact {
            arg: "path".to_owned(),
            class,
            access: PathAccess::Open,
            canonical: Personal::new(canonical.to_owned()),
            runs_code: false,
            opens_web: false,
            git_component: false,
            program_settings: false,
        }
    }

    fn open(path: &str, with_app: Option<&str>, facts: &[PathFact]) -> OpenPathTier {
        let args = AppsOpenPath { path: path.to_owned(), with_app: with_app.map(str::to_owned) };
        open_path_tier(&args, facts)
    }

    fn hud_only(reason: OpenPathReason) -> OpenPathTier {
        OpenPathTier { tier: Tier::Consequential, hud_only: true, reason }
    }

    #[test]
    fn every_linux_file_that_runs_code_is_tier_two_on_the_hud_only() {
        assert_eq!(RUNS_CODE_EXTENSIONS, words(EXTENSIONS), "the table");
        for ext in words(EXTENSIONS) {
            for name in [format!("x.{ext}"), format!("X.{}", ext.to_uppercase())] {
                let path = format!("/home/me/Downloads/{name}");
                let facts = [fact(PathClass::Elsewhere, &path)];
                assert_eq!(open(&path, None, &facts), hud_only(OpenPathReason::RunsCode), "{path}");
                let link = open(DOC, None, &facts);
                assert_eq!(link, hud_only(OpenPathReason::RunsCode), "a link to {path}");
            }
        }
    }

    #[test]
    fn what_only_an_editor_or_an_archive_viewer_opens_stays_tier_one() {
        for name in [
            "notes.txt",
            "site.pl",
            "Gemfile.rb",
            "init.lua",
            "eileen.service",
            "src.tar.gz",
            "ubuntu.iso",
            "x.sh.txt",
            "Videos",
        ] {
            let path = format!("/home/me/{name}");
            let opened = open(&path, None, &[fact(PathClass::Elsewhere, &path)]);
            assert_eq!(opened.reason, OpenPathReason::Document, "{path}");
        }
    }

    #[test]
    fn every_linux_app_that_runs_its_file_is_tier_two_on_the_hud_only() {
        assert_eq!(INTERPRETERS, words(APPS), "the table");
        for app in words(APPS) {
            for with_app in [
                app.to_owned(),
                app.to_uppercase(),
                format!("/usr/bin/{app}"),
                format!("{app}.desktop"),
            ] {
                let opened = open(DOC, Some(&with_app), &[fact(PathClass::Elsewhere, DOC)]);
                assert_eq!(opened, hud_only(OpenPathReason::Interpreter), "{with_app}");
            }
        }
    }

    #[test]
    fn a_version_or_a_prefix_on_an_apps_name_hides_nothing() {
        for app in [
            "perl5.38.2",
            "/usr/bin/ruby3.2",
            "lua5.4",
            "tclsh8.6",
            "php8.3",
            "ksh93",
            "wine64",
            "kde-open5",
            "bash-5.2",
            "perl5.38-x86_64-linux-gnu",
            "/usr/bin/wine-stable",
            "regsvr32-stable",
            "lua54.exe",
            r"C:\lua\lua5.4.exe",
            "perl5.38.2.exe",
            "tclsh86.exe",
            "wish86.exe",
            "php8.3.exe",
            "busybox64.exe",
            r"C:\Program Files\Git\git-bash.exe",
        ] {
            let opened = open(DOC, Some(app), &[fact(PathClass::Elsewhere, DOC)]);
            assert_eq!(opened, hud_only(OpenPathReason::Interpreter), "{app}");
        }
    }

    #[test]
    fn an_app_named_by_its_desktop_entry_is_judged_as_the_app() {
        for (app, reason) in [
            ("org.gnome.TextEditor.desktop", OpenPathReason::Document),
            ("org.videolan.VLC.desktop", OpenPathReason::Document),
            ("Bash.desktop", OpenPathReason::Interpreter),
            ("python3.12.desktop", OpenPathReason::Interpreter),
            ("setup.sh.desktop", OpenPathReason::Interpreter),
            ("/home/me/Downloads/editor.desktop", OpenPathReason::Interpreter),
            (r"C:\d\editor.desktop", OpenPathReason::Interpreter),
            // Ids as Ubuntu 24.04's packages, Telegram, WineHQ and snaps write them.
            ("org.telegram.desktop.desktop", OpenPathReason::Document),
            ("telegram-desktop_telegram-desktop.desktop", OpenPathReason::Document),
            ("snap-store_snap-store.desktop", OpenPathReason::Document),
            ("org.codeberg.dnkl.foot.desktop", OpenPathReason::Interpreter),
            ("org.codeberg.dnkl.footclient.desktop", OpenPathReason::Interpreter),
            ("debian-xterm.desktop", OpenPathReason::Interpreter),
            ("debian-uxterm.desktop", OpenPathReason::Interpreter),
            ("openjdk-21-java.desktop", OpenPathReason::Interpreter),
            ("org.winehq.Wine.desktop", OpenPathReason::Interpreter),
            ("ruby_irb.desktop", OpenPathReason::Interpreter),
        ] {
            let opened = open(DOC, Some(app), &[fact(PathClass::Elsewhere, DOC)]);
            assert_eq!(opened.reason, reason, "{app}");
        }
    }

    #[test]
    fn no_setting_approves_a_linux_scheme_that_reaches_files_or_runs_code() {
        assert_eq!(NEVER_ALLOWED, words(SCHEMES), "the table");
        for scheme in words(SCHEMES) {
            let approved = [scheme.to_owned()];
            for uri in [format!("{scheme}:///etc/shadow"), format!("{}:x", scheme.to_uppercase())] {
                assert_eq!(
                    check_uri(&uri, &approved),
                    Err(UriRefusal::NeverAllowed(scheme.to_owned())),
                    "{uri}"
                );
            }
        }
    }

    #[test]
    fn no_linux_entry_repeats_one_of_windows() {
        for (linux, windows) in [
            (RUNS_CODE_EXTENSIONS, WINDOWS_EXTENSIONS),
            (INTERPRETERS, WINDOWS_INTERPRETERS),
            (NEVER_ALLOWED, WINDOWS_NEVER_ALLOWED),
        ] {
            let twice: Vec<_> = linux.iter().filter(|entry| windows.contains(entry)).collect();
            assert!(twice.is_empty(), "{twice:?}");
        }
    }

    /// The tier Windows' tables give alone, reading the first fact, as the rule stood before
    /// Linux's entries.
    fn windows_alone(path: &str, with_app: Option<&str>, facts: &[PathFact]) -> Tier {
        let code =
            |path: &str| extension(path).is_some_and(|ext| WINDOWS_EXTENSIONS.contains(&&*ext));
        let interpreter = |app: &str| {
            let name = file_name(app).to_ascii_lowercase();
            let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, ""));
            (!matches!(ext, "exe" | "com") && WINDOWS_EXTENSIONS.contains(&ext))
                || stem.starts_with("python")
                || WINDOWS_INTERPRETERS.contains(&stem)
        };
        let fact = facts.iter().find(|fact| fact.arg == "path");
        match fact.map(|fact| fact.class) {
            Some(PathClass::EileenData | PathClass::Credential | PathClass::BrowserProfile) => {
                Tier::Blocked
            }
            None | Some(PathClass::Unknown) => Tier::Consequential,
            _ if fact.is_some_and(|fact| fact.runs_code || code(fact.canonical.get()))
                || code(path)
                || with_app.is_some_and(interpreter) =>
            {
                Tier::Consequential
            }
            Some(_) => Tier::Reversible,
        }
    }

    /// A file or app name in some case: one to three parts from the tables and from ordinary
    /// names, with an ending Windows drops, a version or a desktop entry's suffix.
    fn name() -> impl Strategy<Value = String> {
        let table = [RUNS_CODE_EXTENSIONS, INTERPRETERS, WINDOWS_EXTENSIONS, WINDOWS_INTERPRETERS];
        let listed = proptest::sample::select(table.concat());
        let ordinary = proptest::sample::select(vec!["notes", "txt", "org", "python3", "12", ""]);
        let part = prop_oneof![2 => listed, 1 => ordinary];
        let end = proptest::sample::select(vec!["", ".", " ", "5.38", ".desktop"]);
        (proptest::collection::vec(part, 1..4), end, any::<bool>()).prop_map(
            |(parts, end, upper)| {
                let name = parts.join(".") + end;
                if upper { name.to_uppercase() } else { name }
            },
        )
    }

    /// An ordinary document half the time, so that the app or a fact decides; else a name alone,
    /// or in a Linux or a Windows folder.
    fn path() -> impl Strategy<Value = String> {
        let folder = proptest::sample::select(vec!["", "/home/me/", r"C:\d\"]);
        let named = (folder, name()).prop_map(|(folder, name)| format!("{folder}{name}"));
        prop_oneof![Just(DOC.to_owned()), named]
    }

    /// Up to three facts, most of them for the path and of a class that opens at tier 1.
    fn facts() -> impl Strategy<Value = Vec<PathFact>> {
        let class = prop_oneof![
            4 => Just(PathClass::Elsewhere),
            1 => Just(PathClass::JobFolder),
            1 => Just(PathClass::Credential),
            1 => Just(PathClass::Unknown),
        ];
        let one = (class, path(), proptest::bool::weighted(0.1), proptest::bool::weighted(0.9))
            .prop_map(|(class, canonical, runs_code, for_path)| PathFact {
                arg: if for_path { "path" } else { "with_app" }.to_owned(),
                runs_code,
                ..fact(class, &canonical)
            });
        proptest::collection::vec(one, 0..4)
    }

    proptest! {
        // The names that decide are few among all; these many take about 0.1 s.
        #![proptest_config(ProptestConfig::with_cases(8192))]

        #[test]
        fn no_linux_entry_lowers_a_tier(
            path in path(),
            with_app in proptest::option::of(
                (proptest::sample::select(vec!["", "/usr/bin/"]), name()).prop_map(|(a, b)| a.to_owned() + &b)
            ),
            facts in facts(),
        ) {
            let before = windows_alone(&path, with_app.as_deref(), &facts);
            let now = open(&path, with_app.as_deref(), &facts);
            prop_assert!(now.tier >= before, "{:?} was {:?}", now, before);
            prop_assert_eq!(now.hud_only, now.tier == Tier::Consequential);
        }
    }
}
