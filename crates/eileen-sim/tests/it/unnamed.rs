//! Speech without the name over the whole simulated path (BUILD.md section 2.8, "Speech without the
//! name"): it is quiet, somebody says something without calling Eileen, and the judge in the speech
//! process says yes, no or not sure, too late or nothing at all. Every step keeps every invariant the
//! world checks.

use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Earcon, Effect, Input, UserInput};
use eileen_contracts::hud::JudgeGap;
use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{JudgeState, Judgement, SpeechCmd, VoiceEvent};
use eileen_sim::parts::LOAD_MS;
use eileen_sim::parts::judge::Judge;
use eileen_sim::{BrainReply, Profile, World};

use super::addressee::{asked_since, end_of_turn, said_since, say, settle, step, until_she_speaks};

const WORDS: &str = "how long is the river nile";
const ANSWER: &str = "About four thousand miles.";

/// Eileen listens, and `judge` is in the speech process.
fn listening(judge: Judge) -> World {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    world.set_judge(judge);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS + 5_000);
    world
}

/// What came of [`WORDS`], which the brain would answer.
struct Outcome {
    asked: Vec<String>,
    said: String,
    earcon: bool,
    greyed: Option<TurnId>,
    turn: TurnId,
}

fn says(world: &mut World, n: u64) -> Outcome {
    let from = world.effects().len();
    world.script_brain(BrainReply::text(&[ANSWER]));
    let turn = say(world, n, WORDS);
    settle(world, 5_000);
    let earcon =
        |effect: &Effect| matches!(effect, Effect::Audio(AudioCmd::Earcon(Earcon::Routed)));
    Outcome {
        asked: asked_since(world, from),
        said: said_since(world, from),
        earcon: world.effects().iter().skip(from).any(|effect| earcon(&effect.body)),
        greyed: greyed(world),
        turn,
    }
}

fn greyed(world: &World) -> Option<TurnId> {
    let line = world.hud()?.heard.as_ref()?;
    (line.addressed == Some(false)).then_some(line.turn)
}

fn name_needed(world: &World) -> Option<JudgeGap> {
    world.hud()?.indicators.name_needed
}

#[test]
fn a_yes_is_answered_as_if_the_name_had_been_said() {
    let mut world = listening(Judge::Says(Judgement::Yes, 100));
    let Outcome { asked, said, earcon, greyed, .. } = says(&mut world, 1);
    assert_eq!(asked.len(), 1);
    // The judge may be wrong, and the brain still has the last word.
    assert!(asked[0].contains("[addressee: unsure]") && asked[0].contains(WORDS), "{asked:?}");
    assert_eq!((said.as_str(), earcon, greyed), (ANSWER, true, None));
}

#[test]
fn a_no_never_leaves_the_computer() {
    let mut world = listening(Judge::Says(Judgement::No, 100));
    let Outcome { asked, said, earcon, greyed, turn } = says(&mut world, 1);
    assert_eq!(asked, [""; 0]);
    assert_eq!((said.as_str(), earcon, greyed), ("", false, Some(turn)));
}

/// The brain finds out for whom they were. She does not beep at a room that talks.
#[test]
fn a_not_sure_asks_the_brain_without_a_sign() {
    let mut world = listening(Judge::Says(Judgement::Unsure, 100));
    let Outcome { asked, said, earcon, greyed, .. } = says(&mut world, 1);
    assert_eq!(asked.len(), 1);
    assert_eq!((said.as_str(), earcon, greyed), (ANSWER, false, None));
}

/// She waits 600 ms, so words that were for her are answered all the same. After three late answers
/// she needs the name for a minute and says so, and asks the judge again after that.
#[test]
fn a_late_answer_counts_as_not_sure_and_three_give_the_judge_a_rest() {
    let mut world = listening(Judge::Says(Judgement::No, 900));
    for n in 1..=3 {
        let Outcome { asked, said, .. } = says(&mut world, n);
        assert_eq!((asked.len(), said.as_str()), (1, ANSWER), "turn {n}");
        // Out of the conversation window, so nothing but the judge can take the next words.
        settle(&mut world, 30_000);
    }
    assert_eq!(name_needed(&world), Some(JudgeGap::Late));
    assert_eq!(says(&mut world, 4).asked, [""; 0]);
    settle(&mut world, 60_000);
    assert_eq!(name_needed(&world), None);
    assert_eq!(says(&mut world, 5).asked.len(), 1);
}

