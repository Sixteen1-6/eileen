//! The numbers of the elements that were read, by which others name them.
//!
//! macOS gives an element no number, and says only whether two are the same. The same one has to keep
//! its own, because a second look at a window goes by them: an element with another number counts as
//! one that its app has built anew.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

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

    /// The number of an element that was just read.
    pub(crate) fn number(&mut self, element: &E) -> i32 {
        self.count += 1;
        let at = self.count;
        let number = match self.numbers.get(element) {
            Some(number) => *number,
            None => self.free(),
        };
        let known = Known { element: element.clone(), at };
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

    #[test]
    fn an_element_keeps_its_number() {
        let mut kept = Kept::new();
        let [first, second] = [kept.number(&"ok"), kept.number(&"cancel")];
        assert_ne!(first, second);
        assert_eq!([kept.number(&"cancel"), kept.number(&"ok")], [second, first]);
    }

    #[test]
    fn the_element_that_was_read_longest_ago_goes_first() {
        let mut kept = Kept::new();
        let numbers: Vec<i32> = (0..MOST).map(|element| kept.number(&element)).collect();
        assert_eq!(kept.number(&0), numbers[0]);
        assert!(!numbers.contains(&kept.number(&MOST)));
        let has = |number: i32| kept.known.contains_key(&number);
        assert!(has(numbers[0]) && !has(numbers[1]) && has(numbers[2]));
        // One that comes back is new to those that knew it.
        assert!(!numbers.contains(&kept.number(&1)));
        let sizes = (kept.known.len(), kept.numbers.len(), kept.order.len());
        assert_eq!(sizes, (MOST, MOST, MOST));
    }

    /// Numbers start again after the last one, and pass over those that still stand for an element.
    #[test]
    fn a_number_never_stands_for_two_elements() {
        let mut kept = Kept::new();
        assert_eq!([kept.number(&'a'), kept.number(&'b')], [1, 2]);
        kept.last = i32::MAX - 1;
        assert_eq!([kept.number(&'c'), kept.number(&'d')], [i32::MAX, 3]);
    }
}
