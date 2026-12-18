//! [`LinuxApps`]: `eileen-platform`'s `Apps` over the desktop entries and [`Opener`], through
//! the D-Bus bridge. `index` reads the desktop entries with [`index`] on a thread of its own,
//! with std file reads and no bus; `launch` and the opening methods run [`Opener`], or the
//! `launch` module's start, on the bridge's session bus. Which apps the menu shows, how an app
//! starts and how each target opens are the `index`, `launch` and `open` modules' to decide:
//! this converts types and errors.
//!
//! # The entries
//!
//! The trait's `AppEntry` is the crate's [`AppEntry`] field for field. `id` is the desktop file
//! ID, which names an app to the desktop on Linux as the AUMID the trait's doc names does on
//! Windows, for packaged and desktop apps alike; `name` is the menu's localized name, as the
//! index cleans it: one line of at most 256 characters, with no control, format or default
//! ignorable character but a joiner with a job or a variation selector after a character
//! outside ASCII; `kind` is the same [`AppKind`]; `path` is the desktop entry file,
//! still `Personal`, as a user's own entry lives under their home folder. The trait's `name` is
//! a plain `String`, so no `Untrusted` mark can travel with another app's text there: the index
//! cleans it instead. `launch` and `open_path` with an app find its
//! [`DesktopEntry`] by that ID with [`entry_for`] among the entries of the last `index`, which
//! the adapter keeps for this. An app not among them, as before the first `index` or one
//! installed since, takes a new index, and one not in that either is `NotFound`. So is an app
//! uninstalled since the index that kept it: when starting it, or opening a path with it, answers
//! `Unavailable`, as when nothing owns its name or can start it, or its entry's file is gone
//! (which the `launch` module checks before it asks for a unit), a new index looks for it, and an
//! app no longer listed is gone (`PlatformError::NotFound`'s doc), where one still listed keeps
//! that answer.
//!
//! # The deadlines
//!
//! No method takes a `Deadline`, so each bridge call waits at most [`DEFAULT_DEADLINE`], the
//! connection's method timeout and half a second. So does each read of the index, which a hung
//! network mount can hold: past it the read is left to its thread, and the call answers
//! `DeadlineExceeded` naming the app index; `launch` or `open_path` with an app that answers
//! `Unavailable` reads it once more after the bridge call, with a bound of its own of the same
//! length. So is `launch`'s look for the program of an app that is not D-Bus activatable in the
//! `PATH` folders, past which it names the app launch; the start that follows gets what is left
//! of [`REQUEST_BUDGET`], so it ends within that budget of the trait call, whatever the read
//! took, and before the bridge's deadline.
//! [`LinuxApps::reading_files_on`] runs the reads on a runtime's blocking pool instead,
//! which caps the threads that hung reads keep; a read's wait there for a free thread counts
//! against the same deadline.
//!
//! `open_path`'s checks of the path run on threads that every call's opener shares, at most four
//! at once, as [`Opener::new`] gives one opener and its clones: the opener is made in each bridge
//! job, on the job's connection, so the adapter keeps the places and gives them to each. With an
//! app that takes no file over D-Bus, the start's reads, its entry's file and the `PATH` folders,
//! run in the same check. A check that a hung mount holds keeps its place until it returns. Once
//! all four are held, a call waits for one within its bound, the request's budget without an app
//! or with one the user's systemd manager starts, and the method timeout with one that takes the
//! file over D-Bus, and past it answers `DeadlineExceeded` naming the file check, as a check past
//! its bound does, starting no thread; the first call after a hung check returns is served.
//!
//! An opening method's request gets [`REQUEST_BUDGET`] of the bridge's deadline, counted from the
//! trait call's start: each of the opener's calls, and then its wait for the portal's
//! `Response`, gets what connecting and the steps before it leave, so the request ends before the
//! bridge's deadline and is closed, which dismisses any dialog the portal shows. A request the
//! portal names only after that is closed once it does, by a local task on the bridge. The
//! request's own deadline ends first unless the bridge's thread is held past [`CLOSE_MARGIN`] as
//! it ends. Then the bridge drops the job, and a request whose portal call has been sent is
//! closed all the same, from a local task, as `eileen-dbus-linux`'s `Request::call` and
//! `Request::answer` close one whose job drops them. A connect that runs past the bridge's
//! deadline has the job dropped before any request. An app chooser the portal shows, as when no
//! default app is set, is dismissed when the wait ends: the trait leaves the user no longer to
//! choose.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::desktop::WindowRef;
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE, bounded};
use eileen_platform::{self as platform, Apps, Deadline, PlatformError};
use tokio::runtime::Handle;
use tokio::time::Instant;

