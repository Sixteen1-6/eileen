//! The pull request seed set, one test per seed and profile (BUILD.md section 4.7), each run
//! with every invariant the world checks so far and doublechecked: run twice, one trace hash.
//! The tests and the list the coverage test compares with `PR_SEEDS` and the profile names come
//! from one list of seeds (`with_seeds!`) and one of profiles (`profiles!`), so a seed or a
//! profile cannot be listed without its tests, or the other way round. The same seeds run the
//! handoffs to screen drivers and the outside agents, which have worlds of their own
//! (`eileen_sim::handoff`, `eileen_sim::guest`).

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::core_io::{Input, PlaybackEvent, UserInput};
use eileen_contracts::speech::VoiceEvent;
use eileen_sim::faults::SITES;
use eileen_sim::profile::names;
use eileen_sim::run::{PR_SEEDS, doublecheck, run_seed};
use eileen_sim::{Profile, guest, handoff};

/// Runs `seed` of `profile` twice; fails on a broken invariant or two traces.
fn check(profile: &str, seed: u64) {
    assert!(PR_SEEDS.contains(&seed), "seed {seed} is in the pull request set");
    let profile = Profile::load(profile).unwrap();
    match doublecheck(&profile, seed, None).unwrap() {
        Ok(report) => assert!(
            report.passed(),
            "{}\nseed {seed} of `{}` failed: {:?}\nfaults: {:?}\nreplay: {}",
            report.log,
            profile.name,
            report.failure,
            report.faults,
            report.replay_command()
        ),
        Err((first, second)) => {
            panic!("seed {seed} of `{}`: trace {first:#018x} then {second:#018x}", profile.name)
        }
    }
}

/// Runs the handoffs of `seed` twice; fails on a broken invariant or two traces.
fn check_handoffs(seed: u64) {
    let run = || {
        handoff::run_seed(seed, handoff::TURNS, handoff::Fault::Off)
            .unwrap_or_else(|broken| panic!("the handoffs of seed {seed} failed: {broken}"))
    };
    assert_eq!(run(), run(), "one seed gives one trace");
}

/// Runs the outside agents of `seed` twice; fails on a broken invariant or two traces.
fn check_guests(seed: u64) {
    let run = || {
        guest::run_seed(seed, guest::TURNS, guest::Fault::Off)
            .unwrap_or_else(|broken| panic!("the guests of seed {seed} failed: {broken}"))
    };
    assert_eq!(run(), run(), "one seed gives one trace");
}

/// Calls the macro `$m` with `$args`, then every pull request seed as `test_name = seed;`, in
/// `PR_SEEDS`'s order.
macro_rules! with_seeds {
    ($m:ident! $($args:tt)*) => {
        $m! {
            $($args)*
            seed_1 = 1;
            seed_2 = 2;
            seed_3 = 3;
            seed_7 = 7;
            seed_42 = 42;
            seed_1000 = 1_000;
            seed_65537 = 65_537;
            seed_c0ffee = 0x00C0_FFEE;
            seed_deadbeef = 0xDEAD_BEEF;
            seed_5eed = 0x5EED_0000_0000_0001;
            seed_max_minus_one = u64::MAX - 1;
            seed_max = u64::MAX;
        }
    };
}

/// One module of tests for a profile: one test per seed.
macro_rules! seed_tests {
    ($module:ident = $profile:literal; $($name:ident = $seed:expr;)*) => {
        mod $module {
            use super::check;

            $(
                #[test]
                fn $name() {
                    check($profile, $seed);
                }
            )*
        }
    };
}

/// One module of tests for a world apart from the profiles': one test per seed.
macro_rules! tests_apart {
    ($module:ident = $check:ident; $($name:ident = $seed:expr;)*) => {
        mod $module {
            use super::$check;

            $(
                #[test]
                fn $name() {
                    $check($seed);
                }
            )*
        }
    };
}

/// The seeds, as an array.
macro_rules! seed_list {
    ($($name:ident = $seed:expr;)*) => {
        [$($seed),*]
    };
}

/// A module of seed tests per profile, and the names of the profiles tested.
macro_rules! profiles {
    ($($module:ident = $profile:literal;)*) => {
        $(with_seeds!(seed_tests! $module = $profile;);)*

        /// Every profile with a module of seed tests, in order.
        const TESTED_PROFILES: &[&str] = &[$($profile),*];
    };
}

