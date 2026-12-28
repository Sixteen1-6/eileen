//! The checks just before each input event (BUILD.md section 2.6, "Safety rules in the server").
//!
//! A call is judged when it arrives ([`crate::tiers`]), and then it can wait for minutes: for a
//! yes, for the input lock, for the visible intent to be seen ([`crate::intent`]). The desktop
//! does not. So the backend reads it again right before each event, a second click of two
//! included, and [`Guard::check`] says whether that event may still be sent. It only refuses. What
//! could not be read counts against the event.
//!
//! # What an event needs
//!
//! - **Its window.** It is still the one the call names, by handle and process, because Windows
//!   gives the handle of a closed window to a new one. A call for a point needs the frame that the
//!   window had when the point was chosen too: where the window has moved since, or has another
//!   size, the point is on something else. A point in a window that nobody looked at is a guess.
//! - **A window that takes input.** Eileen's own windows, the Claude app's, those the user keeps
//!   private and those in which the system asks for their finger or password take none. They are
//!   known by their process and never by their title, because a page or a document can be called
//!   anything. The one exception is the core's own stop of an outside agent (section 2.19,
//!   [`Delivery::Stop`]), which may press the agent's Stop button wherever the agent runs, save in
//!   Eileen and in those of the system.
//! - **Nothing over the point.** The window that Windows finds there is the call's own or one that
//!   belongs to it: a menu, a drop-down list, a dialog. The same process is not enough. The taskbar
//!   and the desktop are Explorer's, like its folders, packaged apps can share a frame host, and
//!   all windows of a browser share a process. So nothing a worker does can click Eileen's Allow
//!   button.
//! - **The foreground**, for keys, clicks, drags and the wheel. They go to whatever is in front.
//!   For the mouse that may also be the window under the point, such as a dialog that the click
//!   before has opened. Keys meant for a window do not go to its dialog.
//! - **No more risk than was allowed.** The caller judges the tier again with what has the focus,
//!   or is under the point, right now. When it is above the tier the call was let through with, the
//!   event is not sent: the focus may have come to a password field, or to a chat where Enter sends.

use eileen_contracts::desktop::{Rect, WindowInfo, WindowRef};
use eileen_contracts::jobs::Tier;

use crate::categories::process_key;
use crate::state::reference_to;

/// The process of the Claude app.
const CLAUDE: &str = "claude";

/// The system's own processes that ask for the user's finger or password, whichever program needs
/// it. On Windows for a program that wants more rights, for an account and to unlock the screen. On
/// macOS for an administrator or a keychain, for Touch ID and to unlock the screen.
const ASK_FOR_THE_PERSON: [&str; 6] =
    ["consent", "credentialuibroker", "logonui", "securityagent", "coreautha", "loginwindow"];

/// The same on Linux: polkit's agents, the prompts for the passphrase of a key or a keyring, for
/// another account or for a server, and KDE's wallet and lock screen.
///
/// KDE's polkit agent and lock screen hide their executable, and then Linux gives only the first 15
/// bytes of their name. So these two are here in both forms.
///
/// GNOME's own questions are a part of `gnome-shell`, which must not be here. Its one window is there
/// for as long as the session is, and nothing is pressed while a window of one of these shows. It is
/// for the platform to list that window only while the shell has the keyboard.
const ASK_FOR_THE_PERSON_ON_LINUX: [&str; 36] = [
    "budgie-polkit-dialog",
    "cvsaskpass",
    "enlightenment_askpass",
    "gcr-prompter",
    "gnome-flashback-polkit",
    "gnome-ssh-askpass",
    "hyprpolkitagent",
    "kdesu",
    "kdesvnaskpass",
    "kscreenlocker_g",
    "kscreenlocker_greet",
    "ksecretd",
    "ksecretprompter",
    "ksshaskpass",
    "kwalletd6",
    "lxpolkit",
    "lxqt-openssh-askpass",
    "lxqt-policykit-agent",
    "lxqt-sudo",
    "pinentry-efl",
    "pinentry-fltk",
    "pinentry-gtk-2",
    "pinentry-qt",
    "pinentry-qt4",
    "pinentry-qt5",
    "pinentry-tqt",
    "pinentry-x2go",
    "polkit-gnome-authentication-agent-1",
    "polkit-kde-auth",
    "polkit-kde-authentication-agent-1",
    "polkit-mate-authentication-agent-1",
    "polkit-ukui-authentication-agent-1",
    "qtc-askpass",
    "ssh-askpass",
    "ssh-askpass-fullscreen",
    "xfce-polkit",
];

