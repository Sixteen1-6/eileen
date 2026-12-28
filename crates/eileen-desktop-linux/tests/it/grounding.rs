//! `Grounding` on Linux: `LinuxDesktop` through a bridge on a private session bus, whose fake
//! launcher names a second private bus as the accessibility bus, with a fake registry and fake
//! apps on it (`fake`). The test's thread calls the desktop as the desktop server does, blocking;
//! the fakes run on a runtime of their own. An app is a connection of the test's own process, or a
//! program with a name of its own (`processes`) where that name matters. What has the focus is in
//! `focus`, and what is marked there in `marked`.

use std::sync::atomic::Ordering;
use std::time::Duration;

use eileen_contracts::desktop::{Point, Rect, WindowInfo, WindowRef};
use eileen_contracts::ids::Untrusted;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_dbus_linux::{Bridge, Names, owner_changes};
use eileen_desktop_linux::{CALL_TIMEOUT, LinuxDesktop, LinuxDesktopSettings};
use eileen_platform::{
    Automation, Deadline, ElementHandle, Grounding, PlatformError, SystemVolume, TreeLimits,
    VolumeState, WindowControl,
};
use tokio::time::Instant;

use crate::fake::{
    ACCESS_DENIED, ACTIVE, App, DEFUNCT, EDITABLE, FOCUSED, ICONIFIED, NO_REPLY, Node, ROOT,
    Reference, SHOWING, Session, UNKNOWN_INTERFACE, UNKNOWN_METHOD, UNKNOWN_OBJECT,
    UNKNOWN_PROPERTY, registry, registry_root, words,
};

mod focus;
mod marked;
mod processes;
use processes::Program;

/// AT-SPI2's role numbers the tests use, written out.
const DIALOG: u32 = 16;
const FRAME: u32 = 23;
const TEXT: u32 = 61;
const APPLICATION: u32 = 75;

/// The fakes, on a multi-thread runtime of their own: the session bus with the launcher, and
/// the accessibility bus with the apps and, once a desktop is made, the registry.
struct World {
    runtime: tokio::runtime::Runtime,
    apps: Vec<App>,
    programs: Vec<Program>,
    /// The roots the registry lists, in order.
    roots: Vec<Reference>,
    registry: Option<zbus::Connection>,
    session: Option<Session>,
    a11y: PrivateBus,
}

impl World {
    fn new() -> Self {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        let runtime = runtime.unwrap();
        let a11y = PrivateBus::start();
        let session = Some(runtime.block_on(Session::start(a11y.address())));
        let (apps, programs, roots) = (Vec::new(), Vec::new(), Vec::new());
        Self { runtime, apps, programs, roots, registry: None, session, a11y }
    }

    /// Starts an app of this process with the objects `nodes` gives; its index.
    fn serve(&mut self, nodes: impl FnOnce(&App) -> Vec<(String, Node)>) -> usize {
        let app = self.runtime.block_on(async {
            let app = App::start(&self.a11y).await;
            for (path, node) in nodes(&app) {
                app.add(&path, node).await;
            }
            app
        });
        self.roots.push(app.reference(ROOT));
        self.apps.push(app);
        self.apps.len() - 1
    }

    /// Starts an app of this process with these windows, active or not, which answers always.
    fn app(&mut self, windows: &[(bool, &str)]) -> usize {
        self.serve(|app| app_nodes(app, windows, None))
    }

    /// Starts an app as a program with the file name `exe`, which answers `answers` times.
    fn program(&mut self, exe: &str, windows: &[(bool, &str)], answers: Option<u32>) -> u32 {
        let program = Program::start(&self.a11y, exe, windows, answers);
        let program = self.runtime.block_on(program);
        let pid = program.pid();
        self.roots.push(program.root());
        self.programs.push(program);
        pid
    }

    /// Closes app `app`'s connection, as an app that quits does, and waits until the bus has
    /// seen it go.
    fn close(&mut self, app: usize) {
        let app = self.apps.remove(app);
        let name = app.name();
        self.runtime.block_on(async {
            let watcher = self.a11y.connect().await;
            let mut changes = owner_changes(&watcher, Names::Name(&name)).await.unwrap();
            app.close().await;
            while changes.next().await.unwrap().new.is_some() {}
        });
    }

