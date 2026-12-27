//! A panel without room for all of it shows in pages. Put together they say everything once and in
//! order, what belongs together is on one page, and nothing moves when a page turns.

use eileen_contracts::hud::{Corner, Credit, HudInput, HudPanel, HudState};
use eileen_contracts::ids::{Personal, Untrusted};
use eileen_contracts::jobs::Tier;
use eileen_contracts::machine::FitSource;
use eileen_contracts::record::BlobRef;

use super::parts::texts;
use super::whole::{screen, whole};
use super::{
    NOW, after, all_in_place, bypass, frames, lay, lay_at, machine, panels, picks, read, state,
    turn,
};
use crate::draw::{Frame, Item, Keep, Weight};
use crate::layout::strip::CONTROL;
use crate::layout::{GAP, LINE, NORMAL, SMALL, Screen, Standing, bottom, layout, span};
use crate::pages::Pages;
use crate::text::{Extent, FixedWidth, TextMeasure};

/// The lowest work area that has room for the answers of every question here on one page.
pub(super) const LOW: u32 = 270;

pub(super) fn with(panel: HudPanel, corner: Corner) -> HudState {
    HudState { panel: Some(panel), ..state(corner) }
}

fn reply(text: &str) -> HudState {
    with(HudPanel::Markdown(Untrusted::new(text.to_owned())), Corner::TopRight)
}

/// Every panel, and long ones of the kinds that have a text, a list or a button.
pub(super) fn every_panel() -> Vec<(&'static str, HudPanel)> {
    let mut all = panels::all();
    all.extend(picks::all());
    let sentence = "The export stopped, because the disk was full. ".repeat(30);
    all.extend([
        ("machine", HudPanel::Machine(machine::owners_shape())),
        ("common settings", HudPanel::CommonSettings),
        ("a long reply", HudPanel::Markdown(Untrusted::new(REPLY.repeat(4)))),
        ("a long draft", picks::with_line(REPLY, vec![2, 5, 8])),
        ("a long draft held whole", picks::with_line(REPLY, Vec::new())),
        ("a long error", HudPanel::Error { id: 7, sentence, fix_label: Some("Fix".to_owned()) }),
    ]);
    all
}

/// Every panel on work areas from one `low` pixels high to one with room for most of them, page by
/// page.
fn every_read(low: u32) -> impl Iterator<Item = (String, Screen, HudState, Vec<Frame>)> {
    every_panel().into_iter().flat_map(move |(name, panel)| {
        (low..1_000).step_by(11).map(move |h| {
            let corner = if h % 2 == 0 { Corner::TopRight } else { Corner::BottomLeft };
            let (state, screen) = (with(panel.clone(), corner), screen(h));
            let pages = read(&state, &screen);
            (format!("{name} on {h}"), screen, state, pages)
        })
    })
}

const REPLY: &str = "# The render\n\nIt finished in 4 minutes, and the file is in Videos. It has the \
                     new title, the music under the second scene is a little quieter now, and I \
                     left the old version beside it in case you want to compare the two of them.\n\n\
                     ## What changed\n- The title is the one from your notes\n- 1080p, 24 frames a \
                     second\n- 312 MB, so it can go into an email only as a link\n\nSay \"play \
                     it\" to see it.\n";

/// Something that a panel shows under its title.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Shown {
    /// This many lines of a text, from the one with this number on.
    Text {
        said: String,
        from: u32,
        lines: u32,
        heading: bool,
    },
    Image(BlobRef),
    Click(HudInput),
}

/// The top of the row that turns the page.
fn row(frame: &Frame) -> Option<i32> {
    frame.strip.turns().next().map(|(rect, _)| rect.y)
}

/// The panel under its title, in the order that it is read in, without the row that turns its page.
fn under_title(frame: &Frame) -> Vec<&Item> {
    let hit = |wanted| frame.strip.hits().find(|(_, input)| **input == wanted).unwrap().0;
    let (mic, title) = (hit(HudInput::Mute), hit(HudInput::DismissPanel));
    let after = [row(frame), Some(mic.y)].into_iter().flatten().filter(|y| *y > title.y).min();
    let under = |item: &&Item| {
        let y = item.rect().y;
        y >= bottom(title) && after.is_none_or(|after| y < after)
    };
    let mut items: Vec<_> = frame.strip.items.iter().filter(under).collect();
    items.sort_by_key(|item| (item.rect().y, item.rect().x));
    items
}

