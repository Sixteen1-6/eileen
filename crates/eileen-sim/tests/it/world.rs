//! The world of section 4.7 around the real core: the PC's memory readings every 5 s with a
//! heavy app that grows, pages and closes, the CPU and power, a brain that stalls, and each
//! fault point breaking its part on purpose. Every step keeps every invariant the world checks.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::connectors::{SidecarEvent, SidecarId};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::harness::{
    BrainCmd, BrainSlot, HookDecision, HookReply, ServiceProblem, WorkerCmd, WorkerEvent,
    WorkerRefusal,
};
use eileen_contracts::hud::HudPanel;
use eileen_contracts::ids::{Personal, TurnId, Untrusted};
use eileen_contracts::jobs::MemoryPressure;
use eileen_contracts::speech::{SpeechCmd, TurnEndReason, VoiceEvent};
use eileen_sim::faults::{
    self, BRAIN_CRASH, BRAIN_EMPTY, BRAIN_FAIL, BRAIN_NO_START, BRAIN_PAID, BUS_STALL, Faults,
    SPEECH_CRASH, SPEECH_SLOW_LOAD, WORKER_CRASH,
};
use eileen_sim::invariants::ChildEvent;
use eileen_sim::parts::{Came, LOAD_MS, Outage, Process, SLOW_LOAD_MS, Then};
use eileen_sim::world::StepOutcome;
use eileen_sim::{BrainReply, Profile, World};

/// A world of `profile` whose core took its first step and whose speech process is ready,
/// with `faults` switched on from the start.
fn world_with(profile: &str, faults: Faults) -> World {
    let mut world = World::new(Profile::load(profile).unwrap(), 1);
    world.set_faults(faults);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    world
}

fn ready(profile: &str) -> World {
    let mut world = world_with(profile, Faults::off());
    settle(&mut world, LOAD_MS);
    assert_eq!(world.speech().process(), Process::Up, "speech is ready");
    world
}

fn ok(outcomes: &[StepOutcome]) {
    for outcome in outcomes {
        assert_eq!(outcome.violation, None, "{}", outcome.line);
    }
}

fn step(world: &mut World, input: Input) {
    let outcome = world.step(input);
    assert_eq!(outcome.violation, None, "{}", outcome.line);
}

fn settle(world: &mut World, ms: u64) {
    let outcomes = world.settle(ms);
    ok(&outcomes);
    assert_eq!(world.pending_violation(), None, "after the last step");
}

/// The user speaks `text` as turn `n`: speech starts, 400 ms later the turn ends.
fn say(world: &mut World, n: u64, text: &str) {
    let turn = TurnId::from_parts(world.now_ms(), u128::from(n));
    step(
        world,
        Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }),
    );
    settle(world, 400);
    step(
        world,
        Input::Voice(VoiceEvent::EndOfTurn {
            turn,
            text: Personal::new(text.to_owned()),
            smart_turn_pct: 92,
            silence_ms: 250,
            asr_confidence_pct: 96,
            reason: TurnEndReason::SmartTurn,
            source: 0,
            level_db: -28,
            frame: 0,
        }),
    );
}

/// Every memory reading delivered so far, with the virtual ms it came at.
fn readings(world: &World) -> Vec<(u64, MemoryPressure)> {
    world
        .inputs()
        .iter()
        .filter_map(|record| {
            if let Input::Memory(reading) = &record.input {
                Some((record.mono.0 / 1_000_000, reading.clone()))
            } else {
                None
            }
        })
        .collect()
}

/// Every clause the core sent to the speech process.
fn spoken(world: &World) -> Vec<String> {
    world
        .effects()
        .iter()
        .filter_map(|effect| {
            if let Effect::Speech(SpeechCmd::Speak { clauses, .. }) = &effect.body {
                Some(clauses.clone())
            } else {
                None
            }
        })
        .flatten()
        .collect()
}

