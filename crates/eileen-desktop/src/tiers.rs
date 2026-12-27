//! The tier of one desktop input (BUILD.md section 2.6, WP5 acceptance 10): the op's own tier
//! before the rules, raised by the safety rules that its target and its arguments meet. A tool
//! spec tiers its input ops `ByArgs`; the handler passes the op's own tier as the base and
//! reports the tier given here.
//!
//! [`TierRules::assess`] applies every rule and keeps each one that fired as a [`Reason`], so the
//! approval question can say why. The tier is the highest of the base and the reasons' tiers;
//! [`Tier::Blocked`] means refused. The rules, in the order they are applied:
//!
//! - A chord the key policy refuses ([`crate::keys`]) is refused. `Shift+Delete`, and any chord
//!   while a hotkey in the settings cannot be read, is tier 2.
//! - Typing, pasting or pressing keys into a password field, or while one has focus, is refused.
//! - Text that the Redactor finds a secret or a Luhn-valid card number in is refused ("please
//!   type that yourself"), whichever text tool carries it.
//! - Any input to a terminal or a system tool (the Run dialog, the registry editor, Task
//!   Manager, Windows Security) or to a security page of Settings is tier 2. A terminal's typed
//!   command can be tiered like a shell command (section 2.12) only by the core, which knows
//!   the shell rules, so here it stays tier 2.
//! - In a mail, chat or social app or page, Enter with any modifiers but Shift alone, or typed
//!   text holding a line break, which a field takes as Enter, is tier 2. So is activating a
//!   control nobody can read: a coordinate click whose element is unknown, or a click, Invoke,
//!   Enter or Space on an element with no name and no automation id that reaches nothing which
//!   has either, since it may be a send button.
//! - Activating a control whose name or automation id reads a send-like word
//!   ([`crate::send_like`]) is tier 2 in any app, and so is activating one that reaches such a
//!   control ([`Target::reached`]). What a row of a list shows does not count, such as the subject
//!   of a mail. A click or an Invoke activates the element unless it is a field that takes text,
//!   and so do Enter, Space, or typed text holding either, on a focused element that is not such a
//!   field.
//! - In a browser page of no known category, Enter or a line break in an editable field that
//!   takes several lines, or may, is tier 2.
//! - Any input to an app the user has not allowed desktop input in (`permissions.desktop_apps`)
//!   is tier 2: the first time a worker drives an app, Eileen asks once and stores the grant.
//!   With the grant, typing where the element is unknown keeps the base tier.
//!
//! The rules that need the live desktop are in [`crate::guard`], which the backend asks right
//! before each event: whose window a point is on, private windows, the foreground, and whether
//! the tier is still the one that was allowed.

use std::sync::Arc;

use eileen_contracts::desktop::ElementInfo;
use eileen_contracts::jobs::Tier;
use eileen_trace::redact::{Redactor, SecretKind};

use crate::categories::Category;
use crate::keys::{Blocked, Chord, KeyPolicy, KeyVerdict, Modifiers};
use crate::send_like::SendLikeWords;

/// What a desktop input goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts about one target")]
pub struct Target<'a> {
    /// The target window's category ([`crate::categories::AppCategories::classify`]).
    pub category: Option<Category>,
    /// Whether the window is the Settings app on a security page or below one.
    pub security_settings: bool,
    /// The element the input goes to: the focused element, the indexed element an op names, or
    /// the element at the point of a coordinate action. `None` when it is unknown (a
    /// custom-drawn app, or page content UI Automation does not expose).
    pub element: Option<&'a ElementInfo>,
    /// Whether the name given for `element` is what it shows, and not what activating it does.
    pub is_content: bool,
    /// What else the input can reach: the nearest ancestor of `element` that a user can activate,
    /// such as the button an icon or a label sits in, and what stands in its middle.
    pub reached: &'a [ElementInfo],
    /// Whether a password field has keyboard focus, whatever element the input names.
    pub focused_password: bool,
    /// Whether that element takes several lines of text; `None` when it is not known.
    pub multi_line: Option<bool>,
    /// Whether the user has allowed desktop input in this app.
    pub app_allowed: bool,
    /// Whether the job opened this window itself.
    pub opened_by_job: bool,
}

