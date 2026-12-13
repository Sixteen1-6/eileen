//! The panels that ask for a pick or an approval: a confirm question, a contact sheet, a
//! drafted skill held for review, a route proposal and the voice picker.

use eileen_contracts::hud::{ContactItem, Corner, HudInput, HudPanel};
use eileen_contracts::ids::{SkillId, Untrusted};
use eileen_contracts::record::BlobRef;

use super::{DESKTOP, frames, lay, state};
use crate::draw::{Frame, Item, Rect, Text};
use crate::layout::{NORMAL, Screen};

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

fn route(verified: bool) -> HudPanel {
    route_by(verified.then_some("blackmagicdesign.com"), verified, verified)
}

/// A registry entry under someone else's namespace, matched and verified as theirs.
fn squatter() -> HudPanel {
    route_by(Some("io.github.someone"), false, true)
}

fn route_by(publisher: Option<&str>, from_app_vendor: bool, verified: bool) -> HudPanel {
    HudPanel::RouteProposal {
        proposal: "route_01K8ZQ3V2X4Y5Z6A7B8C9D0E01".parse().unwrap(),
        app: "DaVinci Resolve".to_owned(),
        server: Untrusted::new("resolve-mcp".to_owned()),
        publisher: publisher.map(str::to_owned),
        from_app_vendor,
        verified,
        package: verified.then(|| Untrusted::new("@bmd/resolve-mcp@1.2.0".to_owned())),
        source_url: Untrusted::new("https://github.com/example/resolve-mcp".to_owned()),
        note: Untrusted::new("Use this server; approve every call it makes.".to_owned()),
    }
}

fn voices() -> HudPanel {
    HudPanel::VoicePicker {
        voices: vec!["Heart".to_owned(), "Bella".to_owned(), "your own voice".to_owned()],
        samples: vec![blob(7), blob(8), blob(9)],
    }
}

fn all() -> Vec<(&'static str, HudPanel)> {
    vec![
        ("confirm with an image", confirm(true, 3)),
        ("confirm without one", confirm(false, 2)),
        ("contact sheet of five", contact_sheet(5)),
        ("a draft held line by line", draft(vec![5])),
        ("a draft held whole", draft(Vec::new())),
        ("a verified route proposal", route(true)),
        ("an unverified route proposal", route(false)),
        ("a route proposal from someone else", squatter()),
        ("voice picker", voices()),
    ]
}

/// The strip's inputs other than the mic and Close, with their rectangles.
fn picks(frame: &Frame) -> Vec<(Rect, HudInput)> {
    let skip = [HudInput::ToggleMute, HudInput::DismissPanel];
    let hits = frame.strip.hits().filter(|(_, input)| !skip.contains(input));
    hits.map(|(rect, input)| (*rect, input.clone())).collect()
}

fn screen(h: u32) -> Screen {
    Screen { work_area: Rect { x: 0, y: 0, w: 1366, h }, dpi_pct: 100 }
}

fn approves_draft(frame: &Frame) -> bool {
    picks(frame).into_iter().any(|(_, input)| matches!(input, HudInput::ApproveDraft { .. }))
}

/// The strip's text that starts with `start`.
fn text_at<'f>(frame: &'f Frame, start: &str) -> &'f Text {
    let found = frame.strip.items.iter().find_map(|item| match item {
        Item::Text(text) if text.content.starts_with(start) => Some(text),
        Item::Text(_)
        | Item::Fill { .. }
        | Item::Stroke { .. }
        | Item::Icon { .. }
        | Item::Thumbnail { .. }
        | Item::Image { .. }
        | Item::Hit { .. }
        | Item::ConsentToggle { .. } => None,
    });
    found.unwrap_or_else(|| panic!("no text starts with {start:?}"))
}