#[test]
fn memory_is_read_every_five_seconds_with_eileens_own_share() {
    let mut world = ready("low-memory");
    settle(&mut world, 18_000);
    let readings = readings(&world);
    let times: Vec<u64> = readings.iter().map(|(at, _)| *at).collect();
    assert_eq!(times, [5_000, 10_000, 15_000, 20_000], "every 5 s");
    let (_, first) = &readings[0];
    // 16,384 less 12,600 for the other apps, 60 core, 400 brain and 1,250 speech.
    assert_eq!(first.available_mb, 2_074, "{first:?}");
    assert_eq!(first.commit_headroom_mb, 3_770, "{first:?}");
    assert_eq!(first.paging_kb_s, 0, "above the floor");
    assert_eq!(first.paging_limit_kb_s, 4_000, "the limit the runtime reports");
    assert_eq!(world.memory(), readings[3].1, "the reading now is the last one delivered");
}

#[test]
fn a_heavy_app_grows_pushes_memory_into_paging_and_closes() {
    let mut world = ready("low-memory");
    settle(&mut world, 128_000);
    let at = |ms: u64| {
        readings(&world)
            .into_iter()
            .find(|(when, _)| *when == ms)
            .map_or_else(|| panic!("a reading at {ms} ms"), |(_, reading)| reading)
    };
    assert_eq!(at(20_000).available_mb, 2_074, "opens with nothing at 20 s");
    assert_eq!(at(30_000).available_mb, 1_574, "500 MB after 10 s at 50 MB/s");
    assert_eq!(at(30_000).paging_kb_s, 0, "still above the 1,000 MB floor");
    let peak = at(60_000);
    assert_eq!(peak.available_mb, 74, "2,000 MB at its peak: {peak:?}");
    assert_eq!(peak.paging_kb_s, 37_040, "926 MB under the floor at 40 KB/s each");
    assert_eq!(peak.commit_headroom_mb, 1_770, "{peak:?}");
    assert_eq!(
        peak.largest_process,
        Some((Personal::new("browser".to_owned()), 3_000)),
        "the browser stays the biggest"
    );
    assert_eq!(at(115_000), peak, "it holds its peak");
    assert_eq!(at(120_000), at(20_000), "and gives it all back when it closes");
}

#[test]
fn the_cpu_and_power_follow_the_profile_and_the_heavy_app() {
    let mut world = ready("low-memory");
    assert_eq!(world.load().cpu_busy_pct, 30, "the base load");
    assert!(!world.load().heavy_app_open, "not yet open");
    settle(&mut world, 30_000);
    assert_eq!(world.load().cpu_busy_pct, 90, "the heavy app adds 60 percent");
    assert!(!world.load().power.has_battery, "a desktop");
    assert!(!world.load().build_slot_held, "no build yet");
    settle(&mut world, 40_000);
    assert!(world.load().build_slot_held, "a build holds a slot from 60 s until 100 s");
    assert!(ready("media-playing").load().power.on_battery, "a laptop on its battery");
}

#[test]
fn media_plays_from_the_start_of_a_media_playing_run() {
    let mut world = World::new(Profile::load("media-playing").unwrap(), 1);
    let first = world.advance(10).expect("an input at the start");
    assert_eq!(
        first,
        Input::Activity(ActivityEvent::OtherAudio { playing: true }),
        "the video is already playing"
    );
    let mut quiet = World::new(Profile::default_profile().unwrap(), 1);
    let mut first = Vec::new();
    while let Some(input) = quiet.advance(10) {
        first.push(input);
    }
    assert!(
        !first.iter().any(|input| matches!(input, Input::Activity(_))),
        "the default profile starts in silence: {first:?}"
    );
}

#[test]
fn a_stalled_brains_late_answer_is_never_spoken_after_the_next_turn() {
    let mut world = ready("default");
    world.script_brain(BrainReply::text(&["The stalled answer."]).stalling(20_000));
    world.script_brain(BrainReply::text(&["The fresh answer."]));
    say(&mut world, 1, "Eileen, tell me about rivers");
    settle(&mut world, 5_000);
    assert!(spoken(&world).is_empty(), "nothing yet from the stalled brain");
    say(&mut world, 2, "Eileen, tell me about lakes");
    settle(&mut world, 30_000);
    let late = world.inputs().iter().any(|record| {
        matches!(&record.input, Input::Brain(eileen_contracts::harness::BrainEvent::TextDelta {
            text, ..
        }) if text.get() == "The stalled answer.")
    });
    assert!(late, "the stalled instance did send its whole answer, late");
    let spoken = spoken(&world);
    assert!(spoken.iter().any(|clause| clause == "The fresh answer."), "{spoken:?}");
    assert!(!spoken.iter().any(|clause| clause.contains("stalled")), "{spoken:?}");
}