/// The input a desktop tool sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input<'a> {
    /// A chord (`desktop_press_keys`).
    Keys(Chord),
    /// Text typed, set or inserted (`desktop_type_text`, `desktop_set_value`,
    /// `desktop_insert_text`).
    Text(&'a str),
    /// An Invoke on an indexed element (`desktop_click_element`).
    Invoke,
    /// A click at a point (`desktop_click`); the target's element is the one at the point.
    Click,
    /// A scroll or a drag (`desktop_scroll`, `desktop_drag`).
    Pointer,
}

/// A rule that raised the tier of an input, or of closing a window ([`crate::unsaved`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reason {
    /// The key policy refuses the chord.
    BlockedChord(Blocked),
    /// `Shift+Delete` deletes past the Recycle Bin.
    PermanentDelete,
    /// A hotkey in the settings cannot be read, so the chord might press it.
    UnreadableHotkey,
    /// Typing or keys into a password field.
    PasswordField,
    /// The text holds a secret or a card number.
    Secret(SecretKind),
    /// The window is a terminal or a system tool.
    SensitiveApp(Category),
    /// The window is on a security page of Settings.
    SecuritySettings,
    /// Enter, or a line break, in a mail, chat or social app or page.
    SendsMessage(Category),
    /// Activating, in a mail, chat or social app or page, an element nobody can read.
    UnreadableControl(Category),
    /// The control's name or automation id, or its container's, reads a send-like word.
    SendLikeControl,
    /// Enter, or a line break, in a field of several lines on a page of unknown category.
    EnterOnUnknownPage,
    /// The user has not allowed desktop input in this app yet.
    AppNotAllowed,
    /// The window's app says that it holds work that is not saved.
    UnsavedWork,
    /// Nothing says whether the work in the window is saved.
    MaybeUnsavedWork,
}

impl Reason {
    /// The tier this rule raises an input to.
    #[must_use]
    pub const fn tier(self) -> Tier {
        match self {
            Self::BlockedChord(_) | Self::PasswordField | Self::Secret(_) => Tier::Blocked,
            Self::PermanentDelete
            | Self::UnreadableHotkey
            | Self::SensitiveApp(_)
            | Self::SecuritySettings
            | Self::SendsMessage(_)
            | Self::UnreadableControl(_)
            | Self::SendLikeControl
            | Self::EnterOnUnknownPage
            | Self::AppNotAllowed
            | Self::UnsavedWork
            | Self::MaybeUnsavedWork => Tier::Consequential,
        }
    }

    /// The same in words, for whoever may tell the user why they are asked.
    #[must_use]
    pub const fn why(self) -> &'static str {
        match self {
            Self::BlockedChord(_) => "these keys are kept for the user",
            Self::PermanentDelete => "these keys delete for good",
            Self::UnreadableHotkey => "these keys may be a hotkey of Eileen's",
            Self::PasswordField => "that is a password field",
            Self::Secret(_) => "that text holds a secret or a card number",
            Self::SensitiveApp(Category::Terminal) => "that is a terminal",
            Self::SensitiveApp(_) => "that is a tool of the system",
            Self::SecuritySettings => "that is a page of the system's settings",
            Self::SendsMessage(_) => "that can send a message",
            Self::UnreadableControl(_) => {
                "nothing says what that does, in an app that sends messages"
            }
            Self::SendLikeControl => "that may send, delete, buy or allow something",
            Self::EnterOnUnknownPage => "that can send what is written on the page",
            Self::AppNotAllowed => "the user has not allowed anybody to control that app yet",
            Self::UnsavedWork | Self::MaybeUnsavedWork => "work that is not saved could be lost",
        }
    }
}

/// An input's tier and the rules that set it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assessment {
    /// The tier: the base, or the highest reason's tier above it.
    pub tier: Tier,
    /// Every rule that fired, in the order the module doc lists the rules.
    pub reasons: Vec<Reason>,
}

/// The rules' data: the key policy from the settings, the send-like words and the process's
/// Redactor, which holds the literal secrets registered at run time as well as its patterns.
#[derive(Debug, Clone)]
pub struct TierRules {
    keys: KeyPolicy,
    send_like: SendLikeWords,
    redactor: Arc<Redactor>,
}

impl TierRules {
    /// The rules from their data.
    #[must_use]
    pub const fn new(keys: KeyPolicy, send_like: SendLikeWords, redactor: Arc<Redactor>) -> Self {
        Self { keys, send_like, redactor }
    }

