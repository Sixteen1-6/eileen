//! The vote, its threshold and its failures against a network that answers as told, the thread it
//! runs on, and (`owner_pc`) the real model against its reference.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::ManualClock;
use eileen_trace::test_support::capture;
use tokio::sync::oneshot;

use super::{Judge, Network, NetworkError, SETTLED, SmartTurn};
use crate::mel::LogMel;
use crate::stages::MAX_SOURCES;
use crate::turn::{Ballot, TurnDetector as _, Vote};

/// Answers as told, then with 0.5; `None` fails.
struct Told(VecDeque<Option<f32>>);

impl Network for Told {
    fn run(&mut self, _features: &[f32]) -> Result<f32, NetworkError> {
        let answer = self.0.pop_front().unwrap_or(Some(0.5));
        answer.ok_or_else(|| NetworkError::Failed("no memory".to_owned()))
    }
}

fn judge(answers: impl IntoIterator<Item = Option<f32>>) -> Judge<Told> {
    Judge { mel: LogMel::new(), network: Told(answers.into_iter().collect()), unsettled: 0 }
}

/// Tells the test what it is given, then waits to be let go on with an answer. The runs before
/// the first question are answered at once, each a step slower than the last.
struct Gated {
    clock: Arc<ManualClock>,
    starts: u64,
    given: SyncSender<Box<[f32]>>,
    answers: Receiver<f32>,
}

impl Network for Gated {
    fn run(&mut self, features: &[f32]) -> Result<f32, NetworkError> {
        if let Some(left) = self.starts.checked_sub(1) {
            self.starts = left;
            self.clock.advance(Duration::from_millis(100 + 20 * left));
            return Ok(0.0);
        }
        self.given.send(features.into()).unwrap();
        // The test ending the channel is this network breaking down.
        Ok(self.answers.recv().expect("the test ends this thread"))
    }
}

/// Smart Turn on a [`Gated`] network, the features its thread is given and what answers them.
fn gated() -> (SmartTurn, Receiver<Box<[f32]>>, SyncSender<f32>) {
    let (given, features) = sync_channel(1);
    let (answer, answers) = sync_channel(1);
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    let network = Gated { clock: Arc::clone(&clock), starts: 2, given, answers };
    let english = LanguageSupport::Listed(vec!["en".to_owned()]);
    (SmartTurn::start(network, english, &*clock).unwrap(), features, answer)
}

/// The question's answer channel; a refused question has none.
fn awaited(ballot: Ballot) -> oneshot::Receiver<Vote> {
    match ballot {
        Ballot::Awaited(answer) => answer,
        Ballot::Cast(vote) => panic!("answered at once: {vote:?}"),
    }
}

#[test]
fn a_turn_is_complete_from_90_percent() {
    for (score, complete, smart_turn_pct) in [
        (0.0, false, 0),
        (0.5, false, 50),
        (0.89, false, 89),
        // The whole percent decides, so a log line never contradicts its decision.
        (0.8949, false, 89),
        (0.8951, true, 90),
        (0.9, true, 90),
        (1.0, true, 100),
    ] {
        let vote = judge([Some(score)]).vote(&[0; 512]);
        assert_eq!(vote, Vote { complete, smart_turn_pct }, "a score of {score}");
    }
}

#[test]
fn a_vote_that_fails_is_not_complete_and_the_next_one_counts() {
    // The run fails, then its score is no number, endless, over 1 and under 0.
    for bad in [None, Some(f32::NAN), Some(f32::INFINITY), Some(1.01), Some(-0.01)] {
        let mut judge = judge([bad, Some(0.95)]);
        assert_eq!(judge.vote(&[]), Vote::NONE, "{bad:?}");
        assert_eq!(judge.vote(&[]), Vote { complete: true, smart_turn_pct: 95 }, "{bad:?}");
    }
}

#[test]
fn a_model_that_fails_now_and_then_is_logged_once_until_it_has_settled() {
    let settled = usize::try_from(SETTLED).unwrap();
    let answers = [None, Some(0.0), Some(f32::NAN)].into_iter().chain(vec![Some(0.0); settled]);
    let mut judge = judge(answers.chain([None, None]));
    let ((), log) = capture(|| (0..3 + settled).for_each(|_| _ = judge.vote(&[])));
    assert_eq!(log.events.len(), 1, "every other vote failed");
    let ((), log) = capture(|| (0..2).for_each(|_| _ = judge.vote(&[])));
    assert_eq!(log.events.len(), 1, "again after enough good votes, and once");
}

#[test]
fn a_model_that_cannot_score_silence_is_refused_at_the_start() {
    let clock = ManualClock::new(WallTime(0));
    for answers in [[None, Some(0.0)], [Some(0.0), Some(f32::NAN)]] {
        let network = Told(answers.into());
        assert!(SmartTurn::start(network, LanguageSupport::Any, &clock).is_err(), "{answers:?}");
    }
}

#[test]
fn a_question_returns_at_once_and_its_answer_comes_from_the_turns_own_audio() {
    let (mut smart_turn, features, answer) = gated();
    // The run at the start that comes after the slow first one.
    assert_eq!(smart_turn.measured_cost(), Some(Duration::from_millis(100)));
    assert_eq!(smart_turn.languages(), LanguageSupport::Listed(vec!["en".to_owned()]));
    let audio: Vec<i16> = (0..20_000).map(|n| i16::try_from(n % 320).unwrap() * 50).collect();
    // The network answers only once told to, so a `vote` that waited for it would never return.
    let ballot = awaited(smart_turn.vote(&audio, "open the editor"));
    assert_eq!(features.recv().unwrap(), LogMel::new().features(&audio).unwrap());
    answer.send(0.97).unwrap();
    assert_eq!(ballot.blocking_recv(), Ok(Vote { complete: true, smart_turn_pct: 97 }));
    drop(smart_turn);
    assert!(features.recv().is_err(), "the thread and its network go with it");
}

