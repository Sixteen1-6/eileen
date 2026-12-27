//! The panels that ask for a pick or an approval: a confirm question, a contact sheet, a
//! drafted skill held for review and the voice picker. The route proposal has tests of its own.

use std::collections::BTreeSet;

use eileen_contracts::hud::{ContactItem, Corner, HudInput, HudPanel, HudState};
use eileen_contracts::ids::{SkillId, Untrusted};
use eileen_contracts::record::BlobRef;

use super::panels::said_in;
use super::parts::texts;
use super::routes::{guide, links, makers, squatter};
use super::whole::screen;
use super::{DESKTOP, frames, lay, state, turn};
use crate::draw::{Frame, Item, Rect, Text};
use crate::layout::words::READ_ON_PAGES;
use crate::layout::{NORMAL, Screen, right};

fn blob(n: u8) -> BlobRef {
    BlobRef::from_digest([n; 32])
}

fn confirm(image: bool, options: usize) -> HudPanel {
    HudPanel::Confirm {
        image: image.then(|| blob(1)),
        question: "Sharpen this face?".to_owned(),
        options: ["Yes", "No, the other one", "Cancel", "Four", "Five", "Six", "Seven", "Eight"]
            .iter()
            .take(options)
            .map(|option| (*option).to_owned())
            .collect(),
        id: 41,
    }
}

fn contact_sheet(count: u8) -> HudPanel {
    HudPanel::ContactSheet {
        items: (1..=count)
            .map(|n| ContactItem { image: blob(n), label: format!("IMG_44{n:02}.psd") })
            .collect(),
        id: 42,
    }
}

fn skill() -> SkillId {
    SkillId::new("resolve-goto-15").unwrap()
}

const DRAFT: &str = "---\nname: resolve-goto-15\n---\nOpen the Edit page.\nAsk: \"Which \
                     timeline should I use for the rough cut today?\"\nJump to 00:15:00:00.";

fn draft(held: Vec<u32>) -> HudPanel {
    HudPanel::DraftReview {
        skill: skill(),
        text: Untrusted::new(DRAFT.to_owned()),
        held_lines: held,
    }
}

fn voices() -> HudPanel {
    HudPanel::VoicePicker {
        id: 12,
        voices: vec!["The default voice".to_owned(), "Your voice".to_owned(), "Ada".to_owned()],
        samples: vec![blob(7), blob(8), blob(9)],
    }
}

pub(super) fn all() -> Vec<(&'static str, HudPanel)> {
    let route = HudPanel::RouteProposal;
    vec![
        ("confirm with an image", confirm(true, 3)),
        ("confirm without one", confirm(false, 2)),
        ("contact sheet of five", contact_sheet(5)),
        ("a draft held line by line", draft(vec![5])),
        ("a draft held whole", draft(Vec::new())),
        ("a server from the app's maker", route(makers())),
        ("a server from someone else", route(squatter())),
        ("a scripting guide", route(guide())),
        ("a link scheme", route(links())),
        ("voice picker", voices()),
    ]
}

/// The strip's inputs other than the mic and Close, with their rectangles.
pub(super) fn picks(frame: &Frame) -> Vec<(Rect, HudInput)> {
    let skip = [HudInput::Mute, HudInput::DismissPanel];
    let hits = frame.strip.hits().filter(|(_, input)| !skip.contains(input));
    hits.map(|(rect, input)| (*rect, input.clone())).collect()
}

fn approves_draft(frame: &Frame) -> bool {
    picks(frame).into_iter().any(|(_, input)| matches!(input, HudInput::ApproveDraft { .. }))
}

/// The strip's text that starts with `start`.
pub(super) fn text_at<'f>(frame: &'f Frame, start: &str) -> &'f Text {
    let found = frame.strip.items.iter().find_map(|item| match item {
        Item::Text(text) if text.content.starts_with(start) => Some(text),
        Item::Text(_)
        | Item::Fill { .. }
        | Item::Stroke { .. }
        | Item::Icon { .. }
        | Item::Thumbnail { .. }
        | Item::Image { .. }
        | Item::Hit { .. }
        | Item::Turn { .. } => None,
    });
    found.unwrap_or_else(|| panic!("no text starts with {start:?}"))
}

/// The HUD with `panel` open in its top right corner.
pub(super) fn open(panel: HudPanel, screen: &Screen) -> Frame {
    lay(&HudState { panel: Some(panel), ..state(Corner::TopRight) }, screen)
}

/// Every page of `panel` there.
pub(super) fn read(panel: HudPanel, screen: &Screen) -> Vec<Frame> {
    super::read(&HudState { panel: Some(panel), ..state(Corner::TopRight) }, screen)
}

