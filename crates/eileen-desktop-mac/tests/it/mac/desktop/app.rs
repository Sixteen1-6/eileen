//! An app of the tests' own, `app.m`, with windows where a test wants them.

use std::env::temp_dir;
use std::panic::Location;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// An open app of this name. It ends with its folder, so a test that fails leaves nothing behind.
pub(super) struct App {
    folder: PathBuf,
    /// The app itself, in a folder of its own.
    pub(super) bundle: PathBuf,
    /// What waits for its end, unless a test opened it by itself.
    opened: Option<Child>,
    /// What it was told to do, each on a line.
    orders: String,
    pub(super) pid: u32,
    /// The numbers of its windows, in the order that it was given them.
    pub(super) windows: Vec<i64>,
}

/// Something that goes on until it is let go.
pub(super) struct Held {
    folder: PathBuf,
    hand: Child,
}

/// What the app says of itself.
struct State {
    pid: u32,
    is_front: bool,
    /// How many orders it has carried out.
    done: usize,
    /// The numbers of its windows that show.
    shown: Vec<i64>,
}

impl App {
    /// The app's bundle identifier.
    pub(super) const ID: &str = "dev.eileen.desktop-test";

    /// Opens it and waits until it is in front and shows all of these windows (`app.m` says how each
    /// is described).
    pub(super) async fn open(name: &str, windows: &[&str]) -> Self {
        Self::open_in(&temp_dir(), name, windows, &information(Some(Self::ID), "")).await
    }

    /// The same for an app that does not say which one it is.
    pub(super) async fn open_unnamed(name: &str, windows: &[&str]) -> Self {
        Self::open_in(&temp_dir(), name, windows, &information(None, "")).await
    }

    /// The same for an app that says of itself that it edits documents.
    pub(super) async fn open_editor(name: &str, windows: &[&str]) -> Self {
        let edits = "<key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeRole</key>\
                     <string>Editor</string><key>LSItemContentTypes</key><array>\
                     <string>dev.eileen.letter</string></array></dict></array>";
        Self::open_in(&temp_dir(), name, windows, &information(Some(Self::ID), edits)).await
    }

    /// The same for an app that can open web pages, by what it says of itself.
    pub(super) async fn open_browser(name: &str, windows: &[&str]) -> Self {
        let opens = "<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLSchemes</key><array>\
                     <string>http</string><string>https</string></array></dict></array>\
                     <key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeRole</key>\
                     <string>Viewer</string><key>LSItemContentTypes</key><array>\
                     <string>public.html</string></array></dict></array>";
        // macOS keeps by the identifier what an app opens, so this one has its own. It counts none that
        // is in a folder for temporary files.
        let id = format!("{}-browser", Self::ID);
        let place = Path::new(env!("CARGO_TARGET_TMPDIR"));
        Self::open_in(place, name, windows, &information(Some(&id), opens)).await
    }

    /// The app as it is before anybody has opened it. It finds in its bundle what windows it is to have.
    pub(super) async fn installed(name: &str, windows: &[&str]) -> Self {
        let app = Self::built(&temp_dir(), name, &information(Some(Self::ID), "")).await;
        let resources = app.bundle.join("Contents/Resources");
        std::fs::create_dir_all(&resources).unwrap();
        let lines = [&[app.folder.to_str().unwrap()], windows].concat().join("\n");
        std::fs::write(resources.join("arguments"), lines).unwrap();
        app
    }

    async fn open_in(place: &Path, name: &str, windows: &[&str], information: &str) -> Self {
        let mut app = Self::built(place, name, information).await;
        // It starts as a click in the Dock starts one: macOS lets no other app come to the front by
        // itself.
        let (bundle, folder) = (app.bundle.to_str().unwrap(), app.folder.to_str().unwrap());
        let line = ["-n", "-W", bundle, "--args", folder];
        let open = ChildSpec::new("open", "/usr/bin/open").args(line).args(windows);
        app.opened = Some(spawn(&open.class(ChildClass::Tool)).unwrap());
        app.comes_up(windows.len()).await;
        app
    }

    /// Waits until it is in front and shows this many windows.
    pub(super) async fn comes_up(&mut self, windows: usize) {
        let is_open = |state: &State| state.is_front && state.shown.len() == windows;
        let State { pid, shown, .. } = until(|| self.state().filter(is_open)).await;
        (self.pid, self.windows) = (pid, shown);
    }

    async fn built(place: &Path, name: &str, information: &str) -> Self {
        let own = format!("eileen-{name}-{}", std::process::id());
        let (folder, bundle) =
            (temp_dir().join(&own), place.join(&own).join(format!("{name}.app")));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        std::fs::write(bundle.join("Contents/Info.plist"), information).unwrap();
        std::fs::write(folder.join("open"), "").unwrap();
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/mac/desktop/app.m");
        // The program is not called what the app is, as in many an app of the user's.
        let program = bundle.join("Contents/MacOS/program");
        let frameworks = ["Cocoa", "AudioToolbox", "WebKit"].map(|name| ["-framework", name]);
        let line = ["-fobjc-arc"].into_iter().chain(frameworks.into_iter().flatten());
        let line = line.chain(["-o", program.to_str().unwrap(), source]);
        ended(ChildSpec::new("cc", "/usr/bin/cc").args(line)).await;
        Self { folder, bundle, opened: None, orders: String::new(), pid: 0, windows: Vec::new() }
    }

