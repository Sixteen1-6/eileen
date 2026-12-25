//! The common settings panel: the HUD's size, opacity and corner, and whether it shows what was
//! heard, each a set of choices that send `SetSetting` through the normal settings flow.

use eileen_contracts::config::HudConfig;
use eileen_contracts::hud::{Corner, HudInput, HudLayout, HudLease, HudPanel, HudState};
use eileen_contracts::jobs::JobStatus;
use serde_json::{Value, json};

use super::parts::texts;
use super::whole::{at_every_scale, takes, whole};
use super::{DESKTOP, approval, first_run, frames, job, lay, state};
use crate::draw::{Frame, Item, Rect};
use crate::layout::strip::CONTROL;
use crate::layout::{ASKING_OPACITY, GAP, SMALL_LINE, Screen};

/// The panel on `screen`, with the layout changed by `set`.
fn open_on(screen: &Screen, set: impl Fn(&mut HudLayout)) -> Frame {
    let mut state = state(Corner::BottomRight);
    state.panel = Some(HudPanel::CommonSettings);
    set(&mut state.layout);
    lay(&state, screen)
}

fn open(set: impl Fn(&mut HudLayout)) -> Frame {
    open_on(&DESKTOP, set)
}

/// The key and value each click on the panel sends.
fn sent(frame: &Frame) -> Vec<(String, Value)> {
    let settings = frame.strip.hits().filter_map(|(_, input)| {
        let HudInput::SetSetting { key, value } = input else { return None };
        Some((key.clone(), value.get().clone()))
    });
    settings.collect()
}

/// The values the clicks on `key`'s choices send.
fn sent_for(frame: &Frame, key: &str) -> Vec<Value> {
    sent(frame).into_iter().filter(|(each, _)| each == key).map(|(_, value)| value).collect()
}

#[test]
fn every_settings_view() {
    let cases = [
        ("as installed", open(|_| {})),
        (
            "top left, small and faint, nothing heard shown",
            open(|layout| {
                layout.corner = Corner::TopLeft;
                layout.scale_pct = 75;
                layout.opacity_pct = 30;
                layout.show_transcript = false;
            }),
        ),
        ("so large that the end is cut", open(|layout| layout.scale_pct = 300)),
        ("high contrast", open(|layout| layout.high_contrast = true)),
    ];
    insta::assert_snapshot!(frames(cases.iter().map(|(name, frame)| ((*name).to_owned(), frame))));
}

#[test]
fn each_choice_sends_its_value_and_the_value_now_takes_no_click() {
    let sent = sent(&open(|_| {}));
    let sent: Vec<_> = sent.iter().map(|(key, value)| (key.as_str(), value.clone())).collect();
    assert_eq!(
        sent,
        [
            ("hud.scale_pct", json!(75)),
            ("hud.scale_pct", json!(125)),
            ("hud.scale_pct", json!(150)),
            ("hud.scale_pct", json!(200)),
            ("hud.opacity_pct", json!(30)),
            ("hud.opacity_pct", json!(50)),
            ("hud.opacity_pct", json!(70)),
            ("hud.opacity_pct", json!(100)),
            ("hud.corner", json!("top_left")),
            ("hud.corner", json!("top_right")),
            ("hud.corner", json!("bottom_left")),
            ("hud.show_transcript", json!(false)),
        ]
    );
}

#[test]
fn the_config_reads_every_choice_and_the_panel_then_marks_it() {
    let faint = |layout: &mut HudLayout| layout.opacity_pct = 30;
    let moved = |layout: &mut HudLayout| {
        layout.corner = Corner::TopLeft;
        layout.scale_pct = 75;
        layout.show_transcript = false;
    };
    // Between them the two offer every choice, since each marks another one.
    let offered = [sent(&open(faint)), sent(&open(moved))].concat();
    for (key, value) in offered {
        let field = key.strip_prefix("hud.").unwrap();
        let mut config = serde_json::to_value(HudConfig::default()).unwrap();
        *config.get_mut(field).expect("the config has the setting") = value.clone();
        let config: HudConfig = serde_json::from_value(config).unwrap();
        let after = open(|layout| {
            layout.corner = config.corner;
            layout.scale_pct = config.scale_pct;
            layout.opacity_pct = config.opacity_pct;
            layout.show_transcript = config.show_transcript;
        });
        assert!(!sent_for(&after, &key).contains(&value), "{key} is {value} now");
    }
}