#[test]
fn a_failed_brain_turn_is_answered_with_an_apology() {
    let mut world = world_with("default", Faults::every(&[BRAIN_FAIL]).unwrap());
    settle(&mut world, LOAD_MS);
    say(&mut world, 1, "Eileen, tell me about rivers");
    settle(&mut world, 5_000);
    assert!(
        world.faults().iter().any(|fault| fault.site == BRAIN_FAIL),
        "the fault fired: {:?}",
        world.faults()
    );
    let spoken = spoken(&world);
    assert!(spoken.iter().any(|clause| clause.starts_with("Sorry")), "{spoken:?}");
}

/// A model may end its turn with nothing at all, most of all after a tool's result.
#[test]
fn an_empty_answer_is_answered_with_an_apology_or_what_the_brain_did() {
    for (text, said) in [
        ("Eileen, tell me about rivers", "Sorry, I could not get an answer to that."),
        ("Eileen, create a file called hello dot txt", "Started the hello file."),
    ] {
        let mut world = world_with("default", Faults::every(&[BRAIN_EMPTY]).unwrap());
        settle(&mut world, LOAD_MS);
        say(&mut world, 1, text);
        settle(&mut world, 1_500);
        assert_eq!(spoken(&world), [said], "{text}");
    }
}

/// The generator asks for it, so the random runs check every invariant over an answer that only the
/// screen has, and over one that it has already.
#[test]
fn a_run_has_answers_for_the_screen_alone() {
    let mut world = ready("default");
    for (n, told) in [(1, vec![]), (2, vec!["The answer is still on the HUD."])] {
        let before = spoken(&world).len();
        say(&mut world, n, "Eileen, show me the rivers");
        settle(&mut world, 5_000);
        assert_eq!(spoken(&world)[before..], told, "asked {n} times");
        let panel = world.hud().and_then(|hud| hud.panel.as_ref());
        let table = "| River | Length |\n| Nile | 6,650 km |".to_owned();
        assert_eq!(panel, Some(&HudPanel::Markdown(Untrusted::new(table))));
    }
}

/// The only headset is gone in the middle of an answer. Nothing says where she stopped, so the core
/// goes by what it heard last. Each later answer is tried aloud, for as long as it takes.
#[test]
fn an_answer_that_no_speaker_takes_is_shown_and_the_next_one_is_tried_aloud() {
    let mut world = ready("default");
    let line = |world: &World| world.hud().and_then(|hud| hud.speaking.clone());
    let ask = |world: &mut World, n: u64, answer: &str| {
        world.script_brain(BrainReply::text(&[answer]));
        say(world, n, "Eileen, tell me about rivers");
    };
    ask(&mut world, 1, "Rivers carry water to the sea. They shape the valleys.");
    settle(&mut world, 2_000);
    assert_eq!((world.speaking().len(), line(&world)), (1, None), "she is on it");
    step(&mut world, Input::Playback(PlaybackEvent::Stalled));
    settle(&mut world, 100);
    let shown = line(&world).unwrap_or_default();
    assert!(shown.ends_with(" They shape the valleys."), "{shown:?}");
    assert!(!shown.starts_with("Rivers"), "the start of it was heard: {shown:?}");

    for (n, answer) in [(2, "Lakes hold it."), (3, "Clouds bring it back.")] {
        ask(&mut world, n, answer);
        assert_eq!(line(&world).as_deref(), Some("Thinking..."), "it was taken");
        settle(&mut world, 3_000);
        assert_eq!(line(&world).as_deref(), Some(answer), "it was tried aloud");
    }

    step(&mut world, Input::Playback(PlaybackEvent::DeviceChanged));
    ask(&mut world, 4, "The sea is salt.");
    settle(&mut world, 5_000);
    assert_eq!((world.speaking().len(), line(&world)), (0, None), "it was heard");
}