/// What the picks on every page send, in the order of the pages.
fn sent(pages: &[Frame]) -> Vec<HudInput> {
    pages.iter().flat_map(picks).map(|(_, input)| input).collect()
}

#[test]
fn every_pick_panel() {
    let cases: Vec<_> =
        all().into_iter().map(|(name, panel)| (name.to_owned(), open(panel, &DESKTOP))).collect();
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn confirm_options_answer_with_their_place() {
    let frame = open(confirm(true, 8), &DESKTOP);
    let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
    let wanted: Vec<_> = (0..8).map(|option| HudInput::Answer { id: 41, option }).collect();
    assert_eq!(inputs, wanted);
    let images = frame.strip.items.iter().filter(|item| matches!(item, Item::Image { .. }));
    assert_eq!(images.count(), 1);
}

#[test]
fn a_question_takes_as_many_answers_as_a_click_can_name() {
    let asked = |count: usize| {
        let options = (0..count).map(|n| format!("Option {n}")).collect();
        let question = "Which?".to_owned();
        let panel = HudPanel::Confirm { image: None, question, options, id: 5 };
        let frame = open(panel, &screen(12_000));
        picks(&frame).into_iter().map(|(_, input)| input).collect::<Vec<_>>()
    };
    let all = (0..=u8::MAX).map(|option| HudInput::Answer { id: 5, option });
    assert_eq!(asked(256), all.collect::<Vec<_>>());
    assert_eq!(asked(257), [], "a click could not name the last one, so none is offered");
}

#[test]
fn a_short_screen_never_drops_only_some_of_the_answers() {
    // A question's answers are all on one page, or all in a list to answer by voice.
    let HudPanel::Confirm { options, .. } = confirm(false, 8) else { panic!("a question") };
    let mut seen = BTreeSet::new();
    for (lines, h) in [1, 12].into_iter().flat_map(|lines| (120..760).map(move |h| (lines, h))) {
        let question = "Which of these do you mean?\n".repeat(lines);
        let panel = HudPanel::Confirm { image: None, question, options: options.clone(), id: 41 };
        let pages = read(panel, &screen(h));
        let counts: Vec<_> = pages.iter().map(|page| picks(page).len()).collect();
        let (last, before) = counts.split_last().unwrap();
        assert!([0, 8].contains(last) && before.iter().all(|count| *count == 0), "{h}: {counts:?}");
        let texts: Vec<_> = pages.iter().flat_map(|page| texts(&page.strip.items)).collect();
        let listed =
            texts.contains(&"There is no room for all of the answers at once, so answer by voice.");
        let answers = ["Yes", "Seven", "Eight"].iter().all(|answer| texts.contains(answer));
        assert_eq!(answers, listed || *last == 8, "{h}: {texts:?}");
        seen.insert((listed, *last, before.is_empty()));
    }
    let nothing = (false, 0, true);
    let lists = [(true, 0, true), (true, 0, false)];
    let buttons = [(false, 8, true), (false, 8, false)];
    assert_eq!(seen, [lists, buttons].concat().into_iter().chain([nothing]).collect());

    // The images of a contact sheet are all there, a row of them never cut.
    let all: Vec<_> = (0..9).map(|option| HudInput::Answer { id: 42, option }).collect();
    let mut counts = BTreeSet::new();
    for h in 260..440 {
        let pages = read(contact_sheet(9), &screen(h));
        assert_eq!(sent(&pages), all, "{h}");
        assert!(pages.iter().all(|page| picks(page).len().is_multiple_of(3)), "{h}");
        counts.insert(pages.len());
    }
    assert_eq!(counts, BTreeSet::from([1, 2, 3, 4]));
}

#[test]
fn a_contact_sheet_shows_nine_in_rows_of_three() {
    let frame = open(contact_sheet(11), &DESKTOP);
    let picked = picks(&frame);
    let inputs: Vec<_> = picked.iter().map(|(_, input)| input.clone()).collect();
    let wanted: Vec<_> = (0..9).map(|option| HudInput::Answer { id: 42, option }).collect();
    assert_eq!(inputs, wanted);
    let rows: Vec<i32> = picked.iter().map(|(rect, _)| rect.y).collect();
    assert_eq!(rows[0], rows[2]);
    assert!(rows[3] > rows[2] && rows[3] == rows[5] && rows[6] > rows[5]);
    let images: Vec<_> = frame
        .strip
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Image { rect, blob } => Some((*rect, blob.clone())),
            Item::Fill { .. }
            | Item::Stroke { .. }
            | Item::Text(_)
            | Item::Icon { .. }
            | Item::Thumbnail { .. }
            | Item::Hit { .. }
            | Item::Turn { .. } => None,
        })
        .collect();
    assert_eq!(images.len(), 9);
    assert_eq!(images[8].1, blob(9));
    for (image, (hit, _)) in images.iter().zip(&picked) {
        assert!(super::within(&image.0, hit), "a click on the image picks it");
    }
    let texts = texts(&frame.strip.items);
    assert!(texts.contains(&"1. IMG_4401.psd") && texts.contains(&"9. IMG_4409.psd"));
}

