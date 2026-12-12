//! Dictation at the caret (BUILD.md sections 2.6 and 2.8). The sidecar supplies observations
//! and performs one method at a time under the input lock. The words and clipboard contents
//! stay with the caller.

use std::time::Duration;

/// How the platform can insert at the caret, determined from the actual control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// An edit control with undoable selection replacement, such as Win32 Edit or `RichEdit`.
    NativeEdit,
    /// A terminal window with a distinct paste shortcut.
    Terminal,
    /// Another editable control.
    Other,
}

/// Focus at the start of dictation or just before an insertion attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus<Id> {
    /// An eligible, writable field.
    Editable {
        /// Stable identity of the process, window and field, independent of displayed text.
        id: Id,
        /// The control at that location.
        control: Control,
    },
    /// A password field. Never read its contents, even for verification.
    Password,
    /// The desktop is secure.
    SecureDesktop,
    /// A read-only field.
    ReadOnly {
        /// The same stable identity used for [`Focus::Editable`], even if writability changes.
        id: Id,
    },
    /// A private window or one belonging to Eileen or Claude.
    ExcludedWindow,
    /// No focused field, or its identity or eligibility could not be established.
    Unknown,
}

/// One insertion attempt. Replacing the whole field would discard text around the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Replace the selection with undo enabled (`EM_REPLACESEL` on Windows).
    ReplaceSelection,
    /// A clipboard transaction with the usual paste shortcut (Ctrl+V on Windows).
    Paste,
    /// A clipboard transaction with the terminal shortcut (Ctrl+Shift+V on Windows).
    TerminalPaste,
    /// Type one Unicode character at a time.
    Unicode {
        /// Time between characters.
        interval: Duration,
    },
}

impl Control {
    const fn methods(self) -> &'static [Method] {
        // Unpaced input lost characters in Notepad (BUILD.md section 2.6).
        const TYPING: Method = Method::Unicode { interval: Duration::from_millis(30) };
        match self {
            Self::NativeEdit => &[Method::ReplaceSelection, Method::Paste, TYPING],
            Self::Terminal => &[Method::TerminalPaste, TYPING],
            Self::Other => &[Method::Paste, TYPING],
        }
    }
}

/// Why insertion stopped. Only an unavailable method allows a fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InsertError {
    /// The method was disabled or unsupported. No input was sent.
    #[error("insertion method unavailable")]
    Unavailable,
    /// The caller keeps the text on the HUD until the user asks to paste it.
    #[error("could not confirm focus on the original field")]
    HoldForPaste,
    /// A password field was observed.
    #[error("cannot insert into a password field")]
    Password,
    /// A secure desktop was observed.
    #[error("cannot insert on a secure desktop")]
    SecureDesktop,
    /// The field cannot be edited.
    #[error("the field is read-only")]
    ReadOnly,
    /// Access to the target was denied.
    #[error("insertion refused")]
    Refused,
    /// The user took over or cancelled.
    #[error("insertion cancelled")]
    Cancelled,
    /// Some or all of the text may already have arrived.
    #[error("could not verify the insertion")]
    Unverified,
}

impl<Id> Focus<Id> {
    // A read-only field still has an identity, but no insertion methods.
    const fn target(&self) -> Result<(&Id, Option<Control>), InsertError> {
        match self {
            Self::Editable { id, control } => Ok((id, Some(*control))),
            Self::ReadOnly { id } => Ok((id, None)),
            Self::Password => Err(InsertError::Password),
            Self::SecureDesktop => Err(InsertError::SecureDesktop),
            Self::ExcludedWindow => Err(InsertError::Refused),
            Self::Unknown => Err(InsertError::HoldForPaste),
        }
    }
}