#[test]
fn a_question_taken_back_is_not_worked_on() {
    let (mut smart_turn, features, answer) = gated();
    let first = awaited(smart_turn.vote(&[1000; 512], ""));
    features.recv().unwrap();
    // Both wait behind the first; the speaker goes on before the second's turn comes.
    drop(smart_turn.vote(&[2000; 1024], ""));
    let third = awaited(smart_turn.vote(&[3000; 2048], ""));
    answer.send(0.1).unwrap();
    first.blocking_recv().unwrap();
    assert_eq!(features.recv().unwrap(), LogMel::new().features(&[3000; 2048]).unwrap());
    answer.send(0.2).unwrap();
    assert_eq!(third.blocking_recv(), Ok(Vote { complete: false, smart_turn_pct: 20 }));
}

#[test]
fn a_model_that_hangs_keeps_a_bounded_queue_and_refuses_the_rest() {
    let (mut smart_turn, features, answer) = gated();
    let first = awaited(smart_turn.vote(&[], ""));
    features.recv().unwrap();
    // One is being worked on, and a question from each source may wait.
    let mut waiting: Vec<_> = (0..MAX_SOURCES).map(|_| awaited(smart_turn.vote(&[], ""))).collect();
    let refused = |smart_turn: &mut SmartTurn| {
        let ((), log) = capture(|| {
            for _ in 0..3 {
                assert!(matches!(smart_turn.vote(&[], ""), Ballot::Cast(Vote::NONE)));
            }
        });
        // The queue itself also says that it was full, the first time.
        log.events.iter().filter(|event| event.fields.contains_key("why")).count()
    };
    assert_eq!(refused(&mut smart_turn), 1, "logged once");
    assert!(waiting.iter_mut().all(|answer| answer.try_recv().is_err()));
    answer.send(0.1).unwrap();
    first.blocking_recv().unwrap();
    features.recv().unwrap();
    waiting.push(awaited(smart_turn.vote(&[], "")));
    assert_eq!(refused(&mut smart_turn), 1, "and again after a question was taken");
}

#[test]
fn a_thread_that_dies_leaves_every_vote_not_complete_and_is_logged_once() {
    let (mut smart_turn, features, answer) = gated();
    let ballot = awaited(smart_turn.vote(&[], ""));
    features.recv().unwrap();
    drop(answer);
    assert!(ballot.blocking_recv().is_err(), "no answer, which `turn` takes as not complete");
    while !smart_turn.questions.is_closed() {
        std::thread::yield_now();
    }
    let ((), log) = capture(|| {
        for _ in 0..3 {
            assert!(matches!(smart_turn.vote(&[], ""), Ballot::Cast(Vote::NONE)));
        }
    });
    assert_eq!(log.events.len(), 1);
}

/// The real model, from Eileen's model folder: `cargo xtask test --owner --exclusive
/// --success-output final -p eileen-speech smart_turn::tests::owner_pc::`, once `tools/smart_turn_reference.py` has
/// written the reference, on Linux and macOS with `EILEEN_DATA_DIR` set.
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod owner_pc {
    use eileen_stdx::clock;

    use super::super::session::OnnxSmartTurn;
    use super::super::{Judge, SmartTurn};
    use crate::mel::{LogMel, tests::clip as tones};
    use crate::models::SMART_TURN;
    use crate::onnx::on_this_pc;
    use crate::silero::tests::owner_pc::clip as vowels;
    use crate::turn::TurnDetector as _;

    /// The largest difference allowed from the reference. The 8-bit model's scores move by a few
    /// hundredths from one build of ONNX Runtime, or one CPU, to another (smart-turn issue 47).
    /// The tool refuses clips whose scores would not show a wrong input past this.
    const TOLERANCE: f32 = 0.05;

    #[test]
    fn the_real_model_scores_the_clips_as_smart_turn_does() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/smart-turn.txt");
        let reference = std::fs::read_to_string(path)
            .expect("no reference yet: run tools/smart_turn_reference.py");
        let (model, file) = on_this_pc(SMART_TURN);
        let network = OnnxSmartTurn::load(&file).unwrap();
        let mut judge = Judge { mel: LogMel::new(), network, unsettled: 0 };
        let mut worst = 0.0_f32;
        let mut scored = 0;
        for line in reference.lines().filter(|line| !line.starts_with('#')) {
            let fields: Vec<&str> = line.split(' ').collect();
            let &[kind, samples, expected] = fields.as_slice() else { panic!("{line}") };
            let samples: usize = samples.parse().unwrap();
            let audio = match kind {
                "tones" => tones(samples, 7),
                "vowels" => vowels(samples / 512),
                _ => panic!("{line}"),
            };
            let score = judge.score(&audio).unwrap();
            println!("{line}: {score:.4}");
            worst = worst.max((score - expected.parse::<f32>().unwrap()).abs());
            scored += 1;
        }
        let smart_turn =
            SmartTurn::start(OnnxSmartTurn::load(&file).unwrap(), model.languages, clock::system());
        println!("a vote takes {:?}", smart_turn.unwrap().measured_cost());
        assert_eq!(scored, 8);
        assert!(worst < TOLERANCE, "{worst}");
    }
}
