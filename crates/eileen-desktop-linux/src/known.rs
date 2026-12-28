//! The windows as listings found them. An app that stops answering keeps the windows it had, and a
//! window keeps its id for as long as it is there.

use std::collections::{HashMap, HashSet};

use eileen_contracts::desktop::{Rect, WindowInfo, WindowRef};
use eileen_contracts::ids::Untrusted;
use tokio::time::Instant;

use crate::atspi::{Accessible, ObjectRef, Role, State};
use crate::browsers;
use crate::process::Process;
use crate::toplevel::AppRead;

/// FNV-1a's 64-bit offset basis and prime.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// The largest id. A reader of JSON that keeps numbers as JavaScript does rounds larger ones.
const MAX_ID: i64 = (1 << 53) - 1;

/// What a listing found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listing {
    /// The windows, the one in front first and the rest in the registry's order.
    pub(crate) windows: Vec<WindowInfo>,
    /// Whether it is known which window is in front, if any.
    pub(crate) front_known: bool,
    /// The object of the window in front, the first of `windows`.
    pub(crate) front: Option<ObjectRef>,
}

/// The windows of each app, by its root, as the latest listing that could read them found them.
#[derive(Debug, Default)]
pub(crate) struct Known {
    apps: HashMap<ObjectRef, App>,
    ids: Ids,
}

#[derive(Debug)]
struct App {
    /// When the listing that found them began.
    asked: Instant,
    /// Its windows. None of them is kept as the one in front.
    windows: Vec<(ObjectRef, WindowInfo)>,
}

impl Known {
    /// Takes in what a listing that began at `asked` read, each process being what `process` says,
    /// and gives the windows. It is `None` when an app that no listing has read yet did not answer.
    ///
    /// - An app that did not answer is given as it was, with empty titles: a page can have changed
    ///   since. A window that was private stays so, and one that was not stays that, since no
    ///   window becomes a private one. Nobody knows then which window is in front.
    /// - GNOME Shell's stage is no window. While that has the keyboard, no window is in front.
    /// - The title bars that another program draws around X11 apps' windows are no windows either.
    ///   They look active whenever the window inside does, so they say nothing of what is in front,
    ///   and nothing is missed while that program is silent.
    /// - Of listings that ran at the same time, the one that began last is kept.
    pub(crate) fn take(
        &mut self,
        asked: Instant,
        apps: Vec<AppRead>,
        process: impl Fn(u32) -> Process,
    ) -> Option<Listing> {
        let listed: HashSet<_> = apps.iter().map(|app| app.root.clone()).collect();
        self.apps.retain(|root, app| listed.contains(root) || app.asked > asked);
        self.ids.keep(self.apps.values().flat_map(|app| app.windows.iter().map(|(at, _)| at)));
        let (mut windows, mut active) = (Vec::new(), None);
        let (mut shell_has_keyboard, mut all_answered, mut all_known) = (false, true, true);
        for AppRead { root, pid, windows: read } in apps {
            let process = pid.map(&process);
            if process.as_ref().is_some_and(Process::draws_title_bars) {
                continue;
            }
            let is_shell = process.as_ref().is_some_and(Process::is_shell);
            let (Some(pid), Some(process), Some(read)) = (pid, process, read) else {
                all_answered = false;
                match self.apps.get(&root) {
                    Some(app) => windows.extend(app.windows.iter().map(|(_, info)| untitled(info))),
                    None => all_known &= is_shell,
                }
                continue;
            };
            let is_active = |window: &Accessible| window.states.contains(State::ACTIVE);
            if is_shell {
                shell_has_keyboard |= read.iter().any(is_active);
                continue;
            }
            if let Some((first, window)) =
                read.iter().enumerate().find(|(_, window)| is_active(window))
            {
                active.get_or_insert_with(|| (windows.len() + first, window.object.clone()));
            }
            let read: Vec<_> = read
                .into_iter()
                .map(|window| {
                    let id = self.ids.of(&window.object, id_of(&window.object));
                    (window.object.clone(), info(window, id, pid, &process))
                })
                .collect();
            windows.extend(read.iter().map(|(_, info)| info.clone()));
            if self.apps.get(&root).is_none_or(|app| app.asked <= asked) {
                self.apps.insert(root, App { asked, windows: read });
            }
        }
        let front_known = shell_has_keyboard || all_answered;
        let front = active.filter(|_| all_answered && !shell_has_keyboard);
        if let Some(before) = front.as_ref().and_then(|(front, _)| windows.get_mut(..=*front)) {
            before.rotate_right(1);
        }
        for (window, z) in windows.iter_mut().zip(0..) {
            window.z_order = z;
            window.is_foreground = z == 0 && front.is_some();
        }
        let front = front.map(|(_, object)| object);
        all_known.then_some(Listing { windows, front_known, front })
    }

