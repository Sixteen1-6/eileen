//! The conformance suite of `Apps` (BUILD.md section 3.4; docs/LINUX.md section 6): one case per
//! rule of the trait's docs, and of `PlatformError`'s docs where they say which error a case
//! expects, each named after its rule and citing its source, generic over the trait and run on an
//! [`AppsStage`], the place it runs in. It names no type of any one OS and takes and gives plain
//! data, so it moves to `eileen-platform` unchanged, for every implementation to run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks, or at a call to a
//! method that the stage says its implementation does not serve yet, when that call answers
//! `Unavailable`. It waits only for what it or its stage caused, with no timer of its own but the
//! deadline it gives `main_window`: a target that never reaches its app holds the case until the
//! test harness's timeout.

use std::time::Duration;

use eileen_contracts::desktop::WindowRef;
use eileen_platform::{AppEntry, Apps, Deadline, PlatformError};

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// Who takes what the desktop opens, as a stage reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handler<'a> {
    /// The default browser, which takes web addresses.
    Browser,
    /// The app registered for the scheme of [`AppsStage::handled_uri`]'s URIs.
    Scheme,
    /// The default app of the files [`AppsStage::file`] makes.
    DefaultApp,
    /// The installed app with this id, which takes a path opened with it.
    App(&'a str),
}

/// Where a case runs: the implementation, and the desktop around it, whose apps the stage installs
/// and removes as their user would, and whose handlers report what they receive.
pub trait AppsStage {
    /// The implementation under test.
    type Apps: Apps;

    /// The implementation.
    fn apps(&self) -> &Self::Apps;

    /// Installs an app called `name`, which the menu shows, `launch` can start and a path can be
    /// opened with; answers its id, as the OS names it.
    fn install(&mut self, name: &str) -> Result<String, Lacks>;

    /// Removes the app `id`, as its uninstaller does, with any instance of it that runs.
    fn uninstall(&mut self, id: &str) -> Result<(), Lacks>;

    /// How many times the app `id` has been asked to start.
    fn starts(&mut self, id: &str) -> Result<usize, Lacks>;

    /// The process the app `id` runs in, once started. A stage whose app runs in the caller's own
    /// process lacks this: no pid could tell an answer naming the app from one naming the caller.
    fn process(&mut self, id: &str) -> Result<u32, Lacks>;

    /// The app `id`, running in process `pid`, shows its main window; answers it.
    fn shows_window(&mut self, id: &str, pid: u32) -> Result<WindowRef, Lacks>;

    /// Every target `handler` has received, in order: a web address or URI as given, a file as
    /// its path. A stage whose handler reports in its own time waits until it has `expected`. A
    /// stage that cannot report what the handler received ends the case before anything is
    /// opened, so a real app is never handed what the stage cannot see it take.
    fn received(&mut self, handler: Handler<'_>, expected: usize) -> Result<Vec<String>, Lacks>;

    /// A URI of a scheme whose handler, [`Handler::Scheme`], the stage registered.
    fn handled_uri(&mut self) -> Result<String, Lacks>;

    /// A file the stage made, for an app to open; answers its path.
    fn file(&mut self) -> Result<String, Lacks>;

    /// A path that names no file.
    fn missing_file(&mut self) -> String;

    /// Why the implementation does not serve `method`, named as the trait names it, yet: it then
    /// answers `Unavailable`, and a case that calls it is unchecked from there. `None` when it
    /// serves it.
    fn unserved(&self, method: &str) -> Option<Lacks>;
}

/// The name of the app a case installs.
const NAME: &str = "Conformance Notes";

/// A web address on the domain kept for examples (RFC 2606), with a query, as a link carries one.
const URL: &str = "https://example.com/eileen/conformance?step=1";

/// How long `main_window` waits for a window: short, since one step expects none to appear.
const WINDOW_WAIT: Deadline = Deadline::after(Duration::from_millis(250));

/// `index`: "Every app the Start menu knows." An app installed for the menu is listed, with its
/// id and its name.
pub fn index_lists_every_app_the_menu_knows<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let id = stage.install(NAME)?;
        let listed = stage.apps().index().map_err(failed("index"))?;
        check(listed.iter().any(|app| app.id == id && app.name == NAME), || {
            format!("{id} ({NAME}) is not among the apps listed: {listed:?}")
        })
    })
}

/// `index`, the other way round: an app its user has uninstalled, which the menu no longer knows,
/// is not listed.
pub fn index_leaves_out_an_uninstalled_app<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let id = stage.install(NAME)?;
        indexed(stage, &id)?;
        stage.uninstall(&id)?;
        let listed = stage.apps().index().map_err(failed("index"))?;
        check(listed.iter().all(|app| app.id != id), || {
            format!("{id} is listed after it was uninstalled: {listed:?}")
        })
    })
}

/// `launch`: "Starts `app` through the shell; returns its process id." The app is asked to start
/// once, and the id answered is that of the process it runs in.
pub fn launch_starts_the_app_and_answers_its_process_id<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let id = stage.install(NAME)?;
        let app = indexed(stage, &id)?;
        let before = stage.starts(&id)?;
        let pid = stage.apps().launch(&app).map_err(failed("launch"))?;
        let starts = stage.starts(&id)?.saturating_sub(before);
        check(starts == 1, || format!("one launch asked the app to start {starts} times"))?;
        let process = stage.process(&id)?;
        check(pid == process, || format!("launch answered {pid}, and the app runs in {process}"))
    })
}

