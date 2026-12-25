//! Every order of a few steps after the first state, against the rules written a second way: over
//! the whole history of what the core said and what was drawn, instead of step by step.

use eileen_contracts::hud::{HudInput, HudState};

use super::{
    DESKTOP, Session, asking, at, confirm, delete, draws, email, find, muted_as, showing, up,
};
use crate::draw::Rect;
use crate::layout::{Standing, layout};
use crate::pages::Pages;
use crate::protocol::{encode_input, encode_state};
use crate::session::{Click, MIN_SETTLE, UNMUTE_SETTLE, holds};
use crate::text::FixedWidth;

/// The settle time of the sessions here, [`MIN_SETTLE`], in milliseconds.
const SETTLE: u32 = 500;

/// How long a mute shows before a click ends it, [`UNMUTE_SETTLE`], in milliseconds.
const UNMUTE: u32 = 1_000;

/// The milliseconds between two steps: two short gaps, or one long one, make the settle time.
const GAPS: [u32; 2] = [SETTLE / 2, SETTLE];

/// The states: a question and a panel to answer, then another question in the first one's place,
/// two mutes of the mic, and other words in the panel with the same id. Nothing moves.
const FIRST: usize = 0;
const OTHER_QUESTION: usize = 1;
const MUTED: usize = 2;
const MUTED_AGAIN: usize = 3;
const OTHER_WORDS: usize = 4;

/// The points the user clicks: the first question's Allow, the mic, and the panel's first answer.
const ALLOW: usize = 0;
const MIC: usize = 1;
const ANSWER: usize = 2;

/// What can happen.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The core says something: the state at this index, or a line the HUD cannot read.
    Says { state: Option<usize>, drawn: Drawn },
    /// A click at the point at this index.
    Click { point: usize, physical: bool },
}

/// Whether the windows drew what the core said.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drawn {
    /// At once.
    Yes,
    /// Not before the next step.
    NotYet,
    /// They tried and failed.
    Failed,
}

/// Everything that happened, with its time in milliseconds.
#[derive(Debug, Default)]
struct History {
    /// What the core said and whether it was drawn.
    said: Vec<(u32, Option<usize>, Drawn)>,
    /// Each click, and whether it was physical.
    clicks: Vec<(u32, bool)>,
}

/// What a click at a point does.
#[derive(Debug, Clone, PartialEq)]
struct Meaning {
    input: HudInput,
    /// The question it answers, which its input does not say.
    answers: Option<&'static str>,
    /// How long that must have shown, unless it works at once.
    waits: Option<u32>,
}

struct World {
    /// Each state's line.
    lines: [Vec<u8>; 5],
    /// The points.
    points: [(i32, i32); 3],
    /// What a click at each point does in each state.
    meanings: [[Meaning; 3]; 5],
}

/// How many clicks counted and how many did not, by point.
#[derive(Debug, Default)]
struct Seen {
    counted: [u32; 3],
    held: [u32; 3],
}

impl World {
    fn new() -> (Self, HudState) {
        let open = |id, asks: &str| HudState { panel: confirm(1, asks).panel, ..asking(&[id]) };
        let asks = |state| if state == OTHER_WORDS { "Delete which?" } else { "Open which?" };
        let states = [FIRST, OTHER_QUESTION, MUTED, MUTED_AGAIN, OTHER_WORDS].map(|state| {
            let id = if state == OTHER_QUESTION { delete() } else { email() };
            let open = open(id, asks(state));
            let mic = match state {
                MUTED => muted_as(1),
                MUTED_AGAIN => muted_as(3),
                _ => return open,
            };
            HudState { mic: mic.mic, mute: mic.mute, ..open }
        });

        let first = showing(&states[FIRST]);
        let answer = HudInput::Answer { id: 1, option: 0 };
        let points = [HudInput::Approve(email()), HudInput::Mute, answer];
        let points = points.map(|input| find(&first, &input));
        let control = |state: &HudState, (x, y): (i32, i32)| -> (Rect, HudInput) {
            let frame =
                layout(state, Standing::Latest, &DESKTOP, at(0), &FixedWidth, Pages::default());
            let (rect, input) = frame.strip.hits().find(|(rect, _)| holds(rect, x, y)).unwrap();
            (*rect, input.clone())
        };
        let meanings = [FIRST, OTHER_QUESTION, MUTED, MUTED_AGAIN, OTHER_WORDS].map(|state| {
            [ALLOW, MIC, ANSWER].map(|point| {
                let (rect, input) = control(&states[state], points[point]);
                assert_eq!(rect, control(&states[FIRST], points[point]).0, "nothing moves");
                let waits = match point {
                    MIC => (input != HudInput::Mute).then_some(UNMUTE),
                    _ => Some(SETTLE),
                };
                Meaning { input, answers: (point == ANSWER).then_some(asks(state)), waits }
            })
        });
        let lines = states.each_ref().map(|state| encode_state(state).unwrap());
        (Self { lines, points, meanings }, states[FIRST].clone())
    }

    /// What a click at `point` does by the core's words up to the one at `index`, or `None` when
    /// the HUD cannot know.
    fn meaning(&self, history: &History, index: usize, point: usize) -> Option<Meaning> {
        let read = |(_, state, _): &(u32, Option<usize>, Drawn)| *state;
        let state = history.said[..=index].iter().rev().find_map(read).unwrap();
        let meaning = self.meanings[state][point].clone();
        if history.said[index].1.is_some() {
            return Some(meaning);
        }
        match point {
            // It names its question.
            ALLOW => Some(meaning),
            // The mic may be on, whatever it was.
            MIC => Some(self.meanings[FIRST][MIC].clone()),
            _ => None,
        }
    }

