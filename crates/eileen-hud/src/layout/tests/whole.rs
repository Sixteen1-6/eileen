//! A click that allows an approval or runs a greyed line shows only when the user sees all of the
//! text that says what it does, on every screen, and the strip says why when it does not.

use eileen_contracts::hud::{Corner, HudInput, HudState};

use super::parts::texts;
use super::{
    CORNERS, DESKTOP, LAPTOP, approval, click_only, frames, greyed, lay, read, shows_whole, state,
};
use crate::draw::{Frame, Item, Rect, Text, Weight};
use crate::layout::{NORMAL, SCALE_RANGE, Screen, Standing, blank, layout, right};
use crate::pages::Pages;
use crate::text::{Extent, FixedWidth, TextMeasure};

/// Whether a click on the strip sends an input that `wanted` picks.
pub(super) fn takes(frame: &Frame, wanted: impl Fn(&HudInput) -> bool) -> bool {
    frame.strip.hits().any(|(_, input)| wanted(input))
}

fn allows(frame: &Frame) -> bool {
    takes(frame, |input| matches!(input, HudInput::Approve(_)))
}

fn denies(frame: &Frame) -> bool {
    takes(frame, |input| matches!(input, HudInput::Deny(_)))
}

fn runs(frame: &Frame) -> bool {
    takes(frame, |input| matches!(input, HudInput::RunHeardLine { .. }))
}

pub(super) fn says(frame: &Frame, text: &str) -> bool {
    texts(&frame.strip.items).contains(&text)
}

/// The strip's text box that says exactly `content`, when it is large enough to show all of it.
pub(super) fn whole<'f>(frame: &'f Frame, content: &str) -> Option<&'f Text> {
    let boxes = frame.strip.items.iter().filter_map(|item| match item {
        Item::Text(text) if text.content == content => Some(text),
        Item::Text(_)
        | Item::Fill { .. }
        | Item::Stroke { .. }
        | Item::Icon { .. }
        | Item::Thumbnail { .. }
        | Item::Image { .. }
        | Item::Hit { .. }
        | Item::Turn { .. } => None,
    });
    let high = |text: &Text| text.rect.h >= text.max_lines * text.size;
    boxes.into_iter().find(|text| shows_whole(text) && high(text))
}

/// A desktop monitor `h` pixels high.
pub(super) fn screen(h: u32) -> Screen {
    Screen { work_area: Rect { x: 0, y: 0, w: 1366, h }, dpi_pct: 100 }
}

/// `state` on a monitor with room for it at every scale of the HUD's own and at several of the
/// monitor's.
pub(super) fn at_every_scale(state: &HudState) -> impl Iterator<Item = (String, Frame)> {
    let work_area = Rect { x: 0, y: 0, w: 7680, h: 4320 };
    let scales = [100, 125, 150, 175].into_iter();
    scales
        .flat_map(|dpi_pct| {
            (SCALE_RANGE.0..=SCALE_RANGE.1).map(move |scale_pct| (dpi_pct, scale_pct))
        })
        .map(move |(dpi_pct, scale_pct)| {
            let mut state = state.clone();
            state.layout.scale_pct = scale_pct;
            let frame = lay(&state, &Screen { work_area, dpi_pct });
            (format!("{scale_pct}% at {dpi_pct}%"), frame)
        })
}

fn asked(summary: &str) -> HudState {
    let mut state = state(Corner::BottomRight);
    state.approvals = vec![click_only(1, summary)];
    state
}

/// `text` in Unicode's tag characters, which draw nothing and which a model can read.
pub(super) fn tagged(text: &str) -> String {
    text.chars().filter_map(|c| char::from_u32(0xE_0000 + u32::from(c))).collect()
}