#[test]
fn a_value_between_the_choices_is_named_and_every_choice_takes_a_click() {
    let frame = open(|layout| {
        layout.scale_pct = 110;
        layout.opacity_pct = 85;
    });
    let said = texts(&frame.strip.items);
    assert!(said.contains(&"Size: 110 percent") && said.contains(&"Opacity: 85 percent"));
    assert_eq!(sent_for(&frame, "hud.scale_pct").len(), 5);
    assert_eq!(sent_for(&frame, "hud.opacity_pct").len(), 5);
    // One outside its range is named, and marked, as the layout draws it.
    let frame = open(|layout| {
        layout.scale_pct = 900;
        layout.opacity_pct = 200;
    });
    let said = texts(&frame.strip.items);
    assert!(said.contains(&"Size: 300 percent") && said.contains(&"Opacity: 100 percent"));
    assert!(!sent_for(&frame, "hud.opacity_pct").contains(&json!(100)));
    let frame = open(|layout| layout.scale_pct = 20);
    assert!(texts(&frame.strip.items).contains(&"Size: 75 percent"));
    assert!(!sent_for(&frame, "hud.scale_pct").contains(&json!(75)));
}

#[test]
fn a_click_on_an_opacity_moves_nothing_and_the_panel_says_when_it_will_show() {
    let places = |opacity_pct| {
        let frame = open(|layout| layout.opacity_pct = opacity_pct);
        assert_eq!(frame.strip.opacity_pct, opacity_pct.max(ASKING_OPACITY));
        let why = "Questions and panels show at 85 percent or more, to stay readable.";
        assert!(texts(&frame.strip.items).contains(&why), "{opacity_pct}");
        let place = |item: &Item| {
            let Item::Text(text) = item else { return None };
            Some(text.rect)
        };
        frame.strip.items.iter().filter_map(place).collect::<Vec<_>>()
    };
    let now = places(90);
    for opacity_pct in [30, 50, 70, 100] {
        assert_eq!(places(opacity_pct), now, "{opacity_pct}");
    }
}

/// Common work areas, from a small laptop to a 4K monitor.
const SCREENS: [Screen; 7] = [
    screen(1366, 728, 100),
    screen(1920, 1040, 100),
    screen(1920, 1030, 125),
    screen(1920, 1020, 150),
    screen(2560, 1400, 150),
    screen(2880, 1740, 200),
    screen(3840, 2080, 200),
];

const fn screen(w: u32, h: u32, dpi_pct: u16) -> Screen {
    Screen { work_area: Rect { x: 0, y: 0, w, h }, dpi_pct }
}

#[test]
fn no_size_takes_the_other_sizes_off_the_screen() {
    // The sizes on offer, and the largest that can be set by voice.
    for screen in SCREENS {
        for scale_pct in [75, 100, 125, 150, 200, 300] {
            let frame = open_on(&screen, |layout| layout.scale_pct = scale_pct);
            let others = if scale_pct == 300 { 5 } else { 4 };
            let sizes = sent_for(&frame, "hud.scale_pct");
            assert_eq!(sizes.len(), others, "{scale_pct} percent on {screen:?}");
            let texts = texts(&frame.strip.items);
            let says = |line: String| texts.contains(&line.as_str());
            // The largest leaves some of them no room for a page, so they show it at a smaller one.
            let waits = says(format!("Size: {scale_pct} percent, once there is room"));
            assert!(says(format!("Size: {scale_pct} percent")) || (waits && scale_pct == 300));
        }
    }
}

/// Strips with less and less room for a panel.
fn crowds() -> Vec<HudState> {
    let open = HudState { panel: Some(HudPanel::CommonSettings), ..state(Corner::BottomRight) };
    let mut crowds = Vec::new();
    for words in [1, 60, 130] {
        for count in 0..=4 {
            let approvals = (1..=count).map(|n| approval(n, &"word ".repeat(words))).collect();
            let asks = HudState { approvals, ..open.clone() };
            let mut busy = asks.clone();
            let render = job(1, "render", JobStatus::Queued);
            busy.lease = Some(HudLease::TookOver { job: render.id });
            busy.jobs = vec![render];
            busy.first_run = Some(first_run::view(&first_run::ALL, false));
            crowds.extend([asks, busy]);
        }
    }
    crowds
}