#[test]
fn without_a_judge_the_name_is_needed_and_the_hud_says_why() {
    let mut world = listening(Judge::None);
    assert_eq!(says(&mut world, 1).asked, [""; 0], "none is loaded");
    let missing = Input::Voice(VoiceEvent::Judge(JudgeState::FilesMissing));
    step(&mut world, missing);
    assert_eq!(name_needed(&world), Some(JudgeGap::FilesMissing));
    assert_eq!(says(&mut world, 2).asked, [""; 0]);
}

/// Somebody else talks over her answer, and the speech process hears that they do. She is quiet
/// until the judge has said no, and then goes on with it.
#[test]
fn her_answer_goes_on_after_talk_that_was_not_for_her() {
    let mut world = listening(Judge::Says(Judgement::No, 100));
    let from = world.effects().len();
    let long = ["Rivers carry water to the sea, and so do streams. ", "They begin in the hills. "];
    world.script_brain(BrainReply::text(&long));
    say(&mut world, 1, "Eileen, tell me about rivers");
    until_she_speaks(&mut world, from);
    // Words sooner after the request would go on with it.
    settle(&mut world, 2_000);
    let speak = *world.speaking().first().expect("she is in the middle of it");
    let audio = |world: &World, cmd: &AudioCmd| {
        let is = |effect: &Effect| matches!(effect, Effect::Audio(found) if found == cmd);
        world.effects().iter().skip(from).filter(|effect| is(&effect.body)).count()
    };
    let turn = TurnId::from_parts(world.now_ms(), 2);
    let starts = VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 };
    step(&mut world, Input::Voice(starts));
    for window in 1..=8 {
        settle(&mut world, 32);
        let heard = VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 };
        step(&mut world, Input::Voice(heard));
    }
    assert_eq!(audio(&world, &AudioCmd::Resume { speak }), 0, "she waits for the end of it");
    end_of_turn(&mut world, turn, "did you feed the cat");
    settle(&mut world, 8_000);
    assert_eq!(asked_since(&world, from).len(), 1, "the brain is not asked");
    assert_eq!(audio(&world, &AudioCmd::Pause { speak }), 1);
    assert_eq!(audio(&world, &AudioCmd::Resume { speak }), 1);
}

/// A video that starts while the judge thinks has the last word: from then on the name is needed.
#[test]
fn a_video_that_starts_meanwhile_keeps_the_words_back() {
    let mut world = listening(Judge::Says(Judgement::Yes, 300));
    let from = world.effects().len();
    let turn = say(&mut world, 1, WORDS);
    step(&mut world, Input::Activity(ActivityEvent::OtherAudio { playing: true }));
    settle(&mut world, 5_000);
    assert_eq!(asked_since(&world, from), [""; 0]);
    assert_eq!(greyed(&world), Some(turn));
    assert_eq!(says(&mut world, 2).asked, [""; 0], "and beside the video nobody is asked");
}

/// A restart of the core takes the speech process with it, and the judge comes back with that.
#[test]
fn the_judge_is_there_again_after_a_restart() {
    let mut world = listening(Judge::Says(Judgement::Yes, 100));
    say(&mut world, 1, WORDS);
    world.restart_core();
    settle(&mut world, LOAD_MS + 5_000);
    assert_eq!(says(&mut world, 2).asked.len(), 1);
}

/// It reads the words and what was said just before, which tells an answer to her from a new subject.
#[test]
fn the_judge_reads_what_was_said_before() {
    let mut world = listening(Judge::Says(Judgement::No, 100));
    say(&mut world, 1, "did you feed the cat");
    settle(&mut world, 3_000);
    say(&mut world, 2, "not yet");
    settle(&mut world, 1_000);
    let asks = world.effects().iter().filter_map(|effect| {
        let Effect::Speech(SpeechCmd::Judge { said, before, .. }) = &effect.body else {
            return None;
        };
        Some((said.get().as_str(), before.iter().map(|line| line.text.get().as_str()).collect()))
    });
    let asks: Vec<(&str, Vec<&str>)> = asks.collect();
    let cat = "did you feed the cat";
    assert_eq!(asks, [(cat, vec![]), ("not yet", vec![cat])]);
}
