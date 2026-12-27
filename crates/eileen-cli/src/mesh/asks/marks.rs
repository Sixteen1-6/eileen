//! For whom everything is allowed now, and until when (BUILD.md section 2.20). No IO.
//!
//! - **Each computer and each agent has a mark of its own**, with an id of its own. So the mode can
//!   end on one of them, or be renewed there, while it goes on for the rest.
//! - **A mark covers nothing before its computer shows it** to whoever sits there ([`Shows`]), nor
//!   once its time is over, whatever that computer says.
//! - **Those that end together are told together**, as the person asked for them.

use std::mem;
use std::time::Duration;

use eileen_contracts::ids::BypassId;
use eileen_contracts::mesh::{Bypass, BypassCovers, BypassEnds, MAX_BYPASSES};
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::{Request, Shows};

use super::allow::{Target, lasts, whom};
use super::record::End;
use crate::mesh::mode::On;

/// Everything is allowed for this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mark {
    pub(super) id: BypassId,
    pub(super) target: Target,
    pub(super) begun: Duration,
    /// When it is over by itself, if ever.
    pub(super) until: Option<Duration>,
    /// How many calls it let through.
    pub(super) calls: u32,
    /// How many went through by the ones in whose place it stands.
    pub(super) earlier: u32,
    /// Whether its computer ever showed it, so whatever ends it there came after that.
    pub(super) has_begun: bool,
    pub(super) shows: Showed,
    /// The file of the record that says when it began, or the first of those calls.
    pub(super) file: String,
}

/// Whether its computer shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Showed {
    Now,
    /// Not since then.
    NotSince(Duration),
    /// Not for so long that the person here was told so.
    IsLate,
}

/// Whether the mode covers a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cover {
    /// It does, by this mark.
    Yes(BypassId),
    /// It does as soon as its computer shows it, or the person has still to hear why it never will.
    /// Whether they were told that this takes long.
    NotYet {
        is_late: bool,
    },
    No,
}

/// All that is on.
#[derive(Debug, Default)]
pub(super) struct Marks(Vec<Mark>);

