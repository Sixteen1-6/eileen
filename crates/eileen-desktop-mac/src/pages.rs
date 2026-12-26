//! Waits for a page that is not in its window yet.
//!
//! `WebKit`, in Safari and in many another app, puts a page into its window only once somebody has asked
//! what the window holds, and that can take seconds. Until then the part of the window that is there for
//! the page says that it holds nothing. One without a page says so for good, and one whose page sleeps,
//! because nobody has been able to see it for a while, until the page wakes.
//!
//! So a read waits until each such part holds something, and is then made again. A part has its time from
//! the first question on, whoever asked it, so nobody waits a second time for one that stays empty. A
//! read that ends without its page says that the window holds more.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::MonoTime;

use crate::elements::Said;
use crate::ffi::Silence;
use crate::patience::{Patience, between};
use crate::reading::Read;
use crate::roles::PAGE;

/// How long and wide a part of a window is at least that is there for a page, in points.
const LARGE: f64 = 100.0;

/// How long nobody waits again for a part that has stayed empty.
const PAUSE: Duration = Duration::from_secs(60);

/// How often a window is read for one answer. One that changes all the time would else be read until the
/// time is over.
const LOOKS: usize = 4;

/// What an element without anything in it is there for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lacks {
    /// A page, which `WebKit` has not put there.
    Page,
    /// What a page shows. Many a page is blank.
    Content,
}

impl Lacks {
    /// What an element lacks that can hold others and has said what it holds. `is_view` asks whether it
    /// is where `WebKit` shows pages, which only a large group can be.
    pub(crate) fn of<E>(
        said: &Said<E>,
        is_view: impl FnOnce() -> Result<bool, Silence>,
    ) -> Result<Option<Self>, Silence> {
        let is_large = said.frame.w >= LARGE && said.frame.h >= LARGE;
        if !is_large || !said.holds.is_empty() {
            return Ok(None);
        }
        match said.role.as_str() {
            PAGE => Ok(Some(Self::Content)),
            "AXGroup" if is_view()? => Ok(Some(Self::Page)),
            _ => Ok(None),
        }
    }

    /// How long it has to come. In a Safari that had just started a page was there after 2.2 s.
    const fn time(self) -> Duration {
        match self {
            Self::Page => Duration::from_millis(2_500),
            Self::Content => Duration::from_millis(500),
        }
    }
}

/// A window that is read.
pub(crate) trait Paged<E> {
    /// What is in it now.
    fn look(&self) -> Result<Read<E>, Silence>;
    /// Whether this part of it holds something now, or nothing when the part is gone.
    fn holds(&self, part: &E, patience: &Patience<'_>) -> Result<Option<bool>, Silence>;
    /// Waits a moment before another question, or answers `false` when there is no time for one.
    fn rest(&self, patience: &Patience<'_>) -> bool;
}

/// The parts of windows that were read without anything in them, each with when that was.
#[derive(Debug)]
pub(crate) struct Blank<E>(Mutex<HashMap<E, MonoTime>>);

impl<E: Clone + Eq + Hash> Blank<E> {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(HashMap::new()))
    }

    /// Takes note of which parts lack something, and gives since when each of them does.
    fn note(&self, read: &Read<E>, now: MonoTime) -> Vec<MonoTime> {
        let mut blank = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        blank.retain(|_, since| between(*since, now) < PAUSE);
        if !blank.is_empty() {
            // A part that has held something has its whole time when it is empty again.
            let is_hollow = |part: &E| read.hollow.iter().any(|(hollow, _)| hollow == part);
            let parts = read.found.iter().map(|found| &found.element);
            for part in parts.filter(|part| !is_hollow(part)) {
                blank.remove(part);
            }
        }
        let since = |(part, _): &(E, Lacks)| *blank.entry(part.clone()).or_insert(now);
        let since = read.hollow.iter().map(since).collect();
        drop(blank);
        since
    }
}

