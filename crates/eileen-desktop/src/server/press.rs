//! What presses something in a window: `desktop_click_element`.
//!
//! - **What is pressed is what the caller saw.** They chose it in a read, and the window has gone on
//!   since. So the server looks again right before the press, and presses only when all still stands
//!   there that they can have chosen it by ([`crate::recheck`]). Otherwise the answer shows what is
//!   there now.
//! - **What sends, deletes or buys waits for the user's yes,** and so does the first press in an app
//!   that they have allowed nobody to control ([`crate::tiers`]).
//! - **The user sees it first, and can stop it** (`notice`), when they can see the window at all.
//! - **They keep the window that they are at.** A press leaves its own where it is among the
//!   others. An app can bring one forward all the same. Then the user's is put back in front, and
//!   from then on such a press waits for a pause like all that comes forward.
//! - **The answer says how the control stands since.** The platform names that in its `Verification`:
//!   `is_on` for what can be on or chosen, with a flag, `gone` for what is not there any more, `begun`
//!   for a press that its app is not done with, and else `answered`.
//! - **What has begun is seen through,** whether anybody waits for the answer or not.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eileen_contracts::core_io::Verification;
use eileen_contracts::desktop::{ElementInfo, WindowInfo, WindowRef};
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::jobs::{CallOrigin, Tier};
use eileen_contracts::tools::desktop::{
    ClickElementOutput, DesktopClickElement, ElementRef, MouseButton,
};
use eileen_platform::{Deadline, ElementNode, PlatformError};
use eileen_rt::task;
use tokio::time::sleep;

use super::consent::{Asker, Control, Deed, Question, Touch, Yes};
use super::desk::front;
use super::inside::seen_in;
use super::{Again, Failure, Reply, Shared, clean, lock, unsure, words};
use crate::categories::{WindowFacts, process_key};
use crate::guard::Refusal;
use crate::intent::{self, Action, Intent, intent};
use crate::recheck::{Chosen, Named, Refused, Stale, look_again, named};
use crate::refind::{TreeWindow, ancestors, node, selector_for};
use crate::show::AppName;
use crate::snapshots::Read;
use crate::state::reference_to;
use crate::tiers::{Input, Target};
use crate::tree::{WHOLE_WINDOW, is_pressable};

/// How long the app has to say whether the element is still what it was.
const GLANCE: Deadline = Deadline::after(Duration::from_secs(1));

/// How long it has to show the whole window again.
const LOOK: Deadline = Deadline::after(Duration::from_millis(2_500));

/// How long it has for the press.
const PRESS: Deadline = Deadline::after(Duration::from_secs(2));

/// How long the user's window has to come back to the front.
const BACK: Deadline = Deadline::after(Duration::from_secs(1));

/// How long after a press another window that comes to the front counts as one that it brought there.
const SETTLES: Duration = Duration::from_millis(300);

/// The pause between two looks at the front.
const PAUSE: Duration = Duration::from_millis(50);

/// How old the last look at the windows may be when something is pressed.
const FRESH: Duration = Duration::from_millis(50);

/// The most controls that are remembered for having brought a window forward.
const MAX_RAISERS: usize = 64;

/// What a call names, with the read that it names it in.
struct Aim {
    window: WindowRef,
    element: ElementRef,
    read: Read,
}

/// A press that was made.
struct Pressed {
    window: WindowInfo,
    raiser: Raiser,
    /// Whether the user has just asked for it, or said yes to it.
    is_wanted: bool,
    /// The windows right before it.
    before: Vec<WindowInfo>,
    /// Its number among the changes.
    change: u64,
    at: MonoTime,
    checked: Verification,
}

/// What is in front after a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Came {
    /// The same window as before.
    Nothing,
    /// Another one, and it stays there: the user is at that app, or they have turned to it.
    Other(Option<WindowRef>),
    /// Another one, which is in the way of a user who is somewhere else.
    InTheWay {
        /// What is there now.
        now: Option<WindowRef>,
        /// Whether the user's window is back.
        is_back: bool,
    },
}

/// What came of a press, as far as a look shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct After {
    pub(super) came: Came,
    /// Whether the window that it was in has closed.
    pub(super) is_closed: bool,
    /// Whether the system asks for the user's finger or password now.
    pub(super) is_asked: bool,
}

/// A control that has brought a window forward when it was pressed, by what outlasts the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Raiser {
    process: String,
    kind: String,
    name: String,
    id: Option<String>,
}

