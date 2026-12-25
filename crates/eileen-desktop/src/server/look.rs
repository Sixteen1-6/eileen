//! The tools that only look: `desktop_state` and `desktop_windows`.

use eileen_contracts::desktop::DesktopDelta;
use eileen_contracts::tools::brain::DesktopStateArgs;
use eileen_contracts::tools::desktop::{DesktopWindows, StateOutput, WindowsOutput};

use super::desk::Listing;
use super::{Failure, Reply, Shared, words};
use crate::state::{Field, MAX_WINDOWS};

impl Shared {
    /// The whole state. `since_seq` is for the changes alone, which nobody counts yet, so it gets
    /// the whole state too, as a number that is not known any more does.
    pub(super) fn state(&self, args: DesktopStateArgs) -> Result<Reply, Failure> {
        let look = self.desk.look(self.clock.wall())?;
        let text = words::state(&look, args.detail);
        let mut state = look.state;
        if state.windows.len() > MAX_WINDOWS {
            state.windows.truncate(MAX_WINDOWS);
            state.degraded.push(Field::Windows.name().to_owned());
        }
        let shows_text = state.focused_element.is_some() || state.selection.is_some();
        let seen = self.seen(&state.windows, shows_text);
        let delta = DesktopDelta { seq: 0, changes: Vec::new() };
        Reply::new(text, &StateOutput { state: Some(state), delta }, seen)
    }

    pub(super) fn windows(&self, args: DesktopWindows) -> Result<Reply, Failure> {
        let Listing { mut windows, monitors } = self.desk.list()?;
        windows.retain(|window| !window.is_eileen);
        let all = windows.len();
        windows.retain(|window| args.include_minimized || !window.is_minimized);
        let text = words::windows(&windows, all - windows.len(), monitors.is_ok());
        windows.truncate(MAX_WINDOWS);
        let seen = self.seen(&windows, false);
        Reply::new(text, &WindowsOutput { windows }, seen)
    }
}
