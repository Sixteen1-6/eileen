//! Mute presses that name what they saw, and clicks on the HUD's mic button, against the real core:
//! invariant 9's watch counts the mute's changes from the core's announcements alone, and a press
//! that did not see the mute the core holds never turns capture on, and a core resumed from a
//! snapshot goes on from its number.

use eileen_contracts::core_io::{Input, UserInput};
use eileen_contracts::hud::{HudInput, MicState, MuteSeen};
use eileen_contracts::ids::PressId;

use super::World;
use crate::Profile;

fn step(world: &mut World, input: Input) {
    let outcome = world.step(input);
    assert_eq!(outcome.violation, None, "{}", outcome.line);
}

fn mute(world: &mut World, muted: bool) {
    step(world, Input::User(UserInput::SetMute(muted)));
}

/// The press numbered `press`, which saw the mute numbered `epoch`.
fn press(world: &mut World, press: u64, epoch: u64) {
    let seen = Some(MuteSeen { muted: true, epoch });
    step(world, Input::User(UserInput::MutePress { press: PressId(press), seen }));
}

/// The mute's number as the core's HUD state last said it.
fn epoch(world: &World) -> u64 {
    world.hud.as_ref().map_or(0, |state| state.mute.epoch)
}

fn muted(world: &World) -> bool {
    world.hud.as_ref().is_some_and(|state| state.mic == MicState::Muted)
}

#[test]
fn a_press_unmutes_only_the_mute_it_saw_and_the_watch_agrees() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    mute(&mut world, true);
    let shown = epoch(&world);
    mute(&mut world, false);
    mute(&mut world, true);
    press(&mut world, 1, shown);
    assert!(muted(&world), "a mute the core has left: the press mutes");
    let now = epoch(&world);
    press(&mut world, 2, now);
    assert!(!muted(&world), "the very mute the core holds: it unmutes");
}

#[test]
fn the_watch_takes_the_mute_number_from_the_snapshot_a_core_resumes() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    for muted in [true, false, true] {
        mute(&mut world, muted);
    }
    let then = epoch(&world);
    world.restart_core();
    // The new core's first step turns capture off for the mute it resumed.
    mute(&mut world, true);
    press(&mut world, 3, then);
    assert!(!muted(&world), "the resumed core goes on from that number, and unmutes it");
}

#[test]
fn a_click_on_the_mic_button_mutes_or_ends_the_mute_it_names_and_the_watch_agrees() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    let click = |world: &mut World, input: HudInput, physical: bool| {
        step(world, Input::User(UserInput::Hud { input, physical }));
    };
    click(&mut world, HudInput::Mute, false);
    assert!(muted(&world), "whoever made it");
    let shown = HudInput::Unmute { epoch: epoch(&world) };
    click(&mut world, shown.clone(), false);
    assert!(muted(&world), "a program's click ends no mute");
    click(&mut world, shown.clone(), true);
    assert!(!muted(&world), "the person's own does");
    click(&mut world, shown.clone(), true);
    assert!(!muted(&world), "and one more, on the same picture, changes nothing");
    mute(&mut world, true);
    click(&mut world, shown, true);
    assert!(muted(&world), "nor does one on a mute before this one");
}