use crate::launch::Launch;
use crate::open::check_path;
use crate::open::checks::Checks;
use crate::{AppEntry, AppKind, DesktopEntry, Opener, Session, entry_for, index};

/// How long an opening method's request may take, counted from the trait call's start: the
/// connecting, for `open_path` the checks of the path, the portal's calls and the wait for its
/// `Response`; and so a launch's start through the user's systemd manager. It is the bridge's
/// deadline less [`CLOSE_MARGIN`]; the module's doc says why.
const REQUEST_BUDGET: Duration = DEFAULT_DEADLINE.budget().saturating_sub(CLOSE_MARGIN);

/// What the bridge's deadline keeps beyond [`REQUEST_BUDGET`]: time for the `Close` that ends a
/// wait, at most `eileen_dbus_linux::CLOSE_GRACE`, and for the answer to reach the caller.
const CLOSE_MARGIN: Duration = Duration::from_millis(500);

/// What `index` names when its read passes its deadline, as do `launch` and `open_path` with an
/// app when they index again.
const INDEX: &str = "app index";
/// What `launch` names when it passes its deadline.
const LAUNCH: &str = "app launch";
/// What `open_url` names when it passes its deadline.
const OPEN_URL: &str = "opening a web address";
/// What `open_uri` names when it passes its deadline.
const OPEN_URI: &str = "opening a URI";
/// What `open_path` names when it passes its deadline.
const OPEN_PATH: &str = "opening a file or folder";
/// What `main_window` names as unavailable.
const MAIN_WINDOW: &str = "an app's main window";

/// The apps of the user's session: `Apps` on Linux, from the desktop entries of a [`Session`],
/// started and opened by [`Opener`] on a [`Bridge`]. The module's doc gives the rules.
///
/// - `index` is [`index`] of the session. Each call reads the entries again, on a thread of its
///   own or the pool that [`Self::reading_files_on`] gives, within [`DEFAULT_DEADLINE`], as the
///   trait gives no deadline, and keeps them.
/// - `launch` is [`Opener::launch`]: `Activate` on the app's `org.freedesktop.Application`,
///   which has the bus start the app. Its process ID is that of the connection that answered,
///   the app's own for an app on the host. A Flatpak app whose bus access is filtered answers
///   through `xdg-dbus-proxy`, whose ID it then probably is (yet to be measured on Ubuntu
///   26.04): no closer value is on the bus. An app that is not D-Bus activatable starts from
///   its `Exec` line as a transient service of the user's systemd manager (the `launch`
///   module), its program found in the session's `PATH` on a thread of its own or the pool's,
///   within [`DEFAULT_DEADLINE`]; its process ID is the unit's main process. An app that runs
///   in a terminal is `Unavailable`. An app uninstalled since the last index is `NotFound`,
///   here and for `open_path` with an app.
/// - `main_window` is `Unavailable` until phase L2 finds windows through AT-SPI and the
///   compositor (docs/LINUX.md section 4).
/// - `open_url`, `open_uri` and `open_path` without an app are [`Opener::open_url`],
///   [`Opener::open_uri`] and [`Opener::open_path`], through the `OpenURI` portal. `open_path`
///   with an app is [`Opener::open_path_with`], the app's own `Open`, for an app that is D-Bus
///   activatable and not packaged. Any other starts as `launch` starts one that is not D-Bus
///   activatable, with the file where its `Exec` line's file field code asks for it (the
///   `launch` module), and answers once the manager has started it, with no process ID to read.
#[derive(Debug)]
pub struct LinuxApps {
    bridge: Bridge,
    session: Session,
    /// The runtime whose blocking pool reads the index, if not a thread for each read.
    pool: Option<Handle>,
    /// The places on the threads that `open_path`'s checks run on, which every call's opener
    /// shares.
    checks: Checks,
    /// The entries of the last index, for `launch` and `open_path` with an app.
    indexed: Mutex<Vec<DesktopEntry>>,
}