/// As the audio component does: the sound of a clause comes first, and then the word that it is
/// ready. So the core stops her before it hears of any clause, and none of it was played.
#[test]
fn a_lost_speaker_says_so_before_a_clause_is_ready() {
    let mut world = ready("default");
    step(&mut world, Input::Playback(PlaybackEvent::Stalled));
    for (n, answer) in [(1, "Lakes hold it. They are deep."), (2, "Clouds bring it back.")] {
        let before = world.inputs().len();
        world.script_brain(BrainReply::text(&[answer]));
        say(&mut world, n, "Eileen, tell me about rivers");
        settle(&mut world, 3_000);
        let mut reports = Vec::new();
        for record in &world.inputs()[before..] {
            let ready = matches!(record.input, Input::Voice(VoiceEvent::ClauseReady { .. }));
            assert!(!ready, "she goes on: {record:?}");
            if let Input::Playback(report) = &record.input {
                reports.push(report);
            }
        }
        let once = matches!(
            reports[..],
            [PlaybackEvent::Stalled, PlaybackEvent::Stopped { clause: 0, samples_played: 0, .. },]
        );
        assert!(once, "answer {n}: {reports:?}");
    }
}

/// The CLI goes on for minutes, and nobody waits that long. It is not at fault, so it stays, and
/// the question after the outage is answered without a new start.
#[test]
fn a_question_ends_soon_while_claude_cannot_be_reached_and_the_brain_stays() {
    let mut world = ready("default");
    let then = Then::Lasts;
    let offline = Outage { problem: ServiceProblem::Unreachable, then, came: Came::Nothing };
    let line = |world: &World| world.hud().and_then(|hud| hud.speaking.clone());
    let why = "I can't reach Claude, so I can't answer: check your internet connection, \
               then ask me again.";
    // The CLI's fifth try is its last that comes in ten seconds, and its third that does in two.
    for (n, last_try_ms) in [(1, 7_500), (2, 1_500)] {
        let before = spoken(&world).len();
        world.script_brain(BrainReply::text(&["Nobody hears this."]).failing(offline));
        say(&mut world, n, "Eileen, tell me about rivers");
        settle(&mut world, last_try_ms - 1);
        assert_eq!(line(&world).as_deref(), Some("Can't reach Claude, trying again"));
        assert_eq!(spoken(&world).len(), before, "question {n} still waits");
        settle(&mut world, 1);
        assert_eq!(spoken(&world)[before..].join(" "), why, "question {n}");
        assert_eq!(line(&world), None, "it is over");
        settle(&mut world, 10_000);
    }
    let before = spoken(&world).len();
    world.script_brain(BrainReply::text(&["Rivers carry water."]));
    say(&mut world, 3, "Eileen, tell me about rivers");
    settle(&mut world, 1_000);
    assert_eq!(spoken(&world)[before..], ["Rivers carry water."]);
    let sent = |what: fn(&BrainCmd) -> bool| {
        let cmds = world.effects().iter();
        cmds.filter(|effect| matches!(&effect.body, Effect::Brain(cmd) if what(cmd))).count()
    };
    assert_eq!(sent(|cmd| matches!(cmd, BrainCmd::Interrupt { .. })), 2);
    assert_eq!(sent(|cmd| matches!(cmd, BrainCmd::Start { .. } | BrainCmd::Stop { .. })), 0);
}

/// Whoever keeps asking hears why there is no answer as soon as whoever waits.
#[test]
fn asking_again_does_not_put_off_the_reason_for_no_answer() {
    let mut world = ready("default");
    let offline =
        Outage { problem: ServiceProblem::Unreachable, then: Then::Lasts, came: Came::Nothing };
    let before = spoken(&world).len();
    for n in 1..=3 {
        assert_eq!(spoken(&world).len(), before, "nobody waited for ten seconds yet");
        world.script_brain(BrainReply::text(&["Nobody hears this."]).failing(offline));
        say(&mut world, n, "Eileen, tell me about rivers");
        settle(&mut world, 3_000);
    }
    let words = spoken(&world)[before..].join(" ");
    assert!(words.starts_with("I can't reach Claude, so I can't answer"), "{words}");
}

