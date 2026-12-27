//! The HUD's process in the world: the core starts it, notices a crash, a hang and a load that
//! never finishes, and starts it again, while everything else goes on.

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::ids::Personal;
use eileen_contracts::speech::SpeechCmd;
use eileen_sim::faults::{Faults, HUD_CRASH, HUD_SLOW_LOAD};
use eileen_sim::invariants::{ChildEvent, HUD_HUNG_KILL_MS, HUD_LOAD_KILL_MS};
use eileen_sim::parts::{HEARTBEAT_MS, HUD_LOAD_MS, LOAD_MS, Process, SLOW_LOAD_MS};
use eileen_sim::{BrainReply, Profile, World};

/// A world of `profile` whose core took its first step.
fn world_with(profile: &str, faults: Faults) -> World {
    let mut world = World::new(Profile::load(profile).unwrap(), 1);
    world.set_faults(faults);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    world
}

/// A world with a HUD, in which the HUD and the speech process are ready.
fn ready() -> World {
    let mut world = world_with("flaky-hud", Faults::off());
    settle(&mut world, LOAD_MS);
    assert_eq!(world.speech().process(), Process::Up, "speech is ready");
    assert_eq!(world.hud_process().process(), Process::Up, "and so is the HUD");
    world
}

fn step(world: &mut World, input: Input) {
    let outcome = world.step(input);
    assert_eq!(outcome.violation, None, "{}", outcome.line);
}

fn settle(world: &mut World, ms: u64) {
    for outcome in world.settle(ms) {
        assert_eq!(outcome.violation, None, "{}", outcome.line);
    }
}

/// What happened to `child` so far, and when.
fn life(world: &World, child: SidecarId) -> Vec<(u64, ChildEvent)> {
    let of_it = world.children().iter().filter(|record| record.child == child);
    of_it.map(|record| (record.at_ms, record.event)).collect()
}

#[test]
fn a_core_with_a_hud_starts_it_and_one_without_never_does() {
    let mut world = world_with("flaky-hud", Faults::off());
    assert_eq!(life(&world, SidecarId::Hud), [(0, ChildEvent::Started)], "with the first step");
    settle(&mut world, HUD_LOAD_MS);
    assert_eq!(world.hud_process().process(), Process::Up);
    assert_eq!(world.hud_shown(), world.hud(), "it shows what the core sent last");
    settle(&mut world, 60_000);
    assert_eq!(life(&world, SidecarId::Hud).len(), 1, "and lives on its heartbeats");

    let mut world = world_with("flaky-sidecars", Faults::off());
    settle(&mut world, 60_000);
    assert_eq!(world.hud_process().process(), Process::Off);
    assert_eq!(life(&world, SidecarId::Hud), [], "no command ever named it");
    assert_eq!(world.hud_shown(), None);
}

/// Whether the speech process was told to say something with `part` in it.
fn to_say(world: &World, part: &str) -> bool {
    world.effects().iter().any(|effect| {
        matches!(&effect.body, Effect::Speech(SpeechCmd::Speak { clauses, .. })
            if clauses.iter().any(|clause| clause.contains(part)))
    })
}

#[test]
fn a_hud_that_crashes_comes_back_after_a_second_and_the_talk_goes_on() {
    let mut world = ready();
    world.script_brain(BrainReply::text(&[
        "Rivers carry rain and snow downhill to the sea. ",
        "They also ",
        "shape the ",
        "land and ",
        "feed the ",
        "fields. ",
    ]));
    let text = Personal::new("tell me about rivers".to_owned());
    step(&mut world, Input::User(UserInput::Typed { text }));
    let begins = (0..100).any(|_| {
        settle(&mut world, 50);
        !world.device().speaking().is_empty()
    });
    assert!(begins, "she answers");
    let speaking = world.device().speaking();
    assert!(!to_say(&world, "fields"), "and her answer goes on");
    let at = world.now_ms();
    world.crash_hud();
    settle(&mut world, 500);
    assert_eq!(world.device().speaking(), speaking, "she is not cut off");
    settle(&mut world, 500 + HUD_LOAD_MS);
    assert_eq!(world.hud_process().process(), Process::Up);
    settle(&mut world, 10_000);
    assert!(to_say(&world, "fields"), "and the rest of it is said aloud too");
    assert!(world.device().speaking().is_empty(), "to its end");
    let expected =
        [(0, ChildEvent::Started), (at, ChildEvent::Down), (at + 1_000, ChildEvent::Restarted)];
    assert_eq!(life(&world, SidecarId::Hud), expected);
    assert_eq!(
        life(&world, SidecarId::Speech),
        [(0, ChildEvent::Started)],
        "nobody else went down"
    );
}