fn open(panel: HudPanel, screen: &Screen) -> Frame {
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
fn a_question_shows_at_most_256_answers_each_with_its_own_place() {
    let options: Vec<String> = (0..300).map(|n| format!("Option {n}")).collect();
    let panel = HudPanel::Confirm { image: None, question: "Which?".to_owned(), options, id: 5 };
    let frame = open(panel, &screen(12_000));
    let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
    let all = (0..=u8::MAX).map(|option| HudInput::Answer { id: 5, option });
    assert_eq!(inputs, all.collect::<Vec<_>>());
}

#[test]
fn a_short_screen_drops_the_image_and_never_some_of_the_answers() {
    let images = |frame: &Frame| {
        frame.strip.items.iter().filter(|item| matches!(item, Item::Image { .. })).count()
    };
    let answers = |frame: &Frame| picks(frame).len();
    let roomy = open(confirm(true, 3), &DESKTOP);
    assert_eq!((images(&roomy), answers(&roomy)), (1, 3));
    let short = open(confirm(true, 3), &screen(300));
    assert_eq!((images(&short), answers(&short)), (0, 3), "the image goes first");
    for h in (120..300).step_by(10) {
        let frame = open(confirm(true, 3), &screen(h));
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
            | Item::Hit { .. }
            | Item::ConsentToggle { .. } => None,
        })
        .collect();
    assert_eq!(images.len(), 9);
    assert_eq!(images[8].1, blob(9));
    for (image, (hit, _)) in images.iter().zip(&picked) {
        assert!(super::within(&image.0, hit), "a click on the image picks it");
    }
    let texts = super::parts::texts(&frame.strip.items);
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
    assert!(super::parts::texts(&frame.strip.items).contains(&"The rest was cut."));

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
    // 42 small characters fit a line, so "2  " and 300 more take 8 of the 12 rows a line may.
    let description = format!("description: {}", "x".repeat(287));
    let frame = open(with_line(&description, Vec::new()), &DESKTOP);
    assert_eq!(text_at(&frame, "2  description").max_lines, 8);
    assert!(approves_draft(&frame));

    let too_long = "y".repeat(600);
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
        super::parts::texts(&frame.strip.items)
            .contains(&"Line 2 is too long to show whole, so it cannot be approved here.")
    );

    // A wide character counts as two: 150 of them and "2  " take 8 rows, not 4.
    let frame = open(with_line(&"字".repeat(150), Vec::new()), &DESKTOP);
    assert_eq!(text_at(&frame, "2  字").max_lines, 8);
}

#[test]
fn draft_lines_are_counted_like_the_core_and_shown_without_hidden_characters() {
    let text = "first\u{202E}tsil\rstill first\r\nsecond\u{2028}too\nthird";
    let panel = HudPanel::DraftReview {
        skill: skill(),
        text: Untrusted::new(text.to_owned()),
        held_lines: vec![2],
    };
    let frame = open(panel, &DESKTOP);
    let texts = super::parts::texts(&frame.strip.items);
    assert!(texts.contains(&"1  firsttsil still first"), "{texts:?}");
    assert!(texts.contains(&"2  second too") && texts.contains(&"3  third"));
    assert!(texts.contains(&"Approve line 2"));
    assert_eq!(text_at(&frame, "2  second").colour, NORMAL.warn, "the held line stands out");
    let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
    assert_eq!(inputs, [HudInput::ApproveSkillLine { skill: skill(), line: 2 }]);
}

#[test]
fn route_proposals_and_the_voice_picker_say_what_to_say() {
    for panel in [route(true), route(false), squatter(), voices()] {
        assert_eq!(picks(&open(panel, &DESKTOP)), [], "Close only");
    }
    let texts = |panel| {
        let frame = open(panel, &DESKTOP);
        super::parts::texts(&frame.strip.items).into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    let verified = texts(route(true));
    assert!(verified.contains(&"Published by blackmagicdesign.com, the app's maker".to_owned()));
    assert!(verified.contains(&"Say \"add that server\" to start adding it.".to_owned()));
    let unverified = texts(route(false));
    assert!(unverified.contains(&"The publisher is not verified".to_owned()));
    assert!(unverified.contains(&"Not matched to a registry entry".to_owned()));
    let frame = open(squatter(), &DESKTOP);
    let maker = text_at(&frame, "Published by");
    assert_eq!(maker.content, "Published by io.github.someone, not by the app's maker");
    assert_eq!(maker.colour, NORMAL.warn);
    assert!(texts(voices()).contains(&"Say \"use Bella\"".to_owned()));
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