#[test]
fn every_size_on_offer_shows_the_sizes_or_none_can() {
    const ON_OFFER: [u32; 5] = [75, 100, 125, 150, 200];
    let low = [520, 440, 360, 296].map(|h| screen(1366, h, 100));
    let (mut lost, mut fitted, mut larger) = (0, 0, 0);
    let screens = SCREENS.into_iter().chain(low);
    for (state, screen) in screens.flat_map(|at| crowds().into_iter().map(move |on| (on, at))) {
        let frames = [75, 100, 125, 150, 200, 90, 110, 175, 300].map(|scale_pct| {
            let mut state = state.clone();
            state.layout.scale_pct = scale_pct;
            (u32::from(scale_pct), lay(&state, &screen))
        });
        let offers = |(_, frame): &(u32, Frame)| !sent_for(frame, "hud.scale_pct").is_empty();
        let shows = frames.iter().filter(|frame| offers(frame)).count();
        let on_offer = frames.iter().take(ON_OFFER.len()).filter(|frame| offers(frame)).count();
        let case = format!("{} approvals on {screen:?}", state.approvals.len());
        assert!([0, ON_OFFER.len()].contains(&on_offer), "{on_offer}: {case}");
        assert!(shows == frames.len() || low.contains(&screen), "{shows}: {case}");
        lost += usize::from(shows == 0);
        let says = |frame: &Frame, line: &str| texts(&frame.strip.items).contains(&line);
        let waits = |scale_pct: u32, frame: &Frame| {
            says(frame, &format!("Size: {scale_pct} percent, once there is room"))
        };
        let has_room = |on_offer: &u32| {
            frames.iter().any(|(pct, frame)| pct == on_offer && !waits(*pct, frame))
        };
        for (scale_pct, frame) in &frames {
            let set = says(frame, &format!("Size: {scale_pct} percent"));
            let waits = waits(*scale_pct, frame);
            assert!(shows == 0 || set != waits, "{scale_pct}: {case}");
            fitted += usize::from(waits);
            // It is drawn at the size that is set when that has room, or else at the next smaller
            // one on offer that has, or the next larger one.
            let mut others = ON_OFFER.into_iter().filter(has_room);
            let smaller = others.clone().rfind(|pct| pct < scale_pct);
            larger += usize::from(waits && smaller.is_none());
            let next = smaller.or_else(|| others.find(|pct| pct > scale_pct));
            let expected = if waits { next } else { Some(*scale_pct) };
            let width = 320 * u32::from(screen.dpi_pct) / 100;
            let pct = frame.strip.bounds.w * 100 / width;
            assert_eq!(Some(pct), expected, "{scale_pct}: {case}");
            if waits {
                let (_, drawn) = frames.iter().find(|(pct, _)| Some(*pct) == expected).unwrap();
                assert_eq!(frame.overlay, drawn.overlay, "{scale_pct}: {case}: so is the rest");
            }
        }
    }
    let counts = (lost, fitted, larger);
    assert!(lost > 10 && fitted > 100 && larger > 0, "{counts:?}");
}

#[test]
fn a_question_leaves_room_for_the_sizes_only_while_the_settings_panel_is_open() {
    // The lowest work area from which on a question shows whole beside the panel.
    let least = |panel: HudPanel| {
        let approvals = vec![approval(1, &"word ".repeat(60))];
        let state = HudState { approvals, panel: Some(panel), ..state(Corner::BottomRight) };
        let cut = |h: &u32| {
            let frame = lay(&state, &screen(1366, *h, 100));
            !takes(&frame, |input| matches!(input, HudInput::Approve(_)))
        };
        (100..600).rfind(cut).unwrap() + 1
    };
    let error = HudPanel::Error { id: 9, sentence: "It failed.".to_owned(), fix_label: None };
    // A page as high as a setting needs, with the row that turns it, in place of one line.
    let page = GAP + 96 + GAP + CONTROL;
    assert_eq!(least(HudPanel::CommonSettings) - least(error), page - (GAP + SMALL_LINE));
}

#[test]
fn everything_the_settings_panel_says_shows_whole_at_every_scale() {
    let state = HudState { panel: Some(HudPanel::CommonSettings), ..state(Corner::TopLeft) };
    for (scale, frame) in at_every_scale(&state) {
        let said = texts(&frame.strip.items);
        let last = "Each change applies at once. Say \"undo that\" to go back.";
        assert_eq!(said.last(), Some(&last), "{scale}: all of the panel");
        assert!(said.iter().all(|text| whole(&frame, text).is_some()), "{scale}: {said:?}");
    }
    // The longest caption there is, on a monitor too low for the size and on one too narrow.
    for small in [screen(1000, 300, 100), screen(700, 2000, 100)] {
        let frame = open_on(&small, |layout| layout.scale_pct = 300);
        assert!(whole(&frame, "Size: 300 percent, once there is room").is_some(), "{small:?}");
    }
}

#[test]
fn the_settings_panel_stays_on_the_strip() {
    super::panels::stays_on_the_strip(|state| state.panel = Some(HudPanel::CommonSettings));
}