impl LinuxApps {
    /// The apps of `session`, [`Session::from_env`] in the apps process, started and opened on
    /// `bridge`'s session bus, each read of the index on a thread of its own. It reads nothing
    /// yet.
    #[must_use]
    pub fn new(bridge: Bridge, session: Session) -> Self {
        let checks = Checks::new();
        Self { bridge, session, pool: None, checks, indexed: Mutex::new(Vec::new()) }
    }

    /// The same apps, each read of the index run on `pool`'s blocking pool instead, as
    /// [`Opener::checking_files_on`] runs its checks: it caps the threads that reads hung on a
    /// file system hold, at the cost of every later read waiting once they hold them all, until
    /// its call's deadline. Once the runtime has shut down, a read answers `Io` at once, unrun.
    /// Dropping it, as `#[tokio::main]` does on return, waits for each read it is running, a
    /// hung one included: end it with `Runtime::shutdown_background` or `shutdown_timeout`.
    /// Never the D-Bus bridge's runtime, whose blocking threads are zbus's alone.
    #[must_use]
    pub fn reading_files_on(mut self, pool: Handle) -> Self {
        self.pool = Some(pool);
        self
    }

    /// The indexed entry of `app`: from the last index, else from a new one, which is kept.
    fn desktop_entry(&self, app: &platform::AppEntry) -> Result<DesktopEntry, PlatformError> {
        let wanted = from_platform(app);
        let kept = entry_for(&self.indexed(), &wanted).ok().cloned();
        if let Some(entry) = kept {
            return Ok(entry);
        }
        let entries = self.read_index()?;
        let found = entry_for(&entries, &wanted).cloned();
        *self.indexed() = entries;
        Ok(found?)
    }

    /// A new index of the session, read on a thread of its own or the pool's, within
    /// [`DEFAULT_DEADLINE`].
    fn read_index(&self) -> Result<Vec<DesktopEntry>, PlatformError> {
        let session = self.session.clone();
        bounded::read(INDEX, self.pool.as_ref(), move || index(&session))
    }

    /// What `error`, from starting `app` or opening a path with it, means: when it is
    /// `Unavailable` and a new index no longer lists the app, the app was uninstalled since the
    /// index that gave its entry, and is `NotFound`; otherwise `error`. The new index is kept, and
    /// one that cannot be read leaves `error` as it is.
    fn unless_gone(&self, app: &platform::AppEntry, error: PlatformError) -> PlatformError {
        if !matches!(error, PlatformError::Unavailable { .. }) {
            return error;
        }
        let Ok(entries) = self.read_index() else {
            return error;
        };
        let gone = entry_for(&entries, &from_platform(app)).err();
        *self.indexed() = entries;
        gone.map_or(error, PlatformError::from)
    }

    /// `launch` of `entry`, an app that is not D-Bus activatable, for a trait call made at
    /// `called`: its start, read where a hung mount in `PATH` holds no thread but its own, then
    /// asked of the user's systemd manager within what is left of [`REQUEST_BUDGET`].
    fn start_unit(&self, entry: DesktopEntry, called: Instant) -> Result<u32, PlatformError> {
        let path = self.session.path.clone();
        let launch =
            bounded::read(LAUNCH, self.pool.as_ref(), move || Launch::new(&entry, &path, None))??;
        self.bridge.call(LAUNCH, DEFAULT_DEADLINE, move |buses| async move {
            Ok(launch.start(&buses.session().await?, left(called)).await?)
        })
    }