impl Marks {
    pub(super) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Mark> {
        self.0.iter()
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Mark> {
        self.0.iter_mut()
    }

    /// Whether everything is allowed for `target` already, until then or longer.
    pub(super) fn has(&self, target: &Target, until: Option<Duration>) -> bool {
        self.0.iter().any(|mark| mark.target.holds(target) && outlasts(mark.until, until))
    }

    /// Whether a computer can be told of these as well.
    pub(super) fn has_room(&self, targets: &[Target], until: Option<Duration>) -> bool {
        targets.iter().all(|one| {
            let is_there = |target: &&Target| target.machine == one.machine;
            let stays = |mark: &&Mark| {
                let goes = |new: &Target| new.holds(&mark.target) && outlasts(until, mark.until);
                is_there(&&mark.target) && !targets.iter().any(goes)
            };
            let count = targets.iter().filter(is_there).count();
            count + self.0.iter().filter(stays).count() <= MAX_BYPASSES
        })
    }

    /// Adds `new`, and gives those in whose place it stands from now on.
    pub(super) fn add(&mut self, mut new: Mark) -> Vec<Mark> {
        let goes = |old: &Mark| new.target.holds(&old.target) && outlasts(new.until, old.until);
        let (gone, stay) = mem::take(&mut self.0).into_iter().partition(goes);
        self.0 = stay;
        for old in gone.iter().filter(|old: &&Mark| old.all_calls() > 0) {
            new.earlier = new.earlier.saturating_add(old.all_calls());
            new.file = new.file.min(old.file.clone());
        }
        self.0.push(new);
        gone
    }

    /// Takes these away, and gives them with the reason for each.
    pub(super) fn end(&mut self, over: &[(BypassId, End)]) -> Vec<(End, Mark)> {
        let (mut ended, mut stay) = (Vec::new(), Vec::new());
        for mark in mem::take(&mut self.0) {
            match over.iter().find(|(id, _)| *id == mark.id) {
                Some((_, why)) => ended.push((*why, mark)),
                None => stay.push(mark),
            }
        }
        self.0 = stay;
        ended
    }

    /// Whether one of these covers what `request` wants, as its computer `shown` it.
    pub(super) fn covers(
        &self,
        request: &Request,
        now: Duration,
        shown: impl Fn(&MachineId, BypassId) -> Shows,
    ) -> Cover {
        let mut cover = Cover::No;
        let is_on = |mark: &&Mark| !mark.is_over(now) && mark.target.is_of(request);
        for mark in self.0.iter().filter(is_on) {
            match shown(&mark.target.machine, mark.id) {
                Shows::Yes => return Cover::Yes(mark.id),
                // One that may come at any moment counts before one that takes long. One that ended
                // there goes from here with the next look at all of them, which says why. Nobody is
                // asked again before that, though it may end between two looks of one turn.
                Shows::NotYet | Shows::No | Shows::TooOld => {
                    let is_late = mark.shows == Showed::IsLate;
                    let is_too = !matches!(cover, Cover::NotYet { is_late: false });
                    cover = Cover::NotYet { is_late: is_late && is_too };
                }
            }
        }
        cover
    }

    /// Counts a call that this one let through.
    pub(super) fn counts(&mut self, id: BypassId) {
        if let Some(mark) = self.0.iter_mut().find(|mark| mark.id == id) {
            mark.calls = mark.calls.saturating_add(1);
        }
    }

    /// What `machine` is to hear of it, all of it.
    pub(super) fn of(&self, machine: &MachineId, now: Duration) -> Vec<Bypass> {
        let here = self.0.iter().filter(|mark| mark.target.machine == *machine);
        here.map(|mark| Bypass {
            id: mark.id,
            covers: match mark.target.agent {
                Some(agent) => BypassCovers::One { agent },
                None => BypassCovers::All,
            },
            ends: match mark.until {
                // Not before it ends here, or nobody there would see it to the end.
                Some(until) => BypassEnds::After { seconds: seconds(until.saturating_sub(now)) },
                None => BypassEnds::TurnedOff,
            },
        })
        .collect()
    }

    /// The same for the window's title.
    pub(super) fn on(&self, now: Duration) -> Vec<On> {
        let on = |(until, targets): (Option<Duration>, Vec<&Target>)| On {
            what: format!("everything allowed {}", whom(&targets)),
            left: until.map(|until| until.saturating_sub(now)),
        };
        together(self.iter()).into_iter().map(on).collect()
    }

    /// The same as a part of a sentence: `on desk, for 42 minutes more`.
    pub(super) fn words(&self, now: Duration) -> String {
        words(self.iter(), now)
    }

    /// The same of those that their computers show, or did until just now, if there are any.
    pub(super) fn words_of_shown(&self, now: Duration) -> Option<String> {
        let shown = || self.iter().filter(|mark| mark.has_begun && mark.shows != Showed::IsLate);
        shown().next().map(|_| words(shown(), now))
    }
}

/// These as a part of a sentence, as [`Marks::words`] gives it.
fn words<'a>(marks: impl Iterator<Item = &'a Mark>, now: Duration) -> String {
    let words = |(until, targets): (Option<Duration>, Vec<&Target>)| {
        let more = if until.is_some() { " more" } else { "" };
        let left = until.map(|until| until.saturating_sub(now));
        format!("{}, {}{more}", whom(&targets), lasts(left))
    };
    together(marks).into_iter().map(words).collect::<Vec<_>>().join(", and ")
}

/// Those that end together, in the order in which they began.
fn together<'a>(marks: impl Iterator<Item = &'a Mark>) -> Vec<(Option<Duration>, Vec<&'a Target>)> {
    let mut all: Vec<(Option<Duration>, Vec<&Target>)> = Vec::new();
    for mark in marks {
        match all.iter_mut().find(|(until, _)| *until == mark.until) {
            Some((_, targets)) => targets.push(&mark.target),
            None => all.push((mark.until, vec![&mark.target])),
        }
    }
    all
}

impl Mark {
    /// How many calls went through by it and by the ones in whose place it stands.
    pub(super) const fn all_calls(&self) -> u32 {
        self.calls.saturating_add(self.earlier)
    }

