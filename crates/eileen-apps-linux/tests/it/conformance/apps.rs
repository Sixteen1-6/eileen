//! The `Apps` conformance suite on `eileen-platform`'s `FakeApps`. The fake keeps an index a test
//! sets, records each launch and each target opened, and gives a process's main window once a test
//! sets it; it starts no process, checks no path and records no app a path opened with, so the
//! cases that need those are unchecked or broken here, each a finding for WP0 (CS5).

use eileen_contracts::desktop::WindowRef;
use eileen_platform::{AppEntry, AppKind, FakeApps};

use super::apps_suite::{self as suite, AppsStage, Handler};
use super::verdict::{Lacks, Verdict};

/// What the fake lacks, as the cases' verdicts name it.
const NO_PROCESS: &str =
    "the process a launched app runs in: FakeApps starts none, and answers 1000 and up (CS5)";
const NO_APP_RECORD: &str = "the app a path was opened with: FakeApps records the path alone (CS5)";

/// `FakeApps`, with the apps installed on it.
#[derive(Debug, Default)]
struct OnTheFake {
    apps: FakeApps,
    installed: Vec<AppEntry>,
}

impl AppsStage for OnTheFake {
    type Apps = FakeApps;

    fn apps(&self) -> &FakeApps {
        &self.apps
    }

    fn install(&mut self, name: &str) -> Result<String, Lacks> {
        let id = format!("org.eileen.Fake{}", self.installed.len());
        let kind = AppKind::Desktop;
        self.installed.push(AppEntry { id: id.clone(), name: name.to_owned(), kind, path: None });
        self.apps.set_index(self.installed.clone());
        Ok(id)
    }

    fn uninstall(&mut self, id: &str) -> Result<(), Lacks> {
        self.installed.retain(|app| app.id != id);
        self.apps.set_index(self.installed.clone());
        Ok(())
    }

    fn starts(&mut self, id: &str) -> Result<usize, Lacks> {
        Ok(self.apps.launched().iter().filter(|launched| *launched == id).count())
    }

    fn process(&mut self, _id: &str) -> Result<u32, Lacks> {
        Err(Lacks(NO_PROCESS))
    }

    fn shows_window(&mut self, _id: &str, pid: u32) -> Result<WindowRef, Lacks> {
        let window = WindowRef { hwnd: 0x0004_2a10, pid };
        self.apps.set_window(pid, window);
        Ok(window)
    }

    fn received(&mut self, handler: Handler<'_>, _expected: usize) -> Result<Vec<String>, Lacks> {
        // The fake records every web address, URI and path in one list, whoever would take it.
        match handler {
            Handler::Browser | Handler::Scheme | Handler::DefaultApp => Ok(self.apps.opened()),
            Handler::App(_) => Err(Lacks(NO_APP_RECORD)),
        }
    }

    fn handled_uri(&mut self) -> Result<String, Lacks> {
        Ok("eileen-conformance:item/1".to_owned())
    }

    fn file(&mut self) -> Result<String, Lacks> {
        Ok("/home/sam/Documents/report.odt".to_owned())
    }

    fn missing_file(&mut self) -> String {
        "/home/sam/Documents/gone.odt".to_owned()
    }

    fn unserved(&self, _method: &str) -> Option<Lacks> {
        None
    }
}

#[test]
fn index_lists_every_app_the_menu_knows() {
    let verdict = suite::index_lists_every_app_the_menu_knows(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake lists what it was set");
}

#[test]
fn index_leaves_out_an_uninstalled_app() {
    let verdict = suite::index_leaves_out_an_uninstalled_app(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake lists what it was set last");
}

#[test]
fn launch_starts_the_app_and_answers_its_process_id() {
    let verdict =
        suite::launch_starts_the_app_and_answers_its_process_id(&mut OnTheFake::default());
    // FIXME(CS5): FakeApps records the launch, so the case gets as far as the app's process,
    // which the fake has none of.
    assert_eq!(verdict, Verdict::Unchecked(NO_PROCESS), "launched once, then no process");
}

#[test]
fn launch_of_an_uninstalled_app_is_not_found() {
    let verdict = suite::launch_of_an_uninstalled_app_is_not_found(&mut OnTheFake::default());
    // FIXME(CS5): FakeApps launches an entry its index no longer lists and answers a process id.
    // The rule is `PlatformError::NotFound`'s doc, which `Apps::launch`'s doc does not repeat yet
    // (docs/wp/WP10-linux.md, Findings for other packages).
    assert!(
        matches!(verdict, Verdict::Broken(_)),
        "the fake breaks this rule until WP0 changes it: {verdict:?}"
    );
}

#[test]
fn main_window_finds_the_window_once_the_app_shows_it() {
    let verdict =
        suite::main_window_finds_the_window_once_the_app_shows_it(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "none until the window is set, then that one");
}

#[test]
fn open_url_opens_the_address_in_the_default_browser() {
    let verdict =
        suite::open_url_opens_the_address_in_the_default_browser(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake records the address");
}

#[test]
fn open_uri_opens_the_uri_with_its_registered_handler() {
    let verdict =
        suite::open_uri_opens_the_uri_with_its_registered_handler(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake records the URI");
}

#[test]
fn open_path_opens_the_file_with_its_default_app() {
    let verdict = suite::open_path_opens_the_file_with_its_default_app(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake records the path");
}

#[test]
fn open_path_with_an_app_opens_the_file_in_that_app() {
    let verdict =
        suite::open_path_with_an_app_opens_the_file_in_that_app(&mut OnTheFake::default());
    // FIXME(CS5): the fake records the path and drops the app, so no stage can see which app
    // took it.
    assert_eq!(verdict, Verdict::Unchecked(NO_APP_RECORD), "the fake keeps no app per path");
}

#[test]
fn open_path_of_a_file_that_is_gone_is_not_found() {
    let verdict = suite::open_path_of_a_file_that_is_gone_is_not_found(&mut OnTheFake::default());
    // FIXME(CS5): FakeApps records any path and answers Ok, where nothing was there to open. The
    // rule is `PlatformError::NotFound`'s doc (docs/wp/WP10-linux.md, Findings for other
    // packages).
    assert!(
        matches!(verdict, Verdict::Broken(_)),
        "the fake breaks this rule until WP0 changes it: {verdict:?}"
    );
}