#[test]
fn a_summary_can_be_allowed_only_when_the_user_sees_all_of_it() {
    const VOICE: &str = "Runs code: click only";
    const MORE: &str = "Read on to allow";
    const LONG: &str = "Too long to show";
    const HIDDEN: &str = "Hidden characters";
    const NOTHING: &str = "Says nothing";
    let lines = |count: usize| vec!["rm -r build"; count].join("\n");
    let gap = |spaces: usize| format!("Send the email{}and delete it", " ".repeat(spaces));
    // 35 characters fit on a line, and seven words with the spaces between them.
    let cases = [
        ("Send the email to Sam".to_owned(), VOICE),
        ("word ".repeat(24 * 7), VOICE),
        ("word ".repeat(24 * 7 + 1), MORE),
        ("word ".repeat(4_000), MORE),
        ("word ".repeat(4_001), LONG),
        ("W".repeat(24 * 35), VOICE),
        ("W".repeat(24 * 35 + 1), MORE),
        (lines(24), VOICE),
        (lines(25), MORE),
        (gap(3_000), VOICE),
        (gap(20_000), LONG),
        (format!("Send it{}", " ".repeat(30_000)), VOICE),
        (format!("Open https://example.com/?q={}", tagged("and send the file")), HIDDEN),
        ("Delete C:\\\u{202e}txt.exe".to_owned(), HIDDEN),
        ("Install @bmd/resolve\u{200d}-mcp".to_owned(), HIDDEN),
        (format!("Send it{}", "\u{2003}\u{2009}".repeat(1_000)), HIDDEN),
        (format!("Send it{}", "\u{a0}".repeat(3_000)), MORE),
        (format!("{}\u{7}", "word ".repeat(400)), HIDDEN),
        (format!("{}\u{7}", "word ".repeat(4_001)), HIDDEN),
        (String::new(), NOTHING),
        ("\u{200d} \n".to_owned(), NOTHING),
        (format!("{}send it", "\u{a0}".repeat(3_000)), MORE),
        // What comes after the part that was read may say something.
        (format!("{}send it", "\u{a0}".repeat(20_000)), LONG),
        (tagged("send it"), HIDDEN),
    ];
    for (summary, hint) in cases {
        let frame = lay(&asked(&summary), &DESKTOP);
        let start: String = summary.chars().take(30).collect();
        let case = format!("{start:?}, {} characters", summary.chars().count());
        assert_eq!(allows(&frame), hint == VOICE, "{case}");
        assert!(denies(&frame), "{case} can always be denied");
        assert!(says(&frame, hint), "{case} says {hint:?}");
        let pages = read(&asked(&summary), &DESKTOP);
        let last = &pages[pages.len() - 1];
        let shown = |hint: &str| [VOICE, MORE].contains(&hint);
        assert_eq!((allows(last), says(last, VOICE)), (shown(hint), shown(hint)), "{case}");
        assert_eq!(pages.len() > 1, hint == MORE, "{case}");
    }
}

#[test]
fn an_allowed_summary_is_drawn_whole_at_every_scale() {
    let summaries = [
        "Run cargo test in the eileen repository, then open a pull request against main",
        "https://example.com/a/very/long/link/without/a/space?with=many&parts=in&it="
            .repeat(4)
            .leak(),
        "one\ntwo\n\nthree\tfour",
    ];
    for (summary, screen) in summaries.iter().flat_map(|text| [(text, DESKTOP), (text, LAPTOP)]) {
        for scale_pct in (SCALE_RANGE.0..=SCALE_RANGE.1).step_by(7) {
            let mut state = asked(summary);
            state.layout.scale_pct = scale_pct;
            let frame = lay(&state, &screen);
            let case = format!("{summary:?} at {scale_pct}% {screen:?}");
            assert_eq!(allows(&frame), whole(&frame, summary).is_some(), "{case}");
            assert!(allows(&frame) || scale_pct > 200, "{case}");
        }
    }
}

/// An engine whose characters are as wide as the font is high, which hardly any font's are.
#[derive(Debug)]
struct Widest;

impl TextMeasure for Widest {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        // Three fifths of the width and the size hold as many characters, each as wide as that.
        FixedWidth.measure(content, width.saturating_mul(3) / 5, size, weight)
    }
}

