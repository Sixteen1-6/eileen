//! The numbers of the elements that were read, by which others name them.
//!
//! macOS gives an element no number, and says only whether two are the same. The same one has to keep
//! its own, because a second look at a window goes by them: an element with another number counts as
//! one that its app has built anew.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher as _};

use eileen_contracts::desktop::ElementInfo;
use eileen_contracts::ids::Untrusted;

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

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Known<E> {
    pub(crate) element: E,
    /// What it was in when it was read last.
    pub(crate) holder: Holder,
    /// What it was called then ([`called`]).
    pub(crate) called: u64,
    /// Where it stands in the order.
    at: u64,
}

/// The type, the name and the id of an element in short. An app can give an element to something else,
/// and that has others.
pub(crate) fn called(info: &ElementInfo) -> u64 {
    let id = info.automation_id.as_ref().map(Untrusted::get);
    let mut short = DefaultHasher::new();
    (&info.control_type, info.name.get(), id).hash(&mut short);
    short.finish()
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

    /// The number of an element that was just read, with what holds it and what it is called.
    pub(crate) fn number(&mut self, element: &E, holder: Holder, called: u64) -> i32 {
        self.count += 1;
        let at = self.count;
        let number = match self.numbers.get(element) {
            Some(number) => *number,
            None => self.free(),
        };
        let known = Known { element: element.clone(), holder, called, at };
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

    /// The element with this number, as it was read last.
    pub(crate) fn get(&self, number: i32) -> Option<Known<E>> {
        self.known.get(&number).cloned()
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
    use eileen_contracts::desktop::{ElementInfo, Rect, WindowRef};
    use eileen_contracts::ids::Untrusted;

    use super::{Kept, MOST, called};
    use crate::roles::Holder::{List, Other};

    #[test]
    fn an_element_keeps_its_number() {
        let mut kept = Kept::new();
        let [first, second] = [kept.number(&"ok", Other, 7), kept.number(&"cancel", Other, 8)];
        assert_ne!(first, second);
        assert_eq!(
            [kept.number(&"cancel", Other, 8), kept.number(&"ok", List, 9)],
            [second, first]
        );
        let now = [first, second, first + second].map(|number| {
            kept.get(number).map(|known| (known.element, known.holder, known.called))
        });
        assert_eq!(now, [Some(("ok", List, 9)), Some(("cancel", Other, 8)), None]);
    }

    #[test]
    fn an_element_is_called_by_its_type_its_name_and_its_id() {
        let info = |control_type: &str, name: &str, id: Option<&str>, x: i32| {
            called(&ElementInfo {
                control_type: control_type.to_owned(),
                name: Untrusted::new(name.to_owned()),
                automation_id: id.map(|id| Untrusted::new(id.to_owned())),
                rect: Rect { x, y: 0, w: 9, h: 9 },
                patterns: Vec::new(),
                is_password: false,
                window: WindowRef { hwnd: 1, pid: 2 },
            })
        };
        let save = info("Button", "Save", None, 5);
        assert_eq!(info("Button", "Save", None, 6), save, "it can move");
        for other in [
            info("CheckBox", "Save", None, 5),
            info("Button", "Send", None, 5),
            info("Button", "Save", Some("save"), 5),
        ] {
            assert_ne!(other, save);
        }
    }

    #[test]
    fn the_element_that_was_read_longest_ago_goes_first() {
        let mut kept = Kept::new();
        let numbers: Vec<i32> = (0..MOST).map(|element| kept.number(&element, Other, 0)).collect();
        assert_eq!(kept.number(&0, Other, 0), numbers[0]);
        assert!(!numbers.contains(&kept.number(&MOST, Other, 0)));
        let has = |number: i32| kept.get(number).is_some();
        assert!(has(numbers[0]) && !has(numbers[1]) && has(numbers[2]));
        // One that comes back is new to those that knew it.
        assert!(!numbers.contains(&kept.number(&1, Other, 0)));
        let sizes = (kept.known.len(), kept.numbers.len(), kept.order.len());
        assert_eq!(sizes, (MOST, MOST, MOST));
    }

    /// Numbers start again after the last one, and pass over those that still stand for an element.
    #[test]
    fn a_number_never_stands_for_two_elements() {
        let mut kept = Kept::new();
        assert_eq!([kept.number(&'a', Other, 0), kept.number(&'b', Other, 0)], [1, 2]);
        kept.last = i32::MAX - 1;
        assert_eq!([kept.number(&'c', Other, 0), kept.number(&'d', Other, 0)], [i32::MAX, 3]);
    }
}
