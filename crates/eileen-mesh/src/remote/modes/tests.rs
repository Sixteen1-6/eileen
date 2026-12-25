//! What home says of the bypass mode, what it knows of the other computer's answer, and which yes
//! by the mode goes out.

mod drawn;

use eileen_contracts::mesh::{AgentList, ModeEnded, PermitAgent, PermitAnswer, PermitBy, name};
use serde::Serialize;
use tokio::sync::oneshot::{Receiver, channel};

use super::super::state::{Answer, State};
use super::*;
use crate::agents::NO_MODE;
use crate::backend::MeshError;
use crate::node::{BUSY, Heard, RunId};

const START: Duration = Duration::ZERO;
const SECOND: Duration = Duration::from_secs(1);

fn mode(number: u128) -> BypassId {
    BypassId::from_parts(1, number)
}

fn agent(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

/// The mode for all agents there.
fn all(number: u128, left_s: impl Into<Option<u32>>) -> Bypass {
    Bypass { id: mode(number), agent: None, left_s: left_s.into() }
}

/// The mode for one agent.
fn one(number: u128, of: u128) -> Bypass {
    Bypass { agent: Some(agent(of)), ..all(number, None) }
}

fn body(request: &impl Serialize) -> Body {
    serde_json::to_value(request).unwrap().as_object().unwrap().clone()
}

/// The answer that these are shown.
fn shows(these: &[Bypass]) -> Result<Body, Refusal> {
    Ok(body(&ModeNow { bypass: these.to_vec() }))
}

/// What goes out at `now`, if anything does.
fn say(modes: &mut Modes, now: Duration) -> Option<Vec<Bypass>> {
    let said = modes.next(now)?;
    modes.says(&said);
    Some(said.bypass)
}

/// What is known of the first `N` at `now`.
fn known<const N: usize>(modes: &Modes, now: Duration) -> [Shows; N] {
    std::array::from_fn(|at| modes.shown(mode(at as u128 + 1), now))
}

/// Home with these on, which the other computer shows.
fn shown(these: &[Bypass]) -> Modes {
    let mut modes = Modes::default();
    modes.set(these.to_vec(), START);
    assert_eq!(say(&mut modes, START).as_deref(), Some(these));
    modes.answered(Some(shows(these)));
    assert!(modes.turned() && !modes.turned());
    modes
}

#[test]
fn a_yes_counts_for_the_connection_that_it_came_over() {
    let mut modes = Modes::default();
    modes.set(vec![all(1, 600), all(2, None)], START);
    assert_eq!(known(&modes, START), [Shows::NotYet; 2]);
    assert_eq!(say(&mut modes, 10 * SECOND), Some(vec![all(1, 590), all(2, None)]));
    assert_eq!(say(&mut modes, 10 * SECOND), None, "it is on its way");
    assert_eq!(known(&modes, START), [Shows::NotYet; 2], "and may never come");
    modes.answered(Some(shows(&[all(1, 590), all(2, None)])));
    assert_eq!((known(&modes, START), modes.turned()), ([Shows::Yes; 2], true));
    assert_eq!(say(&mut modes, 10 * SECOND), None, "it is said once");

    modes.lost(false);
    assert_eq!((known(&modes, START), modes.turned()), ([Shows::NotYet; 2], true));
    // As it is by then, and not as it was.
    assert_eq!(say(&mut modes, 100 * SECOND), Some(vec![all(1, 500), all(2, None)]));
    // This one is lost with its connection too.
    modes.lost(false);
    assert_eq!(say(&mut modes, 200 * SECOND), Some(vec![all(1, 400), all(2, None)]));
    modes.answered(Some(shows(&[all(1, 400), all(2, None)])));
    assert_eq!(known(&modes, START), [Shows::Yes; 2]);
}

#[test]
fn what_is_not_shown_there_is_never_named_again() {
    let mut modes = shown(&[all(1, None), all(2, None), one(3, 1), all(4, None)]);
    // One ended there, one was not in the next answer, and one is there for another agent.
    modes.ended(mode(1));
    modes.lost(false);
    assert_eq!(say(&mut modes, START), Some(vec![all(2, None), one(3, 1), all(4, None)]));
    modes.answered(Some(shows(&[one(3, 2), all(4, None), all(5, None)])));
    let now = [Shows::No, Shows::No, Shows::No, Shows::Yes, Shows::No];
    assert_eq!(known(&modes, START), now);
    // It stays so while the user has them on here, also over the next connection.
    modes.set(vec![all(1, None), all(2, None), all(3, None), all(4, None)], START);
    assert_eq!(say(&mut modes, START), Some(vec![all(4, None)]));
    modes.lost(false);
    assert_eq!(say(&mut modes, START), Some(vec![all(4, None)]));
    // That one ended comes late, or twice, and ends no other.
    modes.answered(Some(shows(&[all(4, None)])));
    assert!(modes.turned());
    modes.ended(mode(1));
    assert_eq!((known(&modes, START), modes.turned()), (now, false));
}

#[test]
fn another_run_of_that_computer_hears_of_none_that_the_one_before_heard_of() {
    let mut modes = shown(&[all(1, None)]);
    modes.set(vec![all(1, None), all(2, None)], START);
    assert_eq!(say(&mut modes, START), Some(vec![all(1, None), all(2, None)]));
    // The third was never said, so nobody can have ended it.
    modes.set(vec![all(1, None), all(2, None), all(3, None)], START);
    modes.lost(true);
    assert_eq!(known(&modes, START), [Shows::No, Shows::No, Shows::NotYet]);
    assert_eq!(say(&mut modes, START), Some(vec![all(3, None)]));
    // It has nothing that home must take back.
    let mut modes = shown(&[all(1, None)]);
    modes.lost(true);
    assert_eq!(say(&mut modes, START), None);
}

#[test]
fn the_newest_alone_is_said_and_one_at_a_time() {
    let mut modes = Modes::default();
    modes.set(vec![all(1, None)], START);
    assert_eq!(say(&mut modes, START), Some(vec![all(1, None)]));
    for newer in [vec![all(1, None), all(2, None)], vec![], vec![all(3, None)]] {
        modes.set(newer, START);
        assert_eq!(say(&mut modes, START), None);
    }
    // The answer is to what was asked, which home has turned off meanwhile.
    modes.answered(Some(shows(&[all(1, None)])));
    assert_eq!(known(&modes, START), [Shows::No, Shows::No, Shows::NotYet]);
    assert_eq!(say(&mut modes, START), Some(vec![all(3, None)]));
    // Without an answer it is said again.
    modes.answered(None);
    assert_eq!(known(&modes, START), [Shows::No, Shows::No, Shows::NotYet]);
    assert_eq!(say(&mut modes, START), Some(vec![all(3, None)]));
}

#[test]
fn off_is_said_until_that_computer_has_answered() {
    let mut modes = shown(&[all(1, None)]);
    modes.lost(false);
    modes.set(Vec::new(), START);
    for _ in 0..2 {
        assert_eq!(say(&mut modes, START), Some(vec![]));
        modes.lost(false);
    }
    assert_eq!(say(&mut modes, START), Some(vec![]));
    modes.answered(Some(shows(&[])));
    modes.lost(false);
    assert_eq!(say(&mut modes, START), None, "it has nothing any more");
    // Nor is one asked for nothing, which may be too old for it.
    let mut modes = Modes::default();
    modes.lost(false);
    assert_eq!(say(&mut modes, START), None);
}

#[test]
fn a_time_that_is_over_here_is_over() {
    let mut modes = shown(&[all(1, 60), all(2, 61)]);
    assert_eq!(known(&modes, 59 * SECOND), [Shows::Yes; 2]);
    assert_eq!(known(&modes, 60 * SECOND), [Shows::No, Shows::Yes]);
    modes.lost(false);
    assert_eq!(say(&mut modes, 60 * SECOND), Some(vec![all(2, 1)]));
    modes.lost(false);
    assert_eq!(say(&mut modes, 61 * SECOND), Some(vec![]), "that computer may count slower");
}

#[test]
fn a_computer_that_does_not_know_the_mode_or_refuses_it_shows_none() {
    let mut modes = Modes::default();
    modes.set(vec![all(1, None)], START);
    for _ in 0..2 {
        assert_eq!(say(&mut modes, START), Some(vec![all(1, None)]));
        modes.answered(Some(Err(Refusal::new(NOT_SUPPORTED, "what mode?"))));
        assert_eq!((known(&modes, START), modes.turned()), ([Shows::TooOld], true));
        assert_eq!(say(&mut modes, START), None);
        // Its Eileen may be a newer one by now.
        modes.lost(true);
        assert_eq!(known(&modes, START), [Shows::NotYet]);
    }
    modes.set(Vec::new(), START);
    modes.lost(false);
    assert_eq!(say(&mut modes, START), None, "it never had one");

    // One that refuses it for another reason may still show what it was told before.
    let mut modes = shown(&[all(1, None)]);
    modes.set(vec![all(1, None), all(2, None)], START);
    let refused = || Some(Err(Refusal::new(BUSY, "not now")));
    assert_eq!(say(&mut modes, START), Some(vec![all(1, None), all(2, None)]));
    modes.answered(refused());
    assert_eq!(known(&modes, START), [Shows::No; 2]);
    assert_eq!(say(&mut modes, START), Some(vec![]));
    modes.answered(refused());
    assert_eq!(say(&mut modes, START), None, "it is not asked without an end");
    // What makes no sense shows nothing either.
    let mut modes = Modes::default();
    modes.set(vec![all(1, None)], START);
    say(&mut modes, START);
    modes.answered(Some(Ok(Body::new())));
    assert_eq!(known(&modes, START), [Shows::No]);
}

#[test]
fn only_so_many_are_on_for_one_computer() {
    let mut modes = Modes::default();
    let many: Vec<_> = (1..=MAX_BYPASSES as u128 + 1).map(|number| all(number, None)).collect();
    modes.set(many.clone(), START);
    assert_eq!(say(&mut modes, START).as_deref(), Some(&many[..MAX_BYPASSES]));
    assert_eq!(modes.shown(many[MAX_BYPASSES].id, START), Shows::No);
}

/// Home's requests to a computer that is there and has answered its list.
struct Asks {
    state: State,
    id: u64,
}

impl Asks {
    fn new() -> Self {
        let mut asks = Self { state: State::default(), id: 0 };
        assert_eq!(asks.link(), []);
        asks
    }

    /// Another connection to the same run. Gives what goes out beside the list, which is answered.
    fn link(&mut self) -> Vec<(u64, String)> {
        self.state.up(&RunId::from_random([1; 16]), START);
        let mut made = self.made();
        let (id, name) = made.remove(0);
        assert_eq!(name, name::LIST);
        self.answer(id, Ok(body(&AgentList { routes: Vec::new(), agents: Vec::new() })));
        made
    }

    fn made(&mut self) -> Vec<(u64, String)> {
        let mut made = Vec::new();
        self.state.make(|name, _| {
            self.id += 1;
            made.push((self.id, name.to_owned()));
            Ok(self.id)
        });
        made
    }

    fn answer(&mut self, id: u64, answer: Result<Body, Refusal>) {
        assert_eq!(self.state.heard(Heard::Answer { id, answer }), []);
    }

    /// Turns these on, which that computer then shows.
    fn on(&mut self, these: &[Bypass]) {
        self.state.mode(these.to_vec());
        let made = self.made();
        assert_eq!(names(&made), [name::MODE]);
        self.answer(made[0].0, shows(these));
    }

    /// Somebody answers what agent `of` wants.
    fn permit(&mut self, of: u128, answer: PermitAnswer, by: PermitBy) -> Receiver<Answer> {
        let (agent, request, shown) = (agent(of), 3, String::new());
        let permit = PermitAgent { agent, request, shown, answer, by, words: None };
        let (asker, answer) = channel();
        self.state.ask(name::PERMIT, body(&permit), asker, START).unwrap();
        answer
    }

    fn yes(&mut self, of: u128) -> Receiver<Answer> {
        self.permit(of, PermitAnswer::Allow, PermitBy::Bypass)
    }
}

fn names(made: &[(u64, String)]) -> Vec<&str> {
    made.iter().map(|(_, name)| name.as_str()).collect()
}

/// Whether the yes ended here, since nothing covers its agent there.
fn is_refused(answer: &mut Receiver<Answer>) -> bool {
    match answer.try_recv() {
        Ok(Err(MeshError::Refused(refusal))) => refusal.code == NO_MODE,
        Ok(answer) => panic!("{answer:?}"),
        Err(_) => false,
    }
}

#[test]
fn a_yes_by_the_mode_waits_until_its_agent_is_covered_there() {
    let mut asks = Asks::new();
    let mut early = asks.yes(1);
    asks.state.mode(vec![one(1, 1)]);
    let mut other = asks.yes(2);
    // A no by the mode and whatever the person says themself wait for nothing but the mode.
    let _no = asks.permit(1, PermitAnswer::Deny, PermitBy::Bypass);
    let _person = asks.permit(1, PermitAnswer::Allow, PermitBy::Person);
    let made = asks.made();
    assert_eq!(names(&made), [name::MODE, name::PERMIT, name::PERMIT]);
    assert!(!is_refused(&mut early) && !is_refused(&mut other));
    asks.answer(made[0].0, shows(&[one(1, 1)]));
    let made = asks.made();
    assert_eq!(names(&made), [name::PERMIT]);
    asks.answer(made[0].0, Ok(Body::new()));
    assert_eq!(early.try_recv().unwrap(), Ok(Body::new()));
    assert!(is_refused(&mut other), "it is not for that one");
}

#[test]
fn a_yes_by_a_mode_that_is_over_does_not_go_out() {
    let mut asks = Asks::new();
    let mut never_on = asks.yes(1);
    assert!(asks.made().is_empty() && is_refused(&mut never_on));

    asks.on(&[all(1, 60)]);
    let ended = Heard::Event {
        name: name::MODE_ENDED.to_owned(),
        with: body(&ModeEnded { bypass: mode(1) }),
    };
    assert_eq!(asks.state.heard(ended), []);
    assert_eq!((asks.state.shows(mode(1)), asks.state.turned()), (Shows::No, true));
    let mut ended_there = asks.yes(1);
    assert!(asks.made().is_empty() && is_refused(&mut ended_there));

    asks.on(&[all(2, 60)]);
    let mut left_out = asks.yes(1);
    asks.state.mode(vec![all(2, 60), all(3, 60)]);
    // What was covered at the last answer goes out behind the news, and nothing overtakes that.
    let made = asks.made();
    assert_eq!(names(&made), [name::MODE, name::PERMIT]);
    let mut turned_off = asks.yes(1);
    asks.state.mode(Vec::new());
    assert!(asks.made().is_empty() && !is_refused(&mut turned_off));
    asks.answer(made[0].0, shows(&[all(2, 60), all(3, 60)]));
    let made = asks.made();
    assert_eq!(names(&made), [name::MODE]);
    asks.answer(made[0].0, shows(&[]));
    assert!(asks.made().is_empty() && is_refused(&mut turned_off));
    assert!(!is_refused(&mut left_out), "that computer has it and says what it does");

    asks.on(&[all(4, 60)]);
    let mut late = asks.yes(1);
    asks.state.at(60 * SECOND);
    assert!(asks.made().is_empty() && is_refused(&mut late));
}

#[test]
fn a_yes_that_went_out_goes_out_again_behind_the_mode() {
    let mut asks = Asks::new();
    asks.on(&[all(1, None)]);
    let mut yes = asks.yes(1);
    assert_eq!(names(&asks.made()), [name::PERMIT]);
    asks.state.away();
    assert_eq!(asks.state.shows(mode(1)), Shows::NotYet);
    asks.state.mode(Vec::new());
    // That computer may have taken it, and is told first that the mode is off.
    assert_eq!(names(&asks.link()), [name::MODE, name::PERMIT]);
    assert!(!is_refused(&mut yes));
}
