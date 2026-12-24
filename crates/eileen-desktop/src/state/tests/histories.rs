//! Random histories: a desktop that the cache is compared with, and changes that make no sense as a
//! whole.

use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, PresentationState, Rect, WindowInfo, WindowRef,
};
use eileen_contracts::ids::{Untrusted, WallTime};
use proptest::prelude::*;

use super::super::{Field, MAX_REFERENCES, ReadStart, StateCache};
use super::{at, element, full_read, monitor, reference, window};

/// A desktop, for the cache to be compared with. Its windows with an odd handle are browsers: one
/// that comes to the front takes the focus and reports nothing of it.
#[derive(Debug, Clone, Default)]
struct Desktop {
    /// Front to back.
    windows: Vec<WindowInfo>,
    foreground: Option<WindowRef>,
    focus: Option<ElementInfo>,
}

/// What happens to the desktop, or to a read of one of its fields.
#[derive(Debug, Clone, Copy)]
enum Act {
    /// The window comes to the front, opened when it is not there.
    Raise(i64),
    Rename(i64, char),
    Close(i64),
    Focus(char),
    Lose(Field),
    /// A read begins, the platform looks, and the cache is handed what it saw. The number picks
    /// one of the reads under way.
    Begin(Field),
    Look(usize),
    End(usize),
}

impl Desktop {
    fn take_front(&mut self, front: Option<WindowRef>) {
        self.foreground = front;
        for (index, window) in self.windows.iter_mut().enumerate() {
            window.z_order = u32::try_from(index).unwrap();
            window.is_foreground = front == Some(at(window.hwnd));
        }
    }

    /// Lets one thing happen; the changes the hooks report, in no order that can be relied on.
    fn act(&mut self, act: Act, first: usize) -> Vec<DesktopChange> {
        let held = |hwnd| self.windows.iter().position(|w| w.hwnd == hwnd);
        let mut changes = match act {
            Act::Raise(hwnd) if self.foreground != Some(at(hwnd)) => {
                let index = held(hwnd);
                let raised =
                    index.map_or_else(|| window(hwnd, 0, "new"), |i| self.windows.remove(i));
                self.windows.insert(0, raised);
                self.take_front(Some(at(hwnd)));
                let browser = hwnd % 2 == 1;
                self.focus = browser.then(|| element(hwnd, "page"));
                let raised = self.windows[0].clone();
                let raised = if index.is_some() {
                    DesktopChange::WindowChanged(raised)
                } else {
                    DesktopChange::WindowOpened(raised)
                };
                let mut changes = vec![raised, DesktopChange::Foreground(self.foreground)];
                changes.extend((!browser).then_some(DesktopChange::Focus(None)));
                changes
            }
            Act::Rename(hwnd, title) => {
                let Some(index) = held(hwnd) else { return Vec::new() };
                self.windows[index].title = Untrusted::new(title.to_string());
                vec![DesktopChange::WindowChanged(self.windows[index].clone())]
            }
            Act::Close(hwnd) => {
                let Some(index) = held(hwnd) else { return Vec::new() };
                self.windows.remove(index);
                let mut changes = vec![DesktopChange::WindowClosed { hwnd }];
                if self.foreground == Some(at(hwnd)) {
                    self.foreground = None;
                    self.focus = None;
                    changes.extend([DesktopChange::Foreground(None), DesktopChange::Focus(None)]);
                }
                self.take_front(self.foreground);
                changes
            }
            Act::Focus(name) => {
                let Some(front) = self.foreground.filter(|front| front.hwnd % 2 == 0) else {
                    return Vec::new();
                };
                self.focus = Some(element(front.hwnd, &name.to_string()));
                vec![DesktopChange::Focus(self.focus.clone())]
            }
            Act::Raise(_) | Act::Lose(_) | Act::Begin(_) | Act::Look(_) | Act::End(_) => Vec::new(),
        };
        let first = first % changes.len().max(1);
        changes.rotate_left(first);
        changes
    }