/// The connection drops in the middle of an answer, and the model gives another one.
#[test]
fn an_answer_that_came_anew_has_nothing_of_the_first_one_in_it() {
    let cut_off =
        |came| Outage { problem: ServiceProblem::Unreachable, then: Then::Passes(1), came };
    let answer = ["Rivers carry water.", "\n---hud---\n| Nile |\n"];
    for (came, first) in [(Came::Broken, "That depends."), (Came::BrokenOnScreen, "That depends.")]
    {
        let mut world = ready("default");
        let before = spoken(&world).len();
        world.script_brain(BrainReply::text(&answer).failing(cut_off(came)));
        say(&mut world, 1, "Eileen, tell me about rivers");
        settle(&mut world, 5_000);
        let said = &spoken(&world)[before..];
        assert_eq!(said, [first, "Let me start again.", "Rivers carry water."], "{came:?}");
        let panel = world.hud().and_then(|hud| hud.panel.clone());
        let table = HudPanel::Markdown(Untrusted::new("| Nile |".to_owned()));
        assert_eq!(panel, Some(table), "{came:?}");
    }

    // What came before a tool call was another message, so it stands.
    let mut world = ready("default");
    let before = spoken(&world).len();
    let reply = BrainReply::text(&["Let me look.\n\n", "Rivers carry water."]);
    let reply = reply.dispatching("river notes", "write about rivers");
    world.script_brain(reply.failing(cut_off(Came::BrokenAfterCalls)));
    say(&mut world, 1, "Eileen, tell me about rivers");
    settle(&mut world, 5_000);
    let said = &spoken(&world)[before..];
    let expected = ["Let me look.", "That depends.", "Let me start again.", "Rivers carry water."];
    assert_eq!(said.get(..4), Some(&expected.map(str::to_owned)[..]));
}

/// Every answer is paid for by credits, so only the first one comes before the user's yes.
#[test]
fn questions_wait_for_a_yes_once_paid_credits_go_on() {
    let mut world = world_with("default", Faults::every(&[BRAIN_PAID]).unwrap());
    settle(&mut world, LOAD_MS);
    let asked = |world: &World| {
        let sent = |cmd: &Effect| matches!(cmd, Effect::Brain(BrainCmd::Turn { .. }));
        world.effects().iter().filter(|effect| sent(&effect.body)).count()
    };
    say(&mut world, 1, "Eileen, tell me about rivers");
    settle(&mut world, 10_000);
    let words = spoken(&world).join(" ");
    assert!(words.ends_with("that answer cost usage credits. Shall I go on with them?"), "{words}");
    assert_eq!(asked(&world), 1);
    let before = spoken(&world).len();
    say(&mut world, 2, "Eileen, tell me about lakes");
    settle(&mut world, 10_000);
    assert!(spoken(&world)[before..].join(" ").contains("Shall I go on with them?"));
    assert_eq!(asked(&world), 1, "it waits");
    say(&mut world, 3, "Yes, please.");
    settle(&mut world, 10_000);
    assert_eq!(asked(&world), 2, "sent with the yes");
}

/// The yes of a video is not the user's, who hears that it has to be quiet for an answer aloud.
#[test]
fn a_video_does_not_say_yes_to_paid_credits() {
    let mut world = world_with("default", Faults::every(&[BRAIN_PAID]).unwrap());
    settle(&mut world, LOAD_MS);
    let asked = |world: &World| {
        let sent = |cmd: &Effect| matches!(cmd, Effect::Brain(BrainCmd::Turn { .. }));
        world.effects().iter().filter(|effect| sent(&effect.body)).count()
    };
    step(&mut world, Input::Activity(ActivityEvent::OtherAudio { playing: true }));
    say(&mut world, 1, "Eileen, tell me about rivers");
    settle(&mut world, 10_000);
    say(&mut world, 2, "Eileen, tell me about lakes");
    settle(&mut world, 10_000);
    assert!(spoken(&world).join(" ").ends_with("so pause it before you answer aloud."));
    for (n, yes) in [(3, "Yes, please."), (4, "Eileen, yes, please.")] {
        say(&mut world, n, yes);
        settle(&mut world, 10_000);
        assert_eq!(asked(&world), 1, "{yes}: it still waits");
    }
    step(&mut world, Input::Activity(ActivityEvent::OtherAudio { playing: false }));
    say(&mut world, 5, "Yes, please.");
    settle(&mut world, 10_000);
    assert_eq!(asked(&world), 2, "sent with the yes");
}

