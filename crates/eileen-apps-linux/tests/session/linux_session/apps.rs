//! The `Apps` conformance suite (`tests/conformance/`, docs/LINUX.md section 6) on `LinuxApps`
//! against the session's real services: the session bus, which routes `Activate` and `Open` to an
//! app and names the process that answers, and xdg-desktop-portal with its GTK backend, which
//! takes `OpenURI` and hands the URI to the app registered for its scheme.
//!
//! The stage's apps are the test's own, so no test starts or opens a program of the session's. An
//! installed app is a desktop entry with `DBusActivatable=true` in a data folder of the stage's
//! own, the only one of the `Session` it gives `LinuxApps`, and a connection of the test's own
//! serves its name with `org.freedesktop.Application`; uninstalling it removes both. The scheme's
//! handler is such an entry, for its scheme alone, that the stage writes for the portal in a folder
//! of its own under the session's `$XDG_DATA_HOME/applications`, the portal's first data folder.
//! GIO, which the portal asks for the scheme's app, reads no `MimeType` key from an entry: it takes
//! a folder's associations from the `mimeinfo.cache` that `update-desktop-database` writes there.
//! So the stage writes that folder's cache too, naming the entry by its desktop ID (its subfolder
//! joined to its name with `-`), and only where the folder has none, as on the lane, whose data
//! folder starts empty: where it has one, the session's own, the case is unchecked. GIO then finds
//! the entry as the scheme's only app, the portal launches it without asking, and, as it is D-Bus
//! activatable, GIO sends it `Open` over the bus. The URI case is the only one in a run that
//! reaches the portal's app lookup, so the portal reads its folders for the first time once the
//! handler is there: a second such case would rest on GIO's monitor of the folder having seen a
//! handler come and the first one's go before it asks. When the stage drops, a panicking test's
//! included, its connections leave the bus and what it wrote is removed, the cache and the
//! session's `applications` folder too if the stage made them.
//!
//! What the stage lacks the session lacks: a window (its apps are connections, with none), an app
//! in a process apart from the caller's (its apps are connections of the test's process), a
//! default browser that is the test's own (the runner image's browsers take web addresses, and the
//! portal would start one), and a file type that only the test's app handles. A case that needs
//! one of these is unchecked from that step on, before anything is opened, and says so in the
//! run's log; every other step runs against the session.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use eileen_apps_linux::{LinuxApps, Session};
use eileen_contracts::desktop::WindowRef;
use eileen_dbus_linux::{Bridge, session_bus};
use tokio::sync::mpsc;
use zbus::OwnedVariant;

use super::apps_suite::{self as suite, AppsStage, Handler};
use super::judged;
use super::verdict::{Lacks, Verdict};

/// What `LinuxApps` does not serve yet, and what the session lacks, as the cases' verdicts name
/// it.
const MAIN_WINDOW: &str = "main_window: LinuxApps answers Unavailable until phase L2 finds \
                           windows through AT-SPI2 and the compositor";
const NO_WINDOW: &str = "a window: the stage's apps are connections of the test's own";
const NO_BROWSER: &str = "a default browser of the test's own: the runner image's browsers take \
                          web addresses in the session, and the portal would start one";
const NO_FILE_TYPE: &str = "a file type only the test's app handles: the portal takes a file's \
                            type from the shared MIME database, which a test cannot extend \
                            without changing the session's, and the runner image's apps handle \
                            the common types";
const SAME_PROCESS: &str = "an app in a process of its own: the stage's apps are connections of \
                            the test's process, the caller's, so no pid could tell the app's \
                            from the caller's";
const CACHE_HELD: &str = "a mimeinfo.cache of the stage's own in the session's applications \
                          folder: the folder has the session's, which the stage leaves alone";

/// What a test app took.
#[derive(Debug)]
enum Call {
    Activate,
    Open(Vec<String>),
}

/// An app of the test's own, serving `org.freedesktop.Application`, which records each call it
/// takes before it answers.
struct TestApp {
    calls: mpsc::Sender<Call>,
}

#[zbus::interface(name = "org.freedesktop.Application")]
impl TestApp {
    async fn activate(&self, platform_data: HashMap<String, OwnedVariant>) {
        drop(platform_data);
        self.calls.send(Call::Activate).await.unwrap();
    }

    async fn open(&self, uris: Vec<String>, platform_data: HashMap<String, OwnedVariant>) {
        drop(platform_data);
        self.calls.send(Call::Open(uris)).await.unwrap();
    }
}

/// A test app on the session bus: the name it owns, its connection, and the calls it took.
struct Served {
    name: String,
    connection: zbus::Connection,
    seen: mpsc::Receiver<Call>,
    calls: Vec<Call>,
}

impl Served {
    /// The URIs of every `Open` taken so far.
    fn opened(&self) -> Vec<String> {
        let opens = self.calls.iter().filter_map(|call| match call {
            Call::Open(uris) => Some(uris.iter().cloned()),
            Call::Activate => None,
        });
        opens.flatten().collect()
    }
}

