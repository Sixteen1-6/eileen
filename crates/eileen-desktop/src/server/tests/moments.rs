//! That an answer is what the desktop showed at one moment, and never more than may be told, while
//! the user goes on working.

use eileen_contracts::desktop::DesktopState;
use eileen_contracts::ids::Personal;
use eileen_contracts::tools::desktop::StateOutput;
use eileen_stdx::clock::ManualClock;
use proptest::prelude::*;

use super::super::desk::{Desk, Look, ROUNDS};
use super::*;
use crate::guard::Guard;

/// The questions of a look at a window that holds still.
const LOOK: [&str; 8] =
    ["windows", "focus", "selection", "windows", "focus", "monitors", "presentation", "microphone"];

#[tokio::test(start_paused = true)]
async fn a_look_asks_no_more_than_it_has_to() {
    let desktop = Desktop::new();
    let (notes, chat) = (window(1, "a.exe", "Notes"), window(2, "Signal.exe", "Ann"));
    desktop.screen.show(&[notes.clone(), chat.clone()]);
    desktop.screen.focus(element(&notes, "Edit", "Body"), "milk");
    desktop.say("desktop_state", summary()).await;
    assert_eq!(desktop.screen.asked(), LOOK);
    desktop.say("desktop_windows", every_window()).await;
    assert_eq!(desktop.screen.asked(), ["windows", "monitors"]);
    // Where nothing has the focus, nothing is marked.
    *lock(&desktop.screen.fake.focused) = None;
    let answer = desktop.call("desktop_state", summary()).await;
    assert!(!text(&answer).contains("milk"), "{}", text(&answer));
    let state = output::<StateOutput>(answer).state.unwrap();
    assert_eq!((state.focused_element, state.degraded), (None, vec!["caret".to_owned()]));
    let nothing: Vec<_> = LOOK.into_iter().filter(|question| *question != "selection").collect();
    assert_eq!(desktop.screen.asked(), nothing);
    // Nobody asks a private window, and the desktop has nobody to ask.
    desktop.screen.show(&[chat]);
    desktop.say("desktop_state", summary()).await;
    desktop.screen.leave();
    desktop.say("desktop_state", summary()).await;
    let outside = ["windows", "monitors", "presentation", "microphone"];
    assert_eq!(desktop.screen.asked(), [outside, outside].concat());
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_one_moment_whenever_the_user_turns_to_another_window() {
    for questions in 1..=LOOK.len() {
        for is_private in [false, true] {
            let desktop = Desktop::new();
            let (a, b) = (window(1, "a.exe", "A"), window(2, "b.exe", "B"));
            let b = WindowInfo { is_private, ..b };
            desktop.screen.show(&[a.clone(), b.clone()]);
            desktop.screen.focus(element(&a, "Edit", "field 1"), "text 1");
            desktop.screen.after(questions, move |screen| {
                screen.show(&[b.clone(), a]);
                screen.focus(element(&b, "Edit", "field 2"), "text 2");
            });
            let state = desktop.say("desktop_state", summary()).await;
            let first = "In front: hwnd 1 a.exe \"A\", in front\n\
                         Focus: Edit \"field 1\"\nMarked text: \"text 1\"\n";
            let second = if is_private {
                "In front: hwnd 2 b.exe (private), in front\n\
                 Not known right now: focused_element, selection.\n"
            } else {
                "In front: hwnd 2 b.exe \"B\", in front\n\
                 Focus: Edit \"field 2\"\nMarked text: \"text 2\"\n"
            };
            // What has the focus at the end says for which moment the answer holds.
            let expected = if questions < 5 { second } else { first };
            assert!(state.starts_with(expected), "after {questions}: {state}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_window_that_turns_out_to_be_private_takes_its_text_with_it() {
    // Until the windows are listed again.
    for questions in 1..4 {
        let desktop = Desktop::new();
        // Firefox names a window as a private one a moment after it opened.
        let tab = window(1, "firefox.exe", "");
        desktop.screen.show(std::slice::from_ref(&tab));
        desktop.screen.focus(element(&tab, "Edit", "SECRET name"), "SECRET text");
        desktop.screen.after(questions, move |screen| {
            screen.show(&[WindowInfo { is_private: true, ..tab }]);
        });
        let answer = desktop.call("desktop_state", summary()).await;
        assert!(!whole(&answer).contains("SECRET"), "after {questions}: {}", whole(&answer));
        assert!(text(&answer).contains(" hwnd 1 firefox.exe (private), in front\n"));
    }
}

/// How two pages of one window differ, besides their marked text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Differ {
    /// Another title, and another field that has the focus, also after the way back.
    TitleAndField,
    /// Another title. What has the focus reads the same, as the text of two notes does.
    Title,
    /// Only another address.
    Host,
}

/// The user turns to another page of the same window and back, at any two questions.
#[tokio::test(start_paused = true)]
async fn the_title_of_one_page_never_stands_with_the_text_of_another() {
    // The questions of a look that asks as often as it may.
    let last = 5 * ROUNDS + 1;
    for (there, back) in (1..last).flat_map(|there| (there + 1..=last).map(move |it| (there, it))) {
        for differ in [Differ::TitleAndField, Differ::Title, Differ::Host] {
            if differ != Differ::TitleAndField && there < 3 && back == 3 {
                // The marked text is the other page's then, which only the platform could say.
                continue;
            }
            let desktop = Desktop::new();
            // The page, and the marked text of the moment.
            let moments = [("one", 1), ("two", 2), ("one", 3)];
            let is_titled = differ != Differ::Host;
            let title = move |page: &str| if is_titled { page.to_owned() } else { String::new() };
            let has_fields = differ == Differ::TitleAndField;
            let field =
                move |text: u8| if has_fields { format!("field {text}") } else { String::new() };
            let show = move |screen: &Screen, (page, text): (&str, u8)| {
                let url_host = Some(Personal::new(format!("{page}.example.com")));
                let page = WindowInfo { url_host, ..window(1, "chrome.exe", &title(page)) };
                screen.show(std::slice::from_ref(&page));
                screen.focus(element(&page, "Edit", &field(text)), &format!("text {text}"));
            };
            show(&desktop.screen, moments[0]);
            desktop.screen.always(move |screen, count| {
                if count == there {
                    show(screen, moments[1]);
                } else if count == back {
                    show(screen, moments[2]);
                }
            });
            let state = output::<StateOutput>(desktop.call("desktop_state", summary()).await);
            let state = state.state.unwrap();
            let (front, focus) = (&state.windows[0], state.focused_element.unwrap());
            let marked = state.selection.unwrap();
            let is_moment = moments.iter().any(|(page, text)| {
                *front.title.get() == title(page)
                    && front.url_host == Some(Personal::new(format!("{page}.example.com")))
                    && *focus.name.get() == field(*text)
                    && *marked.text.get() == format!("text {text}")
            });
            assert!(is_moment, "{there} {back} {differ:?}: {front:?} {focus:?} {marked:?}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn what_has_the_focus_behind_the_window_in_front_stays_untold() {
    let desktop = Desktop::new();
    // A panel can take the keys without coming forward, and nobody knows whose it is.
    let (notes, chat) = (window(1, "a.exe", "Notes"), window(2, "Signal.exe", "SECRET"));
    desktop.screen.show(&[notes.clone(), chat.clone()]);
    desktop.screen.focus(element(&chat, "Edit", "SECRET name"), "SECRET text");
    let answer = desktop.call("desktop_state", summary()).await;
    let expected = "In front: hwnd 1 a.exe \"Notes\", in front\n\
                    Not known right now: focused_element, selection.\n";
    assert!(text(&answer).starts_with(expected), "{}", text(&answer));
    assert!(!whole(&answer).contains("SECRET"), "{}", whole(&answer));
    assert!(!desktop.screen.asked().contains(&"selection"));
    // The panel closes while the next look is under way.
    let body = element(&notes, "Edit", "Body");
    desktop.screen.after(4, move |screen| screen.focus(body, "milk"));
    let state = desktop.say("desktop_state", summary()).await;
    assert!(state.contains("\nFocus: Edit \"Body\"\nMarked text: \"milk\"\n"), "{state}");
}

#[tokio::test(start_paused = true)]
async fn a_desktop_that_never_holds_still_is_not_read_for_ever() {
    let page = window(1, "a.exe", "Page");
    let field = |at: usize| element(&window(1, "a.exe", ""), "Edit", &format!("field {at}"));
    let desktop = Desktop::new();
    desktop.screen.show(&[page]);
    desktop.screen.always(move |screen, count| screen.focus(field(count), "text"));
    let answer = desktop.call("desktop_state", summary()).await;
    let expected = "In front: hwnd 1 a.exe \"Page\", in front\n\
                    Not known right now: focused_element, selection.\n\
                    Windows, front to back:\n hwnd 1 a.exe \"Page\", in front\n";
    assert_eq!(text(&answer), expected);
    let state = output::<StateOutput>(answer).state.unwrap();
    assert_eq!(state.degraded, ["focused_element", "selection", "caret"]);
    let asked = desktop.screen.asked();
    assert_eq!(asked.iter().filter(|question| **question == "selection").count(), ROUNDS);
}

/// What the user sees at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Scene {
    /// The window in front, or none of the three. The third is private.
    front: usize,
    /// The page that each window shows.
    pages: [u8; 3],
    /// What has the focus there. Every page and every window has the same fields.
    field: u8,
    is_password: bool,
    /// Whether the focus is in the private window instead.
    is_behind: bool,
    /// What is marked there: another text whenever what is in front changes.
    text: usize,
}

impl Scene {
    fn window(&self, at: usize) -> WindowInfo {
        let app = ["notes.exe", "chrome.exe", "Signal.exe"][at];
        let secret = if at == 2 { "SECRET " } else { "" };
        // Two pages of the browser have one title.
        let page = if at == 1 { self.pages[at] / 2 } else { self.pages[at] };
        let page = format!("{secret}page {page}");
        let host = format!("{secret}{}.example.com", self.pages[at]);
        let url_host = (at > 0).then(|| Personal::new(host));
        WindowInfo { url_host, ..window(i64::try_from(at).unwrap() + 1, app, &page) }
    }

    fn windows(&self) -> Vec<WindowInfo> {
        let mut windows: Vec<_> = (0..3).map(|at| self.window(at)).collect();
        windows.rotate_left(self.front % 3);
        windows
    }

    /// What the list of the windows tells of the one in front.
    fn page(&self) -> Option<(usize, u8)> {
        self.pages.get(self.front).map(|page| (self.front, *page))
    }

    /// What tells one field from another.
    const fn focus(&self) -> (usize, u8, bool) {
        let at = if self.is_behind { 2 } else { self.front % 3 };
        (at, self.field, self.is_password)
    }

    fn put_on(self, screen: &Screen) {
        screen.show(&self.windows());
        if self.front == 3 {
            screen.leave();
        }
        let (at, field, is_password) = self.focus();
        let secret = if at == 2 { "SECRET " } else { "" };
        let named = element(&self.window(at), "Edit", &format!("{secret}field {field}"));
        let secret = if is_password { "SECRET " } else { secret };
        let named = ElementInfo { is_password, ..named };
        screen.focus(named, &format!("{secret}text {}", self.text));
    }

    /// Whether a state tells nothing else than what was so at this moment, as far as it is known.
    fn is_told_by(&self, state: &DesktopState) -> bool {
        let mut windows = self.windows();
        let private = windows.iter_mut().find(|window| window.hwnd == 3).unwrap();
        (private.title, private.url_host) = (Untrusted::new(String::new()), None);
        let page = |it: &WindowInfo| (it.hwnd, it.title.clone(), it.url_host.clone());
        let front = (self.front < 3).then(|| reference_to(&windows[0]));
        let focus = state.focused_element.as_ref();
        let text = state.selection.as_ref();
        let (named, marked) = (format!("field {}", self.field), format!("text {}", self.text));
        state.windows.iter().map(page).eq(windows.iter().map(page))
            && state.foreground == front
            && focus.is_none_or(|it| *it.name.get() == named && it.is_password == self.is_password)
            && text.is_none_or(|it| *it.text.get() == marked)
    }
}

prop_compose! {
    fn scene()(
        front in 0..4_usize,
        pages in [0..4_u8, 0..4_u8, 0..4_u8],
        field in 0..3_u8,
        is_password in prop::bool::weighted(0.2),
        is_behind in prop::bool::weighted(0.1),
    ) -> Scene {
        Scene { front, pages, field, is_password, is_behind, text: 0 }
    }
}

/// The user sees another scene, after `count` questions. They never come back to a page or to a field
/// that they have left, because no question tells whether somebody was gone since the last one.
fn turn(scenes: &mut Vec<Scene>, to: Scene, count: usize) -> Option<Scene> {
    let now = *scenes.last()?;
    let (stays, holds) = (to.page() == now.page(), to.focus() == now.focus());
    let was_there = scenes.iter().any(|it| !stays && it.page() == to.page());
    let had_it = scenes.iter().any(|it| !holds && it.focus() == to.focus());
    if was_there || had_it {
        return None;
    }
    let next = Scene { text: if stays && holds { now.text } else { count }, ..to };
    scenes.push(next);
    Some(next)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// The user does anything at any time: turns to another window, opens another page, moves the
    /// focus.
    #[test]
    fn an_answer_is_what_was_on_screen_at_one_moment(
        first in scene(),
        then in prop::collection::vec(prop::option::weighted(0.3, scene()), 0..24),
    ) {
        let screen = Arc::<Screen>::default();
        let scenes = Arc::new(Mutex::new(vec![first]));
        first.put_on(&screen);
        let seen = Arc::clone(&scenes);
        screen.always(move |screen, count| {
            if let Some(Some(to)) = then.get(count - 1)
                && let Some(next) = turn(&mut lock(&seen), *to, count)
            {
                next.put_on(screen);
            }
        });
        let guard = Guard::new(&["Signal".to_owned()]);
        let clock = Arc::new(ManualClock::default());
        let redactor = Arc::new(Redactor::new());
        let desk = Desk::new(Arc::<Screen>::clone(&screen), clock, redactor, guard, FIRST);
        let Look { state, refusal, .. } = desk.look(WallTime(1)).unwrap();
        prop_assert_eq!(refusal, None);
        let whole = serde_json::to_string(&state).unwrap();
        prop_assert!(!whole.contains("SECRET"), "{}", whole);
        let scenes = lock(&scenes);
        prop_assert!(scenes.iter().any(|scene| scene.is_told_by(&state)), "{:?} {}", scenes, whole);
        // A desktop that holds still is told in full.
        if let [only] = scenes.as_slice() {
            let is_open = only.front < 2 && !only.is_behind;
            prop_assert_eq!(state.focused_element.is_some(), is_open);
            prop_assert_eq!(state.selection.is_some(), is_open && !only.is_password);
        }
    }
}