    /// A desktop on a bridge to the session bus. The first one serves the registry, which lists
    /// the roots so far.
    fn desktop(&mut self, settings: LinuxDesktopSettings) -> LinuxDesktop {
        if self.registry.is_none() {
            let roots = self.roots.clone();
            self.registry = Some(self.runtime.block_on(registry(&self.a11y, roots)));
        }
        let bus = &self.session.as_ref().unwrap().bus;
        LinuxDesktop::new(Bridge::on_private_bus(bus).unwrap(), settings)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // The connections and the programs end inside their runtime's context, a panicking test's
        // included.
        let _context = self.runtime.enter();
        self.programs.clear();
        self.apps.clear();
        self.registry = None;
        self.session = None;
    }
}

/// An app's root and its windows, active or not. The root answers `answers` times, or always.
fn app_nodes(app: &App, windows: &[(bool, &str)], answers: Option<u32>) -> Vec<(String, Node)> {
    let paths: Vec<_> = (0..windows.len()).map(|n| format!("/w{n}")).collect();
    let listed: Vec<_> = paths.iter().map(String::as_str).collect();
    let root = Node { answers, ..root(app, &listed) };
    let windows = windows.iter().map(|(active, title)| {
        let states: &[u32] = if *active { &[ACTIVE] } else { &[] };
        window(FRAME, title, states)
    });
    std::iter::once((ROOT.to_owned(), root)).chain(paths.iter().cloned().zip(windows)).collect()
}

/// An app's root, which lists the app's windows at `windows`.
fn root(app: &App, windows: &[&str]) -> Node {
    Node { role: APPLICATION, ..Node::showing("app", app.references(windows)) }
}

/// A showing top-level window of `role`, named `name`, in `states` too.
fn window(role: u32, name: &str, states: &[u32]) -> Node {
    Node { role, states: words(&[&[SHOWING], states].concat()), ..Node::showing(name, vec![]) }
}

/// A text field with the focus, in which all of `text` is marked.
fn marked(text: &str) -> Node {
    Node {
        role: TEXT,
        states: words(&[SHOWING, FOCUSED, EDITABLE]),
        text: Some(text.to_owned()),
        marked: vec![(0, i32::try_from(text.chars().count()).unwrap())],
        ..Node::default()
    }
}

/// What the tests compare of each window: its title, and whether it is in front.
fn told(windows: &[WindowInfo]) -> Vec<(&str, bool)> {
    windows.iter().map(|window| (window.title.get().as_str(), window.is_foreground)).collect()
}

fn titles_and_privacy(windows: &[WindowInfo]) -> Vec<(&str, bool)> {
    windows.iter().map(|window| (window.title.get().as_str(), window.is_private)).collect()
}

fn ids(windows: &[WindowInfo]) -> Vec<i64> {
    windows.iter().map(|window| window.hwnd).collect()
}

/// The foreground call's answer while nobody knows which window is in front.
const NOBODY_KNOWS: Result<Option<WindowRef>, PlatformError> =
    Err(PlatformError::DeadlineExceeded { call: "foreground window" });

#[test]
fn the_windows_are_each_apps_and_the_active_one_comes_first() {
    let mut world = World::new();
    world.serve(|app| {
        vec![
            (ROOT.to_owned(), root(app, &["/inbox", "/away", "/gone", "/closed", "/inbox"])),
            ("/inbox".to_owned(), window(FRAME, "Inbox \u{202E}(3)", &[])),
            ("/away".to_owned(), window(DIALOG, "Away", &[ICONIFIED])),
            ("/gone".to_owned(), window(FRAME, "Gone", &[ACTIVE, DEFUNCT])),
        ]
    });
    world.app(&[(false, "Files"), (true, "Notes"), (true, "Stale")]);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let windows = desktop.windows(true).unwrap();
    assert_eq!(
        told(&windows),
        [
            ("Notes", true),
            ("Inbox (3)", false),
            ("Away", false),
            ("Files", false),
            ("Stale", false)
        ],
        "the first active window that is still there, then the registry's order, each window once"
    );
    let inbox = &windows[1];
    let exe = std::env::current_exe().unwrap();
    let expected = WindowInfo {
        hwnd: inbox.hwnd,
        pid: std::process::id(),
        process: exe.file_name().unwrap().to_str().unwrap().to_owned(),
        exe_version: None,
        title: Untrusted::new("Inbox (3)".to_owned()),
        class: "frame".to_owned(),
        monitor_ordinal: None,
        frame_rect: Rect::default(),
        z_order: 1,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: false,
        is_eileen: false,
        is_private: false,
        url_host: None,
    };
    assert_eq!(
        inbox, &expected,
        "its process from the bus's daemon, and no place, not even a size"
    );
    let away = &windows[2];
    assert_eq!((away.class.as_str(), away.is_minimized), ("dialog", true));
    let shown = desktop.windows(false).unwrap();
    assert_eq!(shown.len(), 4, "a minimized window only when it is asked for");
    assert!(shown.iter().all(|window| !window.is_minimized));
    let front = WindowRef { hwnd: windows[0].hwnd, pid: std::process::id() };
    assert_eq!(desktop.foreground(), Ok(Some(front)));
}