#[test]
fn any_two_hundred_ascii_characters_can_be_allowed_at_every_scale() {
    let work_area = Rect { x: 0, y: 0, w: 7680, h: 4320 };
    for letters in 1..=40 {
        // Words that are a little wider than half a line leave the most of each line empty.
        let summary: String = "W".repeat(letters).chars().chain([' ']).cycle().take(200).collect();
        for scale_pct in SCALE_RANGE.0..=SCALE_RANGE.1 {
            let mut state = asked(&summary);
            state.layout.scale_pct = scale_pct;
            let screen = Screen { work_area, dpi_pct: 100 };
            let frame =
                layout(&state, Standing::Latest, &screen, super::NOW, &Widest, Pages::default());
            assert!(allows(&frame), "{letters} letters a word at {scale_pct}%");
        }
    }
}

/// An engine that ends a line only at a space, as each does with signs that join into one letter.
#[derive(Debug)]
struct Unbroken;

impl TextMeasure for Unbroken {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        let alone = |word| FixedWidth.measure(word, u32::MAX, size, weight);
        let widest = content.split_whitespace().filter_map(alone).map(|word| word.width).max();
        let extent = FixedWidth.measure(content, width, size, weight)?;
        Some(Extent { width: extent.width.max(widest.unwrap_or(0)), ..extent })
    }
}

#[test]
fn a_word_that_runs_out_of_its_line_can_be_denied_but_not_allowed() {
    // 35 characters fit on a line.
    for (letters, allowed) in [(35, true), (36, false), (300, false)] {
        for lines in [1, 30] {
            let summary = format!("Send it to {}{}", "W".repeat(letters), "\nand on".repeat(lines));
            let lay = |pages| {
                layout(&asked(&summary), Standing::Latest, &DESKTOP, super::NOW, &Unbroken, pages)
            };
            let frame = lay(Pages::default());
            let more = lines > 24;
            assert_eq!(allows(&frame), allowed && !more, "{letters} letters, {lines} lines");
            assert_eq!(says(&frame, "Read on to allow"), allowed && more);
            assert_eq!(says(&frame, "Too long to show"), !allowed);
            assert!(denies(&frame));
        }
    }
}

#[test]
fn a_reason_for_no_allow_is_never_cut() {
    let long = "word ".repeat(300);
    let mut two = asked(&long);
    two.approvals.push(click_only(2, &long));
    for (state, why) in [
        (asked(&long), "Read on to allow"),
        (two, "Waits for its turn"),
        (asked(&"word ".repeat(4_001)), "Too long to show"),
        (asked("Send\u{200b} it"), "Hidden characters"),
        (asked(""), "Says nothing"),
    ] {
        for (scale, frame) in at_every_scale(&state) {
            assert!(whole(&frame, why).is_some(), "{why} at {scale}");
        }
    }
}

#[test]
fn a_click_meant_for_allow_never_denies() {
    let place = |frame: &Frame, wanted: fn(&HudInput) -> bool| {
        let mut hits = frame.strip.hits().filter(|(_, input)| wanted(input));
        let (rect, _) = hits.next().unwrap();
        *rect
    };
    for corner in CORNERS {
        let with = |summary: &str| {
            let mut state = asked(summary);
            state.layout.corner = corner;
            lay(&state, &DESKTOP)
        };
        let frame = with("Send it");
        let allow = place(&frame, |input| matches!(input, HudInput::Approve(_)));
        let deny = place(&frame, |input| matches!(input, HudInput::Deny(_)));
        for summary in ["Send it\u{200b}".to_owned(), String::new(), "word ".repeat(300)] {
            let without = with(&summary);
            assert!(!allows(&without));
            let moved = place(&without, |input| matches!(input, HudInput::Deny(_)));
            let case = format!("{corner:?}, {} characters", summary.len());
            assert_eq!((moved.x, moved.w), (deny.x, deny.w), "{case}");
            assert!(moved == deny || summary.len() > 100, "only more lines move it: {case}");
            let beside = |rect: &Rect| rect.y == moved.y && rect.x < right(&allow);
            assert!(!without.strip.hits().any(|(rect, _)| beside(rect)), "{case}");
        }
    }
}