    /// Where the window `hwnd` is, if a listing found it. So it is none of GNOME Shell's stage and the
    /// title bars, which no listing keeps.
    pub(crate) fn place(&self, hwnd: i64) -> Option<Place> {
        self.apps.iter().find_map(|(app, App { windows, .. })| {
            let (object, info) = windows.iter().find(|(_, info)| info.hwnd == hwnd)?;
            let window = WindowRef { hwnd, pid: info.pid };
            Some(Place { app: app.clone(), object: object.clone(), window })
        })
    }
}

/// Where a window is on the accessibility bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// Its app's root.
    pub(crate) app: ObjectRef,
    /// Its object.
    pub(crate) object: ObjectRef,
    pub(crate) window: WindowRef,
}

/// A window as `Grounding` gives it, not in front.
fn info(window: Accessible, id: i64, pid: u32, process: &Process) -> WindowInfo {
    let title = window.name.get();
    WindowInfo {
        hwnd: id,
        pid,
        process: process.app().to_owned(),
        exe_version: None,
        class: class(window.role).to_owned(),
        monitor_ordinal: None,
        frame_rect: Rect::default(),
        z_order: 0,
        is_minimized: window.states.contains(State::ICONIFIED),
        is_cloaked: false,
        is_foreground: false,
        is_eileen: process.is_eileens(),
        is_private: process.is_unsure() || browsers::may_be_private(process.app(), title),
        url_host: None,
        title: window.name,
    }
}

/// A window of an app that does not answer.
fn untitled(window: &WindowInfo) -> WindowInfo {
    WindowInfo { title: Untrusted::new(String::new()), ..window.clone() }
}

/// What kind of window a role is, by at-spi2-core's own name for it.
const fn class(role: Role) -> &'static str {
    match role {
        Role::FRAME => "frame",
        Role::DIALOG => "dialog",
        Role::WINDOW => "window",
        _ => "unknown",
    }
}

/// The id that the window `object` wants: FNV-1a 64 over its bus name, a zero byte and its path, cut
/// to 53 bits. Every process finds the same one, for as long as the app keeps its
/// connection, and the bus gives no connection's name twice.
fn id_of(object: &ObjectRef) -> i64 {
    let bytes = object.bus.as_bytes().iter().chain(&[0]).chain(object.path.as_bytes());
    let hash =
        bytes.fold(FNV_OFFSET, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME));
    i64::try_from(hash & (u64::MAX >> 11)).unwrap_or(MAX_ID)
}

/// The ids of the windows that are there.
#[derive(Debug, Default)]
struct Ids(HashMap<ObjectRef, i64>);

impl Ids {
    /// The id of `window`: the one it has, else `wanted`, or the next one that no other window has.
    ///
    /// Of each pair of windows, one in 9 * 10^15 wants the same id. The one listed later then has the
    /// next, for as long as this process lists it. Another process, which can list only that one, may
    /// give it the id that both wanted.
    fn of(&mut self, window: &ObjectRef, wanted: i64) -> i64 {
        if let Some(id) = self.0.get(window) {
            return *id;
        }
        let mut id = wanted.max(1);
        while self.0.values().any(|taken| *taken == id) {
            id = if id == MAX_ID { 1 } else { id + 1 };
        }
        self.0.insert(window.clone(), id);
        id
    }

