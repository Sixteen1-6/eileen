//! The tools as a caller sees them, over the platform's stand-ins and a clock that a test moves.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Content, Rung, Verification};
use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Monitor, Point, PresentationState, Rect, Selection,
    SelectionSource, Selector, WindowInfo, WindowRef,
};
use eileen_contracts::ids::{ConnectorId, MonoTime, Untrusted, WallTime};
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_contracts::tools::ResultBudget;
use eileen_contracts::tools::desktop::WindowState;
use eileen_platform::{
    AppEntry, AppKind, Apps, Automation, Deadline, ElementCandidate, ElementHandle, ElementNode,
    ElementTree, FakeApps, FakeAutomation, FakeGrounding, FakeWindow, FakeWindowControl,
    ForegroundGuard, ForegroundOutcome, Grounding, Input, InputEvent, PlatformError, RestoreToken,
    SendOutcome, Subscription, SystemVolume, TreeLimits, VolumeState, WindowControl,
    WindowPlacement,
};
use eileen_stdx::clock::Clock;
use eileen_trace::redact::Redactor;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::{Answer, Call, Control, Deed, LONGEST_TEXT, Question, Server, Setup, Yes, lock};
use crate::specs::{CONNECTOR, LONGEST, specs};
use crate::state::reference_to;

mod changing;
mod inside;
mod look;
mod moments;
mod waiting;

/// The number before that of the first state, and that of the first read.
const FIRST: u32 = 40;

/// Time as tokio has it, which stands still in a test until everything waits, and what the
/// questions took on top of that.
struct TokioClock(Instant, Arc<Screen>);

impl TokioClock {
    fn elapsed(&self) -> Duration {
        self.0.elapsed() + *lock(&self.1.spent)
    }
}

impl Clock for TokioClock {
    fn mono(&self) -> MonoTime {
        MonoTime(u64::try_from(self.elapsed().as_nanos()).unwrap() + 1_000_000_000)
    }

    fn wall(&self) -> WallTime {
        WallTime(1_800_000_000_000_000 + i64::try_from(self.elapsed().as_micros()).unwrap())
    }
}

/// The desktop that a test describes. It keeps a list of what it was asked.
#[derive(Default)]
struct Screen {
    fake: FakeGrounding,
    /// What is in the windows.
    inside: FakeAutomation,
    /// Where they are and how they stand.
    control: FakeWindowControl,
    /// The apps that can be opened.
    apps: FakeApps,
    /// What every change of a window ends in, when its app has a mind of its own.
    ends_in: Mutex<Option<WindowPlacement>>,
    /// How loud the computer is, and whether it is muted.
    sound: Mutex<(u8, bool)>,
    /// Whether it stays as loud as it is, whatever it is told.
    is_fixed: AtomicBool,
    /// Since when the user has touched neither keyboard nor mouse.
    idle_ms: AtomicU32,
    /// What it answers to a question instead.
    fails: Mutex<BTreeMap<&'static str, PlatformError>>,
    asked: Mutex<Vec<&'static str>>,
    /// What was pressed.
    pressed: Mutex<Vec<ElementHandle>>,
    /// What the user was shown before that: where, what, and for how many milliseconds.
    shown: Mutex<Vec<(Rect, String, u32)>>,
    /// How long the app in front takes for each question.
    takes: Mutex<Duration>,
    /// The questions that last a while, and how long all of them took.
    lasts: Mutex<BTreeMap<&'static str, Duration>>,
    spent: Mutex<Duration>,
    /// What happens right after it has found an answer, with how many questions there were by then.
    happens: Mutex<Option<Happens>>,
}

type Happens = Box<dyn FnMut(&Screen, usize) + Send>;

impl Screen {
    /// Answers a question.
    fn answer<T>(
        &self,
        question: &'static str,
        answer: Result<T, PlatformError>,
    ) -> Result<T, PlatformError> {
        lock(&self.asked).push(question);
        let lasts = lock(&self.lasts).get(question).copied();
        *lock(&self.spent) += lasts.unwrap_or_default();
        let count = lock(&self.asked).len();
        let happens = lock(&self.happens).take();
        if let Some(mut happens) = happens {
            happens(self, count);
            *lock(&self.happens) = Some(happens);
        }
        lock(&self.fails).get(question).cloned().map_or(answer, Err)
    }

