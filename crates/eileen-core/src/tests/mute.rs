//! A mute press that names what it saw, through `Core::step`: the core unmutes only the mute
//! whose number the press names, every other press mutes, and the HUD state names each press
//! taken, whether or not it changed the mute.

use eileen_contracts::core_io::{AudioCmd, Effect, Input, UserInput};
use eileen_contracts::hud::{MicState, MuteMark, MuteSeen};
use eileen_contracts::ids::PressId;

use super::Harness;

/// The press numbered `press`, which saw the mute numbered `epoch`, or nothing.
fn press(h: &mut Harness, press: u64, epoch: Option<u64>) -> Vec<Effect> {
    let seen = epoch.map(|epoch| MuteSeen { muted: true, epoch });
    h.step(Input::User(UserInput::MutePress { press: PressId(press), seen }))
}

/// The mute as the HUD state last said it.
fn mark(h: &Harness) -> MuteMark {
    h.hud.as_ref().map(|state| state.mute).unwrap_or_default()
}

fn capture_on(effects: &[Effect]) -> bool {
    effects.contains(&Effect::Audio(AudioCmd::SetCapture(true)))
}

#[test]
fn a_press_unmutes_only_the_mute_whose_number_it_names() {
    let mut h = Harness::new();
    h.step(Input::User(UserInput::SetMute(true)));
    let shown = mark(&h).epoch;
    // Unmuted and muted again elsewhere, a spoken mute say, before the press was read.
    h.step(Input::User(UserInput::SetMute(false)));
    h.step(Input::User(UserInput::SetMute(true)));
    assert_eq!(mark(&h).epoch, shown + 2, "each change has its number");
    let stale = press(&mut h, 1, Some(shown));
    assert!(!capture_on(&stale), "it saw a mute the core has left: {stale:?}");
    assert!(h.core.turns().muted(), "so it mutes, which the core already is");
    assert_eq!(mark(&h), MuteMark { epoch: shown + 2, answers: Some(PressId(1)) });
    let now = mark(&h).epoch;
    let fresh = press(&mut h, 2, Some(now));
    assert!(capture_on(&fresh), "the very mute the tray showed: {fresh:?}");
    assert_eq!(h.mic(), Some(&MicState::Listening));
    assert_eq!(mark(&h), MuteMark { epoch: now + 1, answers: Some(PressId(2)) });
    let again = press(&mut h, 3, Some(now));
    assert!(h.core.turns().muted(), "a second quick press carries the old number and mutes");
    assert!(!capture_on(&again));
    assert_eq!(mark(&h), MuteMark { epoch: now + 2, answers: Some(PressId(3)) });
}

#[test]
fn a_press_that_saw_nothing_or_the_microphone_on_mutes() {
    let mut h = Harness::new();
    let now = mark(&h).epoch;
    let on = Some(MuteSeen { muted: false, epoch: now });
    h.step(Input::User(UserInput::MutePress { press: PressId(4), seen: on }));
    assert!(h.core.turns().muted(), "the tray showed the microphone on");
    let muted = mark(&h).epoch;
    press(&mut h, 5, None);
    assert!(h.core.turns().muted(), "the tray showed nothing it could vouch for");
    assert_eq!(mark(&h), MuteMark { epoch: muted, answers: Some(PressId(5)) }, "yet answered");
}

#[test]
fn a_press_that_changes_nothing_is_still_answered_by_a_snapshot() {
    let mut h = Harness::new();
    h.step(Input::User(UserInput::SetMute(true)));
    let sent = h.hud_sent;
    press(&mut h, 9, None);
    assert_eq!(h.hud_sent, sent + 1, "the mute did not move, but the answer did");
    press(&mut h, 9, None);
    assert_eq!(h.hud_sent, sent + 1, "the same press again is no news");
}
