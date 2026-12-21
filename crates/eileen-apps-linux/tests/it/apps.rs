//! `LinuxApps`, the `Apps` trait over the desktop entries and the opener, through a bridge on the
//! private bus. The index is the fixture session's (`index`), and the fakes are the opener's own
//! (`open`): the `OpenURI` portal and a D-Bus-activatable Text Editor. They run on a runtime of
//! their own, whose workers serve them while the test's thread calls the trait and blocks, as its
//! caller does. What the index lists and how each target opens is pinned by the `index` and
//! `open` tests: these pin that the trait reaches them, and what it adds, the conversions, the
//! kept index, the index's deadline, the portal's wait inside the bridge's deadline, and the
//! checks of paths off the bridge's blocking threads. `conformance` runs the trait's conformance
//! suite on it.

mod conformance;

use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use eileen_apps_linux::{LinuxApps, Session, index};
use eileen_contracts::ids::Personal;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE};
use eileen_platform::{AppEntry, AppKind, Apps, Deadline, PlatformError};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;

use crate::index::session;
use crate::open::{
    Answer, AppCall, Behaviour, Event, Scratch, app, app_seen, call_seen, closed, held_portal,
    next, one_blocking_thread, portal,
};

/// The fixture's D-Bus-activatable Text Editor: its well-known name and its object path.
const EDITOR: &str = "org.gnome.TextEditor";
const EDITOR_PATH: &str = "/org/gnome/TextEditor";

/// What the jobs that take the bridge's blocking threads name.
const TAKE: &str = "taking a blocking thread";

/// How late the slow portal replies: inside the opener's 5 s budget, but late enough that a
/// wait of half the method timeout begun after the reply would pass the bridge's 5.5 s deadline.
const SLOW_REPLY: Duration = Duration::from_millis(3200);

/// Fake services on a multi-thread runtime of their own.
pub(crate) struct Fakes {
    runtime: tokio::runtime::Runtime,
    services: Vec<zbus::Connection>,
}

impl Fakes {
    pub(crate) fn start() -> Self {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        Self { runtime: runtime.unwrap(), services: Vec::new() }
    }

    /// Runs `work` on the fakes' runtime.
    pub(crate) fn run<T>(&self, work: impl Future<Output = T>) -> T {
        self.runtime.block_on(work)
    }

    /// Keeps `service`, a fake's connection, until the fakes drop.
    pub(crate) fn keep(&mut self, service: zbus::Connection) {
        self.services.push(service);
    }

    /// Serves the fake portal, which answers as `answer` says, and returns what it sees.
    fn portal(&mut self, bus: &PrivateBus, answer: Answer) -> mpsc::Receiver<Event> {
        let (service, seen) = self.run(portal(bus, answer));
        self.services.push(service);
        seen
    }

    /// Serves the fake portal, which answers as `answer` says, and returns what it sees and what
    /// ends its holds.
    fn held_portal(
        &mut self,
        bus: &PrivateBus,
        answer: Answer,
    ) -> (mpsc::Receiver<Event>, Arc<Notify>) {
        let (service, seen, release) = self.run(held_portal(bus, answer));
        self.services.push(service);
        (seen, release)
    }

    /// Serves the fake Text Editor, and returns the calls it sees.
    fn editor(&mut self, bus: &PrivateBus) -> mpsc::Receiver<AppCall> {
        let (service, seen) = self.run(app(bus, EDITOR, EDITOR_PATH, Behaviour::Answer));
        self.services.push(service);
        seen
    }
}

impl Drop for Fakes {
    fn drop(&mut self) {
        // The connections end inside their runtime's context, a panicking test's included.
        let _context = self.runtime.enter();
        self.services.clear();
    }
}

/// The apps of the fixture session on a new bridge to `bus`.
fn apps(bus: &PrivateBus) -> LinuxApps {
    let session = session("en_US.UTF-8", "ubuntu:GNOME", None);
    LinuxApps::new(Bridge::on_private_bus(bus).unwrap(), session)
}

/// The app the index lists as `name`.
fn listed(apps: &LinuxApps, name: &str) -> AppEntry {
    let mut listed = apps.index().unwrap().into_iter();
    listed.find(|app| app.name == name).unwrap_or_else(|| panic!("{name} is not listed"))
}

/// An app that no index lists.
fn unlisted() -> AppEntry {
    AppEntry {
        id: "org.eileen.Removed.desktop".to_owned(),
        name: "Removed".to_owned(),
        kind: AppKind::Desktop,
        path: None,
    }
}