    /// What the app in front answers, if the caller waits long enough for it.
    fn in_time<T>(&self, deadline: Deadline, answer: T) -> Result<T, PlatformError> {
        let is_late = *lock(&self.takes) > deadline.budget();
        if is_late { Err(PlatformError::DeadlineExceeded { call: "the app" }) } else { Ok(answer) }
    }

    /// What came of a change of a window.
    fn placed(
        &self,
        question: &'static str,
        hwnd: i64,
        placed: Result<WindowPlacement, PlatformError>,
    ) -> Result<WindowPlacement, PlatformError> {
        let ends_in = *lock(&self.ends_in);
        if let (Some(end), Some(window)) = (ends_in, lock(&self.control.windows).get_mut(&hwnd)) {
            window.placement = end;
        }
        self.answer(question, ends_in.map_or(placed, Ok))
    }

    /// The questions asked since the last time.
    fn asked(&self) -> Vec<&'static str> {
        std::mem::take(&mut *lock(&self.asked))
    }

    fn fail(&self, question: &'static str, error: PlatformError) {
        lock(&self.fails).insert(question, error);
    }

    /// From now on this happens after every question.
    fn always(&self, happens: impl FnMut(&Self, usize) + Send + 'static) {
        lock(&self.asked).clear();
        *lock(&self.happens) = Some(Box::new(happens));
    }

    /// This happens once, after so many questions from now.
    fn after(&self, questions: usize, happens: impl FnOnce(&Self) + Send + 'static) {
        let mut happens = Some(happens);
        self.always(move |screen, count| {
            if let Some(happens) = happens.take_if(|_| count == questions) {
                happens(screen);
            }
        });
    }

    /// Shows these windows from now on. The first is in front, and what had the focus in another one
    /// has it no more.
    fn show(&self, windows: &[WindowInfo]) {
        let front = windows.first().map(reference_to);
        let mut focused = lock(&self.fake.focused);
        *focused = focused.take().filter(|element| Some(element.window) == front);
        drop(focused);
        let mut windows = windows.to_vec();
        for (window, at) in windows.iter_mut().zip(0_u32..) {
            window.z_order = at;
            window.is_foreground = at == 0;
            let placed = FakeWindow::new(window.frame_rect);
            lock(&self.control.windows).entry(window.hwnd).or_insert(placed);
        }
        *lock(&self.fake.windows) = windows;
    }

    /// The user clicks on the desktop, or minimizes what is in front.
    fn leave(&self) {
        lock(&self.fake.windows).iter_mut().for_each(|window| window.is_foreground = false);
    }

    /// Gives an element of a window the focus, with marked text in it.
    fn focus(&self, element: ElementInfo, text: &str) {
        *lock(&self.fake.focused) = Some(element);
        *lock(&self.fake.selection) = Some(marked(text));
    }

    /// Puts these elements in a window, right under it.
    fn fill(&self, window: &WindowInfo, elements: &[ElementInfo]) {
        let whole = element(window, "Window", window.title.get());
        let nodes = [&whole].into_iter().chain(elements).zip(0_i32..).map(|(info, at)| {
            let handle = ElementHandle { hwnd: window.hwnd, runtime_id: vec![at] };
            ElementNode { handle, parent: (at > 0).then_some(0), info: info.clone() }
        });
        let tree = ElementTree { nodes: nodes.collect(), truncated: false };
        lock(&self.inside.trees).insert(window.hwnd, tree);
    }
}

impl Grounding for Screen {
    fn monitors(&self) -> Result<Vec<Monitor>, PlatformError> {
        self.answer("monitors", self.fake.monitors())
    }