/// Reads a window, and once more when there is something in the parts that were empty.
pub(crate) fn whole<E: Clone + Eq + Hash>(
    window: &impl Paged<E>,
    blank: &Blank<E>,
    patience: &Patience<'_>,
) -> Result<Read<E>, Silence> {
    let wait = patience.half();
    let mut read = window.look()?;
    for _ in 1..LOOKS {
        let since = blank.note(&read, patience.now()).into_iter();
        let times = since.zip(&read.hollow);
        let times = times.map(|(since, (part, lacks))| (part, wait.since(since, lacks.time())));
        if read.is_silent || !is_worth_a_look(window, times.collect(), &wait) {
            break;
        }
        match window.look() {
            // An app that falls silent halfway can have said less than before.
            Ok(again) if !again.is_silent || again.found.len() > read.found.len() => read = again,
            Ok(_) | Err(_) => break,
        }
    }
    read.is_cut |= read.hollow.iter().any(|(_, lacks)| *lacks == Lacks::Page);
    Ok(read)
}

/// Waits until each of these parts holds something or has had its time, and says whether anything has
/// come of it.
fn is_worth_a_look<E>(
    window: &impl Paged<E>,
    mut empty: Vec<(&E, Patience<'_>)>,
    wait: &Patience<'_>,
) -> bool {
    let mut is_new = false;
    loop {
        let mut still = Vec::new();
        for (part, time) in empty.into_iter().filter(|(_, time)| !time.is_over()) {
            match window.holds(part, wait) {
                Ok(Some(false)) => still.push((part, time)),
                Ok(_) => is_new = true,
                Err(_) => return is_new,
            }
        }
        if still.is_empty() || !window.rest(wait) {
            return is_new;
        }
        empty = still;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use eileen_contracts::ids::WallTime;
    use eileen_stdx::clock::{Clock as _, ManualClock};

    use super::{Blank, LOOKS, Lacks, PAUSE, Paged, whole};
    use crate::elements::Said;
    use crate::ffi::{Frame, Silence};
    use crate::patience::{Patience, between};
    use crate::reading::{Found, Read};
    use crate::roles::Holder;

    /// How long the server has for a read.
    const LONG: Duration = Duration::from_secs(5);

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// A window whose parts hold something from a moment on.
    struct Made {
        clock: ManualClock,
        parts: Vec<(&'static str, Lacks, Duration)>,
        does: Does,
        looks: Cell<usize>,
    }

    /// What its app does.
    #[derive(Clone, Copy, PartialEq)]
    enum Does {
        Answers,
        /// It falls silent at this look, after so many elements.
        Stops(usize, usize),
        /// It says of each part that it holds something, and never what.
        Wavers,
        /// It takes its parts away after the first look.
        Clears,
        /// It answers no question about a part.
        Hangs,
    }

    impl Made {
        fn new(parts: &[(&'static str, Lacks, u64)]) -> Self {
            let parts =
                parts.iter().map(|(part, lacks, from)| (*part, *lacks, ms(*from))).collect();
            let clock = ManualClock::new(WallTime(0));
            Self { clock, parts, does: Does::Answers, looks: Cell::new(0) }
        }

        fn has(&self, from: Duration) -> bool {
            self.clock.mono().0 >= u64::try_from(from.as_nanos()).unwrap()
        }

        /// What a caller gets with this much time: how many elements, whether that is all, and how long
        /// it took.
        fn read(&self, blank: &Blank<&'static str>, time: Duration) -> (usize, bool, Duration) {
            let from = self.clock.mono();
            let read = whole(self, blank, &Patience::until(&self.clock, time)).unwrap();
            (read.found.len(), !read.is_cut, between(from, self.clock.mono()))
        }
    }

    impl Paged<&'static str> for Made {
        fn look(&self) -> Result<Read<&'static str>, Silence> {
            self.looks.set(self.looks.get() + 1);
            let found = |element| {
                let (parent, holder, said) = (None, Holder::Other, Said::default());
                Found { element, parent, holder, said }
            };
            let mut read = Read {
                found: vec![found("window")],
                is_cut: false,
                is_silent: false,
                hollow: Vec::new(),
            };
            let is_clear = self.does == Does::Clears && self.looks.get() > 1;
            for (part, lacks, from) in self.parts.iter().filter(|_| !is_clear) {
                read.found.push(found(part));
                if self.has(*from) && self.does != Does::Wavers {
                    read.found.push(found("in it"));
                } else {
                    read.hollow.push((*part, *lacks));
                }
            }
            if let Does::Stops(look, most) = self.does
                && look == self.looks.get()
            {
                if most == 0 {
                    return Err(Silence::Late);
                }
                read.found.truncate(most);
                (read.is_cut, read.is_silent) = (true, true);
            }
            Ok(read)
        }

        fn holds(&self, part: &&'static str, _: &Patience<'_>) -> Result<Option<bool>, Silence> {
            let (_, _, from) = self.parts.iter().find(|(name, ..)| name == part).unwrap();
            match self.does {
                Does::Clears => Ok(None),
                Does::Hangs => Err(Silence::Late),
                Does::Wavers => Ok(Some(true)),
                Does::Answers | Does::Stops(..) => Ok(Some(self.has(*from))),
            }
        }

        fn rest(&self, patience: &Patience<'_>) -> bool {
            self.clock.advance(ms(20));
            !patience.is_over()
        }
    }

    #[test]
    fn a_page_that_comes_late_is_there_at_the_first_look() {
        let made = Made::new(&[("page", Lacks::Page, 2_200)]);
        assert_eq!(made.read(&Blank::new(), LONG), (3, true, ms(2_200)));
        assert_eq!(made.looks.get(), 2);
        let made = Made::new(&[("page", Lacks::Page, 0)]);
        assert_eq!(made.read(&Blank::new(), LONG), (3, true, ms(0)));
        assert_eq!(made.looks.get(), 1);
    }

    #[test]
    fn nobody_waits_twice_for_a_page_that_does_not_come() {
        let made = Made::new(&[("page", Lacks::Page, 1_000_000)]);
        let blank = Blank::new();
        assert_eq!(made.read(&blank, LONG), (2, false, ms(2_500)));
        assert_eq!(made.read(&blank, LONG), (2, false, ms(0)));
        assert_eq!(made.read(&Blank::new(), LONG), (2, false, ms(2_500)));
        made.clock.advance(PAUSE);
        assert_eq!(made.read(&blank, LONG), (2, false, ms(2_500)));
        assert_eq!(made.looks.get(), 4);
    }

    /// A caller with little time does not take the page's own time from the next one.
    #[test]
    fn a_page_has_its_time_whoever_waits_for_it() {
        let made = Made::new(&[("page", Lacks::Page, 1_800)]);
        let blank = Blank::new();
        let short = ms(1_000);
        assert_eq!(made.read(&blank, short), (2, false, ms(500)));
        assert_eq!(made.read(&blank, short), (2, false, ms(500)));
        assert_eq!(made.read(&blank, LONG), (3, true, ms(800)));
    }

    #[test]
    fn a_window_with_several_pages_is_read_once_more_when_all_are_there() {
        let pages = [("one", 0), ("two", 300), ("three", 900), ("four", 5_000)];
        let made = Made::new(&pages.map(|(page, from)| (page, Lacks::Page, from)));
        let blank = Blank::new();
        assert_eq!(made.read(&blank, LONG), (8, false, ms(2_500)));
        assert_eq!(made.looks.get(), 2);
        made.clock.advance(ms(2_500));
        assert_eq!(made.read(&blank, LONG), (9, true, ms(0)));
    }

    /// Only a page that `WebKit` keeps back is something that nobody has read.
    #[test]
    fn a_page_without_anything_in_it_is_blank() {
        let made = Made::new(&[("page", Lacks::Content, 1_000_000)]);
        assert_eq!(made.read(&Blank::new(), LONG), (2, true, ms(500)));
        let made = Made::new(&[("page", Lacks::Content, 300)]);
        assert_eq!(made.read(&Blank::new(), LONG), (3, true, ms(300)));
    }

    /// The next page comes into the same part of the window.
    #[test]
    fn a_part_that_is_empty_again_has_its_whole_time_again() {
        let mut made = Made::new(&[("page", Lacks::Page, 300)]);
        let blank = Blank::new();
        assert_eq!(made.read(&blank, LONG), (3, true, ms(300)));
        assert_eq!(made.read(&blank, LONG), (3, true, ms(0)));
        made.clock.advance(ms(4_700));
        made.parts[0].2 = ms(7_000);
        assert_eq!(made.read(&blank, LONG), (3, true, ms(2_000)));
    }

    #[test]
    fn an_app_that_falls_silent_leaves_what_it_has_said() {
        let read = |does| {
            let mut made = Made::new(&[("page", Lacks::Page, 200), ("other", Lacks::Page, 0)]);
            made.does = does;
            made.read(&Blank::new(), LONG)
        };
        assert_eq!(read(Does::Answers), (5, true, ms(200)));
        for (look, most, found, time) in
            [(1, 3, 3, 0), (2, 0, 4, 200), (2, 2, 4, 200), (2, 5, 5, 200)]
        {
            let came = read(Does::Stops(look, most));
            assert_eq!(came, (found, false, ms(time)), "look {look} stops after {most}");
        }
        assert_eq!(read(Does::Hangs), (4, false, ms(0)), "nobody asks for the page a second time");
        let mut made = Made::new(&[]);
        made.does = Does::Stops(1, 0);
        let patience = Patience::until(&made.clock, LONG);
        assert_eq!(whole(&made, &Blank::new(), &patience), Err(Silence::Late));
    }

    #[test]
    fn a_window_that_has_lost_a_part_is_read_again_at_once() {
        let mut made = Made::new(&[("page", Lacks::Page, 1_000_000)]);
        made.does = Does::Clears;
        assert_eq!(made.read(&Blank::new(), LONG), (1, true, ms(0)));
    }

    #[test]
    fn a_window_that_changes_all_the_time_is_read_a_few_times() {
        let mut made = Made::new(&[("page", Lacks::Page, 0)]);
        made.does = Does::Wavers;
        assert_eq!(made.read(&Blank::new(), LONG), (2, false, ms(0)));
        assert_eq!(made.looks.get(), LOOKS);
    }

    #[test]
    fn a_large_part_without_anything_in_it_may_be_there_for_a_page() {
        let asked = Cell::new(false);
        let lacks = |role: &str, (w, h): (f64, f64), holds: &[u8], is_view: bool| {
            let frame = Frame { w, h, ..Frame::default() };
            let said =
                Said { role: role.to_owned(), frame, holds: holds.to_vec(), ..Said::default() };
            asked.set(false);
            let lacks = Lacks::of(&said, || {
                asked.set(true);
                Ok(is_view)
            });
            (lacks.unwrap(), asked.get())
        };
        let large = (700.0, 500.0);
        assert_eq!(lacks("AXGroup", large, &[], true), (Some(Lacks::Page), true));
        assert_eq!(lacks("AXGroup", large, &[], false), (None, true));
        assert_eq!(lacks("AXWebArea", (100.0, 100.0), &[], false), (Some(Lacks::Content), false));
        for (role, size, holds) in [
            ("AXGroup", (700.0, 99.0), &[][..]),
            ("AXGroup", (99.0, 500.0), &[]),
            ("AXWebArea", (700.0, 99.0), &[]),
            ("AXGroup", large, &[1]),
            ("AXWebArea", large, &[1]),
            ("AXImage", large, &[]),
        ] {
            assert_eq!(lacks(role, size, holds, true), (None, false), "{role} {size:?}");
        }
    }
}
