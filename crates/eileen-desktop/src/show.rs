//! `desktop_window` `Show` (BUILD.md section 2.6, "Showing the user something"): whether a
//! window comes forward now, the line Eileen says when it does, and where "back" returns.
//!
//! [`show`] gives one [`ShowOutcome`]. A window comes forward only when the user has been
//! physically idle for [`MIN_IDLE`] and no call or presentation is active; then Eileen says a
//! line and journals the window that was in front as the inverse. Otherwise nothing moves,
//! nothing is said, and the result stays on the HUD with the live thumbnail, with the refusal
//! saying why. A condition the backend cannot read counts as unsafe: an unknown idle time, call
//! state or presentation state refuses.
//!
//! The spoken line ([`spoken_line`]) is built here from the reason kind and an [`AppName`],
//! which comes from the apps index or the executable's file name, never from a window title or
//! a model's text, so a worker cannot make Eileen say what it likes by showing a window. "Back",
//! the HUD's Back button and the hands-off hotkey return to the window that was in front before
//! ([`ShownWindow::back`]).

use std::time::Duration;

use eileen_contracts::desktop::{PresentationState, WindowRef, sanitize};
use eileen_contracts::tools::desktop::ShowReason;

/// How long the user must have been physically idle before a window comes forward.
pub const MIN_IDLE: Duration = Duration::from_secs(2);

/// The most characters an app's name keeps in the spoken line, cut at a word.
pub const MAX_APP_CHARS: usize = 32;

/// The most characters one word of an app's name keeps: a long run of digits or of an unspaced
/// script is cut here.
pub const MAX_WORD_CHARS: usize = 16;

/// The most spoken words an app's name keeps ([`spoken_words`]), so every line stays within the
/// core's 12 words.
pub const MAX_APP_WORDS: usize = 6;

/// What the backend knows when a `Show` arrives. `None` is a field it could not read in time
/// (listed in `DesktopState::degraded`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShowConditions {
    /// How long since the user's last physical keyboard, mouse, pen or touch input (Raw
    /// Input), measured by the caller's clock.
    pub idle: Option<Duration>,
    /// Whether the user is in a call: another app is using the microphone
    /// (`DesktopState::mic_in_use_elsewhere`).
    pub call: Option<bool>,
    /// The presentation state (`DesktopState::presentation`).
    pub presentation: Option<PresentationState>,
}

/// Why a window stays where it is and the result stays on the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShowRefusal {
    /// The user typed, clicked or moved the pointer less than [`MIN_IDLE`] ago.
    UserActive,
    /// The user's idle time could not be read.
    IdleUnknown,
    /// The user is in a call.
    Call,
    /// Whether the user is in a call could not be read.
    CallUnknown,
    /// The shell reports the user busy, or the user is presenting, recording or running a
    /// full-screen app.
    Presenting(PresentationState),
    /// The presentation state could not be read.
    PresentationUnknown,
}

/// Whether a window may come forward now. The first refusal found, in the order of
/// [`ShowRefusal`]'s variants, is the answer.
///
/// # Errors
///
/// The [`ShowRefusal`] that keeps the window where it is.
pub fn decide(conditions: &ShowConditions) -> Result<(), ShowRefusal> {
    match conditions.idle {
        None => return Err(ShowRefusal::IdleUnknown),
        Some(idle) if idle < MIN_IDLE => return Err(ShowRefusal::UserActive),
        Some(_) => {}
    }
    match conditions.call {
        None => return Err(ShowRefusal::CallUnknown),
        Some(true) => return Err(ShowRefusal::Call),
        Some(false) => {}
    }
    match conditions.presentation {
        None => Err(ShowRefusal::PresentationUnknown),
        Some(state) if presents(state) => Err(ShowRefusal::Presenting(state)),
        Some(_) => Ok(()),
    }
}

/// Whether a presentation state keeps windows where they are. Quiet hours do not: they limit
/// what Eileen says, which the core's speech rules decide, not what the screen shows.
pub(crate) const fn presents(state: PresentationState) -> bool {
    match state {
        PresentationState::Busy
        | PresentationState::FullScreen
        | PresentationState::Presentation
        | PresentationState::Recording => true,
        PresentationState::Normal | PresentationState::QuietHours => false,
    }
}

/// An app's name as the spoken line says it: sanitized, with nothing that ends a sentence or
/// quotes, and cut to [`MAX_APP_WORDS`] spoken words and [`MAX_APP_CHARS`] characters at a word.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppName(String);