    fn windows(&self, include_minimized: bool) -> Result<Vec<WindowInfo>, PlatformError> {
        let mut windows = self.fake.windows(include_minimized)?;
        let placed = lock(&self.control.windows);
        for window in &mut windows {
            let is_down = |now: &FakeWindow| now.placement.state == WindowState::Minimized;
            window.is_minimized |= placed.get(&window.hwnd).is_some_and(is_down);
        }
        drop(placed);
        self.answer("windows", Ok(windows))
    }

    fn foreground(&self) -> Result<Option<WindowRef>, PlatformError> {
        self.answer("foreground", self.fake.foreground())
    }

    fn window_from_point(&self, p: Point) -> Result<Option<WindowRef>, PlatformError> {
        self.fake.window_from_point(p)
    }

    fn focused_element(&self, deadline: Deadline) -> Result<Option<ElementInfo>, PlatformError> {
        assert!(deadline.budget() * 3 < LONGEST, "the caller still waits");
        let focused = self.in_time(deadline, self.fake.focused_element(deadline)?);
        self.answer("focus", focused)
    }

    fn element_from_point(
        &self,
        p: Point,
        deadline: Deadline,
    ) -> Result<Option<ElementInfo>, PlatformError> {
        self.fake.element_from_point(p, deadline)
    }

    fn selection(
        &self,
        allow_clipboard: bool,
        deadline: Deadline,
    ) -> Result<Option<Selection>, PlatformError> {
        assert!(!allow_clipboard, "nobody opens the clipboard");
        assert!(deadline.budget() * 3 < LONGEST, "the caller still waits");
        let marked = self.in_time(deadline, self.fake.selection(allow_clipboard, deadline)?);
        self.answer("selection", marked)
    }

    fn presentation_state(&self) -> Result<PresentationState, PlatformError> {
        self.answer("presentation", self.fake.presentation_state())
    }

    fn mic_in_use_elsewhere(&self) -> Result<bool, PlatformError> {
        self.answer("microphone", self.fake.mic_in_use_elsewhere())
    }

    fn app_id(&self, window: WindowRef) -> Result<Option<String>, PlatformError> {
        self.fake.app_id(window)
    }

    fn subscribe(
        &self,
        _sink: Box<dyn Fn(DesktopChange) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        Err(PlatformError::Unavailable { what: "word of what changes" })
    }
}

impl Automation for Screen {
    fn tree(
        &self,
        hwnd: i64,
        limits: TreeLimits,
        deadline: Deadline,
    ) -> Result<ElementTree, PlatformError> {
        assert!(deadline.budget() < LONGEST, "the caller still waits");
        self.answer("tree", self.inside.tree(hwnd, limits, deadline))
    }

    fn refresh(
        &self,
        elements: &[ElementHandle],
        deadline: Deadline,
    ) -> Result<Vec<Option<ElementInfo>>, PlatformError> {
        self.answer("a second look", self.inside.refresh(elements, deadline))
    }

    fn invoke(
        &self,
        element: &ElementHandle,
        deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        assert!(deadline.budget() * 3 < LONGEST, "the caller still waits");
        lock(&self.pressed).push(element.clone());
        let pressed = self.in_time(deadline, ());
        self.answer("press", pressed.and_then(|()| self.inside.invoke(element, deadline)))
    }

    fn set_value(
        &self,
        element: &ElementHandle,
        value: &str,
        deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        assert!(deadline.budget() * 2 < LONGEST, "the caller still waits");
        let written = self.in_time(deadline, ());
        let written = written.and_then(|()| self.inside.set_value(element, value, deadline));
        self.answer("write", written)
    }

    fn find(
        &self,
        _: i64,
        _: &Selector,
        _: Deadline,
    ) -> Result<Vec<ElementCandidate>, PlatformError> {
        panic!("an element is found in what was read")
    }
}

impl WindowControl for Screen {
    fn placement(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        assert!(deadline.budget() * 7 < LONGEST, "the caller still waits");
        self.answer("placement", self.control.placement(hwnd, deadline))
    }

