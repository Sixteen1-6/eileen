//! What looks inside a window: `desktop_tree` and `desktop_selection`, and the reads of a wait.
//!
//! - **Only a window that may be read is asked.** Eileen's own, the Claude app's and private ones
//!   are not, nor is one that is hidden or on another desktop, which would look empty. What came of
//!   a read counts only when all of that still holds after it: a browser names a window as a private
//!   one a moment after it opened.
//! - **A read is kept for its caller.** A later call and an index mean that read, and its answers
//!   count as having seen what the first one did ([`crate::snapshots`]).
//! - **A browser's window has a page.** Its app can take a while to say what is on that, and the
//!   bars around it look like a whole window. So a read without a page counts as one that was cut
//!   short, and the answer says why.

use std::sync::Arc;

use eileen_contracts::core_io::Rung;
use eileen_contracts::desktop::WindowInfo;
use eileen_contracts::ids::MonoTime;
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_contracts::tools::desktop::{DesktopSelection, DesktopTree};
use eileen_platform::{Deadline, ElementNode, ElementTree, TreeLimits};

use super::desk::{Gap, Inside, PATIENT, front};
use super::{Failure, Reply, Seen, Shared, lock, words};
use crate::categories::{Category, WindowFacts};
use crate::selection::{Focus, selection};
use crate::snapshots::Read;
use crate::state::reference_to;
use crate::tree;

impl Shared {
    pub(super) fn tree(&self, caller: &CallOrigin, call: &DesktopTree) -> Result<Reply, Failure> {
        let (id, read) = if let Some(id) = call.snapshot_id {
            (id, lock(&self.snapshots).get(caller, call.hwnd, id).cloned()?)
        } else {
            let (limits, at) = (tree::read_limits(call)?, self.now());
            let (window, tree) = self.read(call.hwnd, limits, Deadline::UIA)?;
            let read = self.to_keep(&window, tree, at);
            (lock(&self.snapshots).keep(caller, call.hwnd, read.clone()), read)
        };
        let note = if read.lacks_page { words::NO_PAGE } else { "" };
        let tree::Answer { text, output } = tree::answer(id, &read.tree, call, note)?;
        Reply::new(text, &output, seen_in(&read))
    }

    /// What is in a window now, with the window. Its texts are whole. Its app has `patience` for that.
    pub(super) fn read(
        &self,
        hwnd: i64,
        limits: TreeLimits,
        patience: Deadline,
    ) -> Result<(WindowInfo, ElementTree), Failure> {
        let named = reference_to(&self.desk.readable(hwnd)?);
        let ask = |patience| self.automation.tree(hwnd, limits, patience);
        let mut tree = self.desk.ask(named, patience, ask)?;
        let window = self.desk.readable(hwnd)?;
        // A handle can name another window by now, and a window always holds itself.
        let is_its = |node: &ElementNode| node.info.window == named;
        if reference_to(&window) != named || !tree.nodes.first().is_some_and(is_its) {
            return Err(Failure::Unsettled);
        }
        tree.truncated |= self.lacks_page(&window, &tree);
        Ok((window, tree))
    }

    /// Whether a window is a browser's, and a read of it has nothing of the page there.
    fn lacks_page(&self, window: &WindowInfo, tree: &ElementTree) -> bool {
        let app = self.desk.app_id(window);
        self.categories.is_browser(&WindowFacts::of(window, app.as_deref())) && !shows_page(tree)
    }

    /// What is kept of a read that began `at` a time, with what it counts as having seen.
    pub(super) fn to_keep(&self, window: &WindowInfo, mut tree: ElementTree, at: MonoTime) -> Read {
        tree::cut(&mut tree);
        let category = self.category(window, self.desk.app_id(window).as_deref());
        let is_from_others = category.is_some_and(Category::sends_messages)
            || category == Some(Category::Browser) && holds_page(&tree);
        let source = if is_from_others { ObservedSource::Web } else { ObservedSource::Tree };
        let lacks_page = self.lacks_page(window, &tree);
        Read { lacks_page, ..Read::new(Arc::new(tree), source, at) }
    }

    /// The marked text. Only the window in front has some that the user sees as marked.
    pub(super) fn selection(&self, args: DesktopSelection) -> Result<Reply, Failure> {
        if args.hwnd.is_some() {
            check_front(args.hwnd, &self.desk.windows()?)?;
        }
        let (windows, Inside { focus, marked }) = self.desk.settled(PATIENT)?;
        check_front(args.hwnd, &windows)?;
        let front = front(&windows);
        let marked = known(marked)?;
        let focus = Focus {
            selected: marked.as_ref().map(|marked| marked.text.get().as_str()),
            is_password: known(focus)?.is_some_and(|element| element.is_password),
            refusal: front.and_then(|front| self.desk.protects(front)),
        };
        // The platform has no way yet to read the clipboard with the marks that keep it private.
        let output = selection(focus, args.allow_clipboard, || None, &self.redactor)?;
        let text = words::selection(front, &output);
        Reply::new(text, &output, (Some(ObservedSource::Selection), Rung::Uia))
    }
}

/// That the window which a call names, if it names one, is in front.
fn check_front(named: Option<i64>, windows: &[WindowInfo]) -> Result<(), Failure> {
    let front = front(windows).map(|front| front.hwnd);
    let other = named.filter(|named| front != Some(*named));
    other.map_or(Ok(()), |other| Err(Failure::NotInFront(other)))
}

/// What was read, or nothing when nobody asked for it.
fn known<T: Default>(read: Result<T, Gap>) -> Result<T, Failure> {
    match read {
        Ok(read) => Ok(read),
        Err(Gap::Unasked) => Ok(T::default()),
        Err(Gap::Unsettled) => Err(Failure::Unsettled),
        Err(Gap::Elsewhere) => Err(Failure::Elsewhere),
        Err(Gap::Failed(failure)) => Err(failure),
    }
}

/// What an answer from a read counts as having seen.
pub(super) fn seen_in(read: &Read) -> Seen {
    let is_page = read.source == ObservedSource::Web && holds_page(&read.tree);
    (Some(read.source), if is_page { Rung::Dom } else { Rung::Uia })
}

/// Whether a tree has a page, and not only the bars around it.
fn holds_page(tree: &ElementTree) -> bool {
    tree.nodes.iter().any(is_page)
}

/// Whether it has something that is on a page.
fn shows_page(tree: &ElementTree) -> bool {
    let holders = tree.nodes.iter().filter_map(|node| node.parent);
    let mut holders = holders.filter_map(|at| tree.nodes.get(usize::try_from(at).ok()?));
    holders.any(is_page)
}

fn is_page(node: &ElementNode) -> bool {
    node.info.control_type == "Document"
}