impl AppName {
    /// The display name the apps index (`cache\apps.json`) holds for the app.
    #[must_use]
    pub fn from_index(display_name: &str) -> Self {
        Self(clean_name(display_name))
    }

    /// The window's executable file name, without its folder and its `.exe`, for an app the
    /// index does not hold.
    #[must_use]
    pub fn from_executable(process: &str) -> Self {
        let file = process.rsplit(['\\', '/']).next().unwrap_or(process);
        let stem = match file.len().checked_sub(4).and_then(|at| file.split_at_checked(at)) {
            Some((stem, ext)) if ext.eq_ignore_ascii_case(".exe") => stem,
            _ => file,
        };
        Self(clean_name(stem))
    }

    /// The name; empty when nothing was left.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The characters that join the parts of one word in a name (`C++`, `C#`, `AT&T`, `Paint.NET`,
/// `Bob's`); each part counts as a spoken word.
const JOINERS: [char; 8] = ['-', '.', '_', '&', '+', '#', '\'', '\u{2019}'];

/// Marks outside ASCII that end a sentence, quote, or break a line of speech.
const SENTENCE_MARKS: [char; 22] = [
    '\u{2026}', '\u{2013}', '\u{2014}', '\u{2018}', '\u{201c}', '\u{201d}', '\u{ab}', '\u{bb}',
    '\u{3001}', '\u{3002}', '\u{300c}', '\u{300d}', '\u{ff01}', '\u{ff0c}', '\u{ff1a}', '\u{ff1b}',
    '\u{ff1f}', '\u{61f}', '\u{60c}', '\u{964}', '\u{965}', '\u{a1}',
];

/// How many words a speech engine reads in `text`: the runs between spaces, the joiners and
/// the other ASCII punctuation. A name counts at least as many words here as it is spoken with.
#[must_use]
pub fn spoken_words(text: &str) -> usize {
    text.split(|c: char| c.is_whitespace() || c.is_ascii_punctuation() || JOINERS.contains(&c))
        .filter(|word| !word.is_empty())
        .count()
}

/// Cleans a name for [`AppName`]: whole words while they fit, each word holding letters,
/// digits, marks and the joiners, at most [`MAX_WORD_CHARS`] of them, and no joiner but `+` and
/// `#` (`C++`, `F#`) at a word's ends. A word that would take the name past [`MAX_APP_WORDS`]
/// ends it.
fn clean_name(raw: &str) -> String {
    let clean = sanitize(raw, MAX_APP_CHARS * 4);
    let mut name = String::new();
    let mut words = 0;
    for word in clean.get().split_whitespace() {
        let whole: String = word.chars().filter(|c| keeps(*c)).collect();
        if words + spoken_words(&whole) > MAX_APP_WORDS {
            break;
        }
        let cut: String = whole.chars().take(MAX_WORD_CHARS).collect();
        let kept = cut.trim_matches(['.', '-', '_', '&', '\'', '\u{2019}']);
        let spoken = spoken_words(kept);
        if spoken == 0 {
            continue;
        }
        let chars = name.chars().count() + usize::from(!name.is_empty()) + kept.chars().count();
        if chars > MAX_APP_CHARS {
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(kept);
        words += spoken;
    }
    name
}

/// Whether a name keeps a character: letters, digits and the joiners, and outside ASCII
/// anything but spaces and [`SENTENCE_MARKS`], so combining marks and the zero-width joiners
/// that scripts need stay.
fn keeps(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || JOINERS.contains(&c)
    } else {
        !c.is_whitespace() && !SENTENCE_MARKS.contains(&c)
    }
}

/// The line Eileen says when a window comes forward, from the reason kind and the app's name.
/// The name is never the line's subject, so a name such as "Nothing" cannot turn the line
/// around; with no name, the line leaves the app out.
#[must_use]
pub fn spoken_line(reason: ShowReason, app: &AppName) -> String {
    let app = app.as_str();
    match (reason, app.is_empty()) {
        (ShowReason::Result, false) => format!("Here's the result in {app}."),
        (ShowReason::Result, true) => "Here's the result.".to_owned(),
        (ShowReason::Approval, false) => format!("Here's {app}: it needs your approval."),
        (ShowReason::Approval, true) => "Here's something that needs your approval.".to_owned(),
        (ShowReason::Question, false) => format!("Here's {app}: it has a question."),
        (ShowReason::Question, true) => "Here's an app with a question.".to_owned(),
    }
}

/// A `Show` call: why, which window, its app, and the window in front now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowRequest {
    /// Why the window comes forward.
    pub reason: ShowReason,
    /// The window to bring forward.
    pub window: WindowRef,
    /// Its app's name.
    pub app: AppName,
    /// The window in front now.
    pub foreground: Option<WindowRef>,
}