#[test]
fn an_id_fits_53_bits_and_is_the_same_for_every_desktop_while_the_window_is_there() {
    let mut world = World::new();
    world.app(&[(false, "A"), (false, "B")]);
    world.app(&[(true, "C"), (false, "D")]);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let first = ids(&desktop.windows(true).unwrap());
    let mut different = first.clone();
    different.sort_unstable();
    different.dedup();
    assert_eq!(different.len(), 4, "each window has its own, two apps' at the same path too");
    assert!(first.iter().all(|id| (1..1 << 53).contains(id)), "{first:?}");
    assert_eq!(ids(&desktop.windows(true).unwrap()), first, "again");
    let other = world.desktop(LinuxDesktopSettings::default());
    assert_eq!(ids(&other.windows(true).unwrap()), first, "as another process finds them");
    world.close(0);
    let left = desktop.windows(true).unwrap();
    assert_eq!(told(&left), [("C", true), ("D", false)], "an app that quit has no window");
    assert_eq!(ids(&left), [first[0], first[3]], "and the others keep their ids");
    assert_eq!(desktop.foreground().unwrap().map(|front| front.hwnd), Some(first[0]));
}

#[test]
fn no_active_window_is_none_in_front() {
    let mut world = World::new();
    world.app(&[(false, "Idle")]);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    assert_eq!(desktop.foreground(), Ok(None));
    assert_eq!(told(&desktop.windows(true).unwrap()), [("Idle", false)]);
}

/// Firefox's titles are what its Linux builds make of `browser-main-private-window-title` in each
/// language, after the page's title and a long dash; Chromium's are its message 6751344591405861699.
#[test]
fn a_browser_window_is_private_unless_its_title_ends_in_the_browsers_name_alone() {
    let firefox = [
        ("Mozilla Firefox", false),
        ("News \u{2014} Mozilla Firefox", false),
        ("Private Browsing tips \u{2014} Mozilla Firefox", false),
        ("News \u{2014} Mozilla Firefox Private Browsing", true),
        ("Mozilla Firefox Private Browsing", true),
        ("Actualités \u{2014} Navigation privée de Mozilla Firefox", true),
        ("Новости \u{2014} Приватный просмотр Mozilla Firefox", true),
        ("Новини \u{2014} Приватний перегляд Mozilla Firefox", true),
        ("Νέα \u{2014} Ιδιωτική περιήγηση Mozilla Firefox", true),
        ("חדשות \u{2014} גלישה פרטית של Mozilla Firefox", true),
        ("גלישה פרטית של Mozilla Firefox", true),
        ("Zprávy \u{2014} Anonymní prohlížení \u{2014} Mozilla Firefox", true),
        ("Anonymní prohlížení \u{2014} Mozilla Firefox", true),
        ("NewsMozilla Firefox", true),
        ("Library", true),
    ];
    let chrome = [
        ("News - Google Chrome", false),
        ("Nyheder \u{2013} Google Chrome", false),
        ("Chromium", false),
        ("News - Chromium", false),
        ("News - Google Chrome (Incognito)", true),
        ("Actualités - Google Chrome (Navigation privée)", true),
        ("ニュース - Google Chrome（シークレット モード）", true),
        ("News - Google Chrome (Guest)", true),
        ("News", true),
        ("", true),
    ];
    let unknown = [("News", true), ("News \u{2014} Mozilla Firefox", true)];
    let edge = [("News - [InPrivate] - Microsoft\u{200B} Edge", true)];
    let others = [("News \u{2014} Mozilla Firefox Private Browsing", false)];
    let mut world = World::new();
    let mut expected = Vec::new();
    for (exe, windows) in [
        ("firefox", &firefox[..]),
        ("chrome", &chrome[..]),
        ("epiphany", &unknown[..]),
        ("msedge", &edge[..]),
        ("nautilus", &others[..]),
    ] {
        let titles: Vec<_> = windows.iter().map(|(title, _)| (false, *title)).collect();
        world.program(exe, &titles, None);
        expected.extend_from_slice(windows);
    }
    let windows = world.desktop(LinuxDesktopSettings::default()).windows(true).unwrap();
    let found: Vec<_> = windows.iter().map(|window| window.is_private).collect();
    let wanted: Vec<_> = expected.iter().map(|(_, is_private)| *is_private).collect();
    assert_eq!(found, wanted, "{:#?}", titles_and_privacy(&windows));
}

