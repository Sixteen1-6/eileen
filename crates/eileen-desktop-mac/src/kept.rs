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

/// The most fields of a window that are told of.
const MOST_FIELDS: usize = 256;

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
    /// The window that it is a field of, if it is one.
    field_of: Option<i64>,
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

    /// The number of an element that was just read, with what holds it and what it said.
    pub(crate) fn number(&mut self, element: &E, holder: Holder, info: &ElementInfo) -> i32 {
        self.count += 1;
        let at = self.count;
        let number = match self.numbers.get(element) {
            Some(number) => *number,
            None => self.free(),
        };
        let is_field = matches!(info.control_type.as_str(), "Edit" | "ComboBox");
        let field_of = is_field.then_some(info.window.hwnd);
        let known = Known { element: element.clone(), holder, called: called(info), field_of, at };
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

    /// The fields of a window in which the user can have the cursor, the one that was read last first.
    pub(crate) fn fields(&self, window: i64) -> Vec<E> {
        let newest = self.order.values().rev().filter_map(|number| self.known.get(number));
        let fields = newest.filter(|known| known.field_of == Some(window)).take(MOST_FIELDS);
        fields.map(|known| known.element.clone()).collect()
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

    use super::{Kept, MOST, MOST_FIELDS, called};
    use crate::roles::Holder::{List, Other};

    fn info(control_type: &str, name: &str) -> ElementInfo {
        ElementInfo {
            control_type: control_type.to_owned(),
            name: Untrusted::new(name.to_owned()),
            automation_id: None,
            rect: Rect { x: 5, y: 0, w: 9, h: 9 },
            patterns: Vec::new(),
            is_password: false,
            window: WindowRef { hwnd: 1, pid: 2 },
        }
    }

    #[test]
    fn an_element_keeps_its_number() {
        let mut kept = Kept::new();
        let [save, send] = [info("Button", "Save"), info("Button", "Send")];
        let [first, second] =
            [kept.number(&"ok", Other, &save), kept.number(&"cancel", Other, &save)];
        assert_ne!(first, second);
        assert_eq!(
            [kept.number(&"cancel", Other, &save), kept.number(&"ok", List, &send)],
            [second, first]
        );
        let now = [first, second, first + second].map(|number| {
            kept.get(number).map(|known| (known.element, known.holder, known.called))
        });
        let [save, send] = [called(&save), called(&send)];
        assert_eq!(now, [Some(("ok", List, send)), Some(("cancel", Other, save)), None]);
    }

    #[test]
    fn an_element_is_called_by_its_type_its_name_and_its_id() {
        let save = called(&info("Button", "Save"));
        let moved = Rect { x: 6, y: 0, w: 9, h: 9 };
        assert_eq!(called(&ElementInfo { rect: moved, ..info("Button", "Save") }), save);
        let id = Some(Untrusted::new("save".to_owned()));
        for other in [
            info("CheckBox", "Save"),
            info("Button", "Send"),
            ElementInfo { automation_id: id, ..info("Button", "Save") },
        ] {
            assert_ne!(called(&other), save);
        }
    }

    /// The user can have the cursor in one of them.
    #[test]
    fn the_fields_of_a_window_are_known() {
        let mut kept = Kept::new();
        let at = |control_type: &str, hwnd: i64| {
            let window = WindowRef { hwnd, pid: 2 };
            ElementInfo { window, ..info(control_type, "Town") }
        };
        for (element, control_type, hwnd) in
            [(0, "Edit", 1), (1, "Button", 1), (2, "ComboBox", 1), (3, "Edit", 2)]
        {
            kept.number(&element, Other, &at(control_type, hwnd));
        }
        assert_eq!([kept.fields(1), kept.fields(2), kept.fields(3)], [vec![2, 0], vec![3], vec![]]);
        kept.number(&0, Other, &at("Edit", 1));
        assert_eq!(kept.fields(1), [0, 2], "the one that was read last comes first");
        // Its app has given it to something else.
        kept.number(&0, Other, &at("Button", 1));
        assert_eq!(kept.fields(1), [2]);
        for field in 0..MOST_FIELDS {
            kept.number(&field, Other, &at("Edit", 4));
        }
        kept.number(&MOST_FIELDS, Other, &at("Edit", 4));
        let fields = kept.fields(4);
        assert_eq!((fields.len(), fields.first()), (MOST_FIELDS, Some(&MOST_FIELDS)));
    }

    #[test]
    fn the_element_that_was_read_longest_ago_goes_first() {
        let (mut kept, any) = (Kept::new(), info("Button", "Save"));
        let numbers: Vec<i32> =
            (0..MOST).map(|element| kept.number(&element, Other, &any)).collect();
        assert_eq!(kept.number(&0, Other, &any), numbers[0]);
        assert!(!numbers.contains(&kept.number(&MOST, Other, &any)));
        let has = |number: i32| kept.get(number).is_some();
        assert!(has(numbers[0]) && !has(numbers[1]) && has(numbers[2]));
        // One that comes back is new to those that knew it.
        assert!(!numbers.contains(&kept.number(&1, Other, &any)));
        let sizes = (kept.known.len(), kept.numbers.len(), kept.order.len());
        assert_eq!(sizes, (MOST, MOST, MOST));
    }

    /// Numbers start again after the last one, and pass over those that still stand for an element.
    #[test]
    fn a_number_never_stands_for_two_elements() {
        let (mut kept, any) = (Kept::new(), info("Button", "Save"));
        assert_eq!([kept.number(&'a', Other, &any), kept.number(&'b', Other, &any)], [1, 2]);
        kept.last = i32::MAX - 1;
        assert_eq!([kept.number(&'c', Other, &any), kept.number(&'d', Other, &any)], [i32::MAX, 3]);
    }
}