/// Insert at the original field after the caller has obtained permission and the input lock.
/// Moving to another read-only field returns [`InsertError::HoldForPaste`]. If the original
/// field becomes read-only, insertion stops with [`InsertError::ReadOnly`].
/// `focus` probes the foreground field. Each `attempt` must guard individual synthetic events
/// against physical input and focus loss, and verify the insertion where the field is readable.
/// Both callbacks must observe the caller's deadline.
/// A timeout after sending a paste shortcut is [`InsertError::Unverified`]. Falling back to
/// typing then could insert the same words twice.
pub fn insert<Id: Eq>(
    start: &Focus<Id>,
    mut focus: impl FnMut() -> Focus<Id>,
    mut attempt: impl FnMut(&Id, Method) -> Result<(), InsertError>,
) -> Result<Method, InsertError> {
    let (id, control) = start.target()?;
    let control = control.ok_or(InsertError::ReadOnly)?;
    for &method in control.methods() {
        match focus().target()? {
            (current, Some(kind)) if current == id && kind == control => {}
            (current, None) if current == id => return Err(InsertError::ReadOnly),
            _ => return Err(InsertError::HoldForPaste),
        }
        match attempt(id, method) {
            Ok(()) => return Ok(method),
            Err(InsertError::Unavailable) => {}
            Err(error) => return Err(error),
        }
    }
    Err(InsertError::Unavailable)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Control, Focus, InsertError, Method, insert};

    // A window and a field within it. A move between fields can leave the window unchanged.
    type Target = (u32, u32);
    const EDIT: Focus<Target> = Focus::Editable { id: (1, 2), control: Control::NativeEdit };
    const DOCUMENT: Focus<Target> = Focus::Editable { id: (1, 2), control: Control::Other };
    const TERMINAL: Focus<Target> = Focus::Editable { id: (1, 2), control: Control::Terminal };
    const TYPING: Method = Method::Unicode { interval: Duration::from_millis(30) };

    // Script the desktop's observations separately from the replies to insertion attempts.
    // An extra attempt would risk sending the words twice, even if the final result is right.
    fn simulate(
        start: Focus<Target>,
        observations: impl IntoIterator<Item = Focus<Target>>,
        replies: impl IntoIterator<Item = Result<(), InsertError>>,
    ) -> (Result<Method, InsertError>, Vec<Method>) {
        let mut observations = observations.into_iter();
        let mut replies = replies.into_iter();
        let mut attempts = Vec::new();
        let result = insert(
            &start,
            || observations.next().expect("unexpected focus check"),
            |id, method| {
                assert_eq!(*id, (1, 2), "the original field");
                attempts.push(method);
                replies.next().expect("unexpected insertion attempt")
            },
        );
        (result, attempts)
    }

    #[test]
    fn chooses_the_first_supported_method() {
        for (start, expected) in [
            (EDIT, Method::ReplaceSelection),
            (DOCUMENT, Method::Paste),
            (TERMINAL, Method::TerminalPaste),
        ] {
            let (result, attempts) = simulate(start, [start], [Ok(())]);
            assert_eq!(result, Ok(expected), "{start:?}");
            assert_eq!(attempts, [expected], "{start:?}");
        }

        let (result, attempts) =
            simulate(EDIT, [EDIT, EDIT], [Err(InsertError::Unavailable), Ok(())]);
        assert_eq!(result, Ok(Method::Paste), "selection replacement unavailable");
        assert_eq!(attempts, [Method::ReplaceSelection, Method::Paste], "stop after paste");
    }

    #[test]
    fn uses_paced_unicode_last() {
        for (start, expected) in [
            (EDIT, &[Method::ReplaceSelection, Method::Paste, TYPING][..]),
            (DOCUMENT, &[Method::Paste, TYPING]),
            (TERMINAL, &[Method::TerminalPaste, TYPING]),
        ] {
            let replies = expected.iter().map(|&method| {
                if method == TYPING { Ok(()) } else { Err(InsertError::Unavailable) }
            });
            let (result, attempts) = simulate(start, [start; 3], replies);
            assert_eq!(result, Ok(TYPING), "{start:?}");
            assert_eq!(attempts, expected, "{start:?}");
        }
    }

    #[test]
    fn refuses_protected_targets_at_each_step() {
        for (blocked, reason) in [
            (Focus::Password, InsertError::Password),
            (Focus::SecureDesktop, InsertError::SecureDesktop),
            (Focus::ReadOnly { id: (1, 2) }, InsertError::ReadOnly),
            (Focus::ExcludedWindow, InsertError::Refused),
            (Focus::Unknown, InsertError::HoldForPaste),
        ] {
            let (result, _) = simulate(blocked, [EDIT], []);
            assert_eq!(result, Err(reason), "started on {blocked:?}");
            let (result, attempts) = simulate(EDIT, [blocked], []);
            assert_eq!(result, Err(reason), "before insertion on {blocked:?}");
            assert!(attempts.is_empty(), "no insertion on {blocked:?}");
            let (result, attempts) =
                simulate(DOCUMENT, [DOCUMENT, blocked], [Err(InsertError::Unavailable)]);
            assert_eq!(result, Err(reason), "before typing on {blocked:?}");
            assert_eq!(attempts, [Method::Paste], "no typing on {blocked:?}");
        }
    }

    #[test]
    fn holds_text_on_focus_change() {
        for moved in [
            Focus::Editable { id: (1, 3), control: Control::Other },
            Focus::ReadOnly { id: (1, 3) },
            Focus::Editable { id: (4, 2), control: Control::Other },
            Focus::ReadOnly { id: (4, 2) },
            TERMINAL,
        ] {
            let (result, attempts) = simulate(DOCUMENT, [moved], []);
            assert_eq!(result, Err(InsertError::HoldForPaste), "{moved:?}");
            assert!(attempts.is_empty(), "no insertion on {moved:?}");

            let (result, attempts) =
                simulate(DOCUMENT, [DOCUMENT, moved], [Err(InsertError::Unavailable)]);
            assert_eq!(result, Err(InsertError::HoldForPaste), "{moved:?}");
            assert_eq!(attempts, [Method::Paste], "{moved:?}");
        }
    }

    #[test]
    fn stops_on_uncertain_or_cancelled_paste() {
        for failure in [InsertError::Unverified, InsertError::Cancelled, InsertError::Refused] {
            let (result, attempts) = simulate(DOCUMENT, [DOCUMENT], [Err(failure)]);
            assert_eq!(result, Err(failure), "{failure:?}");
            assert_eq!(attempts, [Method::Paste], "{failure:?}");
        }
    }

    #[test]
    fn tries_each_method_at_most_once() {
        let (result, attempts) = simulate(EDIT, [EDIT; 3], [Err(InsertError::Unavailable); 3]);
        assert_eq!(result, Err(InsertError::Unavailable), "no method worked");
        assert_eq!(attempts, [Method::ReplaceSelection, Method::Paste, TYPING], "one pass");
    }
}
