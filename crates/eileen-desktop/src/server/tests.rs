//! The tools as a caller sees them, over the platform's stand-ins and a clock that a test moves.

use std::collections::BTreeMap;
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::{Content, Rung};
use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Monitor, Point, PresentationState, Rect, Selection,
    SelectionSource, WindowInfo, WindowRef,
};
use eileen_contracts::ids::{ConnectorId, MonoTime, Untrusted, WallTime};
use eileen_contracts::jobs::ObservedSource;
use eileen_contracts::tools::ResultBudget;
use eileen_platform::{Deadline, FakeGrounding, Grounding, PlatformError, Subscription};
use eileen_stdx::clock::Clock;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::{Answer, Call, Server, Setup, lock};
use crate::specs::{CONNECTOR, LONGEST, specs};
use crate::state::reference_to;

mod look;
mod moments;

/// Time as tokio has it, which stands still in a test until everything waits.
struct TokioClock(Instant);

impl Clock for TokioClock {
    fn mono(&self) -> MonoTime {
        MonoTime(u64::try_from(self.0.elapsed().as_nanos()).unwrap() + 1_000_000_000)
    }

    fn wall(&self) -> WallTime {
        WallTime(1_800_000_000_000_000)
    }
}

/// The desktop that a test describes. It keeps a list of what it was asked.
#[derive(Default)]
struct Screen {
    fake: FakeGrounding,
    /// What it answers to a question instead.
    fails: Mutex<BTreeMap<&'static str, PlatformError>>,
    asked: Mutex<Vec<&'static str>>,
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
        let count = lock(&self.asked).len();
        let happens = lock(&self.happens).take();
        if let Some(mut happens) = happens {
            happens(self, count);
            *lock(&self.happens) = Some(happens);
        }
        lock(&self.fails).get(question).cloned().map_or(answer, Err)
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
}

impl Grounding for Screen {
    fn monitors(&self) -> Result<Vec<Monitor>, PlatformError> {
        self.answer("monitors", self.fake.monitors())
    }

    fn windows(&self, include_minimized: bool) -> Result<Vec<WindowInfo>, PlatformError> {
        self.answer("windows", self.fake.windows(include_minimized))
    }

    fn foreground(&self) -> Result<Option<WindowRef>, PlatformError> {
        self.answer("foreground", self.fake.foreground())
    }

    fn window_from_point(&self, p: Point) -> Result<Option<WindowRef>, PlatformError> {
        self.fake.window_from_point(p)
    }

    fn focused_element(&self, deadline: Deadline) -> Result<Option<ElementInfo>, PlatformError> {
        assert!(deadline.budget() < Duration::from_secs(1), "the user waits");
        self.answer("focus", self.fake.focused_element(deadline))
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
        assert!(deadline.budget() < Duration::from_secs(1), "the user waits");
        self.answer("selection", self.fake.selection(allow_clipboard, deadline))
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

/// A server with the desktop that it looks at.
struct Desktop {
    screen: Arc<Screen>,
    server: Server,
}

impl Desktop {
    /// One for a user who keeps Signal private.
    fn new() -> Self {
        Self::with(&["Signal.exe"])
    }

    /// One for a user who keeps these apps private.
    fn with(private_apps: &[&str]) -> Self {
        let screen = Arc::<Screen>::default();
        let server = Server::new(Setup {
            grounding: Arc::<Screen>::clone(&screen),
            clock: Arc::new(TokioClock(Instant::now())),
            private_apps: private_apps.iter().map(|app| (*app).to_owned()).collect(),
        });
        Self { screen, server: server.unwrap() }
    }

    /// Calls a tool, and holds its answer to the tool's budget.
    async fn call(&self, tool: &str, args: Value) -> Answer {
        let args = Untrusted::new(args);
        let answer = self.server.call(Call { tool: tool.parse().unwrap(), args }).await;
        let specs = specs(&ConnectorId::new(CONNECTOR).unwrap()).unwrap();
        if let Some(spec) = specs.iter().find(|spec| spec.name.as_str() == tool) {
            let count = ResultBudget::count(&text(&answer));
            assert!(count <= usize::from(spec.budget.tokens()), "{tool}: {count} tokens");
        }
        assert_eq!(answer.result.is_error, answer.result.output.is_none());
        assert_eq!(answer.result.is_error, answer.observed.is_none());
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

fn text(answer: &Answer) -> String {
    let [Content::Text(text)] = answer.result.content.as_slice() else {
        panic!("{:?}", answer.result.content)
    };
    text.get().clone()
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

fn element(window: &WindowInfo, kind: &str, name: &str) -> ElementInfo {
    ElementInfo {
        control_type: kind.to_owned(),
        name: Untrusted::new(name.to_owned()),
        automation_id: None,
        rect: Rect { x: 110, y: 60, w: 90, h: 30 },
        patterns: if kind == "Button" { vec!["Invoke".to_owned()] } else { Vec::new() },
        is_password: false,
        window: reference_to(window),
    }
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

#[tokio::test(start_paused = true)]
async fn every_tool_that_is_listed_is_answered_and_no_other() {
    let desktop = Desktop::new();
    let calls = [("desktop_state", summary()), ("desktop_windows", every_window())];
    let listed = specs(&ConnectorId::new(CONNECTOR).unwrap()).unwrap();
    let listed: Vec<_> = listed.iter().map(|spec| spec.name.as_str().to_owned()).collect();
    assert_eq!(listed, calls.iter().map(|(tool, _)| *tool).collect::<Vec<_>>());
    for (tool, args) in calls {
        desktop.say(tool, args).await;
        // What is wrong can repeat what the caller wrote, as it is.
        let text = "\u{202e}x".repeat(5_000);
        for args in [json!(text), json!({ "detail": text, "include_minimized": text })] {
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
    for (tool, args) in [("desktop_state", summary()), ("desktop_windows", every_window())] {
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