/// A folder the stage made, removed with all it holds when it drops.
struct Made(PathBuf);

impl Drop for Made {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

/// `LinuxApps` over a data folder of the stage's own, on a bridge to the session bus, with the
/// test apps installed and the scheme's handler once a case asks for it.
struct RealSession {
    apps: LinuxApps,
    runtime: tokio::runtime::Runtime,
    data: Made,
    installed: BTreeMap<String, Served>,
    handler: Option<Served>,
    /// The handler's folder under the session's `applications` folder.
    handler_folder: Option<Made>,
    /// The `mimeinfo.cache` that registers the handler, which the stage wrote.
    cache: Option<PathBuf>,
    /// The session's `applications` folder, when the stage made it.
    made_applications: Option<PathBuf>,
    count: usize,
}

impl RealSession {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("eileen-apps-{}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("applications")).unwrap();
        let session = Session {
            data_home: None,
            cache_home: None,
            data_dirs: vec![dir.clone()],
            locales: Vec::new(),
            desktops: Vec::new(),
            path: Vec::new(),
        };
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
        Self {
            apps: LinuxApps::new(Bridge::start().unwrap(), session),
            runtime: runtime.unwrap(),
            data: Made(dir),
            installed: BTreeMap::new(),
            handler: None,
            handler_folder: None,
            cache: None,
            made_applications: None,
            count: 0,
        }
    }

    /// A test app on the session bus, owning `name`.
    fn serve(&self, name: &str) -> Served {
        let (calls, seen) = mpsc::channel(16);
        let object = format!("/{}", name.replace('.', "/"));
        let connection = self.runtime.block_on(async {
            let connection = session_bus().await.unwrap();
            connection.object_server().at(object.as_str(), TestApp { calls }).await.unwrap();
            connection.request_name(name).await.unwrap();
            connection
        });
        Served { name: name.to_owned(), connection, seen, calls: Vec::new() }
    }

    /// The bus name of the stage's app `what`, unique on the session bus.
    fn bus_name(what: &str) -> String {
        format!("org.eileen.ConformanceP{}{what}", std::process::id())
    }

    /// Takes what `served` has taken until it has `expected` URIs opened, waiting for the rest.
    fn opened_by(runtime: &tokio::runtime::Runtime, served: &mut Served, expected: usize) {
        while let Ok(call) = served.seen.try_recv() {
            served.calls.push(call);
        }
        while served.opened().len() < expected {
            served.calls.push(runtime.block_on(served.seen.recv()).unwrap());
        }
    }

    /// Writes the scheme's handler where the portal looks, in a folder of the stage's own, with the
    /// `mimeinfo.cache` that registers it for the scheme, and serves it. Writes nothing where the
    /// session's `applications` folder has a cache already.
    fn register_handler(&mut self, scheme: &str) -> Result<(), Lacks> {
        let applications = Session::from_env().data_home.unwrap().join("applications");
        let cache = applications.join("mimeinfo.cache");
        if cache.exists() {
            return Err(Lacks(CACHE_HELD));
        }
        if !applications.exists() {
            fs::create_dir_all(&applications).unwrap();
            self.made_applications = Some(applications.clone());
        }
        let subfolder = format!("eileen-conformance-{}", std::process::id());
        let folder = applications.join(&subfolder);
        fs::create_dir_all(&folder).unwrap();
        self.handler_folder = Some(Made(folder.clone()));
        let name = Self::bus_name("Scheme");
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Eileen conformance handler\nExec=true %u\n\
             MimeType=x-scheme-handler/{scheme};\nDBusActivatable=true\n"
        );
        fs::write(folder.join(format!("{name}.desktop")), entry).unwrap();
        self.cache = Some(cache.clone());
        let associations =
            format!("[MIME Cache]\nx-scheme-handler/{scheme}={subfolder}-{name}.desktop;\n");
        fs::write(&cache, associations).unwrap();
        self.handler = Some(self.serve(&name));
        Ok(())
    }

    /// The desktop entry file of the app `id`.
    fn entry_file(&self, id: &str) -> PathBuf {
        self.data.0.join("applications").join(id)
    }

    /// Takes `served` off the bus, its name first, which the bus has let go once it answers;
    /// answers whether it did.
    fn leave(&self, served: Served) -> zbus::Result<bool> {
        let released = self.runtime.block_on(served.connection.release_name(served.name.as_str()));
        let _context = self.runtime.enter();
        drop(served);
        released
    }
}

impl Drop for RealSession {
    fn drop(&mut self) {
        let installed = std::mem::take(&mut self.installed);
        for served in installed.into_values().chain(self.handler.take()) {
            let _ignored = self.leave(served);
        }
        drop(self.handler_folder.take());
        if let Some(cache) = self.cache.take() {
            let _ignored = fs::remove_file(cache);
        }
        if let Some(applications) = self.made_applications.take() {
            // Only while empty: what anything else wrote there since stays.
            let _ignored = fs::remove_dir(applications);
        }
    }
}

impl AppsStage for RealSession {
    type Apps = LinuxApps;