#[test]
fn a_held_line_approves_only_itself() {
    let frame = open(draft(vec![4, 5]), &DESKTOP);
    let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
    assert_eq!(
        inputs,
        [
            HudInput::ApproveSkillLine { skill: skill(), line: 4 },
            HudInput::ApproveSkillLine { skill: skill(), line: 5 },
        ]
    );
}

#[test]
fn a_whole_draft_can_be_approved_only_past_its_last_line() {
    assert!(approves_draft(&open(draft(Vec::new()), &DESKTOP)), "a short draft");
    let steps = |count: usize| HudPanel::DraftReview {
        skill: skill(),
        text: Untrusted::new("A step.\n".repeat(count)),
        held_lines: Vec::new(),
    };
    let shown = |pages: &[Frame]| {
        let texts = pages.iter().flat_map(|page| texts(&page.strip.items));
        texts.filter(|text| *text == "A step.").count()
    };
    for (count, h) in [(30, 420), (300, 1_040), (1_000, 1_040)] {
        let mut pages = read(steps(count), &screen(h));
        assert_eq!(shown(&pages), count);
        let by_hand = |page: &Frame| turn(page, true).is_some_and(|turn| turn.by_hand);
        let last = pages.pop().unwrap();
        assert!(approves_draft(&last) && pages.len() > 1, "{count} lines");
        assert!(pages.iter().all(|page| by_hand(page) && !approves_draft(page)), "{count} lines");
    }

    let pages = read(steps(1_001), &DESKTOP);
    assert_eq!(shown(&pages), 1_000);
    assert!(!pages.iter().any(approves_draft), "nobody can read the last one here");
    assert!(texts(&pages.last().unwrap().strip.items).contains(&"The rest was cut."));
}

pub(super) fn with_line(line: &str, held: Vec<u32>) -> HudPanel {
    HudPanel::DraftReview {
        skill: skill(),
        text: Untrusted::new(format!("---\n{line}\n---")),
        held_lines: held,
    }
}

#[test]
fn a_long_line_shows_whole_or_holds_its_approval_back() {
    // 37 small characters fit beside a line's number.
    let description = format!("description:{}", "x".repeat(288));
    let frame = open(with_line(&description, Vec::new()), &DESKTOP);
    assert_eq!(text_at(&frame, "description").max_lines, 9);
    assert!(approves_draft(&frame));

    // The most that is read of a line.
    let last = |held: Vec<u32>, count: usize| {
        let mut pages = read(with_line(&"y".repeat(count), held), &DESKTOP);
        assert!(sent(&pages[..pages.len() - 1]).is_empty(), "nothing before all of it was there");
        pages.pop().unwrap()
    };
    assert!(approves_draft(&last(Vec::new(), READ_ON_PAGES)));
    let frame = last(Vec::new(), READ_ON_PAGES + 1);
    assert!(!approves_draft(&frame));
    let why = text_at(&frame, "Line 2 is too long");
    assert_eq!(
        why.content,
        "Line 2 is too long to show whole, so the draft cannot be approved here."
    );
    assert_eq!(why.colour, NORMAL.warn);

    let approve = |line| HudInput::ApproveSkillLine { skill: skill(), line };
    let frame = last(vec![2, 3], READ_ON_PAGES);
    assert_eq!(sent(&[frame]), [approve(2), approve(3)]);
    let frame = last(vec![2, 3], READ_ON_PAGES + 1);
    let why = "Line 2 is too long to show whole, so it cannot be approved here.";
    assert!(texts(&frame.strip.items).contains(&why));
    assert_eq!(sent(&[frame]), [approve(3)], "only the line that shows whole");
}

#[test]
fn draft_lines_are_counted_like_the_core_and_shown_without_hidden_characters() {
    let text = "first\u{200E}line\rstill first\r\nsecond\u{2028}too\nthird";
    let panel = HudPanel::DraftReview {
        skill: skill(),
        text: Untrusted::new(text.to_owned()),
        held_lines: vec![2],
    };
    let frame = open(panel, &DESKTOP);
    let texts = texts(&frame.strip.items);
    let lines = ["1", "firstline\nstill first", "2", "second\ntoo", "Approve line 2", "3", "third"];
    assert!(texts.ends_with(&lines), "{texts:?}");
    assert_eq!(text_at(&frame, "second").colour, NORMAL.warn, "the held line stands out");
    let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
    assert_eq!(inputs, [HudInput::ApproveSkillLine { skill: skill(), line: 2 }]);
}