#[test]
fn index_lists_the_menu_as_the_traits_entries() {
    let bus = PrivateBus::start();
    let listed = apps(&bus).index().unwrap();
    let names: Vec<&str> = listed.iter().map(|app| app.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Back up photos",
            "Firefox (work profile)",
            "Htop",
            "Kate",
            "Spotify",
            "Text Editor",
            "VLC media player"
        ],
        "the index's apps, in its order"
    );
    let entries = index(&session("en_US.UTF-8", "ubuntu:GNOME", None));
    assert_eq!(listed.len(), entries.len(), "one entry for each");
    for (app, entry) in listed.iter().zip(&entries) {
        assert_eq!(app.id, entry.id, "the desktop file ID");
        let path = Personal::new(entry.path.get().to_string_lossy().into_owned());
        assert_eq!(app.path, Some(path), "{}: its desktop entry file, still personal", app.id);
    }
    let kind = |id: &str| listed.iter().find(|app| app.id == id).map(|app| app.kind);
    assert_eq!(kind("org.videolan.VLC.desktop"), Some(AppKind::Packaged), "Flatpak");
    assert_eq!(kind("spotify_spotify.desktop"), Some(AppKind::Packaged), "Snap");
    assert_eq!(kind("htop.desktop"), Some(AppKind::Desktop), "a classic app");
}

#[test]
fn an_index_that_a_read_holds_passes_its_deadline() {
    // The index opens each entry without waiting and skips what is not a file, so no FIFO holds
    // its read, and no unprivileged test can make a read hang as a hung network mount does. The
    // adapter reads on a pool whose one thread the test holds instead, so its read waits behind
    // it. A real wait: the deadline, the bridge's default, is real time, and the call waits all
    // of it. The time is checked from below only, which no slow machine can break: the wait for
    // the read's answer never ends before its deadline.
    let pool = one_blocking_thread();
    let bus = PrivateBus::start();
    let apps = apps(&bus).reading_files_on(pool.handle().clone());
    let release = hold_the_blocking_thread(&pool);
    let started = Instant::now();
    let held = apps.index();
    let waited = started.elapsed();
    assert_eq!(
        held,
        Err(PlatformError::DeadlineExceeded { call: "app index" }),
        "the read still waited for the pool's thread at the deadline, and was left to it"
    );
    assert!(
        waited >= DEFAULT_DEADLINE.budget(),
        "the call waited the whole default deadline, not less: {waited:?}"
    );
    drop(release);
    let listed = apps.index().map(|listed| listed.len());
    assert_eq!(listed, Ok(7), "once the thread is free, the pool reads the whole index again");
}

/// Holds the one blocking thread of `pool`, from `one_blocking_thread`, until the returned sender
/// drops, as a read hung on a network mount would, so a read given that pool waits behind it.
/// It returns once the thread is held; a test that panics drops the sender as it unwinds.
fn hold_the_blocking_thread(pool: &tokio::runtime::Runtime) -> oneshot::Sender<()> {
    let (release, released) = oneshot::channel::<()>();
    let (holding, held) = oneshot::channel();
    let _held = pool.spawn_blocking(move || {
        let _ignored = holding.send(());
        released.blocking_recv()
    });
    assert_eq!(held.blocking_recv(), Ok(()), "the pool's thread held");
    release
}

#[test]
fn an_activatable_app_launches_over_d_bus_and_answers_its_process_id() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = fakes.editor(&bus);
    let indexed = apps(&bus);
    let editor = listed(&indexed, "Text Editor");
    assert_eq!(
        indexed.launch(&editor),
        Ok(std::process::id()),
        "the process of the connection that answered: the fake's, in the test's own process"
    );
    assert_eq!(fakes.run(app_seen(&mut seen)).method, "Activate", "not its Exec line");
    assert_eq!(apps(&bus).launch(&editor), Ok(std::process::id()), "before any index");
    assert_eq!(fakes.run(app_seen(&mut seen)).method, "Activate", "from the index it made");
}

