//! The tools that look inside a window: `desktop_tree` and `desktop_selection`.
//!
//! - **Only a window that may be read is asked.** Eileen's own, the Claude app's and private ones
//!   are not, nor is one that is hidden or on another desktop, which would look empty.
//! - **A read is kept for its caller.** A later call and an index mean that read, and its answers
//!   count as having seen what the first one did ([`crate::snapshots`]).
//! - **An app that hangs is left alone for a while** ([`crate::hangs`]), so that a caller who asks
//!   again and again does not wait each time.

use std::sync::Arc;

use eileen_contracts::core_io::Rung;
use eileen_contracts::desktop::WindowInfo;
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_contracts::tools::desktop::{DesktopSelection, DesktopTree};
use eileen_platform::{Deadline, ElementNode, ElementTree, PlatformError, TreeLimits};

use super::desk::{Gap, Inside, PATIENT, front};
use super::{Failure, Reply, Shared, lock, words};
use crate::categories::Category;
use crate::hangs::{App, Ended};
use crate::selection::{Focus, MAX_SELECTION_CHARS, selection};
use crate::snapshots::Read;
use crate::state::reference_to;
use crate::tree;

impl Shared {
    pub(super) fn tree(&self, caller: &CallOrigin, call: &DesktopTree) -> Result<Reply, Failure> {
        let (id, read) = if let Some(id) = call.snapshot_id {
            (id, lock(&self.snapshots).get(caller, call.hwnd, id).cloned()?)
        } else {
            let read = self.read(call.hwnd, tree::read_limits(call)?)?;
            (lock(&self.snapshots).keep(caller, call.hwnd, read.clone()), read)
        };
        let tree::Answer { text, output } = tree::answer(id, &read.tree, call)?;
        let is_page = read.source == ObservedSource::Web && holds_page(&read.tree);
        Reply::new(text, &output, (read.source, if is_page { Rung::Dom } else { Rung::Uia }))
    }

    /// What is in a window now.
    fn read(&self, hwnd: i64, limits: TreeLimits) -> Result<Read, Failure> {
        let window = self.desk.readable(hwnd)?;
        let mut tree = self.ask(&window, || self.automation.tree(hwnd, limits, Deadline::UIA))?;
        // A handle can name another window by now, and a window always holds itself.
        let is_its = |node: &ElementNode| node.info.window == reference_to(&window);
        if !tree.nodes.first().is_some_and(is_its) {
            return Err(Failure::Unsettled);
        }
        tree::cut(&mut tree);
        let category = self.category(&window, self.desk.app_id(&window).as_deref());
        let is_from_others = category.is_some_and(Category::sends_messages)
            || category == Some(Category::Browser) && holds_page(&tree);
        let source = if is_from_others { ObservedSource::Web } else { ObservedSource::Tree };
        Ok(Read::new(Arc::new(tree), source))
    }

    /// Asks the app of a window something, unless it did not answer a moment ago.
    fn ask<T>(
        &self,
        window: &WindowInfo,
        ask: impl FnOnce() -> Result<T, PlatformError>,
    ) -> Result<T, Failure> {
        // Which of an app's threads answers for a window is only known to the backend.
        let app = App { process: window.pid, thread: window.pid };
        lock(&self.hangs).admit(app, false, self.now())?;
        let answer = ask();
        let is_late = matches!(answer, Err(PlatformError::DeadlineExceeded { .. }));
        let ended = if is_late { Ended::GaveUp } else { Ended::Answered };
        lock(&self.hangs).ended(app, ended, self.now());
        Ok(answer?)
    }

    /// The marked text. Only the window in front has some that the user sees as marked.
    pub(super) fn selection(&self, args: DesktopSelection) -> Result<Reply, Failure> {
        let (windows, Inside { focus, marked }) = self.desk.settled(PATIENT)?;
        let front = front(&windows);
        if let Some(hwnd) = args.hwnd.filter(|hwnd| front.map(|front| front.hwnd) != Some(*hwnd)) {
            return Err(Failure::NotInFront(hwnd));
        }
        let marked = known(marked)?;
        let focus = Focus {
            selected: marked.as_ref().map(|marked| marked.text.get().as_str()),
            is_password: known(focus)?.is_some_and(|element| element.is_password),
            is_private: front.is_some_and(|front| front.is_private),
        };
        // The platform has no way yet to read the clipboard with the marks that keep it private.
        let output = selection(focus, args.allow_clipboard, || None, &self.redactor)?;
        let text = output.selection.as_ref();
        let text = text.map(|it| words::marked(it, output.partial, MAX_SELECTION_CHARS) + "\n");
        let seen = (ObservedSource::Selection, Rung::Uia);
        Reply::new(text.unwrap_or_default(), &output, seen)
    }
}

/// What was read, or nothing when nobody asked for it.
fn known<T: Default>(read: Result<T, Gap>) -> Result<T, Failure> {
    match read {
        Ok(read) => Ok(read),
        Err(Gap::Unasked) => Ok(T::default()),
        Err(Gap::Unsettled) => Err(Failure::Unsettled),
        Err(Gap::Platform(error)) => Err(error.into()),
    }
}

/// Whether a tree has the content of a page, and not only the bars around it.
fn holds_page(tree: &ElementTree) -> bool {
    tree.nodes.iter().any(|node| node.info.control_type == "Document")
}