/// Whether the system asks for the user's finger or password in the windows of a process.
fn asks_for_the_person(process: &str) -> bool {
    ASK_FOR_THE_PERSON.contains(&process) || ASK_FOR_THE_PERSON_ON_LINUX.contains(&process)
}

/// How an event reaches its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery<'a> {
    /// Through UI Automation, wherever the window is.
    Background,
    /// As keys, to what has the focus.
    Keys,
    /// With the mouse, at these points: for each, the window found under it, or `None` when it
    /// could not be read. A drag has two.
    AtPoints(&'a [Option<PointWindow<'a>>]),
    /// The core's own stop of an outside agent, through UI Automation, in a window of the program
    /// that started the agent's shim (section 2.19). The core checks that it is one.
    Stop,
}

/// The top-level window under a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointWindow<'a> {
    /// The window (`WindowFromPoint`, then `GetAncestor` with `GA_ROOT`).
    pub window: &'a WindowInfo,
    /// The windows it belongs to, nearest first: its owner (`GW_OWNER`), the owner of that, and so
    /// on. `GA_ROOTOWNER` alone would leave out a dialog, whose own lists belong to it, and it to
    /// the app's window. Windows gives an open menu (class `#32768`) no owner, so a menu's is the
    /// window that opened it (`hwndMenuOwner` of `GetGUIThreadInfo` for the menu's thread, then
    /// `GA_ROOT`).
    pub owners: &'a [i64],
}

/// An input event about to be sent, with the desktop as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event<'a> {
    /// The window the call names.
    pub named: WindowRef,
    /// The frame it had when the call's points were chosen: that of the screenshot or the outline
    /// that the caller read last. `None` for a call without points, and when the caller read none.
    pub frame: Option<Rect>,
    /// What its handle names now, or `None` for nothing.
    pub window: Option<&'a WindowInfo>,
    /// The way the event goes.
    pub delivery: Delivery<'a>,
    /// The window in front.
    pub front: Option<WindowRef>,
    /// The tier the call was let through with.
    pub allowed: Tier,
    /// Its tier as judged now.
    pub tier: Tier,
}

/// Why an event is not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The window is gone, and its handle may name another one now.
    #[error("that window has closed: list the windows again")]
    Closed,
    /// Its process could not be read.
    #[error("nothing says which app that window belongs to, so Eileen leaves it alone")]
    UnknownApp,
    /// It is one of Eileen's own.
    #[error("that window is Eileen's own, which these tools leave alone")]
    EileensWindow,
    /// It is the Claude app's.
    #[error("that window is the Claude app's, which these tools leave alone")]
    ClaudesWindow,
    /// The system asks for the user's finger or password in it.
    #[error("the system asks the user for their finger or password there, so it is theirs alone")]
    PersonCheck,
    /// The user keeps it private.
    #[error("the user keeps that window private")]
    PrivateWindow,
    /// Nobody knows where it stood when the points were chosen.
    #[error("take a screenshot of that window first, and choose the point on it")]
    NotSeen,
    /// It moved, or has another size, since the points were chosen.
    #[error("the window has moved since that point was chosen: look at it again")]
    Moved,
    /// The window under a point could not be read, or the call has no point.
    #[error("nothing says which window is at that point")]
    UnknownAtPoint,
    /// Another window is under a point.
    #[error("another window ({0:?}) is at that point")]
    Covered(WindowRef),
    /// Another window is in front, or nobody knows which.
    #[error("the window is not in front, so the input would go to another one ({0:?})")]
    NotInFront(Option<WindowRef>),
    /// What the input would reach now needs more than was allowed.
    #[error("what this would reach has changed, and now needs its own yes: look at it again")]
    Riskier(Tier),
}