#[test]
fn an_activatable_app_in_a_subfolder_answers_at_its_files_own_name() {
    // The specification's D-Bus Activation section names the app by its desktop file's name
    // less `.desktop`, as GLib does (`g_path_get_basename`): here `org.example.Editor`, where
    // the desktop file ID is `vendor-org.example.Editor.desktop`.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let (service, mut seen) =
        fakes.run(app(&bus, "org.example.Editor", "/org/example/Editor", Behaviour::Answer));
    fakes.keep(service);
    let data = Scratch::new();
    let vendor = data.path().join("applications").join("vendor");
    std::fs::create_dir_all(&vendor).unwrap();
    std::fs::write(
        vendor.join("org.example.Editor.desktop"),
        "[Desktop Entry]\nType=Application\nName=Editor\nExec=editor %U\nDBusActivatable=true\n",
    )
    .unwrap();
    let session = Session {
        data_home: None,
        cache_home: None,
        data_dirs: vec![data.path().to_owned()],
        locales: Vec::new(),
        desktops: Vec::new(),
        path: Vec::new(),
    };
    let apps = LinuxApps::new(Bridge::on_private_bus(&bus).unwrap(), session);
    let editor = listed(&apps, "Editor");
    assert_eq!(editor.id, "vendor-org.example.Editor.desktop", "the desktop file ID");
    assert_eq!(apps.launch(&editor), Ok(std::process::id()), "activated at its file's name");
    assert_eq!(fakes.run(app_seen(&mut seen)).method, "Activate", "not its Exec line");
    let file = data.file("notes.txt");
    assert_eq!(apps.open_path(file.to_str().unwrap(), Some(&editor)), Ok(()), "with a file");
    assert_eq!(fakes.run(app_seen(&mut seen)).method, "Open", "the app's own Open");
}

#[test]
fn an_app_in_a_terminal_or_not_indexed_is_refused_before_any_call() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = fakes.editor(&bus);
    let apps = apps(&bus);
    assert_eq!(
        apps.launch(&listed(&apps, "Htop")),
        Err(PlatformError::Unavailable { what: "apps that run in a terminal" }),
        "an app that is not D-Bus activatable starts from its Exec line through the user's \
         systemd manager (`launch`), but no terminal is chosen for one that runs in a terminal"
    );
    assert_eq!(
        apps.launch(&unlisted()),
        Err(PlatformError::NotFound { what: "desktop entry" }),
        "in neither the kept index nor a new one"
    );
    // The fake records a call before it answers, so a call made would be here by now.
    assert!(seen.try_recv().is_err(), "the Text Editor was never called");
}

#[test]
fn an_app_uninstalled_since_the_index_is_not_found_and_one_still_listed_is_unavailable() {
    // The private bus starts no service, so it answers a call to a name nothing owns with
    // ServiceUnknown, as a session bus does once an app and its service file are gone.
    let bus = PrivateBus::start();
    let data = Scratch::new();
    let entry = data.path().join("applications").join("org.eileen.Uninstalled.desktop");
    std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
    std::fs::write(
        &entry,
        "[Desktop Entry]\nType=Application\nName=Uninstalled\nExec=uninstalled %U\n\
         DBusActivatable=true\n",
    )
    .unwrap();
    let session = Session {
        data_home: None,
        cache_home: None,
        data_dirs: vec![data.path().to_owned()],
        locales: Vec::new(),
        desktops: Vec::new(),
        path: Vec::new(),
    };
    let (launching, opening) = (
        LinuxApps::new(Bridge::on_private_bus(&bus).unwrap(), session.clone()),
        LinuxApps::new(Bridge::on_private_bus(&bus).unwrap(), session),
    );
    let app = listed(&launching, "Uninstalled");
    assert_eq!(listed(&opening, "Uninstalled"), app, "both keep the app's entry");
    let file = data.file("notes.txt");
    let path = file.to_str().unwrap();
    assert_eq!(
        launching.launch(&app),
        Err(PlatformError::Unavailable { what: "app Activate call" }),
        "still listed, so the bus's answer stands: nothing serves the app"
    );
    assert_eq!(
        opening.open_path(path, Some(&app)),
        Err(PlatformError::Unavailable { what: "app Open call" }),
        "so for opening a file with it"
    );
    std::fs::remove_file(&entry).unwrap();
    let gone = PlatformError::NotFound { what: "desktop entry" };
    assert_eq!(launching.launch(&app), Err(gone.clone()), "uninstalled since its entry was kept");
    assert_eq!(opening.open_path(path, Some(&app)), Err(gone), "so for opening a file with it");
}

#[test]
fn main_window_is_unavailable() {
    let bus = PrivateBus::start();
    assert_eq!(
        apps(&bus).main_window(std::process::id(), Deadline::after(Duration::from_secs(1))),
        Err(PlatformError::Unavailable { what: "an app's main window" }),
        "until phase L2"
    );
}