/// `launch` of an app uninstalled since the index listed it fails as `PlatformError::NotFound`:
/// that variant's doc is "the window, element, app or file is gone or never existed", and
/// `Apps::launch`'s own doc says nothing of it (finding CS5 in docs/wp/WP10-linux.md).
pub fn launch_of_an_uninstalled_app_is_not_found<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let id = stage.install(NAME)?;
        let app = indexed(stage, &id)?;
        stage.uninstall(&id)?;
        let answer = stage.apps().launch(&app);
        check(matches!(answer, Err(PlatformError::NotFound { .. })), || {
            format!("a launch of an uninstalled app answered {answer:?}")
        })
    })
}

/// `main_window`: "The main window of `pid`, waiting up to `deadline` for it to appear." A
/// launched app without a window has none by the deadline, and once it shows one, that is its main
/// window.
pub fn main_window_finds_the_window_once_the_app_shows_it<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let id = stage.install(NAME)?;
        let app = indexed(stage, &id)?;
        let pid = stage.apps().launch(&app).map_err(failed("launch"))?;
        let unserved = stage.unserved("main_window");
        let early = served(stage.apps().main_window(pid, WINDOW_WAIT), "main_window", unserved)?;
        check(early.is_none(), || format!("found {early:?} before the app showed a window"))?;
        let window = stage.shows_window(&id, pid)?;
        let found = stage.apps().main_window(pid, WINDOW_WAIT).map_err(failed("main_window"))?;
        check(found == Some(window), || format!("found {found:?}, not the app's {window:?}"))
    })
}

/// `open_url`: "Opens a web address in the default browser." The browser takes the address as
/// given.
pub fn open_url_opens_the_address_in_the_default_browser<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let before = stage.received(Handler::Browser, 0)?.len();
        stage.apps().open_url(URL).map_err(failed("open_url"))?;
        took(stage, Handler::Browser, before, URL)
    })
}

/// `open_uri`: "Opens a URI (a settings page, a deep link) with its registered handler." The app
/// registered for its scheme takes the URI as given.
pub fn open_uri_opens_the_uri_with_its_registered_handler<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let uri = stage.handled_uri()?;
        let before = stage.received(Handler::Scheme, 0)?.len();
        stage.apps().open_uri(&uri).map_err(failed("open_uri"))?;
        took(stage, Handler::Scheme, before, &uri)
    })
}

/// `open_path`: "Opens a file or folder, with `with_app` when given." Without an app, the file's
/// default app takes it.
pub fn open_path_opens_the_file_with_its_default_app<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let before = stage.received(Handler::DefaultApp, 0)?.len();
        let path = stage.file()?;
        stage.apps().open_path(&path, None).map_err(failed("open_path"))?;
        took(stage, Handler::DefaultApp, before, &path)
    })
}

/// `open_path` with an app: the app given takes the file.
pub fn open_path_with_an_app_opens_the_file_in_that_app<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let id = stage.install(NAME)?;
        let app = indexed(stage, &id)?;
        let before = stage.received(Handler::App(&id), 0)?.len();
        let path = stage.file()?;
        stage.apps().open_path(&path, Some(&app)).map_err(failed("open_path"))?;
        took(stage, Handler::App(&id), before, &path)
    })
}

/// `open_path` of a path that names no file fails as `PlatformError::NotFound`, whose doc is "the
/// window, element, app or file is gone or never existed" (finding CS5).
pub fn open_path_of_a_file_that_is_gone_is_not_found<S: AppsStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let path = stage.missing_file();
        let answer = stage.apps().open_path(&path, None);
        check(matches!(answer, Err(PlatformError::NotFound { .. })), || {
            format!("opening a path that names no file answered {answer:?}")
        })
    })
}

/// The entry `index` lists with the id `id`.
fn indexed<S: AppsStage>(stage: &S, id: &str) -> Result<AppEntry, Verdict> {
    let listed = stage.apps().index().map_err(failed("index"))?;
    let found = listed.iter().find(|app| app.id == id).cloned();
    found.ok_or_else(|| Verdict::Broken(format!("{id} is not among the apps listed: {listed:?}")))
}

/// A step that holds when `handler` has taken `target`, and nothing else, since it had taken
/// `before` targets.
fn took<S: AppsStage>(
    stage: &mut S,
    handler: Handler<'_>,
    before: usize,
    target: &str,
) -> Result<(), Verdict> {
    let received = stage.received(handler, before.saturating_add(1))?;
    let since = received.get(before..).unwrap_or_default();
    check(since == [target], || format!("{handler:?} took {since:?}, not {target:?}"))
}

/// What a call's answer means where the implementation may not serve the method yet: when the
/// stage says so (`unserved`) and the answer is `Unavailable`, the case is unchecked from there,
/// naming why; any other error breaks the rule.
fn served<T>(
    answer: Result<T, PlatformError>,
    call: &'static str,
    unserved: Option<Lacks>,
) -> Result<T, Verdict> {
    answer.map_err(|error| match (unserved, &error) {
        (Some(lacks), PlatformError::Unavailable { .. }) => lacks.into(),
        _ => failed(call)(error),
    })
}
