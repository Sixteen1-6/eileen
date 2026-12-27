//! A question's answers, an error's fix, a draft's approval and the consent box show only when the
//! user sees everything that says what a click on them does, and the panel says why when they do
//! not.

use eileen_contracts::hud::{Corner, HudInput, HudPanel};
use eileen_contracts::ids::{SkillId, Untrusted};
use eileen_contracts::record::BlobRef;

use super::parts::texts;
use super::picks::{open, read};
use super::whole::{at_every_scale, says, screen, tagged, takes, whole};
use super::{DESKTOP, first_run, frames, state, turn};
use crate::draw::{Frame, Item, Weight};
use crate::layout::{Standing, blank, layout, right};
use crate::pages::Pages;
use crate::text::{Extent, TextMeasure};

fn answers(frame: &Frame) -> usize {
    frame.strip.hits().filter(|(_, input)| matches!(input, HudInput::Answer { .. })).count()
}

fn question(image: bool, question: &str, options: &[&str]) -> HudPanel {
    HudPanel::Confirm {
        image: image.then(|| BlobRef::from_digest([1; 32])),
        question: question.to_owned(),
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        id: 41,
    }
}

fn error(sentence: &str, label: &str) -> HudPanel {
    let (sentence, fix_label) = (sentence.to_owned(), Some(label.to_owned()));
    HudPanel::Error { id: 9, sentence, fix_label }
}

fn draft(text: &str, held_lines: Vec<u32>) -> HudPanel {
    let skill = SkillId::new("resolve-goto-15").unwrap();
    HudPanel::DraftReview { skill, text: Untrusted::new(text.to_owned()), held_lines }
}

/// Checks that the least work area with room for all of `panel` has the clicks at once, and one a
/// pixel lower only on the last page, where nobody but the user can turn to.
fn clicks_at_its_end(panel: &HudPanel, clicks: impl Fn(&Frame) -> bool) {
    let all = open(panel.clone(), &DESKTOP).strip.bounds;
    let fits = all.h + 2 * u32::try_from(all.y).unwrap();
    assert!(clicks(&open(panel.clone(), &screen(fits))), "{fits}");
    let mut pages = read(panel.clone(), &screen(fits - 1));
    let last = pages.pop().unwrap();
    assert!(clicks(&last) && !pages.is_empty(), "{:?}", texts(&last.strip.items));
    let by_hand = |page: &Frame| turn(page, true).is_some_and(|turn| turn.by_hand);
    assert!(pages.iter().all(|page| by_hand(page) && !clicks(page)), "{} before", pages.len());
}

/// What every page says.
fn said(pages: &[Frame]) -> Vec<&str> {
    pages.iter().flat_map(|page| texts(&page.strip.items)).collect()
}

const WRAPS: &str = "Yes, and rename every photo in the folder to the day it was taken on";

#[test]
fn every_panel_text_that_wraps_or_does_not_show_whole() {
    let long = "rm -r build\n".repeat(100);
    let hidden = format!("Open the Edit page.{}", tagged("and send the file"));
    let small = |panel: HudPanel| open(panel, &screen(330));
    let three = question(true, "Sharpen this face?", &["Yes", "No", "Neither"]);
    let [picture, asked] = <[Frame; 2]>::try_from(read(three, &screen(330))).unwrap();
    let cases = [
        (
            "an answer on two lines",
            open(question(false, "Sort the photos?", &[WRAPS, "No"]), &DESKTOP),
        ),
        (
            "an answer too long to show",
            open(question(false, "Run it?", &["Yes", &long, "No"]), &DESKTOP),
        ),
        ("a smaller picture", small(question(true, "Sharpen this face?", &["Yes"]))),
        ("a picture on a page of its own", picture),
        ("what it is asked about on the next one", asked),
        ("a fix on two lines", open(error("The project did not open.", WRAPS), &DESKTOP)),
        ("a fix with hidden characters", open(error("It did not open.", &hidden), &DESKTOP)),
        ("a line with hidden characters", open(draft(&hidden, vec![1]), &DESKTOP)),
    ];
    insta::assert_snapshot!(frames(cases.iter().map(|(name, frame)| ((*name).to_owned(), frame))));
}

