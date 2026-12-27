//! What the desktop server asks of a computer beside `Grounding` and `Input`, and [`LinuxDesktop`]
//! does not do, so that the server has something to ask. Every refusal comes before anything is
//! changed: `Refused` where the desktop does not allow it, with the reason in words for the user,
//! and `Unavailable` where nothing of it is built.

use eileen_contracts::core_io::Verification;
use eileen_contracts::desktop::{Rect, Selector};
use eileen_platform::{
    Automation, Deadline, ElementCandidate, ElementHandle, ElementTree, PlatformError,
    SystemVolume, TreeLimits, VolumeState, WindowControl, WindowPlacement,
};

use crate::LinuxDesktop;

/// Why a window stays where it is.
const PLACE: PlatformError = PlatformError::Refused {
    what: "moving a window",
    reason: "GNOME lets no program move or resize another app's window",
};
/// Why it stays as it is. Some apps would minimize or maximize a window of theirs, but nothing says
/// afterwards whether they did.
const STATE: PlatformError = PlatformError::Refused {
    what: "minimizing or maximizing a window",
    reason: "GNOME tells no program how another app's window stands",
};

impl Automation for LinuxDesktop {
    /// Not built yet.
    fn tree(
        &self,
        _hwnd: i64,
        _limits: TreeLimits,
        _deadline: Deadline,
    ) -> Result<ElementTree, PlatformError> {
        Err(PlatformError::Unavailable { what: "what is in a window" })
    }

    /// Not built yet.
    fn invoke(
        &self,
        _element: &ElementHandle,
        _deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        Err(PlatformError::Unavailable { what: "pressing a control" })
    }

    /// The desktop server has no tool that sets a field, on any system.
    fn set_value(
        &self,
        _element: &ElementHandle,
        _value: &str,
        _deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        Err(PlatformError::Unavailable { what: "setting a control's value" })
    }

    /// The desktop server searches the tree for itself.
    fn find(
        &self,
        _hwnd: i64,
        _selector: &Selector,
        _deadline: Deadline,
    ) -> Result<Vec<ElementCandidate>, PlatformError> {
        Err(PlatformError::Unavailable { what: "searching a window for a control" })
    }
}

impl WindowControl for LinuxDesktop {
    /// The server asks this before it moves, minimizes, maximizes or restores a window, so this
    /// reason is the one that the user hears for all of these.
    fn placement(&self, _hwnd: i64, _deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        Err(PlatformError::Refused {
            what: "reading a window's place",
            reason: "GNOME tells no program where another app's window is, and lets none move it",
        })
    }

    fn focus(&self, _hwnd: i64, _deadline: Deadline) -> Result<bool, PlatformError> {
        Err(PlatformError::Refused {
            what: "bringing a window to the front",
            reason: "GNOME lets no program raise another app's window",
        })
    }

    fn minimize(&self, _hwnd: i64, _deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        Err(STATE)
    }

    fn maximize(&self, _hwnd: i64, _deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        Err(STATE)
    }

    fn restore(&self, _hwnd: i64, _deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        Err(STATE)
    }

    fn place(
        &self,
        _hwnd: i64,
        _frame: Rect,
        _deadline: Deadline,
    ) -> Result<WindowPlacement, PlatformError> {
        Err(PLACE)
    }

    /// Not built yet.
    fn close(&self, _hwnd: i64, _deadline: Deadline) -> Result<bool, PlatformError> {
        Err(PlatformError::Unavailable { what: "closing a window" })
    }
}

/// The audio server has the volume, and Eileen's client of it, `eileen-audioserver-linux`, neither
/// asks for it nor sets it.
impl SystemVolume for LinuxDesktop {
    fn get(&self) -> Result<VolumeState, PlatformError> {
        Err(PlatformError::Unavailable { what: "the volume" })
    }

    fn set(&self, _state: &VolumeState) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable { what: "the volume" })
    }
}