    /// Has it do something (`app.m` says what it can do), and does not wait for it.
    pub(super) fn order(&mut self, order: &str) {
        self.orders.push_str(order);
        self.orders.push('\n');
        std::fs::write(self.folder.join("orders"), &self.orders).unwrap();
    }

    /// Has it do something, and waits until it has begun to.
    pub(super) async fn have(&mut self, order: &str) {
        self.order(order);
        self.is_idle().await;
    }

    /// Has it do nothing at all for this many seconds, and waits until that has begun.
    pub(super) async fn hang(&mut self, seconds: u32) {
        self.order(&format!("hang {seconds}"));
        until(|| self.folder.join("hangs").exists().then_some(())).await;
    }

    /// Waits until it has carried out all that it was told to do.
    pub(super) async fn is_idle(&self) {
        let given = self.orders.lines().count();
        until(|| self.state().filter(|state| state.done == given)).await;
    }

    /// Waits until it asks before it closes a window.
    pub(super) async fn asks(&self) {
        until(|| self.folder.join("asks").exists().then_some(())).await;
    }

    /// Has a hand hold a key down ("hold") or press one again and again ("type"), a program send one
    /// ("send") or an ear at the microphone ("listen"). It is a child of the test, which may do that
    /// where the test may ask other apps for their windows. The app itself may do neither.
    pub(super) fn hold(&self, what: &str) -> Held {
        let folder = self.folder.join(what);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("open"), "").unwrap();
        let hand = ChildSpec::new("hand", self.bundle.join("Contents/MacOS/program"));
        let hand = hand.args([folder.to_str().unwrap(), what]).class(ChildClass::Tool);
        Held { folder, hand: spawn(&hand).unwrap() }
    }

    /// What was pressed in its windows so far.
    pub(super) fn heard(&self) -> Vec<String> {
        let heard = std::fs::read_to_string(self.folder.join("heard")).unwrap_or_default();
        heard.lines().map(str::to_owned).collect()
    }

    fn state(&self) -> Option<State> {
        let says = std::fs::read_to_string(self.folder.join("state")).ok()?;
        let mut words = says.split(' ');
        let pid = words.next()?.parse().ok()?;
        let is_front = words.next()? == "front";
        let done = words.next()?.parse().ok()?;
        let shown = words.map(|number| number.parse().unwrap()).collect();
        Some(State { pid, is_front, done, shown })
    }

    /// Has it end, now or as soon as somebody opens it.
    pub(super) fn end(&self) {
        std::fs::remove_file(self.folder.join("open")).unwrap();
    }

    /// Closes it and waits until it has ended.
    pub(super) async fn quit(mut self) {
        self.end();
        let opened = self.opened.as_mut().expect("the test opened it by itself");
        let status = timeout(HANG, opened.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}

impl Held {
    pub(super) async fn let_go(mut self) {
        std::fs::remove_file(self.folder.join("open")).unwrap();
        let status = timeout(HANG, self.hand.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}

impl Drop for App {
    fn drop(&mut self) {
        for folder in [Some(self.folder.as_path()), self.bundle.parent()].into_iter().flatten() {
            let _gone = std::fs::remove_dir_all(folder);
        }
    }
}

/// What an app says of itself, with entries of its own at the end.
fn information(id: Option<&str>, more: &str) -> String {
    let entry = |key, value| format!("<key>{key}</key><string>{value}</string>");
    let id = id.map(|id| entry("CFBundleIdentifier", id)).unwrap_or_default();
    let program = entry("CFBundleExecutable", "program");
    let kind = entry("CFBundlePackageType", "APPL");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <plist version=\"1.0\"><dict>{program}{id}{kind}{more}</dict></plist>"
    )
}

/// Runs a program that ends by itself, and well. The answer is what it prints.
pub(super) async fn ended(spec: ChildSpec) -> String {
    let spec = ChildSpec { raw_stderr: true, ..spec.class(ChildClass::Tool) };
    let mut child = spawn(&spec).unwrap();
    let (mut out, mut err) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    let (mut told, mut wrong) = (String::new(), String::new());
    let read = async {
        tokio::try_join!(out.read_to_string(&mut told), err.read_to_string(&mut wrong)).unwrap()
    };
    timeout(HANG, read).await.expect("a hang");
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(status.success(), "{}: {status:?}: {wrong}", spec.name);
    told
}

/// Looks until there is something, twenty times a second, so that the wait leaves the processor to the
/// app. When nothing comes, the test fails with the line that waited for it.
#[track_caller]
pub(super) fn until<T>(look: impl Fn() -> Option<T>) -> impl Future<Output = T> {
    let waits = Location::caller();
    let found = async move {
        loop {
            if let Some(found) = look() {
                return found;
            }
            ended(ChildSpec::new("sleep", "/bin/sleep").args(["0.05"])).await;
        }
    };
    async move { timeout(HANG, found).await.unwrap_or_else(|_| panic!("it never came: {waits}")) }
}
