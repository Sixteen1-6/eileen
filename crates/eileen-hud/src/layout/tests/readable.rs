//! However faint or small the user sets the HUD, what it asks can be read.

use std::collections::BTreeMap;

use eileen_contracts::hud::{Corner, FirstRunChoice, HudLease, HudPanel, HudState};
use eileen_contracts::jobs::JobStatus;

use super::access::states;
use super::intent::contrast;
use super::{
    CORNERS, DESKTOP, approval, bypass, crowded, first_run, greyed, job, lay, state, within,
};
use crate::draw::Item;
use crate::layout::ASKING_OPACITY;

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

#[test]
fn every_text_on_a_strip_that_asks_stands_out_on_any_background() {
    let mut greyed_too = state(Corner::TopRight);
    greyed_too.approvals = vec![approval(1, "Send it")];
    greyed_too.heard = Some(greyed("want coffee before the meeting"));
    let states = states().into_iter().chain([greyed_too]);
    // A text with each colour on each fill that the strip draws one on.
    let mut texts = BTreeMap::new();
    for (mut state, high_contrast) in
        states.flat_map(|state| [(state.clone(), false), (state, true)])
    {
        state.layout.opacity_pct = 1;
        state.layout.high_contrast = high_contrast;
        let strip = lay(&state, &DESKTOP).strip;
        let mut fills = Vec::new();
        for item in strip.items.iter().filter(|_| strip.opacity_pct >= ASKING_OPACITY) {
            if let Item::Fill { rect, colour, .. } = item {
                fills.push((rect, colour.0));
            } else if let Item::Text(text) = item {
                let under = fills.iter().rev().find(|(rect, _)| within(&text.rect, rect));
                let (_, fill) = under.expect("every text is on the strip's own background");
                texts.insert((text.colour.0, *fill, strip.opacity_pct), text.content.clone());
            }
        }
    }
    assert!(texts.len() > 8, "both themes: {texts:?}");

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