#[test]
fn a_process_that_is_not_the_app_gives_no_name_and_its_window_is_private() {
    let mut world = World::new();
    let not_the_app =
        ["xdg-dbus-proxy", "python3.14", "gjs-console", "node", "java", "perl", "ruby3.3"];
    let mut expected = Vec::new();
    for exe in not_the_app {
        expected.push((world.program(exe, &[(false, "Notes")], None), "", true, false));
    }
    for (exe, is_eileen) in [("nautilus", false), ("eileen-hud", true)] {
        expected.push((world.program(exe, &[(false, "Notes")], None), exe, false, is_eileen));
    }
    let windows = world.desktop(LinuxDesktopSettings::default()).windows(true).unwrap();
    let found: Vec<_> = windows
        .iter()
        .map(|window| (window.pid, window.process.as_str(), window.is_private, window.is_eileen))
        .collect();
    assert_eq!(found, expected, "{not_the_app:?}, then two apps that are themselves");
}

#[test]
fn gnome_shells_stage_is_no_window_and_nothing_is_in_front_while_it_has_the_keyboard() {
    for has_keyboard in [false, true] {
        let mut world = World::new();
        world.app(&[(false, "Files"), (true, "Notes")]);
        world.program("gnome-shell", &[(has_keyboard, "Main stage")], None);
        let desktop = world.desktop(LinuxDesktopSettings::default());
        let windows = desktop.windows(true).unwrap();
        let front = desktop.foreground().unwrap();
        if has_keyboard {
            assert_eq!(told(&windows), [("Files", false), ("Notes", false)]);
            assert_eq!(front, None, "known, and no window");
        } else {
            assert_eq!(told(&windows), [("Notes", true), ("Files", false)]);
            assert_eq!(front.map(|front| front.hwnd), Some(windows[0].hwnd));
        }
    }
}

#[test]
fn a_silent_shell_hides_what_is_in_front_and_no_window() {
    let mut world = World::new();
    world.app(&[(true, "Notes")]);
    world.program("gnome-shell", &[(false, "Main stage")], Some(0));
    let desktop = world.desktop(LinuxDesktopSettings::default());
    assert_eq!(told(&desktop.windows(true).unwrap()), [("Notes", false)]);
    assert_eq!(desktop.foreground(), NOBODY_KNOWS);
}

/// The shell alone says so: what is known of the silent app does not matter then.
#[test]
fn nothing_is_in_front_while_the_shell_has_the_keyboard_and_an_app_is_silent() {
    let mut world = World::new();
    world.serve(|app| app_nodes(app, &[(true, "Notes")], Some(1)));
    world.program("gnome-shell", &[(true, "Main stage")], None);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    assert_eq!(told(&desktop.windows(true).unwrap()), [("Notes", false)]);
    assert_eq!(told(&desktop.windows(true).unwrap()), [("", false)], "it is silent by now");
    assert_eq!(desktop.foreground(), Ok(None));
}