#[test]
fn web_addresses_and_uris_open_through_the_portal() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = fakes.portal(&bus, Answer::Now(0));
    let apps = apps(&bus);
    let url = "https://www.youtube.com/watch?v=abc&t=200";
    assert_eq!(apps.open_url(url), Ok(()), "a web address");
    let call = fakes.run(call_seen(&mut seen));
    assert_eq!((call.method, call.target.as_str()), ("OpenURI", url), "as given");
    assert_eq!(apps.open_uri("mailto:sam@example.com"), Ok(()), "a URI");
    let call = fakes.run(call_seen(&mut seen));
    assert_eq!((call.method, call.target.as_str()), ("OpenURI", "mailto:sam@example.com"), "too");
    assert!(
        matches!(
            apps.open_url("ftp://example.com"),
            Err(PlatformError::Invalid { what: "web address", .. })
        ),
        "a DbusError the opener refuses with, as its PlatformError twin"
    );
    assert!(
        matches!(
            apps.open_uri("https://example.com"),
            Err(PlatformError::Invalid { what: "URI", .. })
        ),
        "a web address opens with open_url"
    );
}

#[test]
fn the_portals_answers_are_platform_errors() {
    let what = "OpenURI request";
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let _seen = fakes.portal(&bus, Answer::Now(1));
    assert_eq!(
        apps(&bus).open_url("https://example.com"),
        Err(PlatformError::Refused { what, reason: "cancelled by the user" }),
        "response code 1"
    );
    let without = PrivateBus::start();
    assert_eq!(
        apps(&without).open_uri("mailto:sam@example.com"),
        Err(PlatformError::Unavailable { what }),
        "no portal on the bus"
    );
}

#[test]
fn a_portal_that_never_answers_passes_its_wait_and_the_request_is_closed() {
    // A real wait, to the end of the request's budget: the bridge's deadline is real time too.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = fakes.portal(&bus, Answer::Later);
    assert_eq!(
        apps(&bus).open_url("https://example.com"),
        Err(PlatformError::DeadlineExceeded { call: "portal response" }),
        "the opener's wait ended first, not the bridge's deadline for opening a web address"
    );
    let call = fakes.run(call_seen(&mut seen));
    match fakes.run(next(&mut seen)) {
        Event::Closed(path) => assert_eq!(path, call.handle, "closed, which dismisses its dialog"),
        other @ Event::Call(_) => panic!("not a Close: {other:?}"),
    }
}

#[test]
fn a_portal_slow_to_reply_still_has_its_request_closed_inside_the_deadline() {
    // A real delay of the fake's reply, and real waits after it: the bridge's deadline is real
    // time.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut seen = fakes.portal(&bus, Answer::Slow(SLOW_REPLY));
    assert_eq!(
        apps(&bus).open_uri("mailto:sam@example.com"),
        Err(PlatformError::DeadlineExceeded { call: "portal response" }),
        "the wait got what the late reply left of the budget, and ended first"
    );
    let call = fakes.run(call_seen(&mut seen));
    match fakes.run(next(&mut seen)) {
        Event::Closed(path) => assert_eq!(path, call.handle, "closed, which dismisses its dialog"),
        other @ Event::Call(_) => panic!("not a Close: {other:?}"),
    }
}

#[test]
fn a_request_the_portal_makes_past_the_budget_is_closed_from_the_bridge() {
    // A real wait, to the end of the request's budget: the bridge's deadline is real time too.
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let (mut seen, release) = fakes.held_portal(&bus, Answer::HoldBefore);
    // Kept to the end: the bridge's thread, where the late close runs, ends with its last handle.
    let apps = apps(&bus);
    assert_eq!(
        apps.open_url("https://example.com"),
        Err(PlatformError::DeadlineExceeded { call: "OpenURI request" }),
        "the request's budget ended the portal's call, not the bridge's deadline"
    );
    let call = fakes.run(call_seen(&mut seen));
    release.notify_one();
    assert_eq!(
        closed(fakes.run(next(&mut seen))),
        call.handle,
        "closed from the bridge once the portal named it, after the call had answered"
    );
}

#[test]
fn a_path_opens_through_the_portal_or_with_an_activatable_app() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut opened = fakes.portal(&bus, Answer::Now(0));
    let mut seen = fakes.editor(&bus);
    let apps = apps(&bus);
    let scratch = Scratch::new();
    let file = scratch.file("Quarterly report #3.odt");
    let path = file.to_str().unwrap();
    assert_eq!(apps.open_path(path, None), Ok(()), "with its default app");
    let call = fakes.run(call_seen(&mut opened));
    assert_eq!((call.method, Path::new(&call.target)), ("OpenFile", file.as_path()), "the portal");
    assert_eq!(apps.open_path(path, Some(&listed(&apps, "Text Editor"))), Ok(()), "with an app");
    let call = fakes.run(app_seen(&mut seen));
    assert_eq!(call.method, "Open", "the app's own Open");
    let uri = format!("file://{}", path.replace(' ', "%20").replace('#', "%23"));
    assert_eq!(call.uris, [uri], "the file's URI");
}

