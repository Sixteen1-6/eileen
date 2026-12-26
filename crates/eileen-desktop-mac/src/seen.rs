//! The windows of the last list, which stay listed until they have closed.
//!
//! An app names no window that is on another desktop than the user, and nothing at all while it hangs.
//! One that is there and not listed would count as closed for good to whoever waits for that. So such a
//! window is asked itself.

use std::collections::BTreeMap;

use eileen_contracts::desktop::WindowInfo;

use crate::ffi::{SaidWindow, Silence};
use crate::listing::App;

/// The windows of the last list, each with its process and what was last said of it.
#[derive(Debug, Default)]
pub(crate) struct Seen(Vec<(u32, SaidWindow)>);

impl Seen {
    pub(crate) const fn new() -> Self {
        Self(Vec::new())
    }

    /// Whether an app had a window then.
    pub(crate) fn has_app(&self, app: u32) -> bool {
        self.0.iter().any(|(pid, _)| *pid == app)
    }

    /// Whether this window was there then.
    pub(crate) fn has_window(&self, number: u32) -> bool {
        self.0.iter().any(|(_, window)| window.number == number)
    }

    /// Adds to each app its windows that it does not name now. `ask` has a window of a process say what
    /// it is, and has nothing for one that has closed.
    pub(crate) fn complete(
        &self,
        apps: &mut BTreeMap<u32, App>,
        ask: impl Fn(u32, &SaidWindow) -> Result<Option<SaidWindow>, Silence>,
    ) {
        for (pid, last) in &self.0 {
            let Some(app) = apps.get_mut(pid).filter(|app| app.said(last.number).is_none()) else {
                continue;
            };
            let says = if app.says.is_some() { ask(*pid, last) } else { Err(Silence::Unasked) };
            // It is still there, but may have another title by now, or a page that is private.
            let silent = |_| {
                Some(SaidWindow { title: String::new(), identifier: String::new(), ..last.clone() })
            };
            app.unnamed.extend(says.unwrap_or_else(silent));
        }
    }

    /// Keeps the windows of a new list, and no others.
    pub(crate) fn keep(&mut self, listed: &[WindowInfo], apps: &BTreeMap<u32, App>) {
        let known = |window: &WindowInfo| {
            let said = apps.get(&window.pid)?.said(u32::try_from(window.hwnd).ok()?)?;
            Some((window.pid, said.clone()))
        };
        self.0 = listed.iter().filter_map(known).collect();
    }
}
