//! The numbers of the elements that were read, by which others name them.
//!
//! macOS gives an element no number, and says only whether two are the same. The same one has to keep
//! its own, because a second look at a window goes by them: an element with another number counts as
//! one that its app has built anew.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

use crate::roles::Holder;

/// The most elements that are kept: ten reads of a window that holds as many as one read takes. Those
/// that were read last stay.
const MOST: usize = 20_000;

/// The elements that were read, each with its number.
#[derive(Debug)]
pub(crate) struct Kept<E> {
    known: BTreeMap<i32, Known<E>>,
    numbers: HashMap<E, i32>,
    /// The numbers, the one that was read longest ago first.
    order: BTreeMap<u64, i32>,
    last: i32,
    count: u64,
}

#[derive(Debug)]
struct Known<E> {
    element: E,
    /// What it was in when it was read last.
    holder: Holder,
    /// Where it stands in the order.
    at: u64,
}

impl<E: Clone + Eq + Hash> Kept<E> {
    pub(crate) fn new() -> Self {
        Self {
            known: BTreeMap::new(),
            numbers: HashMap::new(),
            order: BTreeMap::new(),
            last: 0,
            count: 0,
        }
    }

    /// The number of an element that was just read, in what holds it.
    pub(crate) fn number(&mut self, element: &E, holder: Holder) -> i32 {
        self.count += 1;
        let at = self.count;
        let number = match self.numbers.get(element) {
            Some(number) => *number,
            None => self.free(),
        };
        let known = Known { element: element.clone(), holder, at };
        if let Some(before) = self.known.insert(number, known) {
            self.order.remove(&before.at);
        } else {
            self.numbers.insert(element.clone(), number);
        }
        self.order.insert(at, number);
        while self.known.len() > MOST {
            let Some((_, oldest)) = self.order.pop_first() else { break };
            if let Some(gone) = self.known.remove(&oldest) {
                self.numbers.remove(&gone.element);
            }
        }
        number
    }

    /// Whether nobody has read an element or asked this of it before.
    pub(crate) fn is_new(&mut self, element: &E) -> bool {
        let is_new = !self.numbers.contains_key(element);
        if is_new {
            self.number(element, Holder::Other);
        }
        is_new
    }

    /// The element with this number, and what it was in.
    pub(crate) fn get(&self, number: i32) -> Option<(E, Holder)> {
        self.known.get(&number).map(|known| (known.element.clone(), known.holder))
    }

    /// A number that no element has, and none had for as long as numbers last.
    fn free(&mut self) -> i32 {
        loop {
            self.last = self.last.checked_add(1).unwrap_or(1);
            if !self.known.contains_key(&self.last) {
                return self.last;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kept, MOST};
    use crate::roles::Holder::{List, Other};

    #[test]
    fn an_element_keeps_its_number() {
        let mut kept = Kept::new();
        let [first, second] = [kept.number(&"ok", Other), kept.number(&"cancel", Other)];
        assert_ne!(first, second);
        assert_eq!([kept.number(&"cancel", Other), kept.number(&"ok", List)], [second, first]);
        assert_eq!(
            [kept.get(first), kept.get(second)],
            [Some(("ok", List)), Some(("cancel", Other))]
        );
        assert_eq!(kept.get(first + second), None);
    }

    #[test]
    fn an_element_is_new_once() {
        let mut kept = Kept::new();
        let ok = kept.number(&"ok", List);
        assert_eq!(["ok", "cancel", "cancel"].map(|name| kept.is_new(&name)), [false, true, false]);
        assert_eq!(kept.get(ok), Some(("ok", List)));
    }

    #[test]
    fn the_element_that_was_read_longest_ago_goes_first() {
        let mut kept = Kept::new();
        let numbers: Vec<i32> = (0..MOST).map(|element| kept.number(&element, Other)).collect();
        assert_eq!(kept.number(&0, Other), numbers[0]);
        assert!(!numbers.contains(&kept.number(&MOST, Other)));
        let has = |number: i32| kept.get(number).is_some();
        assert!(has(numbers[0]) && !has(numbers[1]) && has(numbers[2]));
        // One that comes back is new to those that knew it.
        assert!(!numbers.contains(&kept.number(&1, Other)));
        let sizes = (kept.known.len(), kept.numbers.len(), kept.order.len());
        assert_eq!(sizes, (MOST, MOST, MOST));
    }

    /// Numbers start again after the last one, and pass over those that still stand for an element.
    #[test]
    fn a_number_never_stands_for_two_elements() {
        let mut kept = Kept::new();
        assert_eq!([kept.number(&'a', Other), kept.number(&'b', Other)], [1, 2]);
        kept.last = i32::MAX - 1;
        assert_eq!([kept.number(&'c', Other), kept.number(&'d', Other)], [i32::MAX, 3]);
    }
}