    /// `open_path` of `path` with `entry`, an app that takes no file over D-Bus, for a trait call
    /// made at `called`: the path checked as [`Opener::open_path`] checks it, and the start's
    /// reads (the entry's file, the `PATH` folders) made, together on one of the checks' threads
    /// within what is left of [`REQUEST_BUDGET`], past which `DeadlineExceeded` naming the file
    /// check; then the start asked of the user's systemd manager within what is left after.
    fn open_in_unit(
        &self,
        path: String,
        entry: DesktopEntry,
        called: Instant,
    ) -> Result<(), PlatformError> {
        let (checks, programs) = (self.checks.clone(), self.session.path.clone());
        self.bridge.call(OPEN_PATH, DEFAULT_DEADLINE, move |buses| async move {
            let read = move || {
                check_path(Path::new(&path))?;
                Ok(Launch::new(&entry, &programs, Some(&path)))
            };
            let launch = checks.run(left(called), read).await??;
            Ok(launch.open(&buses.session().await?, left(called)).await?)
        })
    }

    /// `open_path` through [`Opener`] for a trait call made at `called`: with `app`, an app that
    /// takes files over D-Bus, its own `Open`; without one, the `OpenURI` portal.
    fn open_with_opener(
        &self,
        path: PathBuf,
        app: Option<DesktopEntry>,
        called: Instant,
    ) -> Result<(), PlatformError> {
        let checks = self.checks.clone();
        self.bridge.call(OPEN_PATH, DEFAULT_DEADLINE, move |buses| async move {
            let opener = Opener::new(&buses.session().await?).checking_files_with(&checks);
            match app {
                Some(app) => opener.open_path_with(&path, &app).await?,
                None => opener.open_path(&path, left(called)).await?,
            }
            Ok(())
        })
    }

