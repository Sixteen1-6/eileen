//! Calls judged by capture frame through `Core::step` (BUILD.md section 2.8, decision D107): the
//! speech process may hold any event behind an earlier turn's late words, and the audio
//! component's stamp of a call's edge comes before every event caused at or after its frame but
//! may overtake events caused earlier. Under every seeded order, speech inside a call is never
//! routed, with the speech outbox's late mark (a start sent 8 frames or more after its frame says
//! `replayed`) and without it. A command said after the call is always routed only without the
//! mark: this models the pipeline once the mark is removed. While the mark stays, such a command
//! held behind a late end is still dropped, as eileen-speech's
//! `a_command_held_behind_a_late_end_after_a_call_goes_to_nobody_as_well` pins. Every step keeps
//! every invariant the world checks.

use eileen_contracts::core_io::{ActivityEvent, Input, UserInput};
use eileen_contracts::ids::{Personal, TurnId};
use eileen_contracts::speech::{TurnEndReason, VoiceEvent};
use eileen_core::call_frames::PRE_ROLL;
use eileen_sim::parts::LOAD_MS;
use eileen_sim::{Profile, World};
use eileen_stdx::rng::CoreRng;

/// An unnamed command, which only live speech may route.
const COMMAND: &str = "what time is it";

/// The speech outbox's `LATE`: a start sent this many frames or more after its own frame is
/// marked `replayed`, while the mark stays.
const LATE: u64 = 8;

/// Paced time between two inputs, and after an end, so a reply is over before the next turn.
const BETWEEN_MS: u64 = 300;
const AFTER_END_MS: u64 = 4_000;

fn step(world: &mut World, input: Input) {
    let outcome = world.step(input);
    assert_eq!(outcome.violation, None, "{}", outcome.line);
}

fn settle(world: &mut World, ms: u64) {
    for outcome in world.settle(ms) {
        assert_eq!(outcome.violation, None, "{}", outcome.line);
    }
    assert_eq!(world.pending_violation(), None, "after the last step");
}

/// One turn the user said, by the frames it was heard in.
#[derive(Debug, Clone, Copy)]
struct Said {
    start: u64,
    end: u64,
}

/// What reaches the core, in the order it comes.
#[derive(Debug, Clone, Copy)]
enum Arrives {
    /// The desktop's notice and, at once after it, the audio component's stamp.
    Edge {
        held: bool,
        frame: u64,
    },
    /// A start, and whether the outbox sent it 8 frames or more after its own frame.
    Start {
        n: usize,
        late: bool,
    },
    End(usize),
}

/// A call from `grab` to `release`, its stamps up to 8 frames late on the take and 64 on the
/// release, and turns one after another from before it to after it.
struct Scenario {
    grab: u64,
    release: u64,
    taken: u64,
    released: u64,
    said: Vec<Said>,
}

fn scenario(rng: &mut CoreRng) -> Scenario {
    let grab = rng.range(600, 1_200);
    let release = grab + rng.range(50, 900);
    let taken = grab + rng.range(0, 9);
    let released = (release + rng.range(0, 65)).max(taken + 1);
    let mut said = Vec::new();
    let mut cursor = grab.saturating_sub(rng.range(0, 500));
    while cursor < released + 300 {
        let start = cursor + rng.range(PRE_ROLL, 250);
        let end = start + rng.range(8, 120);
        said.push(Said { start, end });
        cursor = end + 1;
    }
    Scenario { grab, release, taken, released, said }
}

