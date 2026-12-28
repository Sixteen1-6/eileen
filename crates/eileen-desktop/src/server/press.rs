//! What presses something in a window: `desktop_click_element`.
//!
//! - **What is pressed is what the caller saw.** They chose it in a read, and the window has gone on
//!   since. So the server looks again right before the press, and presses only when all still stands
//!   there that they can have chosen it by ([`crate::recheck`]). Otherwise the answer shows what is
//!   there now.
//! - **What sends, deletes or buys waits for the user's yes,** and so does the first press in an app
//!   that they have allowed nobody to control ([`crate::tiers`]).
//! - **The user sees it first, and can stop it** (`notice`), when they can see the window at all.
//! - **The window stays where it is among the others,** and the pointer where the user has it.
//! - **The answer says how the control stands since.** The platform names that in its `Verification`:
//!   `is_on` for what can be on or chosen, with a flag, `begun` for a press that its app is not done
//!   with, with the same flag where there is one, `gone` for what is not there any more, and else
//!   `answered`.

use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::desktop::{ElementInfo, WindowInfo, WindowRef};
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::jobs::{CallOrigin, Tier};
use eileen_contracts::tools::desktop::{
    ClickElementOutput, DesktopClickElement, ElementRef, MouseButton,
};
use eileen_platform::{Deadline, ElementNode, PlatformError};

use super::consent::{Asker, Control, Deed, Question, Touch, Yes};
use super::desk::front;
use super::inside::seen_in;
use super::notice::Shown;
use super::{Again, Failure, Reply, Shared, clean, lock, unsure, words};
use crate::categories::{WindowFacts, process_key};
use crate::guard::Refusal;
use crate::intent::{self, Action, Intent, intent};
use crate::recheck::{Chosen, Named, Refused, Stale, look_again, named};
use crate::refind::{TreeWindow, node, selector_for};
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

/// How old the last look at the windows may be when something is pressed.
const FRESH: Duration = Duration::from_millis(50);

/// What a call names, with the read that it names it in.
struct Aim {
    window: WindowRef,
    element: ElementRef,
    read: Read,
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
        let shown = intent.and_then(|intent| self.notices.show(intent)).map(Arc::new);
        let aim = Arc::new(aim);
        loop {
            if let Some(shown) = &shown {
                shown.wait().await?;
            }
            let (aim, by, shown) = (Arc::clone(&aim), Arc::clone(&by), shown.clone());
            let press = move |shared: &Self| shared.invoke(&aim, &by, shown.as_deref());
            match self.apart(press).await {
                Ok(None) => {}
                Ok(Some(reply)) => return Ok(reply),
                Err(failure) => return waits.ended(Err(failure)),
            }
        }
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
        let touch = self.touch(&window, &aim, &chosen, by)?;
        let windows = self.leave(aim.window, by, touch)?;
        let info = ElementInfo { name: Untrusted::new(chosen.label()), ..found.info };
        let intent = self.intent(&windows, hwnd, &info);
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
    ) -> Result<Touch<'static>, Failure> {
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
        Ok(Touch::Presses { is_wanted: by.has_just_agreed(question)? })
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

    /// Judges the press once more, as late as it can be, and makes it. There is no answer when
    /// somebody has begun to speak in the meantime, so that it has to wait again.
    fn invoke(
        &self,
        aim: &Aim,
        by: &Asker,
        shown: Option<&Shown>,
    ) -> Result<Option<Reply>, Failure> {
        let window = self.desk.readable(aim.window.hwnd)?;
        let chosen = self.chosen(aim)?;
        let touch = self.touch(&window, aim, &chosen, by)?;
        let is_old = |at: MonoTime| self.now().0.saturating_sub(at.0) > nanos(FRESH);
        let mut before = self.leave(aim.window, by, touch)?;
        let left_at = self.now();
        let mut found = self.again(aim, &chosen, by)?;
        let found_at = self.now();
        // The user can have turned to it while its app took its time, and the app can have gone on
        // while that was looked at once more.
        if is_old(left_at) {
            before = self.leave(aim.window, by, touch)?;
            if is_old(found_at) {
                found = self.again(aim, &chosen, by)?;
            }
        }
        if let Some(shown) = shown
            && !shown.begins()?
        {
            return Ok(None);
        }
        by.begin()?;
        let invoke = |patience| self.automation.invoke(&found.handle, patience);
        let checked = self.desk.put(aim.window, PRESS, invoke)?.map_err(unsure)?;
        // Whatever nobody can say after that, it was pressed.
        let now = self.desk.windows();
        let is_front = |now: &[WindowInfo]| front(now).map(reference_to);
        let within = TreeWindow { process: &window.process, class: &window.class };
        let output = ClickElementOutput {
            selector: selector_for(&aim.read.tree, aim.element.index, within).ok(),
            foreground_changed: now.is_ok_and(|now| is_front(&now) != is_front(&before)),
        };
        let own = (&*found.info.control_type, &*chosen.label());
        let text = words::pressed(own, window.hwnd, &checked);
        let mut saw = checked.observed.into_inner();
        clean(&mut saw);
        Ok(Some(Reply::new(text, &output, seen_in(&aim.read))?.checked(&checked.kind, saw)))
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
}