profiles! {
    default = "default";
    barge_in_heavy = "barge-in-heavy";
    many_jobs = "many-jobs";
    flaky_sidecars = "flaky-sidecars";
    media_playing = "media-playing";
    low_memory = "low-memory";
    room_talk = "room-talk";
    flaky_hud = "flaky-hud";
}

with_seeds!(tests_apart! handoffs = check_handoffs;);
with_seeds!(tests_apart! guests = check_guests;);

/// What of `wanted`, fault sites and names of clicks on the HUD that a hand makes, no pull request
/// seed of `profile` reaches.
fn missed(profile: &str, mut wanted: BTreeSet<&'static str>) -> BTreeSet<&'static str> {
    let profile = Profile::load(profile).unwrap();
    for seed in PR_SEEDS {
        if wanted.is_empty() {
            break;
        }
        let report = run_seed(&profile, *seed, None).unwrap();
        for fault in &report.faults {
            wanted.remove(fault.site.as_str());
        }
        for record in &report.inputs {
            if let Input::User(UserInput::Hud { input, physical: true }) = &record.input {
                wanted.retain(|name| !format!("{input:?}").starts_with(name));
            }
        }
    }
    wanted
}

/// The world's fault sites whose names start with `part`.
fn sites(part: &str) -> BTreeSet<&'static str> {
    SITES.iter().map(|(site, _)| *site).filter(|site| site.starts_with(part)).collect()
}

/// What the invariants say of a brain that fails holds for nothing unless a seed makes one fail in
/// each way. This profile has every fault on.
#[test]
fn the_seeds_reach_every_fault_of_the_brain() {
    assert_eq!(missed("flaky-sidecars", sites("sim.brain.")), BTreeSet::new());
}

/// The same for the HUD's process, and for the clicks that the core acts on.
#[test]
fn the_seeds_reach_every_fault_of_the_hud_and_every_click_on_it() {
    let mut wanted = sites("sim.hud.");
    assert_eq!(wanted.len(), 3, "{wanted:?}");
    wanted.extend(["Mute", "Unmute", "DismissPanel", "RunHeardLine", "Approve", "Deny"]);
    assert_eq!(missed("flaky-hud", wanted), BTreeSet::new());
}

/// What the invariants say of words that no speaker plays holds for nothing unless a seed loses the
/// speaker under some.
#[test]
fn the_seeds_lose_the_speaker_under_her_words() {
    let profile = Profile::load("default").unwrap();
    let lost = PR_SEEDS.iter().any(|seed| {
        // The device reports how far it is until the utterance is over.
        let mut playing = false;
        run_seed(&profile, *seed, None).unwrap().inputs.iter().any(|record| {
            let Input::Playback(event) = &record.input else { return false };
            let was_playing = playing;
            playing = matches!(event, PlaybackEvent::Played { .. });
            was_playing && matches!(event, PlaybackEvent::Stalled)
        })
    });
    assert!(lost, "none does");
}

/// What the invariants say of speech without the name holds for nothing unless a seed has the judge
/// say each of its words, in time and too late, and has it missing.
#[test]
fn the_seeds_reach_every_answer_of_the_judge() {
    let profile = Profile::load("room-talk").unwrap();
    let mut left = BTreeSet::from(
        ["Ready", "FilesMissing", "NotLoaded", "No", "Unsure", "Yes", "a late answer"]
            .map(str::to_owned),
    );
    for seed in PR_SEEDS {
        if left.is_empty() {
            break;
        }
        let mut ended = BTreeMap::new();
        for record in run_seed(&profile, *seed, None).unwrap().inputs {
            let now = record.mono;
            let Input::Voice(event) = record.input else { continue };
            if let VoiceEvent::EndOfTurn { turn, .. } = event {
                ended.insert(turn, now);
            } else if let VoiceEvent::Judge(state) = event {
                left.remove(&format!("{state:?}"));
            } else if let VoiceEvent::Judged { turn, verdict } = event {
                let asked = ended.get(&turn).expect("it is asked at the end of a turn");
                let late = now.0 - asked.0 > 600_000_000;
                left.remove(&if late {
                    "a late answer".to_owned()
                } else {
                    format!("{verdict:?}")
                });
            }
        }
    }
    assert_eq!(left, BTreeSet::new(), "no seed reaches these");
}

#[test]
fn every_pull_request_seed_and_profile_has_a_test() {
    let tested: &[u64] = &with_seeds!(seed_list!);
    assert_eq!(tested, PR_SEEDS, "one test per seed, in order");
    assert_eq!(TESTED_PROFILES, names().as_slice(), "a module of seed tests per profile, in order");
}
