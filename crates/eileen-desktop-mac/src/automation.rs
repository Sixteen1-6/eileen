//! What is in a window, for `eileen-platform`'s `Automation`.

use std::sync::{Mutex, PoisonError};

use eileen_contracts::core_io::Verification;
use eileen_contracts::desktop::{Selector, WindowRef};
use eileen_platform::{
    Automation, Deadline, ElementCandidate, ElementHandle, ElementNode, ElementTree, PlatformError,
    TreeLimits,
};
use eileen_stdx::clock::system;

use crate::control::{GONE, Target};
use crate::ffi::Element;
use crate::grounding::not_yet;
use crate::kept::Kept;
use crate::patience::Patience;
use crate::reading::{Found, read};

/// What is in this Mac's windows: their buttons, fields, lists and texts, by what each app says of its
/// own.
///
/// It takes the permission for Accessibility. An app that hangs has no elements, but an error. What the
/// crate does not do yet has the answer `Unavailable`.
#[derive(Debug)]
pub struct MacAutomation {
    kept: Mutex<Kept<Element>>,
}

impl MacAutomation {
    /// The windows of the user that this process runs for.
    #[must_use]
    pub fn system() -> Self {
        Self { kept: Mutex::new(Kept::new()) }
    }
}

impl Automation for MacAutomation {
    fn tree(
        &self,
        hwnd: i64,
        limits: TreeLimits,
        deadline: Deadline,
    ) -> Result<ElementTree, PlatformError> {
        let patience = Patience::until(system(), deadline.budget()).briefly();
        let target = Target::find(("tree", "reading that window"), hwnd, &patience)?;
        let window = WindowRef { hwnd, pid: target.pid };
        let ask = |element: &Element, holder, inside| element.said(holder, inside, &patience);
        let read = target.answered(read(target.window.clone().into(), limits, ask))?;
        if read.found.is_empty() {
            return Err(GONE);
        }
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let node = |Found { element, parent, holder, said }| ElementNode {
            handle: ElementHandle { hwnd, runtime_id: vec![kept.number(&element)] },
            parent,
            info: said.info(holder, window),
        };
        let nodes = read.found.into_iter().map(node).collect();
        drop(kept);
        Ok(ElementTree { nodes, truncated: read.is_cut })
    }

    fn invoke(&self, _: &ElementHandle, _: Deadline) -> Result<Verification, PlatformError> {
        not_yet("pressing what is in a window")
    }

    fn set_value(
        &self,
        _: &ElementHandle,
        _: &str,
        _: Deadline,
    ) -> Result<Verification, PlatformError> {
        not_yet("filling in a field")
    }

    fn find(
        &self,
        _: i64,
        _: &Selector,
        _: Deadline,
    ) -> Result<Vec<ElementCandidate>, PlatformError> {
        not_yet("finding an element by its selector")
    }
}
