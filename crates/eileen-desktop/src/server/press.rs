//! What does something with one element of a window: `desktop_click_element` presses it, and
//! `desktop_set_value` puts a text into it. All that is said of a press here holds for both, and
//! `value` says what is particular to the second.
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
//!   `is_on` for what can be on or chosen, with a flag, `begun` for a press that its app is not done
//!   with, with the same flag where there is one, `gone` for what is not there any more, and else
//!   `answered`.
//! - **What has begun is seen through,** whether anybody waits for the answer or not, and whether the
//!   app gives one.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::Verification;
use eileen_contracts::desktop::{ElementInfo, Selector, WindowInfo, WindowRef};
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::jobs::{CallOrigin, Tier};
use eileen_contracts::tools::desktop::{
    ClickElementOutput, DesktopClickElement, DesktopSetValue, ElementRef, MouseButton,
    SetValueOutput,
};
use eileen_platform::{Deadline, ElementNode, PlatformError};
use eileen_rt::task;
use tokio::time::sleep;

use super::consent::{Asker, Control, Deed, Question, Touch, Yes};
use super::desk::front;
use super::inside::seen_in;
use super::notice::Shown;
use super::value::{Also, Holds, text_of};
use super::{Again, Failure, Reply, Shared, clean, lock, nanos, unsure, words};
use crate::categories::{WindowFacts, process_key};
use crate::guard::Refusal;
use crate::intent::{self, Action, Intent, intent};
use crate::recheck::{Chosen, Named, Refused, Stale, look_again, named};
use crate::refind::{TreeWindow, node, selector_for};
use crate::show::AppName;
use crate::snapshots::Read;
use crate::state::reference_to;
use crate::tiers::{Input, Reason, Target};
use crate::tree::{WHOLE_WINDOW, is_pressable, is_settable};

/// How long the app has to say whether the element is still what it was.
const GLANCE: Deadline = Deadline::after(Duration::from_secs(1));

/// How long it has to show the whole window again.
const LOOK: Deadline = Deadline::after(Duration::from_millis(2_500));

/// How long it has for the press.
const PRESS: Deadline = Deadline::after(Duration::from_secs(2));

/// How long it has for a text. The cursor goes into the field for that and back after it, and what the
/// app has made of the text shows a while later.
const SET: Deadline = Deadline::after(Duration::from_secs(3));

/// How long the user's window has to come back to the front.
const BACK: Deadline = Deadline::after(Duration::from_secs(1));

/// How long after a press another window that comes to the front counts as one that it brought there.
const SETTLES: Duration = Duration::from_millis(300);

/// How long before the last look a click of the user's can have come that shows only after it.
const JUST: Duration = Duration::from_millis(100);

/// The pause between two looks at the front.
const PAUSE: Duration = Duration::from_millis(50);

/// How old the last look at the windows may be when something is pressed.
const FRESH: Duration = Duration::from_millis(50);

/// The most controls that are remembered for having brought a window forward.
const MAX_RAISERS: usize = 64;

/// What a call does with the element that it names.
enum Act {
    /// It presses it.
    Press,
    /// It puts this text there, in the place of all that it holds.
    Set(String),
}

/// What a call wants done, and with which element.
pub(super) struct Wanted {
    hwnd: i64,
    element: Option<ElementRef>,
    selector: Option<Selector>,
    act: Act,
}

impl From<DesktopClickElement> for Wanted {
    fn from(DesktopClickElement { hwnd, element, selector }: DesktopClickElement) -> Self {
        Self { hwnd, element, selector, act: Act::Press }
    }
}

impl TryFrom<DesktopSetValue> for Wanted {
    type Error = Failure;

    fn try_from(call: DesktopSetValue) -> Result<Self, Failure> {
        let DesktopSetValue { hwnd, element, selector, value } = call;
        Ok(Self { hwnd, element, selector, act: Act::Set(text_of(&value)?) })
    }
}

/// What a call names, with the read that it names it in.
struct Aim {
    window: WindowRef,
    element: ElementRef,
    read: Read,
    act: Act,
}