/// The room on a page under all that it shows, without the gap over the row that turns it.
fn left(page: &Frame) -> u32 {
    let last = under_title(page).into_iter().map(|item| bottom(item.rect())).max();
    span(last.unwrap(), row(page).unwrap()) - GAP
}

/// What the panel shows under its title, in the order that it is read in, without the row that
/// turns its page.
pub(super) fn shown(frame: &Frame) -> Vec<Shown> {
    let shown = under_title(frame).into_iter().filter_map(|item| match item {
        Item::Text(text) => {
            let from = if let Keep::From(from) = text.keep { from } else { 0 };
            let heading =
                (text.size, text.weight, text.colour) == (SMALL, Weight::Bold, NORMAL.dim);
            let said = text.content.clone();
            Some(Shown::Text { said, from, lines: text.max_lines, heading })
        }
        Item::Image { blob, .. } => Some(Shown::Image(blob.clone())),
        Item::Hit { input, .. } => Some(Shown::Click(input.clone())),
        Item::Fill { .. }
        | Item::Stroke { .. }
        | Item::Icon { .. }
        | Item::Thumbnail { .. }
        | Item::Turn { .. } => None,
    });
    shown.collect()
}

/// Where a page goes on with a text that began on an earlier one.
fn goes_on(page: &[Shown]) -> Option<usize> {
    page.iter().position(|item| matches!(item, Shown::Text { from: 1.., .. }))
}

/// The pages put together: a text that goes on is one with its start, and what stands above it or
/// beside it, such as the head of a row, has to be what stood there on the page before.
fn together(pages: &[Frame]) -> Vec<Shown> {
    let mut all = Vec::new();
    for page in pages {
        let mut page = shown(page);
        if let Some(at) = goes_on(&page) {
            let start = all.pop();
            let repeated: Vec<_> = page.drain(..at).collect();
            assert!(all.ends_with(&repeated), "{repeated:?} after {all:?}");
            let Some(Shown::Text { said, from, lines, heading }) = start else {
                panic!("{:?} after {start:?}", page[0])
            };
            let Shown::Text { said: rest, from: at, lines: more, .. } = &page[0] else { panic!() };
            assert_eq!((rest, *at), (&said, lines), "no line left out or shown twice");
            page[0] = Shown::Text { said, from, lines: lines + more, heading };
        }
        all.extend(page);
    }
    all
}

#[test]
fn the_pages_of_every_panel_say_all_of_it_once_and_in_order() {
    let mut most = 0;
    for (case, _, state, pages) in every_read(LOW) {
        assert_eq!(together(&pages), shown(&lay(&state, &screen(9_000))), "{case}");
        most = most.max(pages.len());
    }
    assert!(most > 9, "{most} pages");
}

#[test]
fn a_panel_shows_whole_as_soon_as_there_is_room_for_all_of_it() {
    for (name, panel) in every_panel() {
        let state = with(panel, Corner::TopRight);
        let all = lay(&state, &screen(9_000)).strip;
        let fits = all.bounds.h + 2 * u32::try_from(all.bounds.y).unwrap();
        assert_eq!(lay(&state, &screen(fits)).strip, all, "{name} on {fits}");
        assert_ne!(lay(&state, &screen(fits - 1)).strip, all, "{name} on a pixel less");
    }
}

#[test]
fn nothing_moves_when_a_page_turns() {
    for (case, screen, state, pages) in every_read(LOW) {
        let place = |page: &Frame, next: bool| {
            page.strip.turns().find(|(_, turn)| turn.next == next).map(|(rect, _)| *rect)
        };
        let first = &pages[0];
        for (page, number) in pages.iter().zip(1..) {
            let windows = [first, page].map(|page| (page.strip.bounds, &page.overlay));
            assert_eq!(windows[0], windows[1], "{case}");
            let (back, next) = (place(page, false), place(page, true));
            assert_eq!(
                back,
                place(&pages[pages.len() - 1], false).filter(|_| number > 1),
                "{case}"
            );
            assert_eq!(next, place(first, true).filter(|_| number < pages.len()), "{case}");
            let count = format!("Page {number} of {}", pages.len());
            let counted = texts(&page.strip.items).contains(&count.as_str());
            assert_eq!(counted, pages.len() > 1, "{case}");
            if let Some(back) = turn(page, false) {
                assert_eq!(lay_at(&state, &screen, after(back)), pages[number - 2], "{case}");
            }
        }
    }
}