#[test]
fn every_row_to_pick_from_shows_the_number_that_names_it() {
    for (panel, second) in [
        (confirm(false, 3), &["2", "No, the other one"][..]),
        (contact_sheet(5), &["2. IMG_4402.psd"]),
        (voices(), &["2", "Your voice"]),
    ] {
        let frame = open(panel, &DESKTOP);
        let rows = picks(&frame);
        for ((rect, input), number) in rows.iter().zip(1_u16..) {
            let HudInput::Answer { option, .. } = input else { panic!("{input:?}") };
            assert_eq!(u16::from(*option) + 1, number);
            let said = said_in(&frame, *rect);
            assert_eq!(said[0].split('.').next(), Some(number.to_string().as_str()), "{said:?}");
        }
        assert_eq!(said_in(&frame, rows[1].0), second);
    }
}

#[test]
fn the_voices_go_on_from_page_to_page() {
    let picker = |count: usize| {
        let voices = (0..count).map(|n| format!("Voice {n}")).collect();
        HudPanel::VoicePicker { id: 6, voices, samples: Vec::new() }
    };
    let answers = (0..=u8::MAX).map(|option| HudInput::Answer { id: 6, option });
    let pages = read(picker(40), &DESKTOP);
    assert_eq!(pages.iter().map(|page| picks(page).len()).collect::<Vec<_>>(), [22, 18]);
    assert_eq!(sent(&pages), answers.clone().take(40).collect::<Vec<_>>());
    // Each voice is said whole on its own button, so nobody has to have seen the page before.
    assert!(!turn(&pages[0], true).unwrap().by_hand);
    // At most 256 of them, the most that an answer can name.
    assert_eq!(sent(&read(picker(300), &DESKTOP)), answers.collect::<Vec<_>>());
}

#[test]
fn a_voice_without_a_name_to_read_has_no_button() {
    let voices = ["Ada", "\u{200b}", &"word ".repeat(200), "Sam"].map(str::to_owned).to_vec();
    let frame = open(HudPanel::VoicePicker { id: 3, voices, samples: Vec::new() }, &screen(2_000));
    let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
    assert_eq!(inputs, [0, 3].map(|option| HudInput::Answer { id: 3, option }));
    let line = text_at(&frame, "word");
    assert_eq!((line.max_lines, line.colour), (29, NORMAL.dim), "all of it, to pick by voice");
    let number = text_at(&frame, "3");
    assert_eq!(number.rect.y, line.rect.y, "beside its number");
}

#[test]
fn no_line_of_a_row_to_pick_from_passes_for_another_row() {
    let name = "Ada\n2  Someone else's".to_owned();
    let question = "Which?".to_owned();
    for panel in [
        HudPanel::VoicePicker { id: 3, voices: vec![name.clone()], samples: Vec::new() },
        HudPanel::Confirm { image: None, question, options: vec![name.clone()], id: 3 },
    ] {
        let frame = open(panel, &DESKTOP);
        let [(row, _)] = picks(&frame)[..] else { panic!("one row") };
        assert_eq!(said_in(&frame, row), ["1", &name]);
        let (number, label) = (text_at(&frame, "1"), text_at(&frame, "Ada"));
        assert!(right(&number.rect) <= label.rect.x, "{number:?} beside {label:?}");
        assert_eq!(label.max_lines, 2);
    }
    // A picture's label is a caption on one line.
    let items = vec![ContactItem { image: blob(1), label: name }];
    let frame = open(HudPanel::ContactSheet { items, id: 3 }, &DESKTOP);
    let [(row, _)] = picks(&frame)[..] else { panic!("one picture") };
    assert_eq!(said_in(&frame, row), ["1. Ada 2  Someone else's"]);
}

#[test]
fn pick_panels_stay_on_the_strip() {
    let mut panels: Vec<_> = all().into_iter().map(|(_, panel)| panel).collect();
    panels.push(confirm(true, 8));
    panels.push(contact_sheet(9));
    panels.push(draft(vec![1, 2, 3, 4, 5, 6]));
    panels.push(with_line(&"y".repeat(600), vec![2]));
    panels.push(with_line(&"字".repeat(150), Vec::new()));
    super::panels::stay_on_the_strip(&panels);
}
