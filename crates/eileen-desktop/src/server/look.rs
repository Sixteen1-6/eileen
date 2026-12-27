//! The tools that say what is on the desktop: `desktop_state` and `desktop_windows`.

use eileen_contracts::desktop::{DesktopDelta, PresentationState, WindowInfo};
use eileen_contracts::tools::brain::DesktopStateArgs;
use eileen_contracts::tools::desktop::{DesktopWindows, StateOutput, WindowsOutput};

use super::desk::Listing;
use super::{Failure, Reply, Shared, words};
use crate::show::presents;
use crate::state::{Field, MAX_WINDOWS};

impl Shared {
    /// The whole state with its number, or that nothing has changed since the caller had that
    /// number. Nobody keeps the changes one by one: after a change it is the whole state again.
    pub(super) fn state(&self, args: DesktopStateArgs) -> Result<Reply, Failure> {
        let mut look = self.desk.look(self.clock.wall())?;
        look.state.presentation = self.or_recording(look.state.presentation, &look.state.windows);
        let seq = self.desk.number(&look);
        let shows_text = look.state.focused_element.is_some() || look.state.selection.is_some();
        let seen = self.seen(&look.state.windows, shows_text);
        let delta = DesktopDelta { seq, changes: Vec::new() };
        if args.since_seq == Some(seq) {
            let text = format!("seq {seq}\nNothing has changed since then.\n");
            return Reply::new(text, &StateOutput { state: None, delta }, seen);
        }
        let text = words::state(seq, &look, args.detail);
        let mut state = look.state;
        if state.windows.len() > MAX_WINDOWS {
            state.windows.truncate(MAX_WINDOWS);
            state.degraded.push(Field::Windows.name().to_owned());
        }
        Reply::new(text, &StateOutput { state: Some(state), delta }, seen)
    }

    /// What the system says of a presentation, or that the user records. No system says that itself,
    /// so an app for it counts while it has a window. One in the tray may wait there all day.
    pub(super) fn or_recording(
        &self,
        state: PresentationState,
        windows: &[WindowInfo],
    ) -> PresentationState {
        let records = |window: &WindowInfo| self.categories.is_recorder(&window.process);
        let is_recording = !presents(state) && windows.iter().any(records);
        if is_recording { PresentationState::Recording } else { state }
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