    /// Forgets the windows that are not among `there`.
    fn keep<'a>(&mut self, there: impl Iterator<Item = &'a ObjectRef>) {
        let there: HashSet<_> = there.collect();
        self.0.retain(|window, _| there.contains(window));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_contracts::ids::Untrusted;
    use tokio::time::Instant;
    use zbus::OwnedObjectPath;
    use zbus::names::OwnedUniqueName;

    use super::{Ids, Known, Listing, MAX_ID, id_of};
    use crate::atspi::{Accessible, Interfaces, ObjectRef, Role, StateSet};
    use crate::process::Process;
    use crate::toplevel::AppRead;

    fn object(bus: &str, path: &str) -> ObjectRef {
        let bus = OwnedUniqueName::try_from(bus).unwrap();
        ObjectRef { bus, path: OwnedObjectPath::try_from(path).unwrap() }
    }

    #[test]
    fn an_id_is_fnv_1a_of_its_bus_and_path_cut_to_53_bits() {
        // FNV-1a 64 of ":1.42\0/org/a11y/atspi/accessible/1" is 0xb5d4539254fb2dcb, computed apart
        // from this code, which also gives 0xaf63dc4c8601ec8c for "a".
        let window = object(":1.42", "/org/a11y/atspi/accessible/1");
        assert_eq!(id_of(&window), 0x0014_5392_54fb_2dcb);
    }

    #[test]
    fn two_windows_that_want_one_id_have_two_and_keep_them() {
        let [one, two, three] = ["/1", "/2", "/3"].map(|path| object(":1.1", path));
        let mut ids = Ids::default();
        assert_eq!([ids.of(&one, 5), ids.of(&two, 5), ids.of(&three, 6)], [5, 6, 7]);
        ids.keep([&two, &three].into_iter());
        assert_eq!([ids.of(&two, 5), ids.of(&three, 6)], [6, 7], "after the first has closed");
        assert_eq!(ids.of(&one, 5), 5, "free again");
        assert_eq!(ids.of(&object(":1.2", "/1"), 0), 1, "0 names no window");
        assert_eq!(ids.of(&object(":1.2", "/2"), MAX_ID), MAX_ID);
        assert_eq!(ids.of(&object(":1.2", "/3"), MAX_ID), 2, "the next after the last");
    }

    /// What one app said, whose windows have these titles; `None` for one that did not answer.
    fn app(titles: Option<&[&str]>) -> Vec<AppRead> {
        let window = |title: &&str| Accessible {
            object: object(":1.1", &format!("/{title}")),
            name: Untrusted::new((*title).to_owned()),
            role: Role::FRAME,
            states: StateSet::default(),
            interfaces: Interfaces::default(),
            child_count: 0,
        };
        let windows = titles.map(|titles| titles.iter().map(window).collect());
        vec![AppRead { root: object(":1.1", "/root"), pid: Some(1), windows }]
    }

    #[test]
    fn the_id_of_a_window_that_has_closed_is_forgotten() {
        let mut known = Known::default();
        for titles in [&["old", "new"][..], &["new"], &["new"]] {
            assert!(known.take(Instant::now(), app(Some(titles)), Process::of).is_some());
        }
        assert_eq!(known.ids.0.keys().collect::<Vec<_>>(), [&object(":1.1", "/new")]);
    }

    /// Two calls at the same time: the slower began first, and its app opened a window meanwhile.
    #[test]
    fn a_listing_that_ends_late_does_not_replace_a_newer_one() {
        let (early, late) = (Instant::now(), Instant::now() + Duration::from_millis(1));
        let mut known = Known::default();
        let count = |listing: Option<Listing>| listing.unwrap().windows.len();
        assert_eq!(count(known.take(late, app(Some(&["old", "new"])), Process::of)), 2);
        assert_eq!(count(known.take(early, app(Some(&["old"])), Process::of)), 1);
        assert_eq!(count(known.take(early, vec![], Process::of)), 0, "nor one without the app");
        let silent = known.take(late + Duration::from_millis(1), app(None), Process::of);
        assert_eq!(count(silent), 2, "both windows are still known");
    }
}
