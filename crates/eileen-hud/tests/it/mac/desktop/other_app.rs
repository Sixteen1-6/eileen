//! The app of the tests' own that is in front of the HUD, or behind it.

use std::collections::BTreeSet;

use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use tokio::time::timeout;

use super::{Bounds, Folder, HANG, colours, ended};

/// An app of the test's own, with a green window as large as the first display. It does with the
/// screen what the files in its folder say. It ends when there is none called `open`, and after a
/// minute in any case, so that a test which is killed leaves nothing on the screen. It is started as
/// a click in the Dock starts one, because macOS lets no other come to the front by itself.
pub(super) struct OtherApp {
    folder: Folder,
    opened: Child,
}

impl OtherApp {
    const SOURCE: &str = "
        ObjC.import('Cocoa');
        ObjC.bindFunction('CGShieldingWindowLevel', ['int', []]);
        ObjC.bindFunction('CGDisplayCapture', ['int', ['unsigned int']]);
        ObjC.bindFunction('CGDisplayRelease', ['int', ['unsigned int']]);
        ObjC.bindFunction('CGMainDisplayID', ['unsigned int', []]);
        const files = $.NSFileManager.defaultManager;
        const has = name => files.fileExistsAtPath(FOLDER + name);

        function run() {
            const end = Date.now() + 60000;
            const app = $.NSApplication.sharedApplication;
            app.activateIgnoringOtherApps(true);
            const frame = $.NSScreen.screens.objectAtIndex(0).frame;
            const window = $.NSWindow.alloc
                .initWithContentRectStyleMaskBackingDefer(frame, 15, 2, false);
            window.setReleasedWhenClosed(false);
            window.setBackgroundColor($.NSColor.greenColor);
            window.setCollectionBehavior(1 << 7);
            window.makeKeyAndOrderFront(null);
            const isFull = () => (window.styleMask & 1 << 14) != 0;
            let [film, options, moves, captured] = [null, 0, false, false];
            while (has('open') && Date.now() < end) {
                const soon = $.NSDate.dateWithTimeIntervalSinceNow(0.05);
                const event = app.nextEventMatchingMaskUntilDateInModeDequeue(
                    0xffffffff, soon, $.NSDefaultRunLoopMode, true);
                if (!event.isNil()) app.sendEvent(event);
                const asks = has('slides') ? 10 : has('own') ? 5 : 0;
                if (asks != options) {
                    options = asks;
                    app.setPresentationOptions(options);
                    window.setLevel(options == 10 ? $.CGShieldingWindowLevel() : 0);
                }
                if (has('captured') != captured) {
                    const display = $.CGMainDisplayID();
                    if (captured) $.CGDisplayRelease(display);
                    captured = !captured && $.CGDisplayCapture(display) == 0;
                }
                if (has('full') != isFull() && !moves) {
                    window.toggleFullScreen(null);
                    moves = true;
                }
                if (has('full') == isFull()) moves = false;
                if (has('film') != (film != null)) {
                    const process = $.NSProcessInfo.processInfo;
                    if (film) process.endActivity(film);
                    film = has('film')
                        ? process.beginActivityWithOptionsReason(2 ** 40 + 0xffffff, 'a film')
                        : null;
                }
                const shows = app.active && (window.occlusionState & 1 << 1) != 0;
                const state = [[shows, 'front'], [isFull(), 'full'], [film != null, 'film'],
                    [options == 10, 'slides'], [captured, 'captured'], [options == 5, 'own']];
                const words = state.filter(([is, _]) => is).map(([_, word]) => word).join(' ');
                $(words).writeToFileAtomicallyEncodingError(FOLDER + 'state', true, 4, null);
            }
        }";

    /// Opens it, and waits until its window shows in front.
    pub(super) async fn open(name: &'static str) -> Self {
        let folder = Folder::new(name);
        std::fs::write(folder.path("open"), "").unwrap();
        let source = format!("const FOLDER = '{}';{}", folder.path(""), Self::SOURCE);
        let app = folder.path(&format!("{name}.app"));
        let line = ["-l", "JavaScript", "-o", &app, "-e", &source];
        ended(ChildSpec::new("osacompile", "/usr/bin/osacompile").args(line)).await;
        let open = ChildSpec::new("open", "/usr/bin/open").args(["-n", "-W", &app]);
        let opened = spawn(&open.class(ChildClass::Tool)).unwrap();
        let app = Self { folder, opened };
        app.until("front").await;
        app
    }

    /// Has it begin or end one of `full`, the system's full-screen mode, `own`, one of its own, as
    /// many editors have it, `film`, `slides`, for which its window goes above all others, as some
    /// games do it, and `captured`, which takes the display from every other app, as those games did
    /// to give it another size.
    pub(super) fn set(&self, what: &str, on: bool) {
        let file = self.folder.path(what);
        if on { std::fs::write(file, "") } else { std::fs::remove_file(file) }.unwrap();
    }

    /// Waits until it says this: `front` while its window shows in front, and which of the five are
    /// on. A shell looks twenty times a second, so that the wait leaves the processor to the app.
    pub(super) async fn until(&self, says: &str) {
        const LOOKS: &str = "
            for _ in $(seq 300); do
                state=$(cat \"$0\" 2>/dev/null)
                [ \"$state\" = \"$1\" ] && break
                sleep 0.05
            done
            echo \"$state\"";
        let line = ["-c", LOOKS, &self.folder.path("state"), says];
        assert_eq!(ended(ChildSpec::new("sh", "/bin/sh").args(line)).await, says);
    }

    /// The colours of this part of the first display in a screenshot, each as blue, green and red.
    pub(super) async fn screenshot(&self, part: Bounds) -> BTreeSet<[u8; 3]> {
        let Bounds { x, y, width, height } = part;
        let (picture, plain) = (self.folder.path("part.png"), self.folder.path("part.bmp"));
        let part = format!("{x},{y},{width},{height}");
        let line = ["-x", "-R", &part, &picture];
        ended(ChildSpec::new("screencapture", "/usr/sbin/screencapture").args(line)).await;
        let line = ["-s", "format", "bmp", &picture, "--out", &plain];
        ended(ChildSpec::new("sips", "/usr/bin/sips").args(line)).await;
        colours(&std::fs::read(plain).unwrap())
    }

    /// Closes it, and waits until it has ended.
    pub(super) async fn quit(mut self) {
        self.set("open", false);
        let status = timeout(HANG, self.opened.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}