/// The speech process's events in their own order, one turn's words late by up to 400 frames
/// and every event after them held behind them, with each edge put at a random place no later
/// than the first event caused at or after its frame, and the release after the take.
fn arrival(rng: &mut CoreRng, s: &Scenario) -> Vec<Arrives> {
    let wide = |n: usize| u64::try_from(n).unwrap();
    let late_words = usize::try_from(rng.range(0, wide(s.said.len()))).unwrap();
    let held_until = s.said[late_words].end + rng.range(0, 400);
    let mut speech: Vec<(u64, Arrives)> = Vec::new();
    for (n, said) in s.said.iter().enumerate() {
        let late = n > late_words && held_until >= said.start + LATE;
        speech.push((said.start, Arrives::Start { n, late }));
        speech.push((said.end, Arrives::End(n)));
    }
    let limit = |frame: u64| speech.iter().position(|(at, _)| *at >= frame).unwrap_or(speech.len());
    let pick = |rng: &mut CoreRng, lo: usize, hi: usize| {
        usize::try_from(rng.range(wide(lo), wide(hi.max(lo)) + 1)).unwrap()
    };
    let take_at = pick(rng, 0, limit(s.taken));
    let release_at = pick(rng, take_at, limit(s.released));
    let mut out: Vec<Arrives> = speech.iter().map(|(_, event)| *event).collect();
    out.insert(release_at, Arrives::Edge { held: false, frame: s.released });
    out.insert(take_at, Arrives::Edge { held: true, frame: s.taken });
    out
}

fn turn(n: usize) -> TurnId {
    TurnId::from_parts(1, u128::try_from(n).unwrap() + 1)
}

/// Runs one order through a fresh world, the late mark set on late starts when `late_mark`;
/// which turns were routed.
fn routed(seed: u64, s: &Scenario, order: &[Arrives], late_mark: bool) -> Vec<bool> {
    let mut world = World::new(Profile::default_profile().unwrap(), seed);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    for event in order {
        match *event {
            Arrives::Edge { held, frame } => {
                step(&mut world, Input::Activity(ActivityEvent::MicInUseElsewhere(held)));
                step(&mut world, Input::Voice(VoiceEvent::MicElsewhereAt { held, frame }));
                settle(&mut world, BETWEEN_MS);
            }
            Arrives::Start { n, late } => {
                let frame = s.said[n].start;
                let replayed = late_mark && late;
                let start = VoiceEvent::SpeechStarted { turn: turn(n), source: 0, replayed, frame };
                step(&mut world, Input::Voice(start));
                settle(&mut world, BETWEEN_MS);
            }
            Arrives::End(n) => {
                let end = VoiceEvent::EndOfTurn {
                    turn: turn(n),
                    text: Personal::new(COMMAND.to_owned()),
                    smart_turn_pct: 92,
                    silence_ms: 250,
                    asr_confidence_pct: 96,
                    reason: TurnEndReason::SmartTurn,
                    source: 0,
                    level_db: -28,
                    frame: s.said[n].end,
                };
                step(&mut world, Input::Voice(end));
                settle(&mut world, AFTER_END_MS);
            }
        }
    }
    (0..s.said.len())
        .map(|n| world.published().iter().any(|e| e.ctx.turn == Some(turn(n))))
        .collect()
}

#[test]
fn speech_inside_a_call_is_never_routed_and_a_command_after_it_always_is() {
    let (mut inside, mut after, mut dropped_by_the_mark) = (0, 0, 0);
    for seed in 0..300 {
        let mut rng = CoreRng::from_seed(seed);
        let s = scenario(&mut rng);
        for order in 0..4 {
            let events = arrival(&mut rng, &s);
            let marked = routed(seed, &s, &events, true);
            let unmarked = routed(seed, &s, &events, false);
            for (n, said) in s.said.iter().enumerate() {
                let at = format!("seed {seed}, order {order}, turn {n} {said:?}: {events:?}");
                let heard_from = said.start.saturating_sub(PRE_ROLL);
                // The known gap: a turn ended before the take's stamp is judged without it.
                if said.end >= s.taken && heard_from < s.release && said.end >= s.grab {
                    assert!(!unmarked[n], "{at} leaked");
                    assert!(!marked[n], "{at} leaked with the late mark");
                    inside += 1;
                }
                if heard_from >= s.released {
                    assert!(unmarked[n], "{at} was dropped after the call");
                    after += 1;
                    dropped_by_the_mark += usize::from(!marked[n]);
                }
            }
        }
    }
    assert!(inside > 400 && after > 400, "both kinds were tried: {inside} inside, {after} after");
    // Today's cost of the late mark; once it is removed, this expectation goes with it.
    assert!(dropped_by_the_mark > 0, "the mark still drops some commands after a call");
}