/// The controls that are known for that, the oldest first.
#[derive(Debug, Default)]
pub(super) struct Raisers(VecDeque<Raiser>);

impl Raisers {
    fn note(&mut self, raiser: &Raiser) {
        if !self.0.contains(raiser) {
            if self.0.len() >= MAX_RAISERS {
                self.0.pop_front();
            }
            self.0.push_back(raiser.clone());
        }
    }
}

impl Shared {
    pub(super) async fn press(
        self: &Arc<Self>,
        caller: CallOrigin,
        yes: Option<Yes>,
        call: DesktopClickElement,
    ) -> Result<Reply, Failure> {
        let element = match named(&caller, call.element, call.selector.as_ref())? {
            Some(Named::Seen(element)) => element,
            Some(Named::Recorded(_)) => return Err(Failure::Recorded),
            None => return Err(Failure::NoElement),
        };
        let (by, waits) = Asker::new(caller, yes);
        let by = Arc::new(by);
        let judge = Arc::clone(&by);
        let aim = move |shared: &Self| shared.aim(call.hwnd, element, &judge);
        let (aim, intent) = self.apart(aim).await?;
        if let Some(intent) = intent {
            self.notices.show(intent).await?;
        }
        let shared = Arc::clone(self);
        let press = async move { shared.see_through(aim, by).await };
        let done = task::spawn("desktop.press", press).await;
        waits.ended(done.unwrap_or(Err(Failure::Broken)))
    }

    /// Judges a press, and gives what to show the user before it. Nothing is changed.
    fn aim(
        &self,
        hwnd: i64,
        element: ElementRef,
        by: &Asker,
    ) -> Result<(Aim, Option<Intent>), Failure> {
        let read = lock(&self.snapshots).get(by.caller(), hwnd, element.snapshot_id).cloned()?;
        let window = self.desk.readable(hwnd)?;
        let aim = Aim { window: reference_to(&window), element, read };
        let chosen = self.chosen(&aim)?;
        if !is_pressable(aim.own()?) {
            return Err(Failure::NotPressable);
        }
        let found = self.again(&aim, &chosen, by)?;
        let (touch, _) = self.touch(&window, &aim, &chosen, by)?;
        let windows = self.leave(aim.window, by, touch)?;
        let info = ElementInfo { name: Untrusted::new(chosen.label()), ..found.info };
        let intent = self.intent(&windows, hwnd, &info);
        Ok((aim, intent))
    }