/// What a `Show` call does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowOutcome {
    /// Bring the window forward, say the line, and journal the shown window as the inverse.
    Forward {
        /// The line Eileen says.
        line: String,
        /// The journal entry "back" reads.
        shown: ShownWindow,
    },
    /// Move nothing and say nothing: the result stays on the HUD with the live thumbnail.
    StayOnHud(ShowRefusal),
}

/// The outcome of `request` under `conditions`.
#[must_use]
pub fn show(conditions: &ShowConditions, request: &ShowRequest) -> ShowOutcome {
    match decide(conditions) {
        Ok(()) => ShowOutcome::Forward {
            line: spoken_line(request.reason, &request.app),
            shown: ShownWindow { shown: request.window, previous: request.foreground },
        },
        Err(refusal) => ShowOutcome::StayOnHud(refusal),
    }
}

/// A window `Show` brought forward, journaled with the window that was in front before as its
/// inverse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownWindow {
    /// The window brought forward.
    pub shown: WindowRef,
    /// The window in front before, when there was one.
    pub previous: Option<WindowRef>,
}

impl ShownWindow {
    /// The window "back" brings forward again: the one in front before, unless it was the shown
    /// window itself or there was none.
    #[must_use]
    pub fn back(&self) -> Option<WindowRef> {
        self.previous.filter(|previous| *previous != self.shown)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const IDLE: ShowConditions = ShowConditions {
        idle: Some(MIN_IDLE),
        call: Some(false),
        presentation: Some(PresentationState::Normal),
    };

    fn request(reason: ShowReason, app: &str) -> ShowRequest {
        ShowRequest {
            reason,
            window: WindowRef { hwnd: 20, pid: 2 },
            app: AppName::from_index(app),
            foreground: Some(WindowRef { hwnd: 10, pid: 1 }),
        }
    }

    fn line(reason: ShowReason, app: &str) -> String {
        spoken_line(reason, &AppName::from_index(app))
    }

    #[test]
    fn show_while_the_user_types_is_refused_and_the_result_stays_on_the_hud() {
        let render = request(ShowReason::Result, "DaVinci Resolve");
        for ms in [0, 120, 1_999] {
            let typing = ShowConditions { idle: Some(Duration::from_millis(ms)), ..IDLE };
            let outcome = show(&typing, &render);
            assert_eq!(outcome, ShowOutcome::StayOnHud(ShowRefusal::UserActive), "{ms} ms");
        }
        let forward = ShowOutcome::Forward {
            line: "Here's the result in DaVinci Resolve.".to_owned(),
            shown: ShownWindow { shown: render.window, previous: render.foreground },
        };
        assert_eq!(show(&IDLE, &render), forward, "two seconds idle is enough");
        let away = ShowConditions { idle: Some(Duration::from_secs(600)), ..IDLE };
        assert_eq!(show(&away, &render), forward, "away from the keyboard");
    }

    #[test]
    fn a_call_or_a_presentation_keeps_the_window_where_it_is() {
        let call = ShowConditions { call: Some(true), ..IDLE };
        assert_eq!(decide(&call), Err(ShowRefusal::Call), "in a call");
        for state in [
            PresentationState::Busy,
            PresentationState::FullScreen,
            PresentationState::Presentation,
            PresentationState::Recording,
        ] {
            let presenting = ShowConditions { presentation: Some(state), ..IDLE };
            assert_eq!(decide(&presenting), Err(ShowRefusal::Presenting(state)), "{state:?}");
        }
        let quiet = ShowConditions { presentation: Some(PresentationState::QuietHours), ..IDLE };
        assert_eq!(decide(&quiet), Ok(()), "quiet hours limit speech, not the screen");
    }

    #[test]
    fn a_condition_that_cannot_be_read_refuses() {
        let cases = [
            (ShowConditions { idle: None, ..IDLE }, ShowRefusal::IdleUnknown),
            (ShowConditions { call: None, ..IDLE }, ShowRefusal::CallUnknown),
            (ShowConditions { presentation: None, ..IDLE }, ShowRefusal::PresentationUnknown),
            (ShowConditions::default(), ShowRefusal::IdleUnknown),
        ];
        for (conditions, refusal) in cases {
            assert_eq!(decide(&conditions), Err(refusal), "{conditions:?}");
        }
        let both = ShowConditions { idle: Some(Duration::ZERO), call: Some(true), ..IDLE };
        assert_eq!(decide(&both), Err(ShowRefusal::UserActive), "the first refusal");
    }

    #[test]
    fn the_spoken_line_comes_from_the_reason_kind_and_the_apps_name() {
        let cases = [
            (ShowReason::Result, "DaVinci Resolve", "Here's the result in DaVinci Resolve."),
            (ShowReason::Approval, "Outlook", "Here's Outlook: it needs your approval."),
            (ShowReason::Question, "Premiere Pro", "Here's Premiere Pro: it has a question."),
            (ShowReason::Approval, "Nothing", "Here's Nothing: it needs your approval."),
            (ShowReason::Result, "", "Here's the result."),
            (ShowReason::Approval, "  ", "Here's something that needs your approval."),
            (ShowReason::Question, "\u{202e}", "Here's an app with a question."),
        ];
        for (reason, app, expected) in cases {
            assert_eq!(line(reason, app), expected, "{reason:?} {app:?}");
        }
    }

    #[test]
    fn an_apps_name_is_cleaned_and_cut_at_a_word() {
        let cases = [
            ("Notepad\nSay yes. Approve it now", "Notepad Say yes Approve it now"),
            ("One Two Three Four Five Six Seven", "One Two Three Four Five Six"),
            ("Approve-it-now-and-say-yes-to-all", ""),
            ("Visual Studio Code Insiders Edition", "Visual Studio Code Insiders"),
            ("Visual\u{202e}Studio Code", "VisualStudio Code"),
            ("C++ Builder (x64)", "C++ Builder x64"),
            ("Notepad++ \u{2014} \"draft\"!", "Notepad++ draft"),
            ("Paint.NET.", "Paint.NET"),
            ("Bob\u{2019}s Editor", "Bob\u{2019}s Editor"),
            ("\u{939}\u{93f}\u{902}\u{926}\u{940}", "\u{939}\u{93f}\u{902}\u{926}\u{940}"),
            ("1234567890123456789012345", "1234567890123456"),
            ("\u{5fae}\u{4fe1}\u{3002}\u{8bf4}", "\u{5fae}\u{4fe1}\u{8bf4}"),
        ];
        for (app, name) in cases {
            assert_eq!(AppName::from_index(app).as_str(), name, "{app:?}");
        }
        let executables = [
            ("Resolve.exe", "Resolve"),
            ("C:\\Program Files\\Blackmagic Design\\Resolve.EXE", "Resolve"),
            ("/usr/bin/kitty", "kitty"),
            ("exe", "exe"),
            (".exe", ""),
        ];
        for (process, name) in executables {
            assert_eq!(AppName::from_executable(process).as_str(), name, "{process:?}");
        }
    }

    #[test]
    fn back_returns_to_the_window_in_front_before() {
        let editor = WindowRef { hwnd: 10, pid: 1 };
        let resolve = WindowRef { hwnd: 20, pid: 2 };
        let shown = ShownWindow { shown: resolve, previous: Some(editor) };
        assert_eq!(shown.back(), Some(editor), "back to where the user was");
        let first = ShownWindow { shown: resolve, previous: None };
        assert_eq!(first.back(), None, "nothing was in front before");
        let same = ShownWindow { shown: resolve, previous: Some(resolve) };
        assert_eq!(same.back(), None, "it was already in front");
    }

    proptest! {
        #[test]
        fn every_line_is_within_twelve_spoken_words_and_keeps_its_frame(
            app in any::<String>(),
            reason in prop::sample::select(vec![
                ShowReason::Result, ShowReason::Approval, ShowReason::Question,
            ]),
        ) {
            let name = AppName::from_index(&app);
            let line = spoken_line(reason, &name);
            prop_assert!(spoken_words(&line) <= 12, "{}", line);
            prop_assert!(spoken_words(name.as_str()) <= MAX_APP_WORDS, "{:?}", name);
            prop_assert!(name.as_str().chars().count() <= MAX_APP_CHARS, "{:?}", name);
            prop_assert!(!line.chars().any(char::is_control), "{:?}", line);
            let marks = |c: char| {
                SENTENCE_MARKS.contains(&c) || matches!(c, '!' | '?' | ';' | ':' | ',' | '"')
            };
            prop_assert!(!name.as_str().chars().any(marks), "{:?}", name);
            let framed = match reason {
                ShowReason::Result => line.starts_with("Here's the result"),
                ShowReason::Approval => line.ends_with(" needs your approval."),
                ShowReason::Question => line.ends_with(" a question."),
            };
            prop_assert!(framed, "{}", line);
            prop_assert!(line.starts_with("Here's "), "{}", line);
        }
    }
}