    /// Whether the cache shows this desktop in every field it vouches for.
    fn agrees_with(&self, cache: &StateCache) -> Result<(), TestCaseError> {
        if cache.is_known(Field::Foreground) {
            prop_assert_eq!(cache.foreground(), self.foreground);
        }
        if cache.is_known(Field::FocusedElement) {
            prop_assert_eq!(cache.snapshot(WallTime(0)).focused_element, self.focus.clone());
        }
        if cache.is_known(Field::Windows) {
            let plain = |windows: &[WindowInfo]| -> Vec<_> {
                windows.iter().map(|w| (w.hwnd, w.z_order, w.title.clone())).collect()
            };
            prop_assert_eq!(plain(cache.windows()), plain(&self.windows));
        }
        Ok(())
    }

    /// Hands the cache what a read of a field saw here.
    fn answer(self, start: ReadStart, field: Field, cache: &mut StateCache) -> bool {
        match field {
            Field::Windows => cache.set_windows(start, self.windows),
            Field::Foreground => cache.read(start, DesktopChange::Foreground(self.foreground)),
            Field::FocusedElement => cache.read(start, DesktopChange::Focus(self.focus)),
            Field::Monitors
            | Field::Selection
            | Field::Caret
            | Field::Presentation
            | Field::MicInUseElsewhere => false,
        }
    }
}

const READ: [Field; 3] = [Field::Windows, Field::Foreground, Field::FocusedElement];

fn act() -> impl Strategy<Value = Act> {
    let field = || proptest::sample::select(READ.to_vec());
    let letter = || proptest::char::range('a', 'c');
    prop_oneof![
        3 => (1_i64..6).prop_map(Act::Raise),
        3 => ((1_i64..6), letter()).prop_map(|(hwnd, title)| Act::Rename(hwnd, title)),
        1 => (1_i64..6).prop_map(Act::Close),
        2 => letter().prop_map(Act::Focus),
        1 => field().prop_map(Act::Lose),
        3 => field().prop_map(Act::Begin),
        3 => (0_usize..3).prop_map(Act::Look),
        3 => (0_usize..3).prop_map(Act::End),
    ]
}

/// Plays a history on a desktop and its cache, where the hooks miss the acts that are not heard.
fn play(
    acts: Vec<(Act, usize, bool)>,
    always: bool,
) -> Result<(Desktop, StateCache), TestCaseError> {
    let mut desktop = Desktop::default();
    let mut cache = StateCache::new();
    let mut reads: Vec<(ReadStart, Field, Option<Desktop>)> = Vec::new();
    for (act, first, heard) in acts {
        for change in desktop.act(act, first) {
            if heard {
                cache.apply(change);
            }
        }
        match act {
            Act::Lose(field) => {
                cache.lose(field);
            }
            Act::Begin(field) => reads.push((cache.begin_read(field), field, None)),
            Act::Look(index) => {
                if let Some((_, _, seen)) = reads.get_mut(index) {
                    *seen = Some(desktop.clone());
                }
            }
            Act::End(index) => {
                if reads.get(index).is_some_and(|(_, _, seen)| seen.is_some())
                    && let (start, field, Some(seen)) = reads.remove(index)
                {
                    seen.answer(start, field, &mut cache);
                }
            }
            Act::Raise(_) | Act::Rename(..) | Act::Close(_) | Act::Focus(_) => {}
        }
        if always {
            desktop.agrees_with(&cache)?;
        }
    }
    Ok((desktop, cache))
}

/// One step of a history that makes no sense as a whole: a change, a full read of the windows, or
/// a lost field.
#[derive(Debug, Clone)]
enum Step {
    Change(DesktopChange),
    Read(Vec<WindowInfo>),
    Lose(Field),
}

fn any_window() -> impl Strategy<Value = WindowInfo> {
    (1_i64..8, 0_u32..10, 100_u32..102, "[a-c]", any::<bool>()).prop_map(
        |(hwnd, z_order, pid, title, is_foreground)| WindowInfo {
            pid,
            is_foreground,
            ..window(hwnd, z_order, &title)
        },
    )
}