#[test]
fn what_belongs_together_is_on_one_page() {
    // With room for a question's last line over its answers.
    let low = LOW + LINE + GAP;
    let mut inside = 0;
    for (case, _, _, pages) in every_read(low) {
        let pages: Vec<_> = pages.iter().map(shown).collect();
        for (page, next) in pages.iter().zip(pages.iter().skip(1)) {
            let heading = matches!(page.last(), Some(Shown::Text { heading: true, .. }));
            assert!(!heading, "{case}: a heading ends a page");
            let answers = match next.first() {
                Some(Shown::Click(input)) => {
                    !case.starts_with("voice") && !matches!(input, HudInput::Answer { id: 42, .. })
                }
                Some(Shown::Text { .. } | Shown::Image(_)) | None => false,
            };
            assert!(!answers, "{case}: a page starts with a button and without what it answers");
            let cut = goes_on(next);
            assert!([None, Some(0)].contains(&cut), "{case}: a row that has room on a page is cut");
            inside += usize::from(cut.is_some());
        }
    }
    assert!(inside > 50, "{inside} pages go on with a text");
}

#[test]
fn a_page_ends_in_the_middle_of_a_text_only_when_it_is_full() {
    let question = Untrusted::new("Which of the two files should I keep? ".repeat(12));
    let repo = Some(Personal::new("eileen".to_owned()));
    let question = HudPanel::SessionQuestion { id: 7, repo, question };
    let mut full = 0;
    for panel in [HudPanel::Markdown(Untrusted::new(REPLY.repeat(4))), question] {
        let state = with(panel, Corner::TopRight);
        for h in LOW..LOW + 200 {
            let pages = read(&state, &screen(h));
            for (page, next) in pages.iter().zip(pages.iter().skip(1)) {
                let next = &shown(next)[0];
                if matches!(next, Shown::Text { heading: false, .. }) {
                    assert!(left(page) < GAP + LINE, "{h}: {} left before {next:?}", left(page));
                    full += 1;
                }
            }
        }
    }
    assert!(full > 400, "{full} pages");
}

#[test]
fn a_question_is_cut_only_when_no_page_has_room_for_it_and_its_answers() {
    let question = "Sharpen this face, or leave it as it was in the first cut? ".repeat(3);
    let options = ["Yes", "No", "Neither", "Ask me later", "Cancel"].map(str::to_owned).to_vec();
    let asks = |image| {
        let (question, options) = (question.clone(), options.clone());
        with(HudPanel::Confirm { image, question, options, id: 41 }, Corner::TopRight)
    };
    let picture = asks(Some(BlobRef::from_digest([1; 32])));
    let (mut cut, mut together) = (0, 0);
    // Its two answers more than the other questions here have need a higher page.
    for h in LOW + 2 * (CONTROL + GAP)..560 {
        let pages = read(&picture, &screen(h));
        let fits = row(&lay(&asks(None), &screen(h - (GAP + CONTROL)))).is_none();
        let whole = pages.iter().any(|page| whole(page, question.trim_end()).is_some());
        assert_eq!(whole, fits, "{h}: {} pages", pages.len());
        if fits {
            together += 1;
        } else {
            assert!(left(&pages[0]) < GAP + LINE, "{h}: it starts under its picture");
            cut += 1;
        }
    }
    assert!(cut > 50 && together > 50, "{cut} and {together}");
}