/// GNOME draws the title bar of an X11 app in another program's window, which is as active.
#[test]
fn the_title_bar_of_an_x11_app_is_no_window_and_never_in_front() {
    for answers in [None, Some(0)] {
        let mut world = World::new();
        world.program("mutter-x11-frames", &[(true, "Notes")], answers);
        let notes = world.program("notes", &[(true, "Notes")], None);
        let desktop = world.desktop(LinuxDesktopSettings::default());
        let windows = desktop.windows(true).unwrap();
        assert_eq!(told(&windows), [("Notes", true)], "{answers:?}");
        assert_eq!((windows[0].pid, windows[0].process.as_str()), (notes, "notes"));
        let front = WindowRef { hwnd: windows[0].hwnd, pid: notes };
        assert_eq!(desktop.foreground(), Ok(Some(front)), "{answers:?}");
    }
}

#[test]
fn an_app_that_stops_answering_stays_listed_without_its_titles_and_not_in_front() {
    let mut world = World::new();
    world.app(&[(true, "Stale")]);
    let secret = "Bank \u{2014} Mozilla Firefox Private Browsing";
    let news = "News \u{2014} Mozilla Firefox";
    world.program("firefox", &[(false, secret), (true, news)], Some(1));
    world.app(&[(false, "Files")]);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let before = desktop.windows(true).unwrap();
    assert_eq!(
        titles_and_privacy(&before),
        [("Stale", false), (secret, true), (news, false), ("Files", false)]
    );
    assert!(before[0].is_foreground);
    let after = desktop.windows(true).unwrap();
    assert_eq!(
        titles_and_privacy(&after),
        [("Stale", false), ("", true), ("", false), ("Files", false)],
        "what was private stays so, and what was not does not become it"
    );
    assert_eq!(ids(&after), ids(&before));
    assert!(
        after.iter().all(|window| !window.is_foreground),
        "the silent app may have come to the front"
    );
    assert_eq!(desktop.foreground(), NOBODY_KNOWS);
}

/// It says that there is no such object, as the bus does for an app that has gone.
#[test]
fn an_app_without_its_root_is_silent_and_not_gone() {
    let mut world = World::new();
    let notes = world.app(&[(true, "Notes")]);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let before = desktop.windows(true).unwrap();
    assert_eq!(told(&before), [("Notes", true)]);
    world.runtime.block_on(world.apps[notes].remove(ROOT));
    let after = desktop.windows(true).unwrap();
    assert_eq!((told(&after), ids(&after)), (vec![("", false)], ids(&before)));
    assert_eq!(desktop.foreground(), NOBODY_KNOWS);
    world.close(notes);
    assert_eq!(desktop.windows(true), Ok(vec![]), "gone, as the bus says");
}

#[test]
fn an_app_that_quits_while_it_is_asked_is_gone() {
    let mut world = World::new();
    world.app(&[(true, "Notes")]);
    world.serve(|_| vec![(ROOT.to_owned(), Node { quits: true, ..Node::default() })]);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    assert_eq!(told(&desktop.windows(true).unwrap()), [("Notes", true)]);
}

#[test]
fn an_app_that_does_not_list_all_its_windows_was_not_read() {
    let mut world = World::new();
    world.serve(|app| {
        // It has more than are read at once, and does not give the eleventh.
        let mut nodes = app_nodes(app, &[(false, "W"); 10], None);
        nodes[0].1.child_count = 65;
        nodes
    });
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let slow = Err(PlatformError::DeadlineExceeded { call: "desktop windows" });
    assert_eq!(desktop.windows(true), slow);
}

/// Each takes more than half of an app's time.
#[test]
fn the_registrys_answer_takes_nothing_of_the_apps_time() {
    let patience = Duration::from_secs(1);
    let slow_listing = Some(patience * 3 / 5);
    let mut world = World::new();
    world.serve(|app| {
        let mut nodes = app_nodes(app, &[(true, "Notes")], None);
        nodes[0].1.slow_listing = slow_listing;
        nodes
    });
    let root = Node { slow_listing, ..Node::showing("main", world.roots.clone()) };
    world.registry = Some(world.runtime.block_on(registry_root(&world.a11y, root)));
    let desktop =
        world.desktop(LinuxDesktopSettings { patience, ..LinuxDesktopSettings::default() });
    assert_eq!(told(&desktop.windows(true).unwrap()), [("Notes", true)]);
}