fn step() -> impl Strategy<Value = Step> {
    let place = || (1_i64..8, 100_u32..102).prop_map(|(hwnd, pid)| WindowRef { hwnd, pid });
    let change = prop_oneof![
        any_window().prop_map(DesktopChange::WindowOpened),
        any_window().prop_map(DesktopChange::WindowChanged),
        (1_i64..8).prop_map(|hwnd| DesktopChange::WindowClosed { hwnd }),
        proptest::option::of(place()).prop_map(DesktopChange::Foreground),
        proptest::option::of((place(), "[a-b]")).prop_map(|focus| {
            let focus = focus.map(|(window, name)| ElementInfo { window, ..element(0, &name) });
            DesktopChange::Focus(focus)
        }),
        proptest::option::of(0_i32..3).prop_map(|caret| {
            DesktopChange::Caret(caret.map(|x| Rect { x, y: 0, w: 1, h: 16 }))
        }),
        Just(DesktopChange::Selection(None)),
        Just(DesktopChange::Monitors(vec![monitor()])),
        proptest::sample::select(vec![PresentationState::Normal, PresentationState::Busy])
            .prop_map(DesktopChange::Presentation),
        any::<bool>().prop_map(DesktopChange::MicInUseElsewhere),
        (0_i64..12).prop_map(|n| DesktopChange::Reference(reference(n % 10))),
    ];
    prop_oneof![
        8 => change.prop_map(Step::Change),
        2 => proptest::collection::vec(any_window(), 0..6).prop_map(Step::Read),
        1 => proptest::sample::select(Field::ALL.to_vec()).prop_map(Step::Lose),
    ]
}

proptest! {
    #[test]
    fn what_the_cache_vouches_for_is_what_the_desktop_shows(
        acts in proptest::collection::vec((act(), 0_usize..3, Just(true)), 0..64),
    ) {
        play(acts, true)?;
    }

    #[test]
    fn one_read_of_each_field_makes_good_whatever_the_hooks_missed(
        acts in proptest::collection::vec((act(), 0_usize..3, any::<bool>()), 0..48),
    ) {
        let (desktop, mut cache) = play(acts, false)?;
        for field in READ {
            let start = cache.begin_read(field);
            desktop.clone().answer(start, field, &mut cache);
        }
        prop_assert!(READ.iter().all(|field| cache.is_known(*field)));
        desktop.agrees_with(&cache)?;
    }

    #[test]
    fn any_history_keeps_the_invariants(
        steps in proptest::collection::vec(step(), 0..48),
    ) {
        let mut cache = StateCache::new();
        for step in steps {
            match step {
                Step::Change(change) => {
                    let before = cache.snapshot(WallTime(0));
                    let changed = cache.apply(change);
                    let same = cache.snapshot(WallTime(0)) == before;
                    prop_assert_eq!(changed, !same, "apply reports a change exactly");
                }
                Step::Read(windows) => full_read(&mut cache, windows),
                Step::Lose(field) => {
                    let was_known = cache.is_known(field);
                    prop_assert_eq!(cache.lose(field), was_known);
                }
            }
            let state = cache.snapshot(WallTime(0));
            for (index, window) in state.windows.iter().enumerate() {
                prop_assert_eq!(usize::try_from(window.z_order).unwrap(), index, "no gaps");
                let this = WindowRef { hwnd: window.hwnd, pid: window.pid };
                let front = cache.foreground() == Some(this);
                prop_assert_eq!(window.is_foreground, front, "the vouched foreground alone");
                let twins = state.windows.iter().filter(|w| w.hwnd == window.hwnd).count();
                prop_assert_eq!(twins, 1, "one entry a handle");
            }
            let known = |field, window: Option<WindowRef>| window.filter(|_| cache.is_known(field));
            let front = known(Field::Foreground, state.foreground);
            let focus = state.focused_element.as_ref().map(|element| element.window);
            let focus = known(Field::FocusedElement, focus);
            if cache.is_known(Field::Windows) {
                let holds = |r: WindowRef| {
                    state.windows.iter().any(|w| w.hwnd == r.hwnd && w.pid == r.pid)
                };
                prop_assert!(front.is_none_or(holds) && focus.is_none_or(holds), "both listed");
            }
            if cache.is_known(Field::Foreground) && focus.is_some() {
                prop_assert_eq!(front, focus, "the focus is in the foreground window");
            }
            prop_assert!(state.recent_references.len() <= MAX_REFERENCES);
            for (n, reference) in state.recent_references.iter().enumerate() {
                let mut later = state.recent_references.iter().skip(n + 1);
                prop_assert!(!later.any(|r| r.label == reference.label), "one entry a thing");
            }
        }
    }
}
