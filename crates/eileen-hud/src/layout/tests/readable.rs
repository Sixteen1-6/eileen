//! However faint or small the user sets the HUD, what it asks can be read.

use std::collections::BTreeMap;

use eileen_contracts::config::HudConfig;
use eileen_contracts::hud::{
    Corner, FirstRunChoice, HudIntent, HudJob, HudLease, HudPanel, HudState,
};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::JobStatus;

use super::access::states;
use super::intent::contrast;
use super::{
    CORNERS, DESKTOP, all_on, approval, bypass, crowded, first_run, greyed, job, lay, mic_states,
    state, within,
};
use crate::draw::{Item, Layer, Rect};
use crate::layout::{ASKING_OPACITY, NORMAL};

/// Everything a job can do.
const JOBS: [JobStatus; 8] = [
    JobStatus::Queued,
    JobStatus::Running,
    JobStatus::Blocked,
    JobStatus::AwaitingApproval,
    JobStatus::Completed,
    JobStatus::Failed,
    JobStatus::Cancelled,
    JobStatus::Interrupted,
];

#[test]
fn a_faint_hud_is_readable_while_it_asks() {
    let opacity = |change: &dyn Fn(&mut HudState), set: u8| {
        let mut state = state(Corner::BottomRight);
        state.layout.opacity_pct = set;
        change(&mut state);
        lay(&state, &DESKTOP).strip.opacity_pct
    };
    let render = job(1, "render", JobStatus::Running);
    let learned = HudPanel::Learned { lines: vec!["Resolve: go to a timecode".to_owned()] };
    let asks: [&dyn Fn(&mut HudState); 5] = [
        &|state| state.approvals = vec![approval(1, "Send it")],
        &|state| state.panel = Some(learned.clone()),
        &|state| state.first_run = Some(first_run::view(&[FirstRunChoice::Skip], false)),
        &|state| state.lease = Some(HudLease::TookOver { job: render.id }),
        &|state| state.indicators.bypass = Some(bypass::for_a_task()),
    ];
    for ask in asks {
        assert_eq!(opacity(ask, 20), ASKING_OPACITY);
        assert_eq!(opacity(ask, 95), 95, "an opacity that is enough does not change");
    }
    assert_eq!(opacity(&|_| {}, 20), 20, "nothing asked, as the user set it");
    let holds = HudLease::Active { job: render.id, seconds_left: 9 };
    assert_eq!(opacity(&|state| state.lease = Some(holds.clone()), 20), 20);
}

/// Texts by their colour, the colour of the box they are on and the opacity of the window, in
/// percent.
type Texts = BTreeMap<([u8; 4], [u8; 4], u8), String>;

/// Adds the layer's texts.
fn add(texts: &mut Texts, layer: &Layer) {
    let mut fills = Vec::new();
    for item in &layer.items {
        if let Item::Fill { rect, colour, .. } = item {
            fills.push((rect, colour.0));
        } else if let Item::Text(text) = item {
            let under = fills.iter().rev().find(|(rect, _)| within(&text.rect, rect));
            let (_, fill) = under.expect("every text is on a box of the layer");
            texts.insert((text.colour.0, *fill, layer.opacity_pct), text.content.clone());
        }
    }
}

/// Each text has a contrast of at least 4.5:1 with its box, whatever is behind the HUD, as WCAG 2.2
/// asks.
fn stand_out(texts: Texts) {
    let over = |[red, green, blue, alpha]: [u8; 4], under: [f64; 3], opacity: f64| {
        let alpha = f64::from(alpha) / 255.0 * opacity;
        let colour = [red, green, blue].map(f64::from);
        [0, 1, 2].map(|i| alpha * colour[i] + (1.0 - alpha) * under[i])
    };
    let levels = || (0..=255_u8).step_by(51).map(f64::from);
    for ((ink, fill, opacity_pct), content) in texts {
        let opacity = f64::from(opacity_pct) / 100.0;
        let backgrounds = levels().flat_map(|red| {
            levels().flat_map(move |green| levels().map(move |blue| [red, green, blue]))
        });
        // The window is mixed with what is behind it as one picture, so a text covers its own fill.
        let contrasts = backgrounds
            .map(|under| contrast(over(ink, under, opacity), over(fill, under, opacity)));
        let least = contrasts.fold(f64::INFINITY, f64::min);
        assert!(least >= 4.5, "{content:?} in {ink:?} on {fill:?}: {least:.2}:1");
    }
}

#[test]
fn every_text_on_a_strip_that_asks_stands_out_on_any_background() {
    let mut greyed_too = state(Corner::TopRight);
    greyed_too.approvals = vec![approval(1, "Send it")];
    greyed_too.heard = Some(greyed("want coffee before the meeting"));
    let states = states().into_iter().chain([greyed_too]);
    let mut texts = Texts::new();
    for (mut state, high_contrast) in
        states.flat_map(|state| [(state.clone(), false), (state, true)])
    {
        state.layout.opacity_pct = 1;
        state.layout.high_contrast = high_contrast;
        let strip = lay(&state, &DESKTOP).strip;
        if strip.opacity_pct >= ASKING_OPACITY {
            add(&mut texts, &strip);
        }
    }
    assert!(texts.len() > 8, "both themes: {texts:?}");
    stand_out(texts);
}

/// The strip's and the overlay's: whatever the microphone and the jobs do, every indicator, and an
/// outline with its label.
#[test]
fn every_text_stands_out_on_any_background_at_the_default_opacity() {
    let mut texts = Texts::new();
    let mics = mic_states().map(|mic| HudState { mic, ..state(Corner::TopRight) });
    let jobs = JOBS.map(|status| {
        let line = Some(Untrusted::new("a line".to_owned()));
        HudState {
            jobs: vec![HudJob { line, ..job(1, "render", status) }],
            ..state(Corner::TopRight)
        }
    });
    let mut marked = HudState { indicators: all_on(), ..state(Corner::TopRight) };
    let rect = Rect { x: 300, y: 400, w: 120, h: 40 };
    marked.intent = Some(HudIntent { rect, label: "Save".to_owned() });
    for mut state in states().into_iter().chain(mics).chain(jobs).chain([marked]) {
        state.layout.opacity_pct = HudConfig::default().opacity_pct;
        let frame = lay(&state, &DESKTOP);
        add(&mut texts, &frame.strip);
        add(&mut texts, &frame.overlay);
    }
    for colour in [NORMAL.text, NORMAL.dim, NORMAL.warn, NORMAL.alert] {
        assert!(texts.keys().any(|(ink, ..)| *ink == colour.0), "{colour:?}");
    }
    stand_out(texts);
}

#[test]
fn no_text_on_a_monitor_with_room_is_smaller_than_nine_pixels() {
    for corner in CORNERS {
        let mut state = crowded(corner);
        state.layout.scale_pct = 1;
        let frame = lay(&state, &DESKTOP);
        let items = frame.overlay.items.iter().chain(&frame.strip.items);
        let size = |item: &Item| if let Item::Text(text) = item { Some(text.size) } else { None };
        assert_eq!(items.filter_map(size).min(), Some(9));
    }
}