    fn apps(&self) -> &LinuxApps {
        &self.apps
    }

    fn install(&mut self, name: &str) -> Result<String, Lacks> {
        self.count += 1;
        let bus_name = Self::bus_name(&format!("App{}", self.count));
        let id = format!("{bus_name}.desktop");
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec=true %U\nDBusActivatable=true\n"
        );
        fs::write(self.entry_file(&id), entry).unwrap();
        let served = self.serve(&bus_name);
        self.installed.insert(id.clone(), served);
        Ok(id)
    }

    fn uninstall(&mut self, id: &str) -> Result<(), Lacks> {
        fs::remove_file(self.entry_file(id)).unwrap();
        let served = self.installed.remove(id).unwrap();
        assert!(self.leave(served).unwrap(), "the test app gave up its name");
        Ok(())
    }

    fn starts(&mut self, id: &str) -> Result<usize, Lacks> {
        // The app records an Activate before it answers, so a launch that returned is here.
        let served = self.installed.get_mut(id).unwrap();
        while let Ok(call) = served.seen.try_recv() {
            served.calls.push(call);
        }
        Ok(served.calls.iter().filter(|call| matches!(call, Call::Activate)).count())
    }

    fn process(&mut self, _id: &str) -> Result<u32, Lacks> {
        Err(Lacks(SAME_PROCESS))
    }

    fn shows_window(&mut self, _id: &str, _pid: u32) -> Result<WindowRef, Lacks> {
        Err(Lacks(NO_WINDOW))
    }

    fn received(&mut self, handler: Handler<'_>, expected: usize) -> Result<Vec<String>, Lacks> {
        match handler {
            Handler::Browser => Err(Lacks(NO_BROWSER)),
            Handler::DefaultApp => Err(Lacks(NO_FILE_TYPE)),
            Handler::Scheme => {
                let served = self.handler.as_mut().unwrap();
                Self::opened_by(&self.runtime, served, expected);
                Ok(served.opened())
            }
            Handler::App(id) => {
                let served = self.installed.get_mut(id).unwrap();
                Self::opened_by(&self.runtime, served, expected);
                let uris = served.opened().into_iter();
                Ok(uris.map(|uri| uri.strip_prefix("file://").unwrap().to_owned()).collect())
            }
        }
    }

    fn handled_uri(&mut self) -> Result<String, Lacks> {
        let scheme = format!("x-eileen-conformance-{}", std::process::id());
        self.register_handler(&scheme)?;
        Ok(format!("{scheme}:item/1"))
    }

    fn file(&mut self) -> Result<String, Lacks> {
        let path = self.data.0.join("report.txt");
        fs::write(&path, "a fixture document").unwrap();
        Ok(text(&path))
    }

    fn missing_file(&mut self) -> String {
        text(&self.data.0.join("gone.txt"))
    }

    fn unserved(&self, method: &str) -> Option<Lacks> {
        (method == "main_window").then_some(Lacks(MAIN_WINDOW))
    }
}

/// A path as the trait takes it.
fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

#[test]
fn index_lists_every_app_the_menu_knows() {
    let found = suite::index_lists_every_app_the_menu_knows(&mut RealSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn index_leaves_out_an_uninstalled_app() {
    let found = suite::index_leaves_out_an_uninstalled_app(&mut RealSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn launch_starts_the_app_and_answers_its_process_id() {
    let found = suite::launch_starts_the_app_and_answers_its_process_id(&mut RealSession::new());
    judged(&found, &Verdict::Unchecked(SAME_PROCESS));
}

#[test]
fn launch_of_an_uninstalled_app_is_not_found() {
    let found = suite::launch_of_an_uninstalled_app_is_not_found(&mut RealSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn main_window_finds_the_window_once_the_app_shows_it() {
    let found = suite::main_window_finds_the_window_once_the_app_shows_it(&mut RealSession::new());
    judged(&found, &Verdict::Unchecked(MAIN_WINDOW));
}

#[test]
fn open_url_opens_the_address_in_the_default_browser() {
    let found = suite::open_url_opens_the_address_in_the_default_browser(&mut RealSession::new());
    judged(&found, &Verdict::Unchecked(NO_BROWSER));
}

#[test]
fn open_uri_opens_the_uri_with_its_registered_handler() {
    let found = suite::open_uri_opens_the_uri_with_its_registered_handler(&mut RealSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn open_path_opens_the_file_with_its_default_app() {
    let found = suite::open_path_opens_the_file_with_its_default_app(&mut RealSession::new());
    judged(&found, &Verdict::Unchecked(NO_FILE_TYPE));
}

#[test]
fn open_path_with_an_app_opens_the_file_in_that_app() {
    let found = suite::open_path_with_an_app_opens_the_file_in_that_app(&mut RealSession::new());
    judged(&found, &Verdict::Kept);
}

#[test]
fn open_path_of_a_file_that_is_gone_is_not_found() {
    let found = suite::open_path_of_a_file_that_is_gone_is_not_found(&mut RealSession::new());
    judged(&found, &Verdict::Kept);
}
