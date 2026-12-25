//! The app of the tests' own that is in front of the HUD, or behind it.

use std::collections::BTreeSet;

use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use tokio::time::timeout;

use super::{Bounds, Folder, HANG, colours, ended};

/// An app of the test's own, with a green window as large as the first display. It ends when its
/// folder holds no file called `open`, and after a minute in any case, so that a test which is
/// killed leaves nothing on the screen. It is started as a click in the Dock starts one, because
/// macOS lets no other come to the front by itself.
pub(super) struct OtherApp {
    folder: Folder,
    opened: Child,
}

impl OtherApp {
    const SOURCE: &str = "
        ObjC.import('Cocoa');
        const files = $.NSFileManager.defaultManager;

        function run() {
            const end = Date.now() + 60000;
            const app = $.NSApplication.sharedApplication;
            app.activateIgnoringOtherApps(true);
            const frame = $.NSScreen.screens.objectAtIndex(0).frame;
            const window = $.NSWindow.alloc
                .initWithContentRectStyleMaskBackingDefer(frame, 15, 2, false);
            window.setReleasedWhenClosed(false);
            window.setBackgroundColor($.NSColor.greenColor);
            window.makeKeyAndOrderFront(null);
            while (files.fileExistsAtPath(FOLDER + 'open') && Date.now() < end) {
                const soon = $.NSDate.dateWithTimeIntervalSinceNow(0.05);
                const event = app.nextEventMatchingMaskUntilDateInModeDequeue(
                    0xffffffff, soon, $.NSDefaultRunLoopMode, true);
                if (!event.isNil()) app.sendEvent(event);
                const shows = app.active && (window.occlusionState & 1 << 1);
                $(shows ? 'front' : '').writeToFileAtomicallyEncodingError(
                    FOLDER + 'state', true, 4, null);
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

    /// Waits until it says this: `front` while its window shows in front. A shell looks twenty times
    /// a second, so that the wait leaves the processor to the app.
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
        std::fs::remove_file(self.folder.path("open")).unwrap();
        let status = timeout(HANG, self.opened.wait()).await.expect("a hang").unwrap();
        assert!(status.success(), "{status:?}");
    }
}