    fn focus(&self, hwnd: i64, deadline: Deadline) -> Result<bool, PlatformError> {
        assert!(deadline.budget() < LONGEST, "the caller still waits");
        let is_in_front = self.control.focus(hwnd, deadline);
        if is_in_front == Ok(true) {
            let mut windows = lock(&self.fake.windows).clone();
            windows.sort_by_key(|window| window.hwnd != hwnd);
            self.show(&windows);
        }
        self.answer("bring forward", is_in_front)
    }

    fn minimize(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        self.placed("minimize", hwnd, self.control.minimize(hwnd, deadline))
    }

    fn maximize(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        self.placed("maximize", hwnd, self.control.maximize(hwnd, deadline))
    }

    fn restore(&self, hwnd: i64, deadline: Deadline) -> Result<WindowPlacement, PlatformError> {
        self.placed("restore", hwnd, self.control.restore(hwnd, deadline))
    }

    fn place(
        &self,
        hwnd: i64,
        frame: Rect,
        deadline: Deadline,
    ) -> Result<WindowPlacement, PlatformError> {
        assert!(deadline.budget() * 3 < LONGEST, "the caller still waits");
        self.placed("place", hwnd, self.control.place(hwnd, frame, deadline))
    }

    fn close(&self, hwnd: i64, deadline: Deadline) -> Result<bool, PlatformError> {
        assert!(deadline.budget() * 2 < LONGEST, "the caller still waits");
        self.answer("close", self.control.close(hwnd, deadline))
    }
}

impl SystemVolume for Screen {
    fn get(&self) -> Result<VolumeState, PlatformError> {
        let (percent, muted) = *lock(&self.sound);
        self.answer("volume", Ok(VolumeState { percent, muted }))
    }

    fn set(&self, state: &VolumeState) -> Result<(), PlatformError> {
        assert!(state.percent <= 100, "{state:?}");
        if !self.is_fixed.load(Ordering::SeqCst) {
            *lock(&self.sound) = (state.percent, state.muted);
        }
        self.answer("set volume", Ok(()))
    }
}

impl Apps for Screen {
    fn index(&self) -> Result<Vec<AppEntry>, PlatformError> {
        self.answer("apps", self.apps.index())
    }

    fn launch(&self, app: &AppEntry) -> Result<u32, PlatformError> {
        self.answer("launch", self.apps.launch(app))
    }

    fn main_window(
        &self,
        pid: u32,
        deadline: Deadline,
    ) -> Result<Option<WindowRef>, PlatformError> {
        assert!(deadline.budget() * 3 < LONGEST, "the caller still waits");
        self.answer("main window", self.apps.main_window(pid, deadline))
    }

    fn open_url(&self, _: &str) -> Result<(), PlatformError> {
        panic!("pages are for another server")
    }

    fn open_uri(&self, _: &str) -> Result<(), PlatformError> {
        panic!("so are links")
    }

    fn open_path(&self, _: &str, _: Option<&AppEntry>) -> Result<(), PlatformError> {
        panic!("and files")
    }
}

/// The keyboard and the mouse, which stay the user's own.
impl Input for Screen {
    fn user_idle_ms(&self) -> Result<u32, PlatformError> {
        self.answer("idle", Ok(self.idle_ms.load(Ordering::SeqCst)))
    }

    fn take_foreground(&self, _: i64) -> Result<ForegroundOutcome, PlatformError> {
        panic!("no input follows")
    }

    fn send(
        &self,
        _: i64,
        _: &[InputEvent],
        _: ForegroundGuard,
    ) -> Result<SendOutcome, PlatformError> {
        panic!("nobody types or clicks")
    }

    fn restore(&self, _: RestoreToken, _: bool) -> Result<(), PlatformError> {
        panic!("nobody took the pointer")
    }
}

/// A server with the desktop that it looks at.
struct Desktop {
    screen: Arc<Screen>,
    redactor: Arc<Redactor>,
    server: Server,
}

impl Desktop {
    /// One for a user who keeps Signal private.
    fn new() -> Self {
        Self::with(&["Signal.exe"])
    }