#[test]
fn a_hud_that_hangs_is_killed_after_ten_seconds_and_comes_back() {
    let mut world = ready();
    let at = world.now_ms();
    world.hang_hud();
    settle(&mut world, HUD_HUNG_KILL_MS + 1_000 + HUD_LOAD_MS + 100);
    let hud = life(&world, SidecarId::Hud);
    let down = hud.iter().find(|(_, event)| *event == ChildEvent::Down).unwrap().0;
    assert!((at + 9_000..=at + HUD_HUNG_KILL_MS).contains(&down), "{hud:?}");
    assert_eq!(world.hud_process().process(), Process::Up, "{hud:?}");
}

#[test]
fn a_hud_whose_load_never_finishes_is_killed_after_thirty_seconds_and_tried_again() {
    let mut world = World::new(Profile::load("flaky-hud").unwrap(), 1);
    world.stick_hud_loads(true);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, HUD_LOAD_KILL_MS - 1);
    assert_eq!(world.hud_process().process(), Process::Loading, "it has that long");
    world.stick_hud_loads(false);
    settle(&mut world, 1 + 1_000 + HUD_LOAD_MS + 100);
    let hud = life(&world, SidecarId::Hud);
    assert!(hud.contains(&(HUD_LOAD_KILL_MS, ChildEvent::Down)), "{hud:?}");
    assert_eq!(world.hud_process().process(), Process::Up, "{hud:?}");
}

#[test]
fn a_slow_load_is_waited_for() {
    let mut world = world_with("flaky-hud", Faults::every(&[HUD_SLOW_LOAD]).unwrap());
    let down = HUD_LOAD_MS + HEARTBEAT_MS;
    settle(&mut world, down + 1_000 + HUD_LOAD_MS + SLOW_LOAD_MS - 1);
    assert_eq!(world.hud_process().process(), Process::Loading);
    settle(&mut world, 1);
    assert_eq!(world.hud_process().process(), Process::Up);
    let expected =
        [(0, ChildEvent::Started), (down, ChildEvent::Down), (down + 1_000, ChildEvent::Restarted)];
    assert_eq!(life(&world, SidecarId::Hud), expected, "one more start was enough");
}

#[test]
fn a_hud_that_crashes_at_each_heartbeat_is_restarted_with_backoff() {
    let mut world = world_with("flaky-hud", Faults::every(&[HUD_CRASH]).unwrap());
    settle(&mut world, 180_000);
    let hud = life(&world, SidecarId::Hud);
    let restarts: Vec<u64> = hud
        .iter()
        .filter(|(_, event)| *event == ChildEvent::Restarted)
        .map(|(at, _)| *at)
        .collect();
    let gaps: Vec<u64> = restarts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let up = HUD_LOAD_MS + 1_000;
    assert_eq!(gaps, [2_000 + up, 4_000 + up, 8_000 + up, 16_000 + up, 32_000 + up, 60_000 + up]);
    assert_eq!(
        life(&world, SidecarId::Speech),
        [(0, ChildEvent::Started)],
        "nobody else went down"
    );
}

#[test]
fn a_restarted_core_starts_its_own_hud() {
    let mut world = ready();
    settle(&mut world, 5_000);
    let at = world.now_ms();
    world.restart_core();
    assert_eq!(world.hud_process().process(), Process::Off, "it went with the core");
    settle(&mut world, 5_000 + HUD_LOAD_MS);
    let hud = life(&world, SidecarId::Hud);
    assert_eq!(hud.len(), 3, "{hud:?}");
    assert_eq!(hud[1], (at, ChildEvent::Down));
    assert_eq!(hud[2].1, ChildEvent::Started, "not a restart: this core never had one");
    assert_eq!(world.hud_process().process(), Process::Up);
}