/// A press that was made, or may have been.
struct Pressed {
    by: Arc<Asker>,
    window: WindowInfo,
    raiser: Raiser,
    /// Whether the user has just asked for it, or said yes to it.
    is_wanted: bool,
    /// The windows right before it, and when they were looked at.
    before: Vec<WindowInfo>,
    looked: MonoTime,
    /// What the platform found then, or why nobody knows what came of it.
    checked: Result<Verification, String>,
    done: MonoTime,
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
        /// Whether the user's window is back, when anybody knows.
        is_back: Option<bool>,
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

impl Act {
    /// That it can be done with an element that reads like this.
    fn fits(&self, own: &ElementInfo) -> Result<(), Failure> {
        match self {
            Self::Press if is_pressable(own) => Ok(()),
            Self::Press => Err(Failure::NotPressable),
            Self::Set(_) if own.is_password => Err(Failure::TheirsToType(Reason::PasswordField)),
            Self::Set(_) if is_settable(own) => Ok(()),
            Self::Set(_) => Err(Failure::NotSettable),
        }
    }

    /// What the rules judge it as.
    fn input(&self) -> Input<'_> {
        match self {
            Self::Press => Input::Invoke,
            Self::Set(text) => Input::Text(text),
        }
    }

    /// What the user says yes to.
    fn deed(&self, control: Control) -> Deed {
        match self {
            Self::Press => Deed::Press(control),
            Self::Set(text) => Deed::Set { field: control, text: Untrusted::new(text.clone()) },
        }
    }

    /// What they are shown before it.
    const fn shown(&self) -> Action<'static> {
        match self {
            Self::Press => Action::Click { button: MouseButton::Left, count: 1 },
            Self::Set(_) => Action::SetValue,
        }
    }
}

impl Shared {
    pub(super) async fn act_on(
        self: &Arc<Self>,
        caller: CallOrigin,
        yes: Option<Yes>,
        call: Wanted,
    ) -> Result<Reply, Failure> {
        let element = match named(&caller, call.element, call.selector.as_ref())? {
            Some(Named::Seen(element)) => element,
            Some(Named::Recorded(_)) => return Err(Failure::Recorded),
            None => return Err(Failure::NoElement),
        };
        let (by, waits) = Asker::new(caller, yes);
        let by = Arc::new(by);
        let judge = Arc::clone(&by);
        let aim = move |shared: &Self| shared.aim((call.hwnd, element), call.act, &judge);
        let (aim, intent) = self.apart(aim).await?;
        let shown = intent.and_then(|intent| self.notices.show(intent)).map(Arc::new);
        let aim = Arc::new(aim);
        loop {
            if let Some(shown) = &shown {
                shown.wait().await?;
            }
            let (aim, by, shown) = (Arc::clone(&aim), Arc::clone(&by), shown.clone());
            let shared = Arc::clone(self);
            let act = async move { shared.see_through(aim, by, shown).await };
            let done = task::spawn("desktop.act_on", act).await;
            match done.unwrap_or(Err(Failure::Broken)) {
                Ok(None) => {}
                Ok(Some(reply)) => return Ok(reply),
                Err(failure) => return waits.ended(Err(failure)),
            }
        }
    }

    /// Judges what a call wants, and gives what to show the user before it. Nothing is changed.
    fn aim(
        &self,
        (hwnd, element): (i64, ElementRef),
        act: Act,
        by: &Asker,
    ) -> Result<(Aim, Option<Intent>), Failure> {
        let read = lock(&self.snapshots).get(by.caller(), hwnd, element.snapshot_id).cloned()?;
        let window = self.desk.readable(hwnd)?;
        let aim = Aim { window: reference_to(&window), element, read, act };
        let chosen = self.chosen(&aim)?;
        aim.act.fits(aim.own()?)?;
        let found = self.again(&aim, &chosen, by)?;
        let (touch, _) = self.touch(&window, &aim, &chosen, by)?;
        let windows = self.leave(aim.window, by, touch)?;
        let info = ElementInfo { name: Untrusted::new(chosen.label()), ..found.info };
        let intent = self.intent(&windows, &aim, &info);
        Ok((aim, intent))
    }