#[test]
fn a_row_longer_than_a_page_goes_on_under_its_head_and_its_button_comes_at_its_end() {
    let long = "and then the other one ".repeat(60);
    let credit = Credit {
        component: "Kokoro v1.0".to_owned(),
        licence: "Apache-2.0".to_owned(),
        attribution: long.clone(),
    };
    let (version, channel) = ("0.1.0".to_owned(), "nightly".to_owned());
    let mut view = machine::owners_shape();
    let kept = view.choices.iter_mut().find(|choice| choice.source == FitSource::Override);
    kept.unwrap().sentence.clone_from(&long);
    let calls = vec![bypass::call(7, Tier::Consequential, &long)];
    for (panel, head) in [
        (picks::with_line(&long, vec![2]), Some("2")),
        (HudPanel::About { version, channel, credits: vec![credit] }, Some("Kokoro v1.0")),
        (HudPanel::Machine(view), Some("routing.hot_spare: on")),
        (HudPanel::Bypassed { calls, older: 0 }, None),
    ] {
        let state = with(panel, Corner::TopRight);
        let pages = read(&state, &screen(330));
        assert_eq!(together(&pages), shown(&lay(&state, &screen(9_000))), "{head:?}");
        let mut parts = 0;
        for page in &pages {
            all_in_place(page, &screen(330), "its button is not under every part of it");
            let texts = texts(&page.strip.items);
            let part = texts.iter().any(|text| text.contains("the other one"));
            assert!(head.is_none_or(|head| texts.contains(&head) == part), "{head:?}: {texts:?}");
            parts += usize::from(part);
        }
        assert!(parts > 3, "{head:?} on {parts} pages");
    }
}

#[test]
fn a_reply_that_streams_in_changes_only_its_last_page() {
    let text = REPLY.repeat(4);
    let mut before: Vec<Vec<Shown>> = Vec::new();
    for end in (1..=text.len()).step_by(3) {
        let so_far = text.get(..end).unwrap();
        let pages: Vec<_> = read(&reply(so_far), &screen(330)).iter().map(shown).collect();
        let settled = before.len().saturating_sub(1);
        for (page, was) in pages.iter().zip(&before).take(settled) {
            // The same lines, though the text that goes on on the next page has more to say.
            let same = page.iter().zip(was).all(|(now, was)| match (now, was) {
                (
                    Shown::Text { said, from, lines, heading },
                    Shown::Text { said: start, from: first, lines: all, heading: title },
                ) => said.starts_with(start) && (from, lines, heading) == (first, all, title),
                (now, was) => now == was,
            });
            assert!(same && page.len() == was.len(), "{page:?} was {was:?}");
        }
        assert!(pages.len() >= settled, "{} pages after {}", pages.len(), before.len());
        before = pages;
    }
    assert!(before.len() > 5, "{} pages", before.len());
}

#[test]
fn at_another_size_a_panel_that_asks_starts_over_and_any_other_stays_about_where_it_was() {
    let asks = with(picks::with_line(&REPLY.repeat(4), Vec::new()), Corner::TopRight);
    for (state, starts_over) in [(asks, true), (reply(&REPLY.repeat(4)), false)] {
        let screen = screen(400);
        let pages = read(&state, &screen);
        let [.., before, last] = &pages[..] else { panic!("one page") };
        let at = after(turn(before, true).unwrap());
        // At one percent less, this font is as large as before and only the column is narrower.
        for scale_pct in [99, 110] {
            let mut other = state.clone();
            other.layout.scale_pct = scale_pct;
            let first = turn(&lay_at(&other, &screen, at), false).is_none();
            assert_eq!(first, starts_over, "its lines may break elsewhere at {scale_pct}%");
        }
        assert_eq!(lay_at(&state, &screen, at), *last, "back at the size that it was read at");
    }
}

/// An engine that cannot lay out one line of a draft, as for a moment without memory.
#[derive(Debug)]
struct Fails;

impl TextMeasure for Fails {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        let extent = FixedWidth.measure(content, width, size, weight);
        extent.filter(|_| !content.starts_with("It finished"))
    }
}

/// One with a font that is wider by a pixel in twenty, so that some lines break elsewhere.
#[derive(Debug)]
pub(super) struct Wider;

impl TextMeasure for Wider {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        let extent = FixedWidth.measure(content, width - width / 20, size, weight)?;
        Some(Extent { width: extent.width + extent.width / 20, ..extent })
    }
}

