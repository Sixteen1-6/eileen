//! The panels that ask for a pick or an approval: a confirm question, a contact sheet, a
//! drafted skill held for review and the voice picker. The route proposal has tests of its own.

use eileen_contracts::hud::{ContactItem, Corner, HudInput, HudPanel};
use eileen_contracts::ids::{SkillId, Untrusted};
use eileen_contracts::record::BlobRef;

use super::panels::said_in;
use super::parts::texts;
use super::routes::{guide, links, makers, squatter};
use super::whole::screen;
use super::{DESKTOP, frames, lay, state};
use crate::draw::{Frame, Item, Rect, Text};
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
        | Item::Hit { .. } => None,
    });
    found.unwrap_or_else(|| panic!("no text starts with {start:?}"))
}

/// The HUD with `panel` open in its top right corner.
pub(super) fn open(panel: HudPanel, screen: &Screen) -> Frame {
    let mut state = state(Corner::TopRight);
    state.panel = Some(panel);
    lay(&state, screen)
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
    let answers = |frame: &Frame| picks(frame).len();
    assert_eq!(answers(&open(confirm(false, 3), &DESKTOP)), 3);
    for h in (120..300).step_by(10) {
        let frame = open(confirm(false, 3), &screen(h));
        assert!([0, 3].contains(&answers(&frame)), "all three answers or none at {h}");
    }
    for h in (120..400).step_by(10) {
        let frame = open(contact_sheet(9), &screen(h));
        assert!([0, 9].contains(&answers(&frame)), "the whole sheet or none at {h}");
    }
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
            | Item::Hit { .. } => None,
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
fn a_whole_draft_can_be_approved_only_when_all_of_it_shows() {
    assert!(approves_draft(&open(draft(Vec::new()), &DESKTOP)), "a short draft");

    let long = HudPanel::DraftReview {
        skill: skill(),
        text: Untrusted::new("A step.\n".repeat(300)),
        held_lines: Vec::new(),
    };
    let portrait = Screen { work_area: Rect { x: 0, y: 0, w: 1440, h: 9000 }, dpi_pct: 100 };
    let frame = open(long, &portrait);
    assert!(!approves_draft(&frame), "past 200 lines");
    assert!(texts(&frame.strip.items).contains(&"The rest was cut."));

    let thirty = HudPanel::DraftReview {
        skill: skill(),
        text: Untrusted::new("A step.\n".repeat(30)),
        held_lines: Vec::new(),
    };
    assert!(approves_draft(&open(thirty.clone(), &portrait)));
    assert!(!approves_draft(&open(thirty, &screen(420))), "cut by a short work area");
}

fn with_line(line: &str, held: Vec<u32>) -> HudPanel {
    HudPanel::DraftReview {
        skill: skill(),
        text: Untrusted::new(format!("---\n{line}\n---")),
        held_lines: held,
    }
}

#[test]
fn a_long_line_shows_whole_or_holds_its_approval_back() {
    // 37 small characters fit beside a line's number, so 300 of them take 9 of the 24 rows that a
    // line may.
    let description = format!("description:{}", "x".repeat(288));
    let frame = open(with_line(&description, Vec::new()), &DESKTOP);
    assert_eq!(text_at(&frame, "description").max_lines, 9);
    assert!(approves_draft(&frame));
    let letters = |count: usize| open(with_line(&"x".repeat(count), Vec::new()), &DESKTOP);
    assert!(approves_draft(&letters(24 * 37)));
    assert!(!approves_draft(&letters(24 * 37 + 1)));

    let too_long = "y".repeat(900);
    let frame = open(with_line(&too_long, Vec::new()), &DESKTOP);
    assert!(!approves_draft(&frame));
    let why = text_at(&frame, "Line 2 is too long");
    assert_eq!(
        why.content,
        "Line 2 is too long to show whole, so the draft cannot be approved here."
    );
    assert_eq!(why.colour, NORMAL.warn);

    let frame = open(with_line(&too_long, vec![2, 3]), &DESKTOP);
    assert_eq!(
        picks(&frame).into_iter().map(|(_, input)| input).collect::<Vec<_>>(),
        [HudInput::ApproveSkillLine { skill: skill(), line: 3 }],
        "only the line that shows whole"
    );
    assert!(
        texts(&frame.strip.items)
            .contains(&"Line 2 is too long to show whole, so it cannot be approved here.")
    );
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
fn a_short_screen_shows_the_first_voices_in_order() {
    let voices: Vec<String> = (1..=40).map(|n| format!("Voice {n}")).collect();
    let picker = HudPanel::VoicePicker { id: 6, voices, samples: Vec::new() };
    let frame = open(picker, &DESKTOP);
    let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
    assert!((20..40).contains(&inputs.len()), "{} voices fit", inputs.len());
    let first = (0..).map(|option| HudInput::Answer { id: 6, option }).take(inputs.len());
    assert_eq!(inputs, first.collect::<Vec<_>>(), "the first voices, each at its own place");
    let texts = texts(&frame.strip.items);
    assert!(texts.iter().any(|text| text.ends_with("more rows did not fit")), "{texts:?}");
    // At most 256 voices, each with its own place, on a screen tall enough for all of them.
    let many: Vec<String> = (0..300).map(|n| format!("Voice {n}")).collect();
    let picker = HudPanel::VoicePicker { id: 6, voices: many, samples: Vec::new() };
    let inputs: Vec<_> =
        picks(&open(picker, &screen(12_000))).into_iter().map(|(_, input)| input).collect();
    let all = (0..=u8::MAX).map(|option| HudInput::Answer { id: 6, option });
    assert_eq!(inputs, all.collect::<Vec<_>>());
}

#[test]
fn a_voice_without_a_name_to_read_has_no_button() {
    let voices = ["Ada", "\u{200b}", &"word ".repeat(200), "Sam"].map(str::to_owned).to_vec();
    let frame = open(HudPanel::VoicePicker { id: 3, voices, samples: Vec::new() }, &screen(2_000));
    let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
    assert_eq!(inputs, [0, 3].map(|option| HudInput::Answer { id: 3, option }));
    let line = text_at(&frame, "word");
    assert_eq!((line.max_lines, line.colour), (2, NORMAL.dim), "there, to pick by voice");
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