    pub(super) fn is_over(&self, now: Duration) -> bool {
        self.until.is_some_and(|until| until <= now)
    }
}

/// Whether what ends `one` time is on for at least as long as what ends at the `other`.
fn outlasts(one: Option<Duration>, other: Option<Duration>) -> bool {
    one.is_none_or(|one| other.is_some_and(|other| one >= other))
}

/// Whole seconds, never fewer than `time` has.
fn seconds(time: Duration) -> u32 {
    let more = u64::from(time.subsec_nanos() > 0);
    time.as_secs().saturating_add(more).try_into().unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use std::slice::from_ref;

    use eileen_contracts::ids::AgentId;
    use proptest::prelude::*;

    use super::super::tests::{bash, wanted};
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn machine(number: u8) -> MachineId {
        MachineId::from_random([number; 16])
    }

    fn id(number: u8) -> BypassId {
        BypassId::from_parts(1, number.into())
    }

    /// The mark of this number for a computer, or for an agent there, until so many seconds.
    fn mark(number: u8, on: u8, agent: Option<u8>, until: Option<u32>) -> Mark {
        let name =
            agent.map_or_else(|| format!("box-{on}"), |agent| format!("agent-{agent} on box-{on}"));
        let agent = agent.map(|agent| AgentId::from_parts(1, agent.into()));
        Mark {
            id: id(number),
            target: Target { machine: machine(on), agent, name },
            begun: Duration::ZERO,
            until: until.map(|seconds| seconds * SECOND),
            calls: 0,
            earlier: 0,
            has_begun: false,
            shows: Showed::NotSince(Duration::ZERO),
            file: "record".to_owned(),
        }
    }

    fn marks<const COUNT: usize>(all: [Mark; COUNT]) -> Marks {
        let mut marks = Marks::default();
        for one in all {
            assert_eq!(marks.add(one), []);
        }
        marks
    }

    /// Whether `one` allows all that the `other` does.
    fn is_as_much(one: &Mark, other: &Mark) -> bool {
        one.target.holds(&other.target) && outlasts(one.until, other.until)
    }

    /// What an agent there wants.
    fn request(on: u8, agent: u8) -> Request {
        Request { machine: machine(on), ..wanted(agent, 1, bash("ls")) }
    }

    #[test]
    fn a_call_goes_by_a_mark_that_its_computer_shows() {
        let marks = marks([mark(1, 1, None, Some(60)), mark(2, 1, Some(3), None)]);
        let cover = |on, agent, seconds: u32, shown: [Shows; 2]| {
            let shown = |_: &MachineId, one| if one == id(1) { shown[0] } else { shown[1] };
            marks.covers(&request(on, agent), seconds * SECOND, shown)
        };
        let (yes, later, no, old) = (Shows::Yes, Shows::NotYet, Shows::No, Shows::TooOld);
        for (shown, covered) in [
            ([yes, yes], Cover::Yes(id(1))),
            ([yes, no], Cover::Yes(id(1))),
            ([later, yes], Cover::Yes(id(2))),
            ([no, yes], Cover::Yes(id(2))),
            ([later, no], Cover::NotYet { is_late: false }),
            ([old, later], Cover::NotYet { is_late: false }),
            ([no, no], Cover::NotYet { is_late: false }),
            ([old, old], Cover::NotYet { is_late: false }),
        ] {
            assert_eq!(cover(1, 3, 59, shown), covered, "{shown:?}");
        }
        assert_eq!(
            cover(1, 4, 59, [later, yes]),
            Cover::NotYet { is_late: false },
            "another agent there"
        );
        assert_eq!(cover(2, 3, 59, [yes, yes]), Cover::No, "another computer");
        assert_eq!(cover(1, 4, 60, [yes, yes]), Cover::No, "its time is over");
    }

    #[test]
    fn a_computer_hears_of_its_own_and_never_less_than_is_left() {
        let marks = marks([mark(1, 1, None, Some(60)), mark(2, 2, Some(3), None)]);
        let first = |seconds| Bypass {
            id: id(1),
            covers: BypassCovers::All,
            ends: BypassEnds::After { seconds },
        };
        for (millis, seconds) in [(0, 60), (1, 60), (1_000, 59), (59_999, 1), (60_000, 0)] {
            let hears = marks.of(&machine(1), Duration::from_millis(millis));
            assert_eq!(hears, [first(seconds)], "{millis}");
        }
        let agent = AgentId::from_parts(1, 3);
        let (covers, ends) = (BypassCovers::One { agent }, BypassEnds::TurnedOff);
        assert_eq!(marks.of(&machine(2), 90 * SECOND), [Bypass { id: id(2), covers, ends }]);
        assert_eq!(marks.of(&machine(3), SECOND), []);
    }

    #[test]
    fn those_that_end_together_are_named_together() {
        let marks = marks([
            mark(1, 1, None, Some(120)),
            mark(2, 3, Some(1), None),
            mark(3, 2, None, Some(120)),
        ]);
        let words = "on box-1 and box-2, for 1 minute more, and for agent-1 on box-3, until you \
                     turn it off";
        assert_eq!(marks.words(60 * SECOND), words);
        let on = [
            On {
                what: "everything allowed on box-1 and box-2".to_owned(),
                left: Some(60 * SECOND),
            },
            On { what: "everything allowed for agent-1 on box-3".to_owned(), left: None },
        ];
        assert_eq!(marks.on(60 * SECOND), on);
    }

    #[test]
    fn a_computer_is_told_of_no_more_than_it_takes() {
        let many = u8::try_from(MAX_BYPASSES).unwrap();
        let mut marks = Marks::default();
        for number in 1..=many {
            let new = mark(number, 1, Some(number), Some(60));
            assert!(marks.has_room(from_ref(&new.target), new.until), "{number}");
            marks.add(new);
        }
        for (on, agent, until, has_room) in [
            (1, Some(many + 1), Some(60), false),
            // Beside those for longer than that.
            (1, None, Some(59), false),
            // In the place of one of them, or of all.
            (1, Some(1), None, true),
            (1, None, Some(60), true),
            (2, Some(many + 1), Some(60), true),
        ] {
            let new = mark(99, on, agent, until);
            assert_eq!(marks.has_room(&[new.target], new.until), has_room, "{on} {agent:?}");
        }
    }

    proptest! {
        /// A mark that goes for another one takes nothing along, and none is there for nothing.
        #[test]
        fn one_more_allows_all_that_was_and_its_own(
            drawn in prop::collection::vec(
                (1_u8..3, prop::option::of(1_u8..4), prop::option::of(1_u32..5)),
                1..24,
            ),
        ) {
            let (mut marks, mut all) = (Marks::default(), Vec::<Mark>::new());
            for (number, (on, agent, until)) in (1..).zip(drawn) {
                let new = mark(number, on, agent, until);
                let is_known = marks.has(&new.target, new.until);
                prop_assert_eq!(is_known, all.iter().any(|old| is_as_much(old, &new)));
                if is_known {
                    // Nobody is asked for that.
                    continue;
                }
                prop_assert!(marks.has_room(from_ref(&new.target), new.until));
                let count = marks.iter().count();
                let gone = marks.add(new.clone());
                prop_assert_eq!(marks.iter().count(), count + 1 - gone.len());
                prop_assert!(gone.iter().all(|old| is_as_much(&new, old)));
                for one in marks.iter() {
                    let others = marks.iter().filter(|other| other.id != one.id);
                    let is_of_use = others.filter(|other| is_as_much(other, one)).count() == 0;
                    prop_assert!(is_of_use, "another one covers all of {:?}", one);
                }
                all.push(new);
                for number in 0_u8..30 {
                    let (on, agent, seconds) = (1 + number / 15, 1 + number / 5 % 3, number % 5);
                    let (request, now) = (request(on, agent), u32::from(seconds) * SECOND);
                    let was = all.iter().any(|one| !one.is_over(now) && one.target.is_of(&request));
                    let is = marks.covers(&request, now, |_, _| Shows::Yes) != Cover::No;
                    prop_assert_eq!(is, was, "{} on {} after {}", agent, on, seconds);
                }
            }
        }
    }
}
