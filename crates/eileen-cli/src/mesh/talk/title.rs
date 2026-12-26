//! The title of the terminal's window, which [`Talk::title`](super::Talk::title) sets and gives
//! back. No IO: this says what to write.
//!
//! - **What stood there before comes back.** A terminal that keeps titles is told to keep the old
//!   one first and to take it back at the end. Most of the others read an empty title as the one
//!   they had at first. So both are written, and no window goes on saying what is over.
//! - **A program that is killed gives nothing back.** Its last title stands until the shell or the
//!   next program sets one.
//! - **Nothing in a title ends it.** Control characters are left out, and so is all that hides. GNU
//!   Screen cuts a character beyond ASCII to one byte, which can be a control character, so it gets
//!   a `?` for each.
//! - **A console has no title**, and would show one as text. So would a terminal that does not say
//!   what it is.
//!
//! # Prior art
//!
//! Read on 2026-12-25.
//!
//! - neovim (eb2e20ec92, `src/nvim/tui/tui.c`) has the terminal keep the old title and take it back
//!   (xterm's `CSI 22 t` and `CSI 23 t`), and asks terminfo whether there is a title at all.
//! - Codex (openai/codex f8cc658d46, `codex-rs/tui/src/terminal_title.rs`) gives none back, since
//!   not every terminal can, and leaves an empty one. It leaves out what hides, and writes ASCII
//!   under GNU Screen.
//! - tmux, kitty and Alacritty keep titles. wezterm (5bd1a6af07, `term/src/terminalstate/mod.rs`)
//!   and Windows Terminal (105bb39c99, `src/cascadia/TerminalCore/TerminalApi.cpp`) do not, and the
//!   latter reads an empty one as its first.
//! - Better here: both ways are taken, so none of these goes on with a title that is over.

use std::ffi::OsString;

use crate::mesh::asks::is_seen;

/// Has the terminal keep the titles of its window and its tab.
const KEEP: &str = "\x1b[22;0t";
/// Has it take back the ones that it kept last.
const TAKE_BACK: &str = "\x1b[23;0t";
/// The most characters of a title. No tab has room for so many.
const MOST: usize = 200;

/// The title of a window.
#[derive(Debug)]
pub(super) struct Title {
    /// Whether it can only have ASCII in it.
    ascii: bool,
    /// Eileen's own that stands there.
    stands: Option<String>,
}

impl Title {
    /// That of the terminal that a program with these variables writes to, if it has one.
    pub(super) fn of(var: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let kind = var("TERM")?;
        // GNU Screen sets this one for all that runs in it.
        has_title(kind.to_str()?).then(|| Self { ascii: var("STY").is_some(), stands: None })
    }

    /// What to write for this title to stand there, or for `None` the one that stood there before
    /// Eileen's first. Nothing where it stands there already.
    pub(super) fn turn(&mut self, title: Option<&str>) -> Option<String> {
        let title = title.map(|title| self.fit(title));
        if title == self.stands {
            return None;
        }
        let written = match &title {
            Some(title) if self.stands.is_none() => format!("{KEEP}{}", sequence(title)),
            Some(title) => sequence(title),
            None => format!("{}{TAKE_BACK}", sequence("")),
        };
        self.stands = title;
        Some(written)
    }

    /// What of `title` this window can show.
    fn fit(&self, title: &str) -> String {
        let seen = title.chars().filter(|c| is_seen(*c)).take(MOST);
        seen.map(|c| if self.ascii && !c.is_ascii() { '?' } else { c }).collect()
    }
}

/// What sets the title of a window and its tab.
fn sequence(title: &str) -> String {
    format!("\x1b]0;{title}\x07")
}

/// Whether a terminal that says it is of this `kind` stands in a window with a title.
fn has_title(kind: &str) -> bool {
    let is_number = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit());
    // As `vt220`, which a serial line says of itself. `vte` is one in a window.
    let is_old = kind.strip_prefix("vt").is_some_and(is_number);
    let has_none = ["dumb", "eterm", "linux"].iter().any(|none| kind.starts_with(none));
    !kind.is_empty() && !is_old && !has_none
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title under a terminal of this kind, in GNU Screen or not.
    fn title(kind: &str, in_screen: bool) -> Option<Title> {
        Title::of(|name| match name {
            "TERM" => Some(kind.into()),
            "STY" => in_screen.then(|| "4711.pts-0.studio".into()),
            other => panic!("{other}"),
        })
    }

    #[test]
    fn the_title_that_stood_there_before_comes_back() {
        let mut shown = title("xterm-256color", false).unwrap();
        assert_eq!(shown.turn(None), None, "there is nothing to give back");
        for _ in 0..2 {
            let first = shown.turn(Some("42 minutes left"));
            assert_eq!(first.as_deref(), Some("\x1b[22;0t\x1b]0;42 minutes left\x07"));
            assert_eq!(shown.turn(Some("42 minutes left")), None, "it stands there already");
            // The old one is kept once.
            let next = shown.turn(Some("41 minutes left"));
            assert_eq!(next.as_deref(), Some("\x1b]0;41 minutes left\x07"));
            assert_eq!(shown.turn(None).as_deref(), Some("\x1b]0;\x07\x1b[23;0t"));
            assert_eq!(shown.turn(None), None);
        }
    }

    #[test]
    fn nothing_in_a_title_ends_it_or_hides() {
        let says = "a\x07b\x1b\\c\u{9c}d\n\r\te\u{202e}\u{200b}\u{7f} “Büro” «U+202E» 東京";
        let long = "é".repeat(1_000);
        let hides = "\u{200b}".repeat(200) + "42 minutes left";
        for (in_screen, says, shows) in [
            (false, says, "ab\\cde “Büro” «U+202E» 東京"),
            (true, says, "ab\\cde ?B?ro? ?U+202E? ??"),
            (false, &long, &"é".repeat(200)),
            (true, &long, &"?".repeat(200)),
            (false, &hides, "42 minutes left"),
        ] {
            let written = title("screen", in_screen).unwrap().turn(Some(says));
            assert_eq!(written, Some(format!("\x1b[22;0t\x1b]0;{shows}\x07")));
        }
    }

    #[test]
    fn only_a_terminal_in_a_window_has_a_title() {
        for kind in ["xterm", "screen.xterm-256color", "tmux-256color", "vte-256color", "a-new-one"]
        {
            assert!(title(kind, false).is_some(), "{kind}");
        }
        for kind in ["", "dumb", "eterm-color", "linux", "linux-16color", "vt100", "vt220"] {
            assert!(title(kind, false).is_none(), "{kind}");
        }
        assert!(Title::of(|_| None).is_none());
    }
}