    /// One for a user who keeps these apps private and has not touched anything for a minute.
    fn with(private_apps: &[&str]) -> Self {
        Self::set_up(private_apps, 400)
    }

    /// With this in the settings.
    fn set_up(private_apps: &[&str], visible_intent_ms: u16) -> Self {
        let (screen, redactor) = (Arc::<Screen>::default(), Arc::new(Redactor::new()));
        screen.idle_ms.store(60_000, Ordering::SeqCst);
        let shows = Arc::clone(&screen);
        let server = Server::new(Setup {
            grounding: Arc::<Screen>::clone(&screen),
            automation: Arc::<Screen>::clone(&screen),
            control: Arc::<Screen>::clone(&screen),
            volume: Arc::<Screen>::clone(&screen),
            input: Arc::<Screen>::clone(&screen),
            apps: Arc::<Screen>::clone(&screen),
            clock: Arc::new(TokioClock(Instant::now(), Arc::clone(&screen))),
            redactor: Arc::clone(&redactor),
            private_apps: private_apps.iter().map(|app| (*app).to_owned()).collect(),
            desktop_apps: vec!["Notepad.exe".to_owned(), "film.exe".to_owned()],
            events: Arc::new(move |event| {
                let BusEvent::DesktopIntent { rect, label, until_ms } = event else {
                    panic!("{event:?}")
                };
                lock(&shows.shown).push((rect, label, until_ms));
            }),
            visible_intent_ms,
            first: FIRST,
        });
        Self { screen, redactor, server: server.unwrap() }
    }

    /// Calls a tool as the user's own session does.
    async fn call(&self, tool: &str, args: Value) -> Answer {
        self.call_as(CallOrigin::Session, tool, args).await
    }

    /// Calls a tool, and holds its answer to the tool's budget.
    async fn call_as(&self, caller: CallOrigin, tool: &str, args: Value) -> Answer {
        self.call_with(None, caller, tool, args).await
    }

    /// The same, with what the user has said yes to.
    async fn call_with(
        &self,
        yes: Option<Yes>,
        caller: CallOrigin,
        tool: &str,
        args: Value,
    ) -> Answer {
        let call = Call { caller, tool: tool.parse().unwrap(), args: Untrusted::new(args), yes };
        let answer = self.server.call(call).await;
        let specs = specs(&ConnectorId::new(CONNECTOR).unwrap()).unwrap();
        if let Some(spec) = specs.iter().find(|spec| spec.name.as_str() == tool) {
            let count = ResultBudget::count(&numbered(&answer));
            assert!(count <= usize::from(spec.budget.tokens()), "{tool}: {count} tokens");
        }
        assert_eq!(answer.result.is_error, answer.result.output.is_none());
        // What only acts says nothing but Eileen's own values. A press that is refused can show what
        // is there now.
        let looks = !matches!(tool, "desktop_window" | "desktop_volume");
        let shows = numbered(&answer).contains(". This is there now:\n");
        assert_eq!(answer.observed.is_some(), looks && !answer.result.is_error || shows);
        answer
    }

    /// The text of an answer that has one.
    async fn say(&self, tool: &str, args: Value) -> String {
        let answer = self.call(tool, args).await;
        assert!(!answer.result.is_error, "{}", text(&answer));
        text(&answer)
    }

    /// Why a call has no answer.
    async fn refuse(&self, tool: &str, args: Value) -> String {
        let answer = self.call(tool, args).await;
        assert!(answer.result.is_error, "{}", text(&answer));
        text(&answer)
    }
}

fn numbered(answer: &Answer) -> String {
    let [Content::Text(text)] = answer.result.content.as_slice() else {
        panic!("{:?}", answer.result.content)
    };
    text.get().clone()
}

/// The text of an answer. A state has its number on a line of its own before that.
fn text(answer: &Answer) -> String {
    let text = numbered(answer);
    let rest = text.strip_prefix("seq ").and_then(|text| text.split_once('\n'));
    rest.map(|(_, rest)| rest.to_owned()).unwrap_or(text)
}