    /// The element with all that its caller can have chosen it by.
    fn chosen<'a>(&'a self, aim: &'a Aim) -> Result<Chosen<'a>, Failure> {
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
        // A button without a name does what stands in it.
        let own = ElementInfo { name: Untrusted::new(chosen.label()), ..aim.own()?.clone() };
        let reached = chosen.reached();
        let target = Target {
            category: self.categories.classify(&facts),
            // Nobody reads yet which page of the settings shows, so it can be any.
            security_settings: self.categories.is_settings(&facts),
            element: Some(&own),
            is_content: chosen.is_content(),
            reached: &reached,
            app_allowed: by.is_the_user() || self.desktop_apps.contains(&process),
            ..Target::default()
        };
        let reasons = self.rules.assess(Tier::Reversible, &target, &aim.act.input()).reasons;
        if let Some(reason) = reasons.iter().find(|reason| reason.tier() == Tier::Blocked) {
            return Err(Failure::TheirsToType(*reason));
        }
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
        let question = Question::about(&window, aim.act.deed(control), reasons);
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

    /// What to show the user before it is done, when they can see the window.
    fn intent(&self, windows: &[WindowInfo], aim: &Aim, element: &ElementInfo) -> Option<Intent> {
        let window = windows.iter().find(|window| window.hwnd == aim.window.hwnd)?;
        let monitors = self.desk.monitors().unwrap_or_default();
        let app = AppName::from_executable(&window.process);
        let target = intent::Target { window, app: &app, element: Some(element), point: None };
        intent(aim.act.shown(), target, front(windows), &monitors)
    }

    /// Does it, and sees to what comes of that. There is no answer when somebody has begun to speak
    /// in the meantime, so that it has to wait again.
    async fn see_through(
        self: &Arc<Self>,
        aim: Arc<Aim>,
        by: Arc<Asker>,
        shown: Option<Arc<Shown>>,
    ) -> Result<Option<Reply>, Failure> {
        let judged = Arc::clone(&aim);
        let act = move |shared: &Self| shared.carry_out(&judged, &by, shown.as_deref());
        let Some(pressed) = self.apart(act).await?.map(Arc::new) else { return Ok(None) };
        // Whatever is not known of it by now, it was pressed.
        let after = self.settled(&pressed).await.ok();
        let checked = pressed.checked.as_ref().map_err(|why| Failure::Unsure(why.clone()))?;
        aim.reply(&pressed, checked, after).map(Some)
    }

    /// Judges it once more, as late as it can be, and does it unless it has to wait again.
    fn carry_out(
        &self,
        aim: &Aim,
        by: &Arc<Asker>,
        shown: Option<&Shown>,
    ) -> Result<Option<Pressed>, Failure> {
        let window = self.desk.readable(aim.window.hwnd)?;
        let chosen = self.chosen(aim)?;
        let (touch, raiser) = self.touch(&window, aim, &chosen, by)?;
        let is_old = |at: MonoTime| self.now().0.saturating_sub(at.0) > nanos(FRESH);
        let mut looked = self.now();
        let mut before = self.leave(aim.window, by, touch)?;
        let left_at = self.now();
        let mut found = self.again(aim, &chosen, by)?;
        let found_at = self.now();
        // The user can have turned to it while its app took its time, and the app can have gone on
        // while that was looked at once more.
        if is_old(left_at) {
            looked = self.now();
            before = self.leave(aim.window, by, touch)?;
            if is_old(found_at) {
                found = self.again(aim, &chosen, by)?;
            }
        }
        aim.act.fits(&found.info)?;
        if let Some(shown) = shown
            && !shown.begins()?
        {
            return Ok(None);
        }
        self.begin(by)?;
        let act = |patience| match &aim.act {
            Act::Press => self.automation.invoke(&found.handle, patience),
            Act::Set(text) => self.automation.set_value(&found.handle, text, patience),
        };
        let patience = if matches!(aim.act, Act::Press) { PRESS } else { SET };
        let checked = match self.desk.put(aim.window, patience, act)?.map_err(unsure) {
            // It can have been pressed all the same, so what comes of that is seen to.
            Err(Failure::Unsure(why)) => Err(why),
            checked => Ok(checked?),
        };
        if matches!(aim.act, Act::Set(_)) {
            let read = node(&aim.read.tree, aim.element.index).map(|own| own.handle.clone());
            let field = read.into_iter().chain([found.handle]);
            lock(&self.snapshots).typed(by.caller(), aim.element.snapshot_id, field);
        }
        let agreed = matches!(touch, Touch::Presses { is_wanted: true, .. });
        let is_wanted = agreed || by.is_the_user();
        let (by, done) = (Arc::clone(by), self.now());
        Ok(Some(Pressed { by, window, raiser, is_wanted, before, looked, checked, done }))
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
        let is_alone = pressed.by.is_alone();
        let since = MonoTime(pressed.looked.0.saturating_sub(nanos(JUST)));
        let mut came = pressed.came(&windows, self.has_user_acted(since));
        if let Came::InTheWay { now, .. } = came {
            // Whatever else Eileen does in the meantime may have brought it there.
            came = Came::Other(now);
            if is_alone {
                lock(&self.raisers).note(&pressed.raiser);
                let was = front(&pressed.before).filter(|_| !is_asked);
                let back = |was: &WindowInfo| {
                    let is_back = self.control.focus(was.hwnd, BACK);
                    let is_there = |now: &[WindowInfo]| {
                        front(now).map(reference_to) == Some(reference_to(was))
                    };
                    is_back.or_else(|_| self.desk.windows().map(|now| is_there(&now))).ok()
                };
                came = was.map(back).map_or(came, |is_back| Came::InTheWay { now, is_back });
            }
        }
        let is_late = self.now().0.saturating_sub(pressed.done.0) >= nanos(SETTLES);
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

impl Aim {
    /// The element as its caller saw it.
    fn own(&self) -> Result<&ElementInfo, Failure> {
        let own = node(&self.read.tree, self.element.index);
        Ok(&own.ok_or(Stale::NoElement(self.element.index))?.info)
    }

    /// The answer once it is done.
    fn reply(
        &self,
        Pressed { window, raiser, .. }: &Pressed,
        checked: &Verification,
        after: Option<After>,
    ) -> Result<Reply, Failure> {
        let within = TreeWindow { process: &window.process, class: &window.class };
        let selector = selector_for(&self.read.tree, self.element.index, within).ok();
        let (own, seen) = ((&*raiser.kind, &*raiser.name), seen_in(&self.read));
        let (reply, mut saw) = match &self.act {
            Act::Press => {
                let foreground_changed = after.is_none_or(|after| after.came != Came::Nothing);
                let output = ClickElementOutput { selector, foreground_changed };
                let told = words::pressed(own, window.hwnd, checked, after);
                (Reply::new(told, &output, seen)?, checked.observed.get().clone())
            }
            Act::Set(text) => {
                let holds = Holds::after(text, checked);
                let output = SetValueOutput { selector, verified: holds == Holds::It };
                let also = Also::after(checked);
                let told = words::set(own, window.hwnd, (text, &holds, &also), after);
                (Reply::new(told, &output, seen)?, holds.seen(text))
            }
        };
        clean(&mut saw);
        Ok(reply.checked(&checked.kind, saw))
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
        // What was open before can be what the user has turned to in the meantime, and in the app
        // that they are at they can have opened a new one.
        let is_at_it = was.map(|was| was.pid) == now.map(|now| now.pid);
        let is_theirs = has_user_acted && !is_its_own && (now.is_none() || !is_new || is_at_it);
        if !is_still_there || is_expected || is_theirs {
            Came::Other(now)
        } else {
            Came::InTheWay { now, is_back: None }
        }
    }
}