#[test]
fn a_panel_that_asks_starts_over_when_the_engine_breaks_its_lines_elsewhere() {
    let asks = with(picks::with_line(&REPLY.repeat(4), Vec::new()), Corner::TopRight);
    let engines: [&dyn TextMeasure; 2] = [&Fails, &Wider];
    for (state, starts_over) in [(asks, true), (reply(&REPLY.repeat(4)), false)] {
        for engine in engines {
            let lay = |engine: &dyn TextMeasure, at| {
                layout(&state, Standing::Latest, &screen(400), NOW, engine, at)
            };
            let mut at = Pages::default();
            while let Some(next) = turn(&lay(engine, at), true) {
                at.turn(next);
            }
            let first = turn(&lay(&FixedWidth, at), false).is_none();
            assert_eq!(first, starts_over, "{engine:?}: nobody has read these lines");
            assert!(turn(&lay(engine, at), false).is_some(), "{engine:?}: as they were read");
        }
    }
}

#[test]
fn a_page_of_a_list_stays_at_its_rows_when_others_come_and_go_at_its_top() {
    let call = |n: u32| bypass::call(0, Tier::Consequential, &format!("Call {n}"));
    let list = |calls: std::ops::RangeInclusive<u32>, on: bool| {
        let older = *calls.start() - 1;
        let calls = calls.rev().map(call).collect();
        let mut state = with(HudPanel::Bypassed { calls, older }, Corner::TopRight);
        state.indicators.bypass = on.then(bypass::for_a_task);
        state
    };
    let screen = screen(500);
    let reads = |state: &HudState, at: Pages| {
        let frame = lay_at(state, &screen, at);
        let calls = texts(&frame.strip.items).into_iter();
        let calls = calls.filter(|text| text.starts_with("Call ")).map(str::to_owned);
        calls.collect::<Vec<_>>()
    };
    for older in [0, 1, 7] {
        let before = list(older + 1..=older + 40, true);
        let second = after(turn(&lay(&before, &screen), true).unwrap());
        let first = reads(&before, second)[0].clone();
        for (now, says) in [
            (list(older + 1..=older + 40, false), "the mode ended"),
            (list(older + 1..=older + 43, true), "it let more through"),
            (list(older + 4..=older + 43, true), "and the oldest left the line"),
        ] {
            assert!(reads(&now, second).contains(&first), "{older} older: {says}");
            let Some(HudPanel::Bypassed { calls, .. }) = &now.panel else { panic!() };
            assert_eq!(reads(&now, Pages::default())[0], calls[0].summary, "the newest");
        }
    }
}

#[test]
fn a_panel_without_room_for_a_page_says_so_and_keeps_close() {
    let state = with(HudPanel::Machine(machine::owners_shape()), Corner::TopRight);
    let shows = |h| {
        let frame = lay(&state, &screen(h));
        let closes = frame.strip.hits().any(|(_, input)| *input == HudInput::DismissPanel);
        let says = texts(&frame.strip.items).contains(&"There is no room to show this here.");
        (closes, says, frame.strip.turns().count())
    };
    let without = (true, true, 0);
    assert_eq!(
        [139, 140, 257, 258].map(shows),
        [(false, false, 0), without, without, (true, false, 1)]
    );
}

#[test]
fn every_page_of_a_draft_and_of_a_list_of_calls() {
    let line = "Open the Edit page, and ask which timeline to use for the rough cut today. ";
    let draft = picks::with_line(&line.repeat(5), Vec::new());
    let calls = vec![
        bypass::call(7, Tier::Consequential, &line.repeat(5)),
        bypass::call(130, Tier::Blocked, "Open the sign-in page of the bank"),
    ];
    let mut cases = Vec::new();
    for (name, panel) in [("a draft", draft), ("calls", HudPanel::Bypassed { calls, older: 9 })] {
        let pages = read(&with(panel, Corner::BottomRight), &screen(300));
        cases.extend(pages.into_iter().zip(1..).map(|(page, at)| (format!("{name}, {at}"), page)));
    }
    insta::assert_snapshot!(frames(cases.iter().map(|(name, page)| (name.clone(), page))));
}