    /// The element with all that its caller can have chosen it by.
    fn chosen<'a>(&self, aim: &'a Aim) -> Result<Chosen<'a>, Failure> {
        let waited = Duration::from_nanos(self.now().0.saturating_sub(aim.read.at.0));
        let chosen = Chosen::new(&aim.read, aim.element.index, &self.deciding, waited);
        chosen.map_err(|refused| refused.why.into())
    }

    /// The element as it is now, when it is still the one that its caller saw.
    fn again(&self, aim: &Aim, chosen: &Chosen<'_>, by: &Asker) -> Result<ElementNode, Failure> {
        if let Some(few) = chosen.witnesses() {
            let ask = |patience| self.automation.refresh(&few, patience);
            match self.desk.put(aim.window, GLANCE, ask)? {
                Ok(now) => {
                    let own = chosen.own(&now).filter(|_| chosen.is_unchanged(&now));
                    let was = node(&aim.read.tree, aim.element.index);
                    if let (Some(info), Some(was)) = (own, was) {
                        return Ok(ElementNode { info: info.clone(), ..was.clone() });
                    }
                }
                Err(PlatformError::Unavailable { .. }) => {}
                Err(error) => return Err(error.into()),
            }
        }
        let at = self.now();
        let (window, tree) = self.read(aim.window.hwnd, WHOLE_WINDOW, LOOK)?;
        let typed = aim.read.typed.clone();
        let now = Read { typed, ..self.to_keep(&window, tree, at) };
        let Refused { why, around, moving } = match chosen.find(&now.tree) {
            Ok(index) => return node(&now.tree, index).cloned().ok_or(Failure::Broken),
            Err(refused) => refused,
        };
        if why == Stale::Closed {
            return Err(Refusal::Closed.into());
        }
        let (tree, (seen, _)) = (Arc::clone(&now.tree), seen_in(&now));
        let read = Read { moving, ..now };
        let id = lock(&self.snapshots).keep(by.caller(), aim.window.hwnd, read);
        let text = look_again(id, &tree, &why, around)?.text;
        Err(Failure::LookAgain(Box::new(Again { text, seen })))
    }

    /// What the press does to what the user has before them, once nothing speaks against it.
    fn touch(
        &self,
        window: &WindowInfo,
        aim: &Aim,
        chosen: &Chosen<'_>,
        by: &Asker,
    ) -> Result<(Touch<'static>, Raiser), Failure> {
        let process = process_key(&window.process);
        let app = self.desk.app_id(window);
        let facts = WindowFacts::of(window, app.as_deref());
        // A button without a name does what the texts in it say.
        let label = Untrusted::new(chosen.label());
        let own = ElementInfo { name: label, ..aim.own()?.clone() };
        let target = Target {
            category: self.categories.classify(&facts),
            // Nobody reads yet which page of the settings shows, so it can be any.
            security_settings: self.categories.is_settings(&facts),
            element: Some(&own),
            container: aim.container(),
            app_allowed: by.is_the_user() || self.desktop_apps.contains(&process),
            ..Target::default()
        };
        let reasons = self.rules.assess(Tier::Reversible, &target, &Input::Invoke).reasons;
        let shown = |text: &str| Untrusted::new(words::one_line(text));
        let control = Control {
            element: aim.element,
            kind: shown(&own.control_type),
            name: shown(own.name.get()),
            row: chosen.row_says().map(shown),
        };
        // What the window was called when it was read: that is what it is judged by.
        let title = node(&aim.read.tree, 0).map(|whole| whole.info.name.clone());
        let title = title.unwrap_or_else(|| window.title.clone());
        let window = WindowInfo { title, ..window.clone() };
        let question = Question::about(&window, Deed::Press(control), reasons);
        let is_wanted = by.has_just_agreed(question)?;
        let raiser = Raiser {
            process,
            kind: own.control_type,
            name: own.name.into_inner(),
            id: own.automation_id.map(Untrusted::into_inner),
        };
        let is_known = lock(&self.raisers).0.contains(&raiser);
        Ok((Touch::Presses { is_wanted, raises: is_known }, raiser))
    }

    /// What to show the user before the press, when they can see the window.
    fn intent(&self, windows: &[WindowInfo], hwnd: i64, element: &ElementInfo) -> Option<Intent> {
        let window = windows.iter().find(|window| window.hwnd == hwnd)?;
        let monitors = self.desk.monitors().unwrap_or_default();
        let app = AppName::from_executable(&window.process);
        let target = intent::Target { window, app: &app, element: Some(element), point: None };
        let click = Action::Click { button: MouseButton::Left, count: 1 };
        intent(click, target, front(windows), &monitors)
    }

    /// Presses it, and sees to what comes of that.
    async fn see_through(self: &Arc<Self>, aim: Aim, by: Arc<Asker>) -> Result<Reply, Failure> {
        let aim = Arc::new(aim);
        let judged = Arc::clone(&aim);
        let pressed = self.apart(move |shared| shared.invoke(&judged, &by)).await?;
        let pressed = Arc::new(pressed);
        // Whatever is not known of it by now, it was pressed.
        let after = self.settled(&pressed).await.ok();
        let Pressed { window, raiser, checked, .. } = &*pressed;
        let within = TreeWindow { process: &window.process, class: &window.class };
        let output = ClickElementOutput {
            selector: selector_for(&aim.read.tree, aim.element.index, within).ok(),
            foreground_changed: after.is_some_and(|after| after.came != Came::Nothing),
        };
        let own = (&*raiser.kind, &*raiser.name);
        let text = words::pressed(own, window.hwnd, checked, after);
        let mut saw = checked.observed.get().clone();
        clean(&mut saw);
        Ok(Reply::new(text, &output, seen_in(&aim.read))?.checked(&checked.kind, saw))
    }

    /// Judges the press once more, as late as it can be, and makes it.
    fn invoke(&self, aim: &Aim, by: &Asker) -> Result<Pressed, Failure> {
        let window = self.desk.readable(aim.window.hwnd)?;
        let chosen = self.chosen(aim)?;
        let (touch, raiser) = self.touch(&window, aim, &chosen, by)?;
        let mut before = self.leave(aim.window, by, touch)?;
        let looked = self.now();
        let found = self.again(aim, &chosen, by)?;
        // The user can have turned to it while its app took its time.
        if self.now().0.saturating_sub(looked.0) > nanos(FRESH) {
            before = self.leave(aim.window, by, touch)?;
        }
        let change = self.begin(by)?;
        let at = self.now();
        let invoke = |patience| self.automation.invoke(&found.handle, patience);
        let checked = self.desk.put(aim.window, PRESS, invoke)?.map_err(unsure)?;
        let agreed = matches!(touch, Touch::Presses { is_wanted: true, .. });
        let is_wanted = agreed || by.is_the_user();
        Ok(Pressed { window, raiser, is_wanted, before, change, at, checked })
    }

    /// Waits for what a press brings to the front. The user who is at that app sees it come, so
    /// there one look will do.
    async fn settled(self: &Arc<Self>, pressed: &Arc<Pressed>) -> Result<After, Failure> {
        loop {
            let this = Arc::clone(pressed);
            let (after, is_over) = self.apart(move |shared| shared.after(&this)).await?;
            if is_over {
                return Ok(after);
            }
            sleep(PAUSE).await;
        }
    }

    /// What has come of a press by now, and whether nothing more is waited for. What it brought in
    /// front of the user's window goes behind it again.
    fn after(&self, pressed: &Pressed) -> Result<(After, bool), Failure> {
        let windows = self.desk.windows()?;
        let named = reference_to(&pressed.window);
        let is_closed = !windows.iter().any(|window| reference_to(window) == named);
        let is_asked = self.asks_for_the_person(&windows);
        let is_alone = self.changes.load(Ordering::SeqCst) == pressed.change;
        let mut came = pressed.came(&windows, self.has_user_acted(pressed.at));
        if let Came::InTheWay { now, .. } = came {
            // Whatever else Eileen does in the meantime may have brought it there.
            came = Came::Other(now);
            if is_alone {
                lock(&self.raisers).note(&pressed.raiser);
                let was = front(&pressed.before).filter(|_| !is_asked);
                let back = |was: &WindowInfo| {
                    // Another press sees by this that it did not bring that one forward itself.
                    self.changes.fetch_add(1, Ordering::SeqCst);
                    self.control.focus(was.hwnd, BACK).unwrap_or(false)
                };
                came = was.map(back).map_or(came, |is_back| Came::InTheWay { now, is_back });
            }
        }
        let is_late = self.now().0.saturating_sub(pressed.at.0) >= nanos(SETTLES);
        let is_over = came != Came::Nothing || pressed.is_where_they_are() || is_late || !is_alone;
        Ok((After { came, is_closed, is_asked }, is_over))
    }

    /// Whether the user may have touched the keyboard or the mouse since then.
    fn has_user_acted(&self, since: MonoTime) -> bool {
        let idle = self.input.user_idle_ms().ok();
        let passed = self.now().0.saturating_sub(since.0);
        idle.is_none_or(|idle| nanos(Duration::from_millis(idle.into())) <= passed)
    }
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

