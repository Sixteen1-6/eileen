//! What a refusal says of an order that may have been done before.

use super::*;

#[test]
fn what_was_refused_may_be_asked_of_a_later_run() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    let refused = |id| Heard::Answer { id, answer: Err(Refusal::new(BUSY, "too many agents")) };
    let names = ["once", "late", "twice"];
    // Whoever asked for these is gone. The first of them may have been done.
    let gone = ["twice", "left"].map(|name| order(&mut state, name));
    let left = wire.made(&mut state)[1].0;
    drop(gone);
    let answers = names.map(|name| order(&mut state, name));
    let made = wire.made(&mut state);
    state.heard(refused(left));
    state.heard(refused(made[0].0));
    // This one too, before its answer was late.
    state.heard(Heard::Expired(made[1].0));
    state.heard(refused(made[2].0));
    let made = wire.made(&mut state);
    state.heard(refused(made[0].0));
    let [once, late, twice] = answers.map(|mut answer| answer.try_recv().unwrap());
    assert!(matches!(once, Err(MeshError::Refused(_))), "{once:?}");
    assert_eq!([late, twice], [const { Err(MeshError::NoAnswer) }; 2], "it may be busy to look");

    state.up(&run(2), Duration::ZERO);
    let mut answers = ["left", "once", "late", "twice"].map(|name| order(&mut state, name));
    let made = wire.made(&mut state);
    let made: Vec<_> = made.iter().map(|(_, name, _)| name.as_str()).collect();
    assert_eq!(made, [name::LIST, "left", "once"]);
    for answer in &mut answers[2..] {
        assert_eq!(answer.try_recv().unwrap(), Err(MeshError::Restarted));
    }
}

#[test]
fn a_no_that_is_certain_is_told_as_it_is() {
    let (mut state, mut wire) = (State::default(), Wire::default());
    wire.link(&mut state, Ok(listed([])));
    // A new order would hear the same, and reading does nothing.
    for (asked, code) in [(ORDER, NO_AGENT), (name::LIST, BUSY), (name::READ, BUSY)] {
        let mut answer = order(&mut state, asked);
        let late = wire.made(&mut state)[0].0;
        state.heard(Heard::Expired(late));
        let again = wire.made(&mut state)[0].0;
        let no = Refusal::new(code, "");
        state.heard(Heard::Answer { id: again, answer: Err(no.clone()) });
        assert_eq!(answer.try_recv().unwrap(), Err(no.into()));
    }
}
