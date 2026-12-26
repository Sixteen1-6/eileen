//! The texts that may wrap. The layout asks the engine that draws them how many lines each takes,
//! draws each as it asked about it, and keeps everything in its place whatever the engine answers.

use std::cell::RefCell;

use eileen_contracts::hud::{Corner, HudInput, HudIntent, HudPanel, HudState};
use eileen_contracts::ids::{SkillId, Untrusted};
use eileen_contracts::jobs::Tier;

use super::{
    DESKTOP, LAPTOP, NOW, access, all_in_place, bypass, crowded, ctx, first_run, greyed, state,
};
use crate::draw::{Frame, Item, Keep, Rect, Rgba, Text, Weight};
use crate::layout::words::{BODY, FINE, READ, READ_ON_PAGES, Shows, Words};
use crate::layout::{SCALE_RANGE, Screen, Standing, layout, right};
use crate::pages::Pages;
use crate::text::{Extent, FixedWidth, TextMeasure};

/// An engine that keeps what it is asked.
#[derive(Debug, Default)]
struct Asked(RefCell<Vec<(String, u32, u32, Weight)>>);

impl TextMeasure for Asked {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        self.0.borrow_mut().push((content.to_owned(), width, size, weight));
        FixedWidth.measure(content, width, size, weight)
    }
}

/// An engine with one answer.
#[derive(Debug)]
struct Always(Option<Extent>);

impl TextMeasure for Always {
    fn measure(&self, _: &str, _: u32, _: u32, _: Weight) -> Option<Extent> {
        self.0
    }
}

/// Every state whose strip has something to click, live words and the reveal's question, each at
/// a scale of `scale_pct`.
fn states(scale_pct: u16) -> Vec<HudState> {
    let mut states = access::states();
    let mut live = greyed(&"and then the other one ".repeat(9));
    live.is_final = false;
    states.push(HudState { heard: Some(live), ..state(Corner::TopRight) });
    states.push(HudState { first_run: Some(first_run::reveal()), ..state(Corner::TopRight) });
    for state in &mut states {
        state.layout.scale_pct = scale_pct;
    }
    states
}

fn texts(frame: &Frame) -> impl Iterator<Item = &Text> {
    frame.overlay.items.iter().chain(&frame.strip.items).filter_map(|item| match item {
        Item::Text(text) => Some(text),
        Item::Fill { .. }
        | Item::Stroke { .. }
        | Item::Icon { .. }
        | Item::Thumbnail { .. }
        | Item::Image { .. }
        | Item::Hit { .. }
        | Item::Turn { .. } => None,
    })
}

#[test]
fn a_text_is_drawn_with_the_width_size_and_weight_it_was_measured_with() {
    let mut several = 0;
    for scale_pct in [50, 75, 100, 107, 110, 125, 133, 150, 175, 300] {
        for (screen, mut state) in states(scale_pct)
            .into_iter()
            .flat_map(|state| [(DESKTOP, state.clone()), (LAPTOP, state)])
        {
            // An approval has room for two lines of its summary, whatever that takes.
            state.approvals.clear();
            let engine = Asked::default();
            let frame = layout(&state, Standing::Latest, &screen, NOW, &engine, Pages::default());
            let asked = engine.0.into_inner();
            let strip = frame.strip.bounds;
            let (mic, _) = frame.strip.hits().next().unwrap();
            let end = right(&strip) - (mic.x - strip.x);
            for text in texts(&frame) {
                assert!(right(&text.rect) <= end, "{scale_pct}%: {text:?} past the padding");
                let drawn = (text.content.clone(), text.rect.w, text.size, text.weight);
                let about = asked.iter().any(|(content, ..)| *content == text.content);
                let one_line = !about && text.max_lines == 1;
                assert!(one_line || asked.contains(&drawn), "{scale_pct}%: {drawn:?}");
                several += usize::from(text.max_lines > 1);
            }
        }
    }
    assert!(several > 500, "only {several} texts wrap");
}

#[test]
fn a_box_has_room_for_the_lines_the_engine_counts_up_to_its_own_limit() {
    let mut speaking = state(Corner::BottomRight);
    speaking.speaking = Some("Done.".to_owned());
    let height = |lines: Option<u32>| {
        let engine = Always(lines.map(|lines| Extent { lines, width: 40 }));
        let frame = layout(&speaking, Standing::Latest, &DESKTOP, NOW, &engine, Pages::default());
        let shown = texts(&frame).find(|text| text.content == "Done.").unwrap();
        (frame.overlay.bounds.h, shown.rect.h, shown.max_lines)
    };
    let heights = [Some(0), Some(1), Some(2), Some(3), Some(4), Some(u32::MAX), None].map(height);
    let (one, two, three) = ((34, 18, 1), (52, 36, 2), (70, 54, 3));
    assert_eq!(heights, [one, one, two, three, three, three, three]);
}