/// All that an answer holds, for the model and for a recipe.
fn whole(answer: &Answer) -> String {
    serde_json::to_string(&answer.result).unwrap()
}

/// The result struct of an answer that has one.
fn output<T: DeserializeOwned>(answer: Answer) -> T {
    let output = answer.result.output.unwrap_or_else(|| panic!("an error"));
    serde_json::from_value(output.into_inner()).unwrap()
}

/// An app under this identifier and name.
fn app(id: &str, name: &str) -> AppEntry {
    AppEntry { id: id.to_owned(), name: name.to_owned(), kind: AppKind::Desktop, path: None }
}

fn window(hwnd: i64, process: &str, title: &str) -> WindowInfo {
    WindowInfo {
        hwnd,
        pid: u32::try_from(hwnd).unwrap() + 1_000,
        process: process.to_owned(),
        exe_version: None,
        title: Untrusted::new(title.to_owned()),
        class: "Window".to_owned(),
        monitor_ordinal: None,
        frame_rect: Rect { x: 100, y: 50, w: 800, h: 600 },
        z_order: 0,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: false,
        is_eileen: false,
        is_private: false,
        url_host: None,
    }
}

fn screen(device: &str, name: &str, x: i32) -> Monitor {
    let rect = Rect { x, y: 0, w: 1_920, h: 1_080 };
    Monitor {
        ordinal: 0,
        device_path: device.to_owned(),
        friendly_name: name.to_owned(),
        rect,
        work_rect: rect,
        dpi: 96,
        is_primary: x == 0,
    }
}

/// Where every element of a test stands, unless it says otherwise.
const PLACE: Rect = Rect { x: 110, y: 60, w: 90, h: 30 };

/// An element. A type with `*` can be pressed as a button can, and one with `+` can be chosen.
fn element(window: &WindowInfo, kind: &str, name: &str) -> ElementInfo {
    let (written, kind) = (kind, kind.trim_end_matches(['*', '+', '=']));
    let can = [
        (written.contains('*') || kind == "Button", "Invoke"),
        (written.contains('+'), "SelectionItem"),
        (written.contains('='), "Value"),
    ];
    let can = can.into_iter();
    ElementInfo {
        control_type: kind.to_owned(),
        name: Untrusted::new(name.to_owned()),
        automation_id: None,
        rect: PLACE,
        patterns: can.filter(|(can, _)| *can).map(|(_, pattern)| pattern.to_owned()).collect(),
        is_password: false,
        window: reference_to(window),
    }
}

/// What the platform found once it had pressed something.
fn found(kind: &str, saw: Value) -> Verification {
    Verification { kind: kind.to_owned(), observed: Untrusted::new(saw) }
}

fn marked(text: &str) -> Selection {
    Selection { text: Untrusted::new(text.to_owned()), source: SelectionSource::TextPattern }
}

fn summary() -> Value {
    json!({ "detail": "summary" })
}

fn full() -> Value {
    json!({ "detail": "full" })
}

fn every_window() -> Value {
    json!({ "include_minimized": true })
}

/// A call for the marked text, and whether what was copied will do.
fn copied(allow_clipboard: bool) -> Value {
    json!({ "allow_clipboard": allow_clipboard })
}

/// A wait for a window of an app to open.
fn for_window(process: &str, timeout_ms: u32) -> Value {
    let opens = json!({ "window_open": { "process": process, "title_contains": null } });
    json!({ "conditions": [opens], "timeout_ms": timeout_ms })
}