    /// Whether a click at `point` counts at `ms`: it does what the user read, and unless that
    /// works at once, it was on screen before the wait began, everything the core has said since
    /// left it as it is, no drawing has failed since, and no other click that matters came within
    /// the settle time.
    fn counts(&self, history: &History, point: usize, physical: bool, ms: u32) -> bool {
        let shown = |before: u32| {
            let seen = |(at, _, drawn): &_| *drawn == Drawn::Yes && at + before <= ms;
            history.said.iter().rposition(seen)
        };
        let Some(now) = self.meaning(history, shown(0).unwrap(), point) else { return false };
        let Some(waits) = now.waits else { return true };
        let Some(began) = shown(waits) else { return false };
        let as_it_was = |index| self.meaning(history, index, point).is_some_and(|then| then == now);
        (began..history.said.len()).all(as_it_was)
            && history.said[began..].iter().all(|(.., drawn)| *drawn != Drawn::Failed)
            && history
                .clicks
                .iter()
                .all(|(at, by_hand)| at + SETTLE <= ms || (physical && !by_hand))
    }
}

/// A walk through every order of `steps`, with what happened on the way to where it is.
struct Walk<'a> {
    world: &'a World,
    steps: &'a [Step],
    history: History,
    seen: Seen,
}

impl Walk<'_> {
    /// Tries every step after `session` at `ms`, then every step after each, `left` steps deep.
    fn on(&mut self, session: &Session, ms: u32, left: u32) {
        if left == 0 {
            return;
        }
        for (step, ms) in self.steps.iter().flat_map(|step| GAPS.map(|gap| (*step, ms + gap))) {
            let mut session = session.clone();
            match step {
                Step::Says { state, drawn } => {
                    let line = state.map_or(b"{".as_slice(), |state| &self.world.lines[state]);
                    assert_eq!(session.state_line(line, up(0), at(0)).is_ok(), state.is_some());
                    let drawn = match drawn {
                        Drawn::NotYet => Drawn::NotYet,
                        Drawn::Failed if session.draw(|_| Err(())).is_err() => Drawn::Failed,
                        // With nothing new to draw, there is nothing to fail at.
                        Drawn::Failed | Drawn::Yes => {
                            draws(&mut session, ms);
                            Drawn::Yes
                        }
                    };
                    self.history.said.push((ms, state, drawn));
                    self.on(&session, ms, left - 1);
                    self.history.said.pop();
                }
                Step::Click { point, physical } => {
                    self.click(&mut session, point, physical, ms);
                    self.history.clicks.push((ms, physical));
                    self.on(&session, ms, left - 1);
                    self.history.clicks.pop();
                }
            }
        }
    }

    /// Clicks, and checks what that did.
    fn click(&mut self, session: &mut Session, point: usize, physical: bool, ms: u32) {
        let (world, history) = (self.world, &self.history);
        let shown = history.said.iter().rposition(|(.., drawn)| *drawn == Drawn::Yes).unwrap();
        let counts = world.counts(history, point, physical, ms);
        let sends = match world.meaning(history, shown, point) {
            Some(meaning) if counts => Some(meaning.input),
            _ if point == MIC => Some(HudInput::Mute),
            _ => None,
        };
        let expected =
            sends.map_or(Click::Held, |input| Click::Send(encode_input(&input, physical).unwrap()));
        let (x, y) = world.points[point];
        let did = session.click(x, y, physical, up(ms), at(0));
        assert_eq!(did, expected, "a click on point {point} at {ms} ms after {history:?}");
        let tally = if counts { &mut self.seen.counted } else { &mut self.seen.held };
        tally[point] += 1;
    }
}

/// Every order of `depth` of the `steps`, and how the clicks in them fared.
fn every_order(steps: &[Step], depth: u32) -> Seen {
    let (world, first) = World::new();
    let history = History { said: vec![(0, Some(FIRST), Drawn::Yes)], ..History::default() };
    let mut walk = Walk { world: &world, steps, history, seen: Seen::default() };
    walk.on(&showing(&first), 0, depth);
    walk.seen
}

/// Three steps of everything that can happen.
#[test]
fn every_order_of_what_the_core_says_and_clicks_answers_only_what_was_there_to_read() {
    assert_eq!((MIN_SETTLE, UNMUTE_SETTLE), (up(SETTLE), up(UNMUTE)));
    let says = [FIRST, OTHER_QUESTION, MUTED, MUTED_AGAIN, OTHER_WORDS].map(Some);
    let says = says
        .into_iter()
        .chain([None])
        .flat_map(|state| [Drawn::Yes, Drawn::NotYet].map(|drawn| Step::Says { state, drawn }));
    let fails = [Some(MUTED), None].map(|state| Step::Says { state, drawn: Drawn::Failed });
    let clicks = [ALLOW, MIC, ANSWER].map(|point| Step::Click { point, physical: true });
    let steps: Vec<_> = says
        .chain(fails)
        .chain(clicks)
        .chain([Step::Click { point: ALLOW, physical: false }])
        .collect();
    let seen = every_order(&steps, 3);
    assert!(seen.counted.iter().chain(&seen.held).all(|clicks| *clicks > 100), "{seen:?}");
}

/// Five steps, so that a mute has the time to settle, end and come back, or to be followed by
/// another.
#[test]
fn every_order_of_mutes_and_clicks_on_the_mic_lets_it_listen_only_after_a_settled_mute() {
    let mic = Step::Click { point: MIC, physical: true };
    let says = [FIRST, MUTED, MUTED_AGAIN]
        .map(|state| Step::Says { state: Some(state), drawn: Drawn::Yes });
    let seen = every_order(&[says[0], says[1], says[2], mic], 5);
    assert!(seen.counted[MIC] > 100 && seen.held[MIC] > 100, "{seen:?}");
}