#[test]
fn a_line_wider_than_its_box_by_as_much_as_a_letter_does_not_show_whole() {
    // At 100 percent body text is 14 pixels high.
    for (width, shows) in
        [(200, Shows::Whole), (203, Shows::Whole), (204, Shows::Cut), (u32::MAX, Shows::Cut)]
    {
        let engine = Always(Some(Extent { lines: 2, width }));
        let words = Words::agreed("Send it", 200, BODY, 2, ctx(&engine));
        assert_eq!((words.shows(), words.lines()), (shows, 2), "{width} pixels on 200");
    }
}

#[test]
fn whatever_the_engine_answers_everything_stays_in_place() {
    let answers = [
        None,
        Some(Extent { lines: 0, width: 0 }),
        Some(Extent { lines: 1, width: u32::MAX }),
        Some(Extent { lines: 7, width: 90 }),
        Some(Extent { lines: u32::MAX, width: u32::MAX }),
    ];
    let short = Screen { work_area: Rect { x: 0, y: 0, w: 640, h: 90 }, dpi_pct: 200 };
    for answer in answers {
        for scale_pct in [SCALE_RANGE.0, 100, SCALE_RANGE.1] {
            for screen in [DESKTOP, LAPTOP, short] {
                for state in states(scale_pct) {
                    let engine = Always(answer);
                    let frame =
                        layout(&state, Standing::Latest, &screen, NOW, &engine, Pages::default());
                    all_in_place(&frame, &screen, &format!("{answer:?} at {scale_pct}%"));
                }
            }
        }
    }
}

#[test]
fn no_text_is_measured_or_drawn_past_what_is_read() {
    let long = "word ".repeat(12_000);
    let mut state = crowded(Corner::TopLeft);
    state.speaking = Some(long.clone());
    for is_final in [false, true] {
        let mut heard = greyed(&long);
        heard.is_final = is_final;
        state.heard = Some(heard);
        let engine = Asked::default();
        let frame = layout(&state, Standing::Latest, &DESKTOP, NOW, &engine, Pages::default());
        let asked = engine.0.into_inner();
        let asked = asked.iter().map(|(content, ..)| content.chars().count());
        let drawn = texts(&frame).map(|text| text.content.chars().count());
        let longest = asked.chain(drawn).max();
        assert_eq!(longest, Some(READ + 1), "with the ellipsis");
    }
}

/// What a text would be drawn as.
fn drawn(words: &Words) -> (String, u32, Keep) {
    let Item::Text(text) = words.draw(Rect::default(), Rgba([0; 4])) else { panic!("no text") };
    (text.content, text.max_lines, text.keep)
}

#[test]
fn a_text_that_is_not_read_to_its_end_does_not_fit() {
    let ctx = ctx(&FixedWidth);
    let new = |content: &str| Words::new(content, 304, BODY, 60, ctx);
    let all = "\u{e9}".repeat(READ);
    let words = new(&all);
    assert_eq!((drawn(&words), words.shows()), ((all.clone(), 56, Keep::First), Shows::Whole));
    let words = new(&format!("{all}s"));
    let cut = format!("{all}\u{2026}");
    assert_eq!((drawn(&words), words.shows()), ((cut, 56, Keep::First), Shows::Cut));
    let fits = |most: u32| Words::new(&all, 304, BODY, most, ctx).shows() == Shows::Whole;
    assert_eq!((fits(56), fits(55)), (true, false), "nor does one that needs a line more");
}

#[test]
fn someone_else_s_words_show_that_they_were_not_read_to_their_end() {
    let (all, more) = ("x".repeat(READ_ON_PAGES), "x".repeat(READ_ON_PAGES + 1));
    let question = |question: &str| HudPanel::SessionQuestion {
        id: 1,
        repo: None,
        question: Untrusted::new(question.to_owned()),
    };
    let calls = |did: &str| HudPanel::Bypassed {
        calls: vec![bypass::call(0, Tier::Consequential, did)],
        older: 0,
    };
    // Answers that are listed, because one says nothing.
    let answers = |answer: &str| HudPanel::Confirm {
        image: None,
        question: "Which one?".to_owned(),
        options: vec![answer.to_owned(), String::new()],
        id: 1,
    };
    let screen = Screen { work_area: Rect { h: 40_000, ..DESKTOP.work_area }, ..DESKTOP };
    let panels: [&dyn Fn(&str) -> HudPanel; 3] = [&question, &calls, &answers];
    for panel in panels {
        let ends = |said: &str| {
            let state = HudState { panel: Some(panel(said)), ..state(Corner::TopRight) };
            let frame =
                layout(&state, Standing::Latest, &screen, NOW, &FixedWidth, Pages::default());
            let content = texts(&frame).map(|text| text.content.clone());
            content.max_by_key(String::len).unwrap().trim_start_matches('x').to_owned()
        };
        assert_eq!([ends(&all), ends(&more)], ["", "\u{2026}"]);
    }
}

