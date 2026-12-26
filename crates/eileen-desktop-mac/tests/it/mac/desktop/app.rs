//! An app of the tests' own, `app.m`, with windows where a test wants them.

use std::path::PathBuf;
use std::time::Duration;

use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// An open app of this name. It ends with its folder, so a test that fails leaves nothing behind.
pub(super) struct App {
    folder: PathBuf,
    opened: Child,
    pub(super) pid: u32,
    /// The numbers of its windows, in the order that it was given them.
    pub(super) windows: Vec<i64>,
}

impl App {
    /// The app's bundle identifier.
    pub(super) const ID: &str = "dev.eileen.desktop-test";

    /// Opens it and waits until it is in front and shows all of these windows (`app.m` says how each
    /// is described).
    pub(super) async fn open(name: &str, windows: &[&str]) -> Self {
        let folder = std::env::temp_dir().join(format!("eileen-{name}-{}", std::process::id()));
        let bundle = folder.join(format!("{name}.app"));
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        std::fs::write(bundle.join("Contents/Info.plist"), information()).unwrap();
        std::fs::write(folder.join("open"), "").unwrap();
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/mac/desktop/app.m");
        // The program is not called what the app is, as in many an app of the user's.
        let program = bundle.join("Contents/MacOS/program");
        let line = ["-fobjc-arc", "-framework", "Cocoa", "-o", program.to_str().unwrap(), source];
        ended(ChildSpec::new("cc", "/usr/bin/cc").args(line)).await;
        // It starts as a click in the Dock starts one: macOS lets no other app come to the front by
        // itself.
        let line = ["-n", "-W", bundle.to_str().unwrap(), "--args", folder.to_str().unwrap()];
        let open = ChildSpec::new("open", "/usr/bin/open").args(line).args(windows);
        let opened = spawn(&open.class(ChildClass::Tool)).unwrap();
        let mut app = Self { folder, opened, pid: 0, windows: Vec::new() };
        let state = app.folder.join("state");
        (app.pid, app.windows) = until(|| {
            let says = std::fs::read_to_string(&state).ok()?;
            let mut words = says.split(' ');
            let pid = words.next()?.parse().ok()?;
            let is_front = words.next()? == "front";
            let shown: Vec<_> = words.map(|number| number.parse().unwrap()).collect();
            (is_front && shown.len() == windows.len()).then_some((pid, shown))
        })
        .await;
        app
    }

    /// Closes it and waits until it has ended.
    pub(super) async fn quit(mut self) {
        std::fs::remove_file(self.folder.join("open")).unwrap();
        let status = timeout(HANG, self.opened.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.folder);
    }
}

fn information() -> String {
    let entries = [("CFBundleExecutable", "program"), ("CFBundleIdentifier", App::ID)];
    let entries = entries.map(|(key, value)| format!("<key>{key}</key><string>{value}</string>"));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>{}\
         <key>CFBundlePackageType</key><string>APPL</string></dict></plist>",
        entries.concat()
    )
}

/// Runs a program that ends by itself, and well.
async fn ended(spec: ChildSpec) {
    let spec = ChildSpec { raw_stderr: true, ..spec.class(ChildClass::Tool) };
    let mut child = spawn(&spec).unwrap();
    let (mut said, mut stderr) = (String::new(), child.take_stderr().unwrap());
    timeout(HANG, stderr.read_to_string(&mut said)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(status.success(), "{}: {status:?}: {said}", spec.name);
}

/// Looks until there is something, twenty times a second, so that the wait leaves the processor to the
/// app.
pub(super) async fn until<T>(look: impl Fn() -> Option<T>) -> T {
    let found = async {
        loop {
            if let Some(found) = look() {
                return found;
            }
            ended(ChildSpec::new("sleep", "/bin/sleep").args(["0.05"])).await;
        }
    };
    timeout(HANG, found).await.expect("it never came")
}