/// Each question starts the process again, and is told why it did not start this time.
#[test]
fn a_question_that_waits_for_a_brain_that_cannot_start_is_told_why() {
    let mut world = world_with("default", Faults::every(&[BRAIN_NO_START]).unwrap());
    settle(&mut world, LOAD_MS);
    say(&mut world, 1, "Eileen, tell me about rivers");
    settle(&mut world, 1_500);
    let before = spoken(&world).len();
    for (n, why) in [(2, "stopped"), (3, "can't find"), (4, "too old"), (5, "not signed in")] {
        say(&mut world, n, "Eileen, tell me about lakes");
        settle(&mut world, 2_100);
        let spoken = spoken(&world);
        assert_eq!(spoken.len(), before + usize::try_from(n).unwrap() - 1, "{spoken:?}");
        assert!(spoken.last().unwrap().contains(why), "{why}: {spoken:?}");
    }
}

#[test]
fn a_brain_that_dies_mid_answer_is_started_again_and_answers_the_next_turn() {
    let mut world = world_with("default", Faults::every(&[BRAIN_CRASH]).unwrap());
    settle(&mut world, LOAD_MS);
    say(&mut world, 1, "Eileen, tell me about rivers");
    settle(&mut world, 5_000);
    assert!(
        world.faults().iter().any(|fault| fault.site == BRAIN_CRASH),
        "the fault fired: {:?}",
        world.faults()
    );
    let starts = |world: &World| {
        world
            .effects()
            .iter()
            .filter(|effect| {
                matches!(effect.body, Effect::Brain(BrainCmd::Start { slot: BrainSlot::Primary }))
            })
            .count()
    };
    assert_eq!(starts(&world), 1, "the core started the primary again");
    // Every turn crashes its process after the first clause, so each turn says only that.
    let crashes = world.faults().len();
    say(&mut world, 2, "Eileen, tell me about lakes");
    settle(&mut world, 10_000);
    assert!(world.faults().len() > crashes, "the next turn reached a fresh process");
    assert_eq!(starts(&world), 2, "and the core started one after that crash too");
    let spoken = spoken(&world);
    assert_eq!(spoken, ["Here is a short answer,", "Here is a short answer,"], "both answered");
}

#[test]
fn a_slow_load_readies_the_speech_process_later() {
    let mut world = world_with("default", Faults::every(&[SPEECH_SLOW_LOAD]).unwrap());
    settle(&mut world, LOAD_MS);
    assert_eq!(world.speech().process(), Process::Loading, "not ready after the usual load");
    settle(&mut world, SLOW_LOAD_MS);
    assert_eq!(world.speech().process(), Process::Up, "ready after the slow one");
    assert_eq!(world.faults().len(), 1, "one load, one fault: {:?}", world.faults());
}

#[test]
fn a_speech_process_that_crashes_at_each_heartbeat_is_restarted_with_backoff() {
    let mut world = world_with("default", Faults::every(&[SPEECH_CRASH]).unwrap());
    settle(&mut world, 180_000);
    let speech = |event: ChildEvent| {
        world
            .children()
            .iter()
            .filter(|c| c.child == SidecarId::Speech && c.event == event)
            .map(|c| c.at_ms)
            .collect::<Vec<u64>>()
    };
    let downs = speech(ChildEvent::Down);
    assert!(downs.len() >= 5, "it crashed again and again: {:?}", world.children());
    let restarts = speech(ChildEvent::Restarted);
    assert!(restarts.len() >= 5, "and was restarted each time: {:?}", world.children());
    // Each gap is a load, a heartbeat and the backoff step of 1 s doubling to 60 s, so the
    // fourth gap's step is at least 8 s longer than the first's.
    let gaps: Vec<u64> = restarts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(gaps.windows(2).all(|pair| pair[1] >= pair[0]), "the restarts space out: {gaps:?}");
    assert!(gaps[3] >= gaps[0] + 8_000, "by a doubling step: {gaps:?}");
    assert!(
        world.inputs().iter().any(|record| matches!(
            record.input,
            Input::Sidecar(SidecarId::Speech, SidecarEvent::Exited { code: Some(_) })
        )),
        "each crash is an exit with a code"
    );
}