#[test]
fn an_app_that_was_never_read_makes_the_call_fail() {
    let slow = Err(PlatformError::DeadlineExceeded { call: "desktop windows" });
    // Silent, or with an answer that says nothing of its windows: the bus's for an app past its
    // time, a refusal, and an error name of the app's own.
    let silent = Node { silent: true, ..Node::default() };
    let says = |name| Node { error_name: Some(name), ..Node::default() };
    let unread = [silent, says(NO_REPLY), says(ACCESS_DENIED), says("com.example.Busy")];
    let unread = unread.map(|broken| (broken, &[true, false][..]));
    // A window that is not there has closed. An app that is on the bus without its root has not.
    let unknown = [UNKNOWN_METHOD, UNKNOWN_OBJECT, UNKNOWN_INTERFACE, UNKNOWN_PROPERTY];
    let unknown = unknown.map(|name| (says(name), &[true][..]));
    for (broken, places) in unread.into_iter().chain(unknown) {
        for &is_root in places {
            let mut world = World::new();
            world.app(&[(true, "Notes")]);
            world.serve(|app| {
                let (top, window) = if is_root {
                    (broken.clone(), window(FRAME, "Hung", &[]))
                } else {
                    (root(app, &["/w"]), broken.clone())
                };
                vec![(ROOT.to_owned(), top), ("/w".to_owned(), window)]
            });
            let patience = Duration::from_millis(400);
            let desktop =
                world.desktop(LinuxDesktopSettings { patience, ..LinuxDesktopSettings::default() });
            let what = format!("{:?}, the root: {is_root}", broken.error_name);
            assert_eq!(desktop.windows(true), slow, "{what}");
            assert_eq!(desktop.foreground(), NOBODY_KNOWS, "{what}");
        }
    }
}

/// One after the other these would take 8 x 0.8 s, longer than the call may.
#[test]
fn eight_silent_apps_take_no_longer_than_one() {
    let mut world = World::new();
    for _ in 0..8 {
        world.serve(|app| app_nodes(app, &[(false, "Hung")], Some(1)));
    }
    world.app(&[(true, "Notes")]);
    let settings = LinuxDesktopSettings::default();
    assert!(settings.deadline.budget() < CALL_TIMEOUT * 8);
    let desktop = world.desktop(settings);
    assert_eq!(desktop.windows(true).unwrap().len(), 9);
    let began = Instant::now();
    let windows = desktop.windows(true).unwrap();
    let took = began.elapsed();
    assert_eq!(windows.iter().filter(|window| window.title.get().is_empty()).count(), 8);
    assert!(took >= CALL_TIMEOUT && took < CALL_TIMEOUT * 4, "{took:?}");
}

#[test]
fn what_is_known_of_a_silent_app_is_told_before_the_deadline() {
    let mut world = World::new();
    world.serve(|app| app_nodes(app, &[(false, "Hung")], Some(1)));
    let deadline = Deadline::after(Duration::from_secs(2));
    // An app has more time than the whole call.
    let desktop =
        world.desktop(LinuxDesktopSettings { deadline, patience: Duration::from_secs(9) });
    assert_eq!(told(&desktop.windows(true).unwrap()), [("Hung", false)]);
    let began = Instant::now();
    assert_eq!(told(&desktop.windows(true).unwrap()), [("", false)]);
    assert!(began.elapsed() < deadline.budget());
}

/// Asked all at once, the windows of one app are more calls than the bus lets a connection wait for.
#[test]
fn an_apps_windows_are_asked_eight_at_a_time() {
    let mut world = World::new();
    let next = window(FRAME, "Ninth", &[]);
    let asked = next.calls.clone();
    world.serve(|app| {
        let silent = Node { silent: true, ..window(FRAME, "Hung", &[]) };
        let paths: Vec<_> = (1..=9).map(|n| format!("/w{n}")).collect();
        let listed: Vec<_> = paths.iter().map(String::as_str).collect();
        let root = (ROOT.to_owned(), root(app, &listed));
        let windows = std::iter::once(silent).chain(vec![window(FRAME, "W", &[]); 7]).chain([next]);
        std::iter::once(root).chain(paths.iter().cloned().zip(windows)).collect()
    });
    let desktop = world.desktop(LinuxDesktopSettings::default());
    assert!(desktop.windows(true).is_err(), "it did not say what windows it has");
    assert_eq!(asked.role_reads.load(Ordering::SeqCst), 0, "the first one is still to answer");
}

