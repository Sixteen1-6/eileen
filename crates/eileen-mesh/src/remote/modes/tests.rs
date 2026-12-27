//! What home says of the bypass mode, what it knows of the other computer's answer, and which yes
//! by the mode goes out.

mod drawn;

use std::ops::{Deref, DerefMut};

use eileen_contracts::ids::WallTime;
use eileen_contracts::mesh::{
    AgentEntry, AgentEvent, AgentList, AgentNews, BypassEnds, ModeEnded, PermitAgent, PermitAnswer,
    PermitBy, name,
};
use serde::Serialize;
use serde_json::json;
use tokio::sync::oneshot::{Receiver, channel};

use super::super::state::{Answer, State};
use super::*;
use crate::agents::NO_MODE;
use crate::backend::MeshError;
use crate::conn::ConnError;
use crate::mode::tests::{all, mode, one};
use crate::node::{BUSY, Heard, RunId};

const START: Duration = Duration::ZERO;
const SECOND: Duration = Duration::from_secs(1);

fn agent(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

fn body(request: &impl Serialize) -> Body {
    serde_json::to_value(request).unwrap().as_object().unwrap().clone()
}

/// What is on here for one computer, and all that were ever on.
#[derive(Default)]
struct Here {
    modes: Modes,
    taken: Taken,
}

impl Here {
    fn set(&mut self, modes: Vec<Bypass>, now: Duration) {
        self.modes.set(modes, &mut self.taken, now);
    }
}

impl Deref for Here {
    type Target = Modes;

    fn deref(&self) -> &Modes {
        &self.modes
    }
}

impl DerefMut for Here {
    fn deref_mut(&mut self) -> &mut Modes {
        &mut self.modes
    }
}

/// The answer that these are shown.
fn shows(these: &[Bypass]) -> Body {
    body(&ModeNow { bypass: these.to_vec() })
}

/// What goes out at `now`, if anything does. All agents are known to be there.
fn say(modes: &mut Modes, now: Duration) -> Option<Vec<Bypass>> {
    let said = modes.next(now, |_| true)?;
    modes.says(&said);
    Some(said.bypass)
}

/// That computer answers that it shows these.
fn answers(modes: &mut Modes, these: &[Bypass]) {
    modes.answered(Some(Ok(shows(these))), START);
}

/// What is known of the first `N` at `now`.
fn known<const N: usize>(modes: &Modes, now: Duration) -> [Shows; N] {
    std::array::from_fn(|at| modes.shown(mode(at as u128 + 1), now))
}

/// Home with these on, which the other computer shows.
fn shown(these: &[Bypass]) -> Here {
    let mut modes = Here::default();
    modes.set(these.to_vec(), START);
    assert_eq!(say(&mut modes, START).as_deref(), Some(these));
    answers(&mut modes, these);
    assert!(modes.turned() && !modes.turned());
    modes
}

#[test]
fn a_yes_counts_for_the_connection_that_it_came_over() {
    let mut modes = Here::default();
    modes.set(vec![all(1, 600), all(2, None)], START);
    assert_eq!(known(&modes, START), [Shows::NotYet; 2]);
    assert_eq!(say(&mut modes, 10 * SECOND), Some(vec![all(1, 590), all(2, None)]));
    assert_eq!(say(&mut modes, 10 * SECOND), None, "it is on its way");
    assert_eq!(known(&modes, START), [Shows::NotYet; 2], "and may never come");
    answers(&mut modes, &[all(1, 590), all(2, None)]);
    assert_eq!((known(&modes, START), modes.turned()), ([Shows::Yes; 2], true));
    assert_eq!(say(&mut modes, 10 * SECOND), None, "it is said once");

    modes.lost(false);
    assert_eq!((known(&modes, START), modes.turned()), ([Shows::NotYet; 2], true));
    // As it is by then, and not as it was.
    assert_eq!(say(&mut modes, 100 * SECOND), Some(vec![all(1, 500), all(2, None)]));
    // This one is lost with its connection too.
    modes.lost(false);
    assert_eq!(say(&mut modes, 200 * SECOND), Some(vec![all(1, 400), all(2, None)]));
    answers(&mut modes, &[all(1, 400), all(2, None)]);
    assert_eq!(known(&modes, START), [Shows::Yes; 2]);
}

#[test]
fn what_is_not_shown_there_is_never_named_again() {
    let mut modes = shown(&[all(1, None), all(2, None), one(3, 1), all(4, None)]);
    // One ended there, one was not in the next answer, and one is there for another agent.
    modes.ended(mode(1));
    modes.lost(false);
    assert_eq!(say(&mut modes, START), Some(vec![all(2, None), one(3, 1), all(4, None)]));
    answers(&mut modes, &[one(3, 2), all(4, None), all(5, None)]);
    let now = [Shows::No, Shows::No, Shows::No, Shows::Yes, Shows::No];
    assert_eq!(known(&modes, START), now);
    // It stays so while the user has them on here, also over the next connection.
    modes.set(vec![all(1, None), all(2, None), all(3, None), all(4, None)], START);
    assert_eq!(say(&mut modes, START), Some(vec![all(4, None)]));
    modes.lost(false);
    assert_eq!(say(&mut modes, START), Some(vec![all(4, None)]));
    // That one ended comes late, or twice, and ends no other.
    answers(&mut modes, &[all(4, None)]);
    assert!(modes.turned());
    modes.ended(mode(1));
    assert_eq!((known(&modes, START), modes.turned()), (now, false));

    // One that ended while an answer was on its way has ended, whatever that says.
    let mut modes = Here::default();
    modes.set(vec![all(1, None)], START);
    say(&mut modes, START);
    modes.ended(mode(1));
    answers(&mut modes, &[all(1, None)]);
    assert_eq!(known(&modes, START), [Shows::No]);
}

/// Whoever sits there read what it was, and it is that or nothing.
#[test]
fn one_that_means_something_else_than_before_is_over() {
    for (was, is) in [
        (one(1, 1), all(1, None)),
        (all(1, None), one(1, 1)),
        (one(1, 1), one(1, 2)),
        (all(1, 60), all(1, None)),
        (all(1, None), all(1, 60)),
    ] {
        for answered in [true, false] {
            let mut modes = Here::default();
            modes.set(vec![was, all(2, None)], START);
            say(&mut modes, START);
            if answered {
                answers(&mut modes, &[was, all(2, None)]);
            }
            modes.set(vec![is, all(2, None)], START);
            assert_eq!(known::<1>(&modes, START), [Shows::No]);
            assert_eq!(say(&mut modes, START), Some(vec![all(2, None)]));
            answers(&mut modes, &[is, all(2, None)]);
            // For good, also for those that it was for.
            modes.set(vec![was, all(2, None)], START);
            assert_eq!(known(&modes, START), [Shows::No, Shows::Yes]);
        }
    }
}

#[test]
fn an_id_that_was_on_here_is_never_on_again() {
    for ended_there in [true, false] {
        let mut modes = shown(&[all(1, None), all(2, 60)]);
        if ended_there {
            modes.ended(mode(1));
        }
        // The user turned the first one off, and the second one's time was over.
        modes.set(vec![all(2, 60), all(3, None)], 60 * SECOND);
        assert_eq!(known(&modes, 60 * SECOND), [Shows::No, Shows::No, Shows::NotYet]);
        for fresh in 4..8 {
            modes.set(vec![all(1, None), all(2, None), all(fresh, None)], 60 * SECOND);
            assert_eq!(known(&modes, 60 * SECOND), [Shows::No, Shows::No, Shows::No]);
            assert_eq!(say(&mut modes, 60 * SECOND), Some(vec![all(fresh, None)]));
            // Whatever becomes of the connection, and of that computer.
            modes.lost(fresh % 2 == 0);
            if fresh == 6 {
                // It is forgotten here and paired again.
                modes.modes = Modes::default();
            }
        }
    }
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
fn what_changes_is_said_at_once_and_again_until_it_is_answered() {
    let mut modes = Here::default();
    let both = vec![all(1, None), all(2, None)];
    for newer in [both[..1].to_vec(), both, vec![], vec![all(3, None)]] {
        modes.set(newer.clone(), START);
        assert_eq!(say(&mut modes, START), Some(newer));
        assert_eq!(say(&mut modes, START), None, "it is on its way");
    }
    // Without an answer it is said again.
    modes.answered(None, START);
    assert_eq!(known(&modes, START), [Shows::No, Shows::No, Shows::NotYet]);
    assert_eq!(say(&mut modes, START), Some(vec![all(3, None)]));
    // Home has turned it off by the time that it hears that it is shown.
    modes.set(vec![all(4, None)], START);
    answers(&mut modes, &[all(3, None)]);
    let now = [Shows::No, Shows::No, Shows::No, Shows::NotYet];
    assert_eq!((known(&modes, START), say(&mut modes, START)), (now, Some(vec![all(4, None)])));
}

#[test]
fn off_is_said_until_that_computer_has_answered() {
    let mut modes = Here::default();
    // It shows one, or nobody knows whether it heard of that. The second time it surely had none.
    for (number, answered) in [(1, false), (2, false), (3, true)] {
        modes.set(vec![all(number, None)], START);
        say(&mut modes, START);
        if answered {
            answers(&mut modes, &[all(number, None)]);
        }
        modes.lost(false);
        modes.set(Vec::new(), START);
        for _ in 0..2 {
            assert_eq!(say(&mut modes, START), Some(vec![]));
            modes.lost(false);
        }
        assert_eq!(say(&mut modes, START), Some(vec![]));
        modes.answered(None, START);
        assert_eq!(say(&mut modes, START), Some(vec![]), "that answer was late");
        answers(&mut modes, &[]);
        modes.lost(false);
        assert_eq!(say(&mut modes, START), None, "it has nothing any more");
    }
}

/// It may have one of before it was forgotten here and paired again.
#[test]
fn a_computer_that_is_new_here_hears_first_that_none_is_on() {
    let too_old = Refusal::new(NOT_SUPPORTED, "what mode?");
    for answer in [Ok(shows(&[])), Err(too_old)] {
        let mut modes = Here::default();
        for _ in 0..2 {
            modes.lost(false);
            assert_eq!(say(&mut modes, START), Some(vec![]));
        }
        modes.answered(Some(answer), START);
        for other_run in [false, true] {
            modes.lost(other_run);
            assert_eq!(say(&mut modes, START), None, "it surely has none");
        }
    }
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
    // Nor is it on again with more time.
    modes.set(vec![all(1, 60), all(2, 60)], 61 * SECOND);
    assert_eq!(known(&modes, 61 * SECOND), [Shows::No; 2]);

    // None gets more time as it is named again, and one may get less.
    let mut modes = shown(&[all(1, 60)]);
    for (says, left) in [(51, 50), (50, 50), (20, 20), (60, 20)] {
        modes.set(vec![all(1, says)], 10 * SECOND);
        assert_eq!(say(&mut modes, 10 * SECOND), Some(vec![all(1, left)]));
        answers(&mut modes, &[all(1, left)]);
    }
    assert_eq!(known(&modes, 29 * SECOND), [Shows::Yes]);
    assert_eq!(known(&modes, 30 * SECOND), [Shows::No]);
}

#[test]
fn a_computer_that_does_not_know_the_mode_or_refuses_it_shows_none() {
    let mut modes = Here::default();
    modes.set(vec![all(1, None)], START);
    for _ in 0..2 {
        assert_eq!(say(&mut modes, START), Some(vec![all(1, None)]));
        modes.answered(Some(Err(Refusal::new(NOT_SUPPORTED, "what mode?"))), START);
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
    modes.answered(refused(), START);
    assert_eq!(known(&modes, START), [Shows::No; 2]);
    assert_eq!(say(&mut modes, START), Some(vec![]));
    modes.answered(refused(), START);
    assert_eq!(say(&mut modes, START), None, "it is not asked without an end");
    // What makes no sense shows nothing either.
    let mut modes = Here::default();
    modes.set(vec![all(1, None)], START);
    say(&mut modes, START);
    modes.answered(Some(Ok(Body::new())), START);
    assert_eq!(known(&modes, START), [Shows::No]);
}

/// Without that word each of these would be a wider mode than the other computer shows.
#[test]
fn an_answer_with_something_unknown_in_it_shows_nothing() {
    let (all_of_them, off) = (json!({"kind": "all"}), json!({"kind": "turned_off"}));
    for (covers, ends) in [
        (json!({"kind": "folder", "folder": "~/site"}), &off),
        (all_of_them, &json!({"kind": "calls", "count": 3})),
    ] {
        let mut modes = Here::default();
        modes.set(vec![all(1, None), all(2, None)], START);
        say(&mut modes, START);
        let later = json!({"id": mode(1), "covers": covers, "ends": ends});
        let answer = json!({"bypass": [later, all(2, None)]});
        modes.answered(Some(Ok(answer.as_object().unwrap().clone())), START);
        assert_eq!(known(&modes, START), [Shows::No, Shows::Yes], "{later}");
    }
    // Nor does this computer say such a word itself.
    let mut modes = Here::default();
    let covers = Bypass { covers: BypassCovers::Other, ..all(1, None) };
    let ends = Bypass { ends: BypassEnds::Other, ..all(2, None) };
    modes.set(vec![covers, ends, all(3, None)], START);
    assert_eq!(say(&mut modes, START), Some(vec![all(3, None)]));
    assert_eq!(known(&modes, START), [Shows::No, Shows::No, Shows::NotYet]);
}

#[test]
fn only_so_many_are_on_for_one_computer() {
    let mut modes = Here::default();
    let many: Vec<_> = (1..=MAX_BYPASSES as u128 + 1).map(|number| all(number, None)).collect();
    modes.set(many.clone(), START);
    assert_eq!(say(&mut modes, START).as_deref(), Some(&many[..MAX_BYPASSES]));
    assert_eq!(modes.shown(many[MAX_BYPASSES].id, START), Shows::No);
}

/// Home's requests to a computer that is there and has answered its list.
struct Asks {
    state: State,
    taken: Taken,
    id: u64,
    /// What it said last of the mode.
    said: Vec<Bypass>,
}

impl Asks {
    fn new() -> Self {
        let (state, taken) = Default::default();
        let mut asks = Self { state, taken, id: 0, said: Vec::new() };
        let made = asks.link(1);
        assert_eq!(names(&made), [name::MODE, name::LIST]);
        asks.answer(made[0].0, shows(&[]));
        asks
    }

    /// Another connection, to this run. Gives what goes out, of which the list is answered.
    fn link(&mut self, run: u8) -> Vec<(u64, String)> {
        self.state.up(&RunId::from_random([run; 16]), START);
        let made = self.made();
        let (id, _) = made.iter().find(|(_, name)| name == name::LIST).unwrap();
        self.answer(*id, body(&AgentList { routes: Vec::new(), agents: Vec::new() }));
        made
    }

    fn made(&mut self) -> Vec<(u64, String)> {
        self.made_in(usize::MAX)
    }

    /// What goes out where there is room for only so many.
    fn made_in(&mut self, room: usize) -> Vec<(u64, String)> {
        let mut made = Vec::new();
        self.state.make(|name, with| {
            if made.len() >= room {
                return Err(ConnError::Busy);
            }
            self.id += 1;
            made.push((self.id, name.to_owned()));
            if let Some(now) = read::<ModeNow>(with.clone()) {
                self.said = now.bypass;
            }
            Ok(self.id)
        });
        made
    }

    /// That computer tells the first entry of agent `number`, which has just started there.
    fn starts(&mut self, number: u128) {
        let event = AgentEvent::Started { model: None, folder: None };
        let entry = AgentEntry { seq: 1, at: WallTime(0), event };
        let with = body(&AgentNews { agent: agent(number), entry });
        let told = self.state.heard(Heard::Event { name: name::ENTRY.to_owned(), with });
        assert_eq!(told.len(), 1);
    }

    fn answer(&mut self, id: u64, answer: Body) {
        assert_eq!(self.state.heard(Heard::Answer { id, answer: Ok(answer) }), []);
    }

    /// The user has these on.
    fn mode(&mut self, these: Vec<Bypass>) {
        self.state.mode(these, &mut self.taken);
    }

    /// Turns these on, which that computer then shows.
    fn on(&mut self, these: &[Bypass]) {
        self.mode(these.to_vec());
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
        self.permit(of, PermitAnswer::AllowOnce, PermitBy::Bypass)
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

/// What was said before may wait for a screen there.
#[test]
fn a_newer_word_does_not_wait_and_its_answer_alone_counts() {
    let mut asks = Asks::new();
    let says = |asks: &mut Asks, these: &[Bypass]| {
        asks.mode(these.to_vec());
        let made = asks.made();
        let said = (names(&made) == [name::MODE]).then(|| asks.said.clone());
        assert!(said.as_deref().is_none_or(|said| said == these), "{said:?}");
        said.map(|_| made[0].0)
    };
    let first = says(&mut asks, &[all(1, None)]).unwrap();
    assert!(asks.made().is_empty(), "it is said once");
    let second = says(&mut asks, &[]).expect("it is off");
    // No third one before that computer has heard of the two.
    assert_eq!(says(&mut asks, &[all(2, None)]), None);
    let mut early = asks.yes(1);
    assert_eq!(says(&mut asks, &[all(3, None)]), None);
    asks.answer(first, shows(&[]));
    let made = asks.made();
    assert_eq!((names(&made), &*asks.said), (vec![name::MODE], &[all(3, None)][..]));
    // An answer says nothing once a newer one is awaited, nor when it comes behind that one.
    asks.answer(second, shows(&[all(3, None)]));
    assert_eq!((asks.state.shows(mode(3)), asks.made()), (Shows::NotYet, Vec::new()));
    let last = says(&mut asks, &[all(3, None), all(4, None)]).unwrap();
    asks.answer(last, shows(&[all(3, None), all(4, None)]));
    asks.answer(made[0].0, shows(&[]));
    assert_eq!([3, 4].map(|number| asks.state.shows(mode(number))), [Shows::Yes; 2]);
    assert_eq!(names(&asks.made()), [name::PERMIT], "there is nothing more to say");
    assert!(!is_refused(&mut early));
}

/// That computer would leave it out, and home would take that for its end.
#[test]
fn one_for_an_agent_is_named_once_that_agent_is_known_to_be_there() {
    let mut asks = Asks::new();
    asks.mode(vec![one(1, 1), all(2, None)]);
    let made = asks.made();
    assert_eq!((names(&made), &*asks.said), (vec![name::MODE], &[all(2, None)][..]));
    asks.answer(made[0].0, shows(&[all(2, None)]));
    let knows = |asks: &Asks| [1, 2, 3].map(|number| asks.state.shows(mode(number)));
    assert_eq!(knows(&asks), [Shows::NotYet, Shows::Yes, Shows::No]);
    assert!(asks.made().is_empty(), "nothing is new");
    asks.starts(3);
    assert!(asks.made().is_empty(), "it is for another one");
    asks.starts(1);
    let made = asks.made();
    assert_eq!((names(&made), &*asks.said), (vec![name::MODE], &[one(1, 1), all(2, None)][..]));
    asks.answer(made[0].0, shows(&asks.said));
    assert_eq!(knows(&asks), [Shows::Yes, Shows::Yes, Shows::No]);
    assert_eq!(names(&asks.made()), [""; 0]);

    // One that was there once is known too, so that home hears that it is over.
    asks.mode(vec![one(3, 1)]);
    assert_eq!(names(&asks.link(2)), [name::MODE, name::LIST]);
    assert_eq!(asks.said, [one(3, 1)]);
}

#[test]
fn a_yes_by_the_mode_waits_until_its_agent_is_covered_there() {
    let mut asks = Asks::new();
    asks.starts(1);
    let mut early = asks.yes(1);
    asks.mode(vec![one(1, 1)]);
    let mut other = asks.yes(2);
    // One that lasts is none, and waits all the same.
    let mut lasts = asks.permit(1, PermitAnswer::AllowSame, PermitBy::Bypass);
    // A no by the mode and whatever the person says themself wait for nothing but the mode.
    let _no = asks.permit(1, PermitAnswer::Deny, PermitBy::Bypass);
    let _person = asks.permit(1, PermitAnswer::AllowOnce, PermitBy::Person);
    let made = asks.made();
    assert_eq!(names(&made), [name::MODE, name::PERMIT, name::PERMIT]);
    assert!(!is_refused(&mut early) && !is_refused(&mut other) && !is_refused(&mut lasts));
    asks.answer(made[0].0, shows(&[one(1, 1)]));
    let made = asks.made();
    assert_eq!(names(&made), [name::PERMIT; 2]);
    asks.answer(made[0].0, Body::new());
    assert_eq!(early.try_recv().unwrap(), Ok(Body::new()));
    assert!(is_refused(&mut other), "it is not for that one");
}

#[test]
fn a_yes_by_a_mode_that_is_over_does_not_go_out() {
    let mut asks = Asks::new();
    let mut never_on = asks.yes(1);
    assert!(asks.made().is_empty() && is_refused(&mut never_on));

    // Nor does one wait for an answer that was lost with its connection.
    asks.mode(Vec::new());
    assert_eq!(names(&asks.made()), [name::MODE]);
    assert_eq!(names(&asks.link(1)), [name::LIST]);
    let mut never_answered = asks.yes(1);
    assert!(asks.made().is_empty() && is_refused(&mut never_answered));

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
    asks.mode(vec![all(2, 60), all(3, 60)]);
    // What was covered at the last answer goes out behind the news, and nothing overtakes that.
    let made = asks.made();
    assert_eq!(names(&made), [name::MODE, name::PERMIT]);
    let mut turned_off = asks.yes(1);
    asks.mode(Vec::new());
    let off = asks.made();
    assert_eq!((names(&off), &*asks.said), (vec![name::MODE], &[][..]));
    // The answer to what was on before that says nothing any more.
    asks.answer(made[0].0, shows(&[all(2, 60), all(3, 60)]));
    assert!(asks.made().is_empty() && !is_refused(&mut turned_off));
    asks.answer(off[0].0, shows(&[]));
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
    asks.mode(Vec::new());
    // That computer may have taken it, and is told before all else that the mode is off.
    assert_eq!(names(&asks.link(1)), [name::MODE, name::LIST, name::PERMIT]);
    assert!(!is_refused(&mut yes));
}

/// There was no room for it when that computer was back. Then the user turned another one on, and
/// both off before that computer had answered anything.
#[test]
fn a_yes_that_went_out_does_not_overtake_that_the_mode_is_off() {
    let mut asks = Asks::new();
    asks.on(&[all(1, None)]);
    let mut yes = asks.yes(1);
    assert_eq!(names(&asks.made()), [name::PERMIT]);
    asks.state.up(&RunId::from_random([1; 16]), START);
    let made = asks.made_in(2);
    assert_eq!(names(&made), [name::MODE, name::LIST]);
    asks.mode(vec![all(1, None), all(2, None)]);
    assert_eq!(names(&asks.made_in(1)), [name::MODE]);
    asks.mode(Vec::new());
    assert_eq!(names(&asks.made()), [""; 0]);
    asks.answer(made[0].0, shows(&[all(1, None)]));
    assert_eq!(names(&asks.made()), [name::MODE, name::PERMIT]);
    assert_eq!(asks.said, []);
    assert!(!is_refused(&mut yes));
}