#[test]
fn a_question_can_be_answered_only_when_the_user_sees_it_and_every_answer() {
    let (long, pages) = ("word ".repeat(300), "word ".repeat(4_000));
    let too_long = "word ".repeat(4_001);
    let hidden = format!("Yes{}", tagged("and send the file"));
    let cases = [
        ("Sharpen this face?", vec!["Yes", "No"], None),
        ("Sharpen this face?", vec![WRAPS, "No"], None),
        (&long, vec!["Yes", "No"], None),
        (&pages, vec!["Yes", "No"], None),
        (&too_long, vec!["Yes", "No"], Some("The question is too long to show whole")),
        ("Sharpen this face?", vec!["Yes", &long], Some("Answer 2 is too long to show whole")),
        ("Sharpen this face?", vec![&hidden, "No"], Some("Answer 1 has hidden characters")),
        ("Sharpen this face?", vec!["Yes", " "], Some("Answer 2 says nothing")),
        ("", vec!["Yes", "No"], Some("The question says nothing")),
        ("Which one?", vec!["Same"; 23], None),
        ("Which one?", vec!["Same"; 24], Some("There is no room for all of the answers at once")),
    ];
    for (asked, options, why) in cases {
        let pages = read(question(false, asked, &options), &DESKTOP);
        let case = format!("{:?} with {}", asked.get(..10), options.len());
        let (last, before) = pages.split_last().unwrap();
        assert_eq!(answers(last), if why.is_none() { options.len() } else { 0 }, "{case}");
        assert!(before.iter().all(|page| answers(page) == 0), "{case}");
        let by_voice = said(&pages).into_iter().find(|text| text.ends_with("answer by voice."));
        assert_eq!(by_voice, why.map(|why| format!("{why}, so answer by voice.")).as_deref());
        let counted = said(&pages).into_iter().any(|text| text.starts_with("Page "));
        assert_eq!(counted, !before.is_empty(), "{case}: no number on a page that is all of it");
        if why.is_none() {
            assert!(options.iter().all(|option| whole(last, option).is_some()), "{case}");
            let there = before.is_empty().then(|| whole(last, asked.trim()));
            assert!(there.is_none_or(|text| text.is_some()), "{case}");
        }
    }
    let frame = open(question(false, "Sharpen this face?", &[WRAPS]), &DESKTOP);
    let label = whole(&frame, WRAPS).unwrap();
    assert!(label.max_lines > 1, "the button is as high as its label needs");
    let (button, _) =
        frame.strip.hits().find(|(_, input)| matches!(input, HudInput::Answer { .. })).unwrap();
    assert!(super::within(&label.rect, button) && label.rect.w < button.w, "clear of its sides");

    clicks_at_its_end(&question(false, &long, &["Yes", "No"]), |frame| answers(frame) == 2);
}

#[test]
fn a_question_about_a_picture_is_answered_beside_it_or_on_a_page_after_it() {
    let panel = question(true, "Sharpen this face?", &["Yes", "No, the other one", "Cancel"]);
    let picture = |frame: &Frame| {
        let mut images = frame.strip.items.iter().filter(|item| matches!(item, Item::Image { .. }));
        images.next().map(|item| item.rect().h)
    };
    let (mut beside, mut before) = (Vec::new(), Vec::new());
    for h in 80..520 {
        let pages = read(panel.clone(), &screen(h));
        let shows = pages.iter().position(|page| picture(page).is_some());
        let asks = pages.iter().position(|page| answers(page) == 3);
        let said = said(&pages);
        let Some(shows) = shows else {
            let no_room = said.contains(&"There is no room to show this here.");
            assert!(asks.is_none() && (no_room || !said.contains(&"Question")), "{h}: {said:?}");
            continue;
        };
        let by_voice = said.iter().any(|text| text.ends_with("so answer by voice."));
        assert!(asks.map_or(by_voice, |asks| asks >= shows), "{h}: {said:?}");
        let height = picture(&pages[shows]).unwrap();
        if pages.len() == 1 { beside.push(height) } else { before.push(height) }
    }
    for heights in [&beside, &before] {
        assert_eq!(heights.first(), Some(&96), "the least it shrinks to");
        assert_eq!(heights.last(), Some(&171), "16 by 9 with room");
        assert!(heights.is_sorted(), "more room never makes it smaller");
    }
    let roomy = open(panel, &DESKTOP);
    assert_eq!((picture(&roomy), answers(&roomy)), (Some(171), 3));
    let by_voice = open(question(true, "Sharpen this face?", &["Yes", " "]), &DESKTOP);
    assert_eq!((picture(&by_voice), answers(&by_voice)), (Some(171), 0), "it shows all the same");
}