#[test]
fn an_app_has_at_most_64_windows_listed() {
    let mut world = World::new();
    world.app(&[(false, "W"); 65]);
    // A busy machine takes its time over so many.
    let settings = LinuxDesktopSettings { patience: CALL_TIMEOUT * 4, ..Default::default() };
    let windows = world.desktop(settings).windows(true).unwrap();
    assert_eq!(windows.len(), 64);
}

#[test]
fn an_app_cannot_pass_off_another_apps_window_as_its_own() {
    let mut world = World::new();
    let files = world.app(&[(false, "Files")]);
    let theirs = world.apps[files].reference("/w0");
    world.serve(|_| {
        let root = Node { role: APPLICATION, ..Node::showing("app", vec![theirs]) };
        vec![(ROOT.to_owned(), root)]
    });
    world.roots.reverse();
    let windows = world.desktop(LinuxDesktopSettings::default()).windows(true).unwrap();
    assert_eq!(told(&windows), [("Files", false)], "once, as the window of its own process");
}

#[test]
fn without_an_accessibility_bus_or_its_registry_there_is_nothing_to_ask() {
    let bus = PrivateBus::start();
    let settings = LinuxDesktopSettings::default();
    let desktop = LinuxDesktop::new(Bridge::on_private_bus(&bus).unwrap(), settings);
    let missing = |what| PlatformError::Unavailable { what };
    assert_eq!(desktop.windows(true), Err(missing("accessibility bus")));
    assert_eq!(desktop.foreground(), Err(missing("accessibility bus")));
    let world = World::new();
    let bus = &world.session.as_ref().unwrap().bus;
    let desktop = LinuxDesktop::new(Bridge::on_private_bus(bus).unwrap(), settings);
    assert_eq!(desktop.windows(true), Err(missing("accessibility registry")));
}

/// The desktop server takes `Unavailable` and `Refused` alone to mean that nothing was changed and
/// that another try brings no more.
#[test]
fn what_is_not_served_refuses_before_it_asks_anything() {
    let bus = PrivateBus::start();
    let desktop =
        LinuxDesktop::new(Bridge::on_private_bus(&bus).unwrap(), LinuxDesktopSettings::default());
    let (point, by, id) = (Point { x: 1, y: 1 }, Deadline::UIA, 7);
    let element = ElementHandle { hwnd: id, runtime_id: vec![1] };
    let limits = TreeLimits { max_depth: 1, max_nodes: 1 };
    let volume = VolumeState { percent: 50, muted: false };
    let unavailable = [
        desktop.monitors().unwrap_err(),
        desktop.window_from_point(point).unwrap_err(),
        desktop.element_from_point(point, by).unwrap_err(),
        desktop.presentation_state().unwrap_err(),
        desktop.mic_in_use_elsewhere().unwrap_err(),
        desktop.subscribe(Box::new(|_change| {})).unwrap_err(),
        desktop.tree(id, limits, by).unwrap_err(),
        desktop.invoke(&element, by).unwrap_err(),
        desktop.set_value(&element, "x", by).unwrap_err(),
        desktop.close(id, by).unwrap_err(),
        SystemVolume::get(&desktop).unwrap_err(),
        SystemVolume::set(&desktop, &volume).unwrap_err(),
    ];
    for error in unavailable {
        assert!(matches!(error, PlatformError::Unavailable { .. }), "{error}");
    }
    let refused = [
        desktop.placement(id, by).unwrap_err(),
        desktop.focus(id, by).unwrap_err(),
        desktop.minimize(id, by).unwrap_err(),
        desktop.maximize(id, by).unwrap_err(),
        desktop.restore(id, by).unwrap_err(),
        desktop.place(id, Rect::default(), by).unwrap_err(),
    ];
    for error in refused {
        assert!(error.to_string().contains("GNOME"), "it says why for good: {error}");
        assert!(matches!(error, PlatformError::Refused { .. }), "{error}");
    }
}