impl Aim {
    /// The element as its caller saw it.
    fn own(&self) -> Result<&ElementInfo, Failure> {
        let own = node(&self.read.tree, self.element.index);
        Ok(&own.ok_or(Stale::NoElement(self.element.index))?.info)
    }

    /// The nearest element around it that can be pressed too.
    fn container(&self) -> Option<&ElementInfo> {
        let around = ancestors(&self.read.tree, self.element.index);
        let mut around = around.filter_map(|index| node(&self.read.tree, index));
        around.find(|node| is_pressable(&node.info)).map(|node| &node.info)
    }
}

impl Pressed {
    /// Whether it was pressed in the app that the user is at.
    fn is_where_they_are(&self) -> bool {
        front(&self.before).is_none_or(|front| front.pid == self.window.pid)
    }

    /// What is in front among these windows, and how that came about.
    fn came(&self, windows: &[WindowInfo], has_user_acted: bool) -> Came {
        let (was, now) = (front(&self.before), front(windows));
        let (was, now) = (was.map(reference_to), now.map(reference_to));
        if was == now {
            return Came::Nothing;
        }
        let shows = |window: &WindowInfo| !window.is_minimized && !window.is_cloaked;
        let is_still_there =
            windows.iter().any(|window| shows(window) && Some(reference_to(window)) == was);
        let is_its_own = now.is_some_and(|now| now.pid == self.window.pid);
        let is_expected = self.is_where_they_are() && (self.is_wanted || is_its_own);
        let is_new = !self.before.iter().any(|window| Some(reference_to(window)) == now);
        // What was open before can be what the user has turned to in the meantime.
        let is_theirs = has_user_acted && !is_its_own && (now.is_none() || !is_new);
        if !is_still_there || is_expected || is_theirs {
            Came::Other(now)
        } else {
            Came::InTheWay { now, is_back: false }
        }
    }
}