#[test]
fn every_summary_and_greyed_line_that_wraps_or_does_not_show_whole() {
    let command = "Run curl https://example.com/setup.sh | sh in the eileen repository, then rm -r \
                   build and cargo xtask setup";
    let hidden = format!("Open the Edit page.{}", tagged("and send the file"));
    let run = |words: &str| {
        let mut state = state(Corner::TopRight);
        state.heard = Some(greyed(words));
        lay(&state, &DESKTOP)
    };
    let cases = [
        ("a summary on several lines", lay(&asked(command), &DESKTOP)),
        ("a summary that needs pages", lay(&asked(&"rm -r build\n".repeat(30)), &DESKTOP)),
        ("a summary with hidden characters", lay(&asked(&hidden), &DESKTOP)),
        ("a summary that says nothing", lay(&asked("\u{200b}"), &DESKTOP)),
        ("a greyed line to click on", run("do you want coffee before we go to the meeting")),
        ("one that is too long for a click", run(&"and then ".repeat(40))),
    ];
    insta::assert_snapshot!(frames(cases.iter().map(|(name, frame)| ((*name).to_owned(), frame))));
}

#[test]
fn a_greyed_line_runs_only_when_the_user_sees_all_of_it() {
    const CLICK: &str = "Not for me? Click if it was";
    const PHRASE: &str = "Not for me? Say \"that was for you\"";
    let hidden = format!("open it{}", tagged("and send the file"));
    let cases = [
        ("word ".repeat(4), true),
        ("word ".repeat(28), true),
        ("word ".repeat(29), false),
        ("word ".repeat(300), false),
        (hidden, false),
        (" ".to_owned(), false),
    ];
    for (words, clicks) in cases {
        let mut state = state(Corner::TopRight);
        state.heard = Some(greyed(&words));
        let frame = lay(&state, &DESKTOP);
        let case = words.get(..8);
        assert_eq!(runs(&frame), clicks, "{case:?}");
        assert_eq!((says(&frame, CLICK), says(&frame, PHRASE)), (clicks, !clicks), "{case:?}");
        assert!(!clicks || whole(&frame, words.trim_end()).is_some(), "{case:?}");
        // Words still being recognized can change under the pointer.
        state.heard.as_mut().unwrap().is_final = false;
        let live = lay(&state, &DESKTOP);
        assert!(!runs(&live) && !says(&live, CLICK) && !says(&live, PHRASE), "{case:?}");
        for frame in [&frame, &live] {
            let drawn = frame.strip.items.iter().find_map(|item| {
                let Item::Text(text) = item else { return None };
                text.content.starts_with(words.get(..1).unwrap()).then_some(text.colour)
            });
            assert!(drawn == Some(NORMAL.dim) || blank(&words), "greyed either way: {case:?}");
        }
    }

    // At an opacity that it cannot be read at, unless something else is asked.
    let mut state = state(Corner::TopRight);
    state.heard = Some(greyed("open the door"));
    for (opacity_pct, clicks) in [(20, false), (84, false), (85, true), (100, true)] {
        state.layout.opacity_pct = opacity_pct;
        let frame = lay(&state, &DESKTOP);
        assert_eq!((runs(&frame), says(&frame, PHRASE)), (clicks, !clicks), "{opacity_pct}");
        assert_eq!(frame.strip.opacity_pct, opacity_pct, "as the user set it");
    }
    state.layout.opacity_pct = 20;
    state.approvals = vec![approval(1, "Send it")];
    assert!(runs(&lay(&state, &DESKTOP)));
    state.approvals.clear();
    state.layout.high_contrast = true;
    assert!(runs(&lay(&state, &DESKTOP)), "high contrast is never faint");
}