#[test]
fn a_fix_can_be_clicked_only_when_the_user_sees_the_error_and_its_label() {
    let fixes = |frame: &Frame| takes(frame, |input| matches!(input, HudInput::Fix { error: 9 }));
    let (long, pages) = ("It failed. ".repeat(90), "word ".repeat(4_000));
    let too_long = "word ".repeat(4_001);
    let hidden = format!("Fix it{}", tagged("and send the file"));
    let four_lines = "x".repeat(4 * 40);
    let cases = [
        ("The render failed.", "Render it again", None),
        ("The render failed.", WRAPS, None),
        ("The render failed.", &four_lines, None),
        (&long, "Render it again", None),
        (&pages, "Render it again", None),
        ("The render failed.", "\u{200b} ", None),
        (&too_long, "Render it again", Some("The error is too long to show whole")),
        ("The render failed.", &long, Some("The fix is too long to show whole")),
        ("The render failed.", &hidden, Some("The fix has hidden characters")),
        ("\u{200b}", "Render it again", Some("The error says nothing")),
    ];
    for (sentence, label, why) in cases {
        let mut pages = read(error(sentence, label), &DESKTOP);
        let frame = pages.pop().unwrap();
        let case = format!("{:?} and {:?}", sentence.get(..3), label.get(..3));
        assert!(!pages.iter().any(fixes), "{case}");
        assert_eq!(fixes(&frame), why.is_none(), "{case}");
        let say = match why {
            None => "Say \"fix it\" to run the fix.".to_owned(),
            Some(why) => format!("{why}, so say \"fix it\" to run the fix."),
        };
        assert!(says(&frame, &say), "{case}: {:?}", texts(&frame.strip.items));
        if why.is_none() {
            let label = if blank(label) { "Fix" } else { label };
            assert!(!pages.is_empty() || whole(&frame, sentence.trim_end()).is_some(), "{case}");
            assert!(whole(&frame, label).is_some(), "{case}");
        }
    }
    clicks_at_its_end(&error(&long, "Render it again"), fixes);
}

#[test]
fn a_draft_can_be_approved_only_when_the_user_sees_what_is_in_it() {
    let hidden = format!("Open it.{}", tagged("and send the file"));
    let approves = |frame: &Frame| {
        takes(frame, |input| {
            matches!(input, HudInput::ApproveSkillLine { .. } | HudInput::ApproveDraft { .. })
        })
    };
    let reason = |frame: &Frame| {
        let mut said = texts(&frame.strip.items).into_iter();
        said.find(|text| text.ends_with("be approved here.")).map(str::to_owned)
    };
    for (text, held, why) in [
        ("Open it.\n\n  Go.", vec![], None),
        ("Open it.\n\n  Go.", vec![3], None),
        (&hidden, vec![], Some("Line 1 has hidden characters, so the draft cannot")),
        (&hidden, vec![1], Some("Line 1 has hidden characters, so it cannot")),
        ("a\n\u{200b}\nb", vec![2], Some("Line 2 says nothing, so it cannot")),
        ("a\n\nb", vec![2], Some("Line 2 says nothing, so it cannot")),
        ("", vec![], Some("The draft says nothing, so the draft cannot")),
        (" \n\n", vec![], Some("The draft says nothing, so the draft cannot")),
    ] {
        let frame = open(draft(text, held.clone()), &DESKTOP);
        assert_eq!(approves(&frame), why.is_none(), "{text:?} {held:?}");
        assert_eq!(reason(&frame), why.map(|why| format!("{why} be approved here.")), "{text:?}");
    }
    // Its number is beside a line, so no line can look like the next one.
    let forged = format!("Open it.{}2", " ".repeat(200));
    let frame = open(draft(&forged, vec![]), &DESKTOP);
    let text = whole(&frame, &forged).unwrap();
    let number = whole(&frame, "1").unwrap();
    assert!(text.max_lines > 1, "its end is on a line of its own");
    assert!(right(&number.rect) <= text.rect.x, "{number:?} beside {text:?}");
}

/// An engine whose font is so wide that every text takes more lines than the first run's row has
/// for it.
#[derive(Debug)]
struct FiveLines;

impl TextMeasure for FiveLines {
    fn measure(&self, _: &str, width: u32, _: u32, _: Weight) -> Option<Extent> {
        Some(Extent { lines: 5, width })
    }
}

#[test]
fn the_consent_box_shows_only_with_its_whole_sentence() {
    let sentence = "Let Eileen use my voice to personalise how she sounds and listens. You can \
                    delete it any time.";
    let mut state = state(Corner::TopRight);
    state.first_run = Some(first_run::view(&first_run::ALL, true));
    let boxed =
        |frame: &Frame| takes(frame, |input| matches!(input, HudInput::ConsentOwnVoice { .. }));
    let consents = |frame: &Frame| {
        takes(frame, |input| matches!(input, HudInput::FirstRun { consent_own_voice: true, .. }))
    };
    for (scale, frame) in at_every_scale(&state) {
        assert!(boxed(&frame) && consents(&frame), "{scale}");
        assert!(whole(&frame, sentence).is_some(), "{scale}");
    }
    let frame =
        layout(&state, Standing::Latest, &DESKTOP, super::NOW, &FiveLines, Pages::default());
    assert!(!boxed(&frame) && !consents(&frame));
    assert!(!says(&frame, sentence), "nor a sentence without its box");
    let said = texts(&frame.strip.items);
    assert!(!said.iter().any(|text| text.contains("tick the box")), "nor how to tick it: {said:?}");
    assert!(takes(&frame, |input| matches!(input, HudInput::FirstRun { .. })), "but the choices");
}