    /// The tier of `input` to `target` for a tool whose base tier is `base`.
    #[must_use]
    pub fn assess(&self, base: Tier, target: &Target<'_>, input: &Input<'_>) -> Assessment {
        let mut reasons = Vec::new();
        let password =
            target.focused_password || target.element.is_some_and(|element| element.is_password);
        if let Input::Keys(chord) = *input {
            match self.keys.verdict(chord, target.opened_by_job) {
                KeyVerdict::Ordinary => {}
                KeyVerdict::PermanentDelete => reasons.push(Reason::PermanentDelete),
                KeyVerdict::UnreadableHotkey => reasons.push(Reason::UnreadableHotkey),
                KeyVerdict::Blocked(blocked) => reasons.push(Reason::BlockedChord(blocked)),
            }
        }
        if password && matches!(input, Input::Keys(_) | Input::Text(_)) {
            reasons.push(Reason::PasswordField);
        }
        if let Input::Text(text) = *input
            && let Some(found) = self.redactor.find(text).first()
        {
            reasons.push(Reason::Secret(found.kind));
        }
        if let Some(category @ (Category::Terminal | Category::System)) = target.category {
            reasons.push(Reason::SensitiveApp(category));
        }
        if target.security_settings {
            reasons.push(Reason::SecuritySettings);
        }
        let enters = match *input {
            Input::Keys(chord) => is_enter(chord),
            Input::Text(text) => text.contains(['\n', '\r']),
            Input::Invoke | Input::Click | Input::Pointer => false,
        };
        let control = target.element.filter(|element| !takes_text(element));
        let activates = target.element.is_none_or(|element| !takes_text(element))
            && match *input {
                Input::Invoke | Input::Click => true,
                Input::Keys(chord) => control.is_some() && matches!(chord.key().0, 0x0D | 0x20),
                Input::Text(text) => control.is_some() && text.contains(['\n', '\r', ' ']),
                Input::Pointer => false,
            };
        let unreadable = activates
            && target
                .element
                .is_none_or(|element| unnamed(element) && target.reached.iter().all(unnamed));
        if let Some(category) = target.category.filter(|category| category.sends_messages()) {
            if enters {
                reasons.push(Reason::SendsMessage(category));
            }
            if unreadable {
                reasons.push(Reason::UnreadableControl(category));
            }
        }
        let own_reads = |own: &ElementInfo| {
            let id = own.automation_id.as_ref().is_some_and(|id| self.send_like.reads(id.get()));
            id || (!target.is_content && self.send_like.reads(own.name.get()))
        };
        if activates
            && (target.element.is_some_and(own_reads)
                || target.reached.iter().any(|other| self.send_like.element_reads(other)))
        {
            reasons.push(Reason::SendLikeControl);
        }
        let several_lines = target.multi_line != Some(false) && target.element.is_none_or(editable);
        if target.category == Some(Category::Browser) && enters && several_lines {
            reasons.push(Reason::EnterOnUnknownPage);
        }
        if !target.app_allowed {
            reasons.push(Reason::AppNotAllowed);
        }
        let tier = reasons.iter().map(|reason| reason.tier()).fold(base, Tier::max);
        Assessment { tier, reasons }
    }
}

/// Whether a chord is Enter with any modifiers but Shift alone: plain Enter and Ctrl+Enter send
/// a message, some apps send on Alt+Enter or Ctrl+Shift+Enter, and Shift+Enter starts a line.
const fn is_enter(chord: Chord) -> bool {
    let modifiers = chord.modifiers();
    let shift_alone = modifiers.contains(Modifiers::SHIFT) && Modifiers::SHIFT.contains(modifiers);
    chord.key().0 == 0x0D && !shift_alone
}

/// Whether an element is a field that takes text, by its control type: Space and Enter there
/// type, where on a button they press it.
fn takes_text(element: &ElementInfo) -> bool {
    matches!(element.control_type.as_str(), "Edit" | "Document")
}

/// Whether an element has no name and no automation id to read.
fn unnamed(element: &ElementInfo) -> bool {
    element.name.get().trim().is_empty()
        && element.automation_id.as_ref().is_none_or(|id| id.get().trim().is_empty())
}

/// Whether an element takes typed text: an edit or a document, or anything with a value or
/// text pattern.
fn editable(element: &ElementInfo) -> bool {
    matches!(element.control_type.as_str(), "Edit" | "Document")
        || element.patterns.iter().any(|pattern| pattern == "Value" || pattern == "Text")
}

#[cfg(test)]
mod tests;