/// The checks, with the apps the user keeps private.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Guard {
    private_apps: Vec<String>,
}

impl Guard {
    /// A guard for the apps in `permissions.private_apps`, by process.
    #[must_use]
    pub fn new(private_apps: &[String]) -> Self {
        Self { private_apps: private_apps.iter().map(|app| process_key(app)).collect() }
    }

    /// Why a window is left alone, neither read nor given any input, or `None` when it is not.
    #[must_use]
    pub fn protects(&self, window: &WindowInfo) -> Option<Refusal> {
        let process = process_key(&window.process);
        if window.is_eileen {
            Some(Refusal::EileensWindow)
        } else if process.is_empty() {
            Some(Refusal::UnknownApp)
        } else if asks_for_the_person(&process) {
            Some(Refusal::PersonCheck)
        } else if process == CLAUDE {
            Some(Refusal::ClaudesWindow)
        } else if self.is_private(window) {
            Some(Refusal::PrivateWindow)
        } else {
            None
        }
    }

    /// Whether the user keeps a window private, whatever else holds for it. One whose app cannot be
    /// read may be one of the apps they named.
    #[must_use]
    pub fn is_private(&self, window: &WindowInfo) -> bool {
        let process = process_key(&window.process);
        let may_be_named = process.is_empty() && !self.private_apps.is_empty();
        window.is_private || may_be_named || self.private_apps.contains(&process)
    }

    /// Whether the event may be sent.
    ///
    /// # Errors
    ///
    /// The first [`Refusal`] in the order of the module's list.
    pub fn check(&self, event: &Event<'_>) -> Result<(), Refusal> {
        let named = event.named;
        let window = event.window.filter(|window| reference_to(window) == named);
        let window = window.ok_or(Refusal::Closed)?;
        let is_stop = event.delivery == Delivery::Stop;
        match self.protects(window) {
            None => {}
            Some(Refusal::ClaudesWindow | Refusal::PrivateWindow) if is_stop => {}
            Some(refusal) => return Err(refusal),
        }
        let is_front = |window: WindowRef| event.front == Some(window);
        let is_in_front = match event.delivery {
            Delivery::Background | Delivery::Stop => true,
            Delivery::Keys => is_front(named),
            Delivery::AtPoints(points) => {
                if event.frame.ok_or(Refusal::NotSeen)? != window.frame_rect {
                    return Err(Refusal::Moved);
                }
                self.check_points(points, named)?;
                let mut under = points.iter().flatten().map(|point| reference_to(point.window));
                is_front(named) || under.any(is_front)
            }
        };
        if !is_in_front {
            return Err(Refusal::NotInFront(event.front));
        }
        if event.tier > event.allowed { Err(Refusal::Riskier(event.tier)) } else { Ok(()) }
    }

    fn check_points(
        &self,
        points: &[Option<PointWindow<'_>>],
        named: WindowRef,
    ) -> Result<(), Refusal> {
        if points.is_empty() {
            return Err(Refusal::UnknownAtPoint);
        }
        for point in points {
            let PointWindow { window, owners } = point.ok_or(Refusal::UnknownAtPoint)?;
            if let Some(refusal) = self.protects(window) {
                return Err(refusal);
            }
            let found = reference_to(window);
            let is_its_own = found.hwnd == named.hwnd || owners.contains(&named.hwnd);
            if !is_its_own || found.pid != named.pid {
                return Err(Refusal::Covered(found));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
