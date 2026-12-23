//! The depth 8 counterexample from the paused start, reduced to one reply. The user
//! interrupts before its first clause is ready, then the samples arrive during the pause.

use eileen_sim::exhaustive::{Bench, Fact, Fault, Step};

#[test]
fn an_early_pause_holds_the_first_clause_at_sample_zero() {
    let mut bench = Bench::new(Fault::Off);
    for step in [
        Step::SpeechStart,
        Step::EndOfTurn,
        Step::SpeechStart,
        Step::BrainText,
        Step::PlaybackTick,
        Step::PlaybackTick,
        Step::PlaybackTick,
        Step::ClauseReady,
        Step::PlaybackTick,
    ] {
        bench.apply(step).unwrap();
    }
    assert!(bench.turns().paused());
    bench.apply(Step::EndOfTurn).unwrap();
    assert!(!bench.events().contains(&Fact::HeardTold), "no prefix was heard");
}