    /// The kept entries. A thread that panicked while holding them left a whole list, so a
    /// poisoned lock is taken all the same.
    fn indexed(&self) -> std::sync::MutexGuard<'_, Vec<DesktopEntry>> {
        self.indexed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Apps for LinuxApps {
    fn index(&self) -> Result<Vec<platform::AppEntry>, PlatformError> {
        let entries = self.read_index()?;
        let listed = entries.iter().map(|entry| to_platform(AppEntry::from(entry))).collect();
        *self.indexed() = entries;
        Ok(listed)
    }

    fn launch(&self, app: &platform::AppEntry) -> Result<u32, PlatformError> {
        let called = Instant::now();
        let entry = self.desktop_entry(app)?;
        let launched = if entry.bus_name.is_some() {
            self.bridge.call(LAUNCH, DEFAULT_DEADLINE, move |buses| async move {
                Ok(Opener::new(&buses.session().await?).launch(&entry).await?)
            })
        } else {
            self.start_unit(entry, called)
        };
        launched.map_err(|error| self.unless_gone(app, error))
    }

    /// `Unavailable` until phase L2: AT-SPI's frames and the compositor.
    fn main_window(
        &self,
        _pid: u32,
        _deadline: Deadline,
    ) -> Result<Option<WindowRef>, PlatformError> {
        Err(PlatformError::Unavailable { what: MAIN_WINDOW })
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        let (url, called) = (url.to_owned(), Instant::now());
        self.bridge.call(OPEN_URL, DEFAULT_DEADLINE, move |buses| async move {
            let opener = Opener::new(&buses.session().await?);
            Ok(opener.open_url(&url, left(called)).await?)
        })
    }

    fn open_uri(&self, uri: &str) -> Result<(), PlatformError> {
        let (uri, called) = (uri.to_owned(), Instant::now());
        self.bridge.call(OPEN_URI, DEFAULT_DEADLINE, move |buses| async move {
            let opener = Opener::new(&buses.session().await?);
            Ok(opener.open_uri(&uri, left(called)).await?)
        })
    }

    fn open_path(
        &self,
        path: &str,
        with_app: Option<&platform::AppEntry>,
    ) -> Result<(), PlatformError> {
        let app = with_app.map(|app| self.desktop_entry(app)).transpose()?;
        let called = Instant::now();
        let opened = match app {
            Some(entry) if !takes_files_over_dbus(&entry) => {
                self.open_in_unit(path.to_owned(), entry, called)
            }
            app => self.open_with_opener(PathBuf::from(path), app, called),
        };
        match with_app {
            Some(app) => opened.map_err(|error| self.unless_gone(app, error)),
            None => opened,
        }
    }
}

/// What is left of [`REQUEST_BUDGET`] for the request of a trait call made at `called`.
fn left(called: Instant) -> Duration {
    REQUEST_BUDGET.saturating_sub(called.elapsed())
}

/// Whether `app` takes a file over D-Bus, through its own `Open`, as [`Opener::open_path_with`]
/// opens one: D-Bus activatable (it has a bus name) and not packaged, since a sandboxed app reads
/// files through the document portal, which its `Exec` line's file forwarding arranges.
fn takes_files_over_dbus(app: &DesktopEntry) -> bool {
    app.bus_name.is_some() && app.kind == AppKind::Desktop
}

/// The trait's entry for an indexed app, field for field.
fn to_platform(app: AppEntry) -> platform::AppEntry {
    let kind = match app.kind {
        AppKind::Packaged => platform::AppKind::Packaged,
        AppKind::Desktop => platform::AppKind::Desktop,
    };
    platform::AppEntry { id: app.id, name: app.name, kind, path: app.path }
}

/// The crate's entry for the trait's, field for field, which [`entry_for`] looks up.
fn from_platform(app: &platform::AppEntry) -> AppEntry {
    let kind = match app.kind {
        platform::AppKind::Packaged => AppKind::Packaged,
        platform::AppKind::Desktop => AppKind::Desktop,
    };
    AppEntry { id: app.id.clone(), name: app.name.clone(), kind, path: app.path.clone() }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use eileen_dbus_linux::Bridge;
    use eileen_dbus_linux::testing::PrivateBus;
    use eileen_platform::{Apps, PlatformError};
    use tokio::time::Instant;

    use super::{LinuxApps, REQUEST_BUDGET};
    use crate::open::checks::CHECK_THREADS;
    use crate::open::checks::tests::Hangs;
    use crate::{Session, index};

    #[test]
    fn the_calls_openers_share_one_cap_on_the_threads_hung_checks_hold() {
        // A real wait: the call's bound is what the request's budget leaves, in real time, and
        // with every place held the call waits all of it.
        let bus = PrivateBus::start();
        let session = Session::from_vars(|_| None);
        let apps = LinuxApps::new(Bridge::on_private_bus(&bus).unwrap(), session);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let mut hangs = Hangs::default();
        for _ in 0..CHECK_THREADS {
            let held = runtime.block_on(apps.checks.run(Duration::from_millis(20), hangs.check()));
            assert!(held.is_err(), "a hung check, left to its thread");
        }
        // A file, whose checks pass at once once they have a thread.
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        assert_eq!(
            apps.open_path(file, None),
            Err(PlatformError::DeadlineExceeded { call: "file check" }),
            "every place held: the call's opener waited through its budget for one, which ended \
             inside the bridge's deadline, and started no check"
        );
        hangs.release();
        assert_eq!(
            apps.open_path(file, None),
            Err(PlatformError::Unavailable { what: "OpenFile request" }),
            "served once the hung checks return: checked, then the portal asked, which the \
             private bus lacks"
        );
    }

    /// A connection that owns the systemd manager's name on the private bus and serves nothing,
    /// so a call to the manager is never answered. It ends inside its runtime's context, a
    /// panicking test's included.
    struct SilentManager {
        runtime: tokio::runtime::Runtime,
        connection: Option<zbus::Connection>,
    }

    impl SilentManager {
        fn on(bus: &PrivateBus) -> Self {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            let runtime = runtime.unwrap();
            let builder = zbus::connection::Builder::address(bus.address());
            let connection = runtime.block_on(builder.name("org.freedesktop.systemd1").build());
            Self { runtime, connection: Some(connection.unwrap()) }
        }
    }

    impl Drop for SilentManager {
        fn drop(&mut self) {
            let _context = self.runtime.enter();
            self.connection = None;
        }
    }

    #[test]
    fn a_start_gets_only_what_the_trait_call_has_left_of_its_budget() {
        // `called` stands for a trait call whose reads before the start, of the index and of
        // `PATH`, took all of the budget but `LEFT`, as reads a hung mount holds can. A real
        // wait: the start then waits `LEFT` for a manager that never answers. Given the budget
        // afresh it would wait 5 s, so the upper bound leaves 2.5 s of slack for a slow machine.
        const LEFT: Duration = Duration::from_millis(500);
        let bus = PrivateBus::start();
        let _manager = SilentManager::on(&bus);
        let flatpak = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/session/var/lib/flatpak/exports/share");
        let session = Session {
            data_home: None,
            cache_home: None,
            data_dirs: vec![flatpak],
            locales: Vec::new(),
            desktops: Vec::new(),
            path: Vec::new(),
        };
        let vlc = index(&session).into_iter().find(|entry| entry.id == "org.videolan.VLC.desktop");
        let vlc = vlc.unwrap();
        assert_eq!(vlc.bus_name, None, "an app for the systemd manager's route");
        let apps = LinuxApps::new(Bridge::on_private_bus(&bus).unwrap(), session);
        let started = Instant::now();
        let called = started.checked_sub(REQUEST_BUDGET.checked_sub(LEFT).unwrap()).unwrap();
        assert_eq!(
            apps.start_unit(vlc, called),
            Err(PlatformError::DeadlineExceeded { call: "app start job" }),
            "the manager never answered the start"
        );
        let waited = started.elapsed();
        assert!(waited >= LEFT, "it waited what the call had left, not less: {waited:?}");
        assert!(waited < LEFT * 6, "and not the whole budget afresh: {waited:?}");
    }

    #[test]
    fn opening_with_an_exec_app_checks_in_the_shared_places_within_what_the_call_has_left() {
        // Every place held by a hung check, and `called` back-dated as in the start's test, so
        // the open's check waits `LEFT` for a place. A real wait, with the same slack above it.
        const LEFT: Duration = Duration::from_millis(500);
        let bus = PrivateBus::start();
        let _manager = SilentManager::on(&bus);
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let session = Session {
            data_home: None,
            cache_home: None,
            data_dirs: vec![manifest.join("tests/fixtures/session/usr/share")],
            locales: Vec::new(),
            desktops: Vec::new(),
            path: Vec::new(),
        };
        let firefox = index(&session).into_iter().find(|entry| entry.id == "firefox.desktop");
        let firefox = firefox.unwrap();
        assert_eq!(firefox.bus_name, None, "an app for the systemd manager's route");
        let apps = LinuxApps::new(Bridge::on_private_bus(&bus).unwrap(), session);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let mut hangs = Hangs::default();
        for _ in 0..CHECK_THREADS {
            let held = runtime.block_on(apps.checks.run(Duration::from_millis(20), hangs.check()));
            assert!(held.is_err(), "a hung check, left to its thread");
        }
        let file = manifest.join("Cargo.toml").to_str().unwrap().to_owned();
        let started = Instant::now();
        let called = started.checked_sub(REQUEST_BUDGET.checked_sub(LEFT).unwrap()).unwrap();
        assert_eq!(
            apps.open_in_unit(file, firefox, called),
            Err(PlatformError::DeadlineExceeded { call: "file check" }),
            "every place held: the check of the path and the start's reads never ran"
        );
        let waited = started.elapsed();
        assert!(waited >= LEFT, "it waited what the call had left, not less: {waited:?}");
        assert!(waited < LEFT * 6, "and not the whole budget afresh: {waited:?}");
        hangs.release();
    }
}