#[test]
fn paths_are_checked_while_the_bridges_blocking_threads_are_taken() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut opened = fakes.portal(&bus, Answer::Now(0));
    let mut seen = fakes.editor(&bus);
    let bridge = Bridge::on_private_bus(&bus).unwrap();
    let apps = LinuxApps::new(bridge.clone(), session("en_US.UTF-8", "ubuntu:GNOME", None));
    // The session bus first, so that only the checks below could wait for a blocking thread.
    assert_eq!(apps.open_url("https://example.com"), Ok(()), "connected");
    assert_eq!(fakes.run(call_seen(&mut opened)).method, "OpenURI", "the web address");
    let editor = listed(&apps, "Text Editor");
    let _taken = take_blocking_threads(&bridge);
    let scratch = Scratch::new();
    let file = scratch.file("notes.txt");
    let path = file.to_str().unwrap();
    assert_eq!(apps.open_path(path, None), Ok(()), "checked off the bridge's blocking threads");
    assert_eq!(fakes.run(call_seen(&mut opened)).method, "OpenFile", "then opened by the portal");
    assert_eq!(apps.open_path(path, Some(&editor)), Ok(()), "and checked for an app");
    assert_eq!(fakes.run(app_seen(&mut seen)).method, "Open", "then opened by the app");
}

/// Takes the bridge's two blocking threads (`eileen-dbus-linux`'s `BLOCKING_THREADS`), as two
/// checks hung on a file system would, until the returned senders drop: each job starts a
/// blocking task that holds its thread until released, and answers once it runs.
fn take_blocking_threads(bridge: &Bridge) -> Vec<oneshot::Sender<()>> {
    let take = |_n| {
        let (release, released) = oneshot::channel::<()>();
        let held =
            bridge.call(TAKE, Deadline::after(Duration::from_secs(30)), move |_buses| async move {
                let (running, runs) = oneshot::channel();
                let _held = tokio::runtime::Handle::current().spawn_blocking(move || {
                    let _ignored = running.send(());
                    released.blocking_recv()
                });
                runs.await.map_err(|_ended| PlatformError::Io { what: TAKE, detail: String::new() })
            });
        assert_eq!(held, Ok(()), "a blocking thread taken");
        release
    };
    (0..2).map(take).collect()
}

#[test]
fn a_path_or_an_app_that_cannot_open_it_is_refused_before_any_call() {
    let bus = PrivateBus::start();
    let mut fakes = Fakes::start();
    let mut opened = fakes.portal(&bus, Answer::Now(0));
    let apps = apps(&bus);
    let scratch = Scratch::new();
    let file = scratch.file("notes.txt");
    let path = file.to_str().unwrap();
    assert_eq!(
        apps.open_path(file.with_file_name("gone.txt").to_str().unwrap(), None),
        Err(PlatformError::NotFound { what: "file to open" }),
        "a missing file: a FileError in an OpenError, as its PlatformError twin"
    );
    assert_eq!(
        apps.open_path("Documents/notes.txt", None),
        Err(PlatformError::Invalid { what: "path", detail: "not absolute".to_owned() }),
        "a relative path"
    );
    let vlc = listed(&apps, "VLC media player");
    assert_eq!(
        apps.open_path(path, Some(&vlc)),
        Err(PlatformError::Unavailable { what: "the user's systemd manager" }),
        "a Flatpak app's Exec line goes to the user's systemd manager (`launch::open_with`), \
         which the private bus lacks, and the app is still listed"
    );
    assert_eq!(
        apps.open_path(path, Some(&listed(&apps, "Htop"))),
        Err(PlatformError::Unavailable { what: "apps that run in a terminal" }),
        "a classic one's, but no terminal is chosen for one that runs in a terminal"
    );
    assert_eq!(
        apps.open_path(path, Some(&unlisted())),
        Err(PlatformError::NotFound { what: "desktop entry" }),
        "an app that no index lists"
    );
    // The fake records a call before it replies, so a call made would be here by now.
    assert!(opened.try_recv().is_err(), "the portal was never asked");
}