#[tokio::test(start_paused = true)]
async fn every_tool_that_is_listed_is_answered_and_no_other() {
    let desktop = Desktop::new();
    let notes = window(1, "notepad.exe", "Notes");
    desktop.screen.show(std::slice::from_ref(&notes));
    let inside = [element(&notes, "Button", "New"), element(&notes, "Edit=", "Body")];
    desktop.screen.fill(&notes, &inside);
    desktop.screen.focus(element(&notes, "Edit", "Body"), "milk");
    *lock(&desktop.screen.inside.verification) = Some(found("answered", Value::Null));
    desktop.screen.apps.set_index(vec![app("notepad", "Notepad")]);
    let calls = [
        ("desktop_state", summary()),
        ("desktop_windows", every_window()),
        ("desktop_tree", json!({ "hwnd": 1 })),
        ("desktop_selection", copied(false)),
        ("desktop_wait_for", for_window("notepad", 0)),
        (
            "desktop_click_element",
            json!({ "hwnd": 1, "element": { "snapshot_id": FIRST, "index": 1 } }),
        ),
        (
            "desktop_set_value",
            json!({ "hwnd": 1, "element": { "snapshot_id": FIRST, "index": 2 }, "value": "eggs" }),
        ),
        ("desktop_window", json!({ "hwnd": 1, "action": "minimize" })),
        ("desktop_launch_app", json!({ "name": "notepad", "wait_main_window_ms": 0 })),
        ("desktop_volume", json!({ "action": "get" })),
    ];
    let listed = specs(&ConnectorId::new(CONNECTOR).unwrap()).unwrap();
    let listed: Vec<_> = listed.iter().map(|spec| spec.name.as_str().to_owned()).collect();
    assert_eq!(listed, calls.iter().map(|(tool, _)| *tool).collect::<Vec<_>>());
    for (tool, args) in calls {
        desktop.say(tool, args).await;
        // What is wrong can repeat what the caller wrote, as it is.
        let text = "\u{202e}x".repeat(5_000);
        let wrong = json!({
            "detail": text, "include_minimized": text, "hwnd": text, "allow_clipboard": text,
            "conditions": text, "action": text, "name": 7,
        });
        for args in [json!(text), wrong] {
            let why = desktop.refuse(tool, args).await;
            assert!(why.starts_with("the arguments do not fit the tool: "), "{tool}: {why}");
            assert!(why.len() < 400 && !why.contains('\u{202e}'), "{tool}: {why}");
        }
    }
    let why = desktop.refuse("desktop_drag", json!({})).await;
    assert_eq!(why, "there is no tool desktop_drag here");
}

#[tokio::test(start_paused = true)]
async fn what_the_system_says_went_wrong_is_as_clean_and_as_short_as_an_answer() {
    let desktop = Desktop::new();
    let detail = "\u{202e}x".repeat(5_000);
    desktop.screen.fail("windows", PlatformError::Io { what: "the windows", detail });
    for (tool, args) in [
        ("desktop_state", summary()),
        ("desktop_windows", every_window()),
        ("desktop_tree", json!({ "hwnd": 1 })),
        ("desktop_selection", copied(false)),
        ("desktop_wait_for", for_window("notepad", 0)),
        ("desktop_window", json!({ "hwnd": 1, "action": "close" })),
    ] {
        let why = desktop.refuse(tool, args).await;
        assert!(why.contains("the windows") && why.contains("xxx"), "{tool}: {why}");
        assert!(why.len() <= 300 && !why.contains('\u{202e}'), "{tool}: {why}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_platform_that_hangs_keeps_no_caller_waiting() {
    let desktop = Desktop::new();
    desktop.screen.show(&[window(1, "notepad.exe", "Notes")]);
    let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
    let held = Arc::clone(&gate);
    desktop.screen.after(1, move |_| {
        hangs.send(()).unwrap();
        held.wait();
    });
    let meanwhile = async {
        has_hung.await.unwrap();
        let other = desktop.say("desktop_state", summary()).await;
        tokio::time::advance(LONGEST + Duration::from_millis(1)).await;
        other
    };
    let (answer, other) = tokio::join!(desktop.call("desktop_state", summary()), meanwhile);
    assert_eq!(text(&answer), "the desktop took too long to answer: try again");
    assert_eq!(answer.result.duration_ms, 7_501);
    assert!(other.starts_with("In front: hwnd 1 notepad.exe \"Notes\""), "{other}");
    gate.wait();
}