#[test]
fn a_text_that_cannot_be_laid_out_does_not_fit_its_room() {
    let engine = Always(None);
    let words = Words::new("one two", 304, BODY, 3, ctx(&engine));
    assert_eq!(
        (drawn(&words), words.shows()),
        (("one two".to_owned(), 3, Keep::First), Shows::Cut)
    );
}

#[test]
fn a_reply_that_cannot_be_laid_out_is_no_longer_than_a_question_may_be() {
    let reply = Some(HudPanel::Markdown(Untrusted::new("one two".to_owned())));
    let state = HudState { panel: reply, ..state(Corner::TopRight) };
    let frame = layout(&state, Standing::Latest, &DESKTOP, NOW, &Always(None), Pages::default());
    let lines = texts(&frame).find(|text| text.content == "one two").map(|text| text.max_lines);
    assert_eq!((lines, frame.strip.turns().count()), (Some(24), 0), "and has no empty pages");
}

#[test]
fn a_draft_with_a_line_that_is_not_read_to_its_end_cannot_be_approved() {
    let engine = Always(Some(Extent { lines: 1, width: 10 }));
    let approves = |chars: usize| {
        let skill = SkillId::new("resolve-goto-15").unwrap();
        let text = Untrusted::new("x".repeat(chars));
        let panel = HudPanel::DraftReview { skill, text, held_lines: Vec::new() };
        let state = HudState { panel: Some(panel), ..state(Corner::TopRight) };
        let frame = layout(&state, Standing::Latest, &DESKTOP, NOW, &engine, Pages::default());
        frame.strip.hits().any(|(_, input)| matches!(input, HudInput::ApproveDraft { .. }))
    };
    assert!(approves(READ_ON_PAGES), "all that is read");
    assert!(!approves(READ_ON_PAGES + 1), "even when the engine finds room for what was read");
}

#[test]
fn live_words_leave_from_the_start_only_now_and_then() {
    let newest = |said: &str| drawn(&Words::newest(said, 304, FINE, 2, ctx(&FixedWidth)));
    assert_eq!(newest("open the"), ("open the".to_owned(), 1, Keep::Last));
    let said: String = ('a'..='z').cycle().take(2 * READ).collect();
    let mut starts = Vec::new();
    for count in 1..=said.len() {
        let said = said.get(..count).unwrap();
        let (shown, ..) = newest(said);
        assert!(said.ends_with(&shown), "the newest part");
        starts.push(count - shown.len());
    }
    starts.dedup();
    assert_eq!(starts, [0, 500, 1_000, 1_500, 2_000], "so their lines hold still in between");
    let fits = |count: usize| {
        let said = said.get(..count).unwrap();
        Words::newest(said, 304, FINE, u32::MAX, ctx(&FixedWidth)).shows() == Shows::Whole
    };
    assert_eq!((fits(READ), fits(READ + 1)), (true, false), "without their start they do not fit");
}

#[test]
fn an_intent_s_label_is_as_wide_as_its_bold_words() {
    let mut state = state(Corner::BottomRight);
    let rect = Rect { x: 400, y: 300, w: 80, h: 24 };
    state.intent = Some(HudIntent { rect, label: "Save".to_owned() });
    let width = |engine: &dyn TextMeasure| {
        let frame = layout(&state, Standing::Latest, &DESKTOP, NOW, engine, Pages::default());
        texts(&frame).find(|text| text.content == "Save").map(|text| (text.rect.w, text.weight))
    };
    let engine = Asked::default();
    assert_eq!(width(&engine), Some((29, Weight::Bold)), "four characters of 7.2 pixels");
    let asked = engine.0.into_inner();
    assert!(asked.contains(&("Save".to_owned(), u32::MAX, 12, Weight::Bold)), "{asked:?}");
    assert_eq!(width(&Always(None)), Some((304, Weight::Bold)), "a panel's when nobody can say");
}