#[test]
fn a_worker_binds_on_ready_and_checks_its_first_turn_before_a_write() {
    let mut world = ready("default");
    world.script_brain(
        BrainReply::text(&["Sure. "]).dispatching("the hello file", "create hello.txt"),
    );
    say(&mut world, 1, "Eileen, create a file called hello dot txt");
    settle(&mut world, 5_000);
    let mut workers = world.inputs().iter().filter_map(|record| {
        if let Input::Worker(session, event) = &record.input {
            Some((*session, record.mono, event))
        } else {
            None
        }
    });
    let (session, ready_at, WorkerEvent::Ready { .. }) = workers.next().unwrap() else {
        panic!("the session must be ready before it can write its first init");
    };
    let (started, init_at, WorkerEvent::Init { .. }) = workers.next().unwrap() else {
        panic!("the bound task must give a checked init");
    };
    assert_eq!(session, started);
    let binds: Vec<_> = world
        .effects()
        .iter()
        .filter_map(|e| {
            let Effect::Worker(s, WorkerCmd::Bind(_)) = &e.body else { return None };
            Some((*s, e.mono))
        })
        .collect();
    assert_eq!(binds, [(session, ready_at)], "exactly one bind on readiness");
    assert!(init_at > ready_at, "the first turn follows the bind");
    assert!(
        world.effects().iter().any(|e| matches!(
            e.body,
            Effect::Hook(s, HookReply::PreToolUse { decision: HookDecision::None, .. })
                if s == session && e.mono >= init_at
        )),
        "the write passes after init"
    );
}

#[test]
fn a_worker_refused_in_place_of_ready_never_binds_and_fails_once() {
    let mut world = ready("default");
    world.script_brain(
        BrainReply::text(&["Sure. "]).dispatching("the hello file", "create hello.txt"),
    );
    say(&mut world, 1, "Eileen, create a file called hello dot txt");
    let deadline = world.now_ms() + 5_000;
    let session = loop {
        let input = world.advance(deadline - world.now_ms()).expect("a worker starts");
        if let Input::Worker(session, WorkerEvent::Ready { .. }) = input {
            break session;
        }
        step(&mut world, input);
    };
    let reason = WorkerRefusal::EileenNotConnected;
    step(&mut world, Input::Worker(session, WorkerEvent::Refused { reason }));
    settle(&mut world, 5_000);
    assert!(
        !world.effects().iter().any(|e| matches!(e.body, Effect::Worker(_, WorkerCmd::Bind(_))))
    );
    let failures: Vec<_> = world
        .published()
        .iter()
        .filter_map(|event| {
            let BusEvent::JobFailed { error, .. } = &event.body else { return None };
            Some(error.as_str())
        })
        .collect();
    assert_eq!(failures, ["the worker could not reach Eileen's tools"]);
    assert_eq!(world.eileen_use().workers, 0, "the exit freed the session");
}

#[test]
fn a_worker_that_stops_part_way_fails_its_job() {
    let mut world = world_with("default", Faults::every(&[WORKER_CRASH]).unwrap());
    settle(&mut world, LOAD_MS);
    world.script_brain(
        BrainReply::text(&["Sure, I will make it. "])
            .dispatching("the hello file", "create hello.txt containing hi"),
    );
    say(&mut world, 1, "Eileen, create a file called hello dot txt containing hi");
    settle(&mut world, 20_000);
    let exited = world.inputs().iter().any(|record| {
        matches!(record.input, Input::Worker(_, WorkerEvent::Exited { code: Some(_) }))
    });
    assert!(exited, "the session exited part way");
    assert!(
        world.published().iter().any(|event| matches!(event.body, BusEvent::JobFailed { .. })),
        "and its job failed"
    );
    assert_eq!(world.eileen_use().workers, 0, "the session's memory is free again");
}

#[test]
fn a_bus_subscriber_that_stalls_at_every_step_keeps_the_invariants() {
    let mut world = world_with("default", Faults::every(&[BUS_STALL]).unwrap());
    settle(&mut world, LOAD_MS);
    for n in 1..=20 {
        say(&mut world, n, "what time is it");
        settle(&mut world, 3_000);
    }
    let steps = world.steps();
    let stalls = world.faults().iter().filter(|fault| fault.site == BUS_STALL).count();
    assert_eq!(stalls, usize::try_from(steps).unwrap(), "the subscriber stalled at every step");
    assert!(world.faults().iter().all(|fault| faults::is_world_site(&fault.site)), "world sites");
}
