//! What the log says of the shell ([`super`]'s doc, "The log"): `shell.mutes` and
//! `shell.unserved`, as `eileen-shell-win`'s component has them, from the neutral component's
//! [`ShellReport`]. The component's thread and the holders on the bridge's thread leave what they
//! learn in a [`News`], and the component's task writes it, so neither thread waits for the log
//! and nothing is written once the run ends.
//!
//! Each reason comes from the kind of the error alone, in words that say what to do where there
//! is something to do: never an error's own text, a toast's, a path or a bus name.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eileen_platform::PlatformError;
use eileen_platform::shell_component::{Mutes, ShellReport, Way};
use eileen_trace::names;
use tokio::sync::Notify;

use super::worth_another_try;
use crate::{BoundHotkey, DbusError, LinuxShellEvent, MUTE_HOTKEY, ShortcutId};

/// What the hotkey's errors name.
const HOTKEY: &str = "mute hotkey";
/// A shortcut the desktop has with no key of its own.
const NO_KEY: PlatformError = PlatformError::Refused { what: HOTKEY, reason: "it has no key" };
/// One the desktop left out of what it bound.
const LEFT_OUT: PlatformError = PlatformError::Refused { what: HOTKEY, reason: "it was left out" };
/// No chord to register.
const UNBOUND: PlatformError = PlatformError::NotFound { what: HOTKEY };
/// No watcher has the tray's item.
const NO_TRAY: PlatformError = PlatformError::Unavailable { what: "tray" };

/// What the shell has learned since the log last heard: the latest of each, so what came and went
/// before the task looked leaves no line.
#[derive(Default)]
pub(super) struct News {
    learned: Mutex<Learned>,
    come: Notify,
}

#[derive(Default)]
struct Learned {
    /// The hotkey, once the desktop has answered for it: bound, refused, or no portal there.
    hotkey: Option<Way>,
    /// The tray, once a watcher has taken the item, none has, or its call failed.
    tray: Option<Way>,
    /// What the log said last of the two.
    told: Option<Mutes>,
    /// Why the shell did not start, until the log has it.
    unstarted: Option<PlatformError>,
    /// Why a toast was not shown, until the log has it.
    unshown: Option<PlatformError>,
    /// Whether the last toast was not shown, so that the next one's failure is no news.
    toasts_fail: bool,
}

impl News {
    /// Takes in what `learn` changes, and wakes the task.
    fn learn(&self, learn: impl FnOnce(&mut Learned)) {
        learn(&mut self.learned());
        self.come.notify_one();
    }

    /// The lock, which nothing holds for longer than one change.
    fn learned(&self) -> MutexGuard<'_, Learned> {
        self.learned.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The shell did not start, for `why`.
    pub(super) fn unstarted(&self, why: PlatformError) {
        self.learn(|learned| learned.unstarted = Some(why));
    }

    /// The settings name no chord for the hotkey.
    pub(super) fn unbound(&self) {
        self.learn(|learned| learned.hotkey = Some(Way::Missing(UNBOUND)));
    }

    /// A try of the hotkey failed. One that did not says nothing yet: the desktop has the request,
    /// and [`Self::hears`] gets its answer.
    pub(super) fn hotkey_failed(&self, why: PlatformError) {
        self.learn(|learned| learned.hotkey = Some(Way::Missing(why)));
    }

    /// A call of the tray failed with no item on the bus. Once the item's holder has told where it
    /// stands ([`Self::tray_told`]), its word counts and this one does not.
    pub(super) fn tray_failed(&self, why: PlatformError) {
        self.learn(|learned| {
            learned.tray.get_or_insert(Way::Missing(why));
        });
    }

    /// A toast was shown, or not.
    pub(super) fn toast(&self, shown: Result<(), PlatformError>) {
        self.learn(|learned| {
            let failed_before = std::mem::replace(&mut learned.toasts_fail, shown.is_err());
            if let Err(why) = shown
                && !failed_before
            {
                learned.unshown = Some(why);
            }
        });
    }

    /// The sink for the desktop's answers to the hotkey, among the shell's events.
    pub(super) fn hears(self: &Arc<Self>) -> Arc<dyn Fn(LinuxShellEvent) + Send + Sync> {
        let news = Arc::clone(self);
        Arc::new(move |event| {
            let hotkey = match event {
                LinuxShellEvent::ShortcutsBound(bound) => bound_as(&bound),
                LinuxShellEvent::ShortcutsRefused(why) => Way::Missing(off(why)),
                LinuxShellEvent::Hotkey { .. } | LinuxShellEvent::TrayChoice(_) => return,
            };
            news.learn(|learned| learned.hotkey = Some(hotkey));
        })
    }

    /// The sink for whether a watcher has the tray's item.
    pub(super) fn tray_told(self: &Arc<Self>) -> Arc<dyn Fn(bool) + Send + Sync> {
        let news = Arc::clone(self);
        Arc::new(move |shown| {
            let tray = if shown { Way::Ready } else { Way::Missing(NO_TRAY) };
            news.learn(|learned| learned.tray = Some(tray));
        })
    }

    /// Writes each piece of news to the log as it comes. It never ends.
    pub(super) async fn write(&self) -> ! {
        loop {
            self.come.notified().await;
            let reports = self.learned().reports();
            reports.into_iter().flatten().for_each(log);
        }
    }
}

impl Learned {
    /// What the log has yet to hear.
    fn reports(&mut self) -> [Option<ShellReport>; 3] {
        let mutes = self.mutes().filter(|now| {
            self.told.as_ref().is_none_or(|told| {
                !(alike(&told.hotkey, &now.hotkey) && alike(&told.tray, &now.tray))
            })
        });
        if mutes.is_some() {
            self.told.clone_from(&mutes);
        }
        [
            self.unstarted.take().map(ShellReport::NotStarted),
            mutes.map(ShellReport::Mutes),
            self.unshown.take().map(ShellReport::NoToasts),
        ]
    }

    /// The two ways as they stand, once both have had an answer. A hotkey no tray stands beside
    /// only mutes: nothing shows the user that the core is muted.
    fn mutes(&self) -> Option<Mutes> {
        let (hotkey, tray) = (self.hotkey.clone()?, self.tray.clone()?);
        let alone = hotkey == Way::Ready && tray != Way::Ready;
        Some(Mutes { hotkey: if alone { Way::MutesOnly } else { hotkey }, tray })
    }
}

/// Whether `now` is no news after `told`: the same, or missing still for a reason that a later try
/// may end, whichever of them each try met.
fn alike(told: &Way, now: &Way) -> bool {
    match (told, now) {
        (Way::Missing(told), Way::Missing(now)) => {
            told == now || (worth_another_try(told) && worth_another_try(now))
        }
        _ => told == now,
    }
}

/// The hotkey as the desktop `bound` Eileen's shortcuts.
fn bound_as(bound: &[BoundHotkey]) -> Way {
    match bound.iter().find(|bound| bound.id == ShortcutId::Hotkey(MUTE_HOTKEY)) {
        Some(hotkey) if hotkey.trigger.get().is_empty() => Way::Missing(NO_KEY),
        Some(_) => Way::Ready,
        None => Way::Missing(LEFT_OUT),
    }
}

/// Why the desktop binds no shortcut now. A portal without `GlobalShortcuts` is none for the
/// hotkey, as `register_hotkey` has it, so `NotFound` stays [`UNBOUND`]'s.
fn off(why: DbusError) -> PlatformError {
    if let DbusError::NotFound { what } = why {
        return PlatformError::Unavailable { what };
    }
    why.into()
}

/// The hotkey's field.
fn hotkey_words(hotkey: &Way) -> String {
    let words = match hotkey {
        Way::Ready | Way::MutesOnly => return hotkey.to_string(),
        Way::Missing(PlatformError::Unavailable { .. }) => {
            "the desktop's portal for global shortcuts is not there: GNOME has it from version 48 on"
        }
        Way::Missing(PlatformError::DeadlineExceeded { .. } | PlatformError::Os { .. }) => {
            "the desktop's portal for global shortcuts did not answer in time"
        }
        Way::Missing(PlatformError::Io { .. }) => {
            "the desktop's portal for global shortcuts stopped serving it: start Eileen again if \
             it stays so"
        }
        Way::Missing(why) if *why == NO_KEY => {
            "the desktop names no key for it: choose one in its keyboard settings"
        }
        Way::Missing(PlatformError::Refused { .. }) => {
            "the desktop refused it, or its dialog was dismissed: start Eileen again to be asked \
             again"
        }
        Way::Missing(PlatformError::Invalid { .. }) => {
            "the desktop has no shortcut for the chord in the settings (hotkeys.mute): choose \
             another"
        }
        Way::Missing(PlatformError::NotFound { .. }) => {
            "the settings name no chord for it (hotkeys.mute)"
        }
    };
    words.to_owned()
}

/// The tray's field.
fn tray_words(tray: &Way) -> String {
    let words = match tray {
        Way::Ready | Way::MutesOnly => return tray.to_string(),
        Way::Missing(PlatformError::Unavailable { .. }) => {
            "no tray has taken Eileen's icon: on GNOME, the AppIndicator extension must be on"
        }
        Way::Missing(_) => "the desktop did not take the icon in time",
    };
    words.to_owned()
}

/// Why the shell did not start.
const fn unstarted_words(why: &PlatformError) -> &'static str {
    if let PlatformError::Unavailable { .. } = why {
        "there is no session bus: start Eileen from the desktop session"
    } else if let PlatformError::DeadlineExceeded { .. } = why {
        "the session bus did not answer in time"
    } else {
        "the session bus could not be used"
    }
}

/// Why a toast was not shown.
const fn unshown_words(why: &PlatformError) -> &'static str {
    if let PlatformError::Unavailable { .. } = why {
        "the desktop has no notification service"
    } else if let PlatformError::DeadlineExceeded { .. } = why {
        "the desktop's notification service did not answer in time"
    } else {
        "the desktop's notification service did not take it"
    }
}

/// Writes `report`, with the names, fields and levels Windows' component gives it.
fn log(report: ShellReport) {
    match report {
        ShellReport::NotStarted(why) => tracing::warn!(
            name: names::SHELL_UNSERVED,
            part = "shell",
            reason = unstarted_words(&why),
            "this run has no tray, no mute hotkey and no toasts",
        ),
        ShellReport::NoToasts(why) => tracing::warn!(
            name: names::SHELL_UNSERVED,
            part = "toasts",
            reason = unshown_words(&why),
            "a toast was not shown",
        ),
        ShellReport::Mutes(mutes) => {
            let (hotkey, tray) = (hotkey_words(&mutes.hotkey), tray_words(&mutes.tray));
            if mutes.hotkey == Way::Ready && mutes.tray == Way::Ready {
                tracing::info!(
                    name: names::SHELL_MUTES,
                    hotkey,
                    tray,
                    "the mute hotkey and the tray's mute item are there",
                );
            } else {
                tracing::warn!(
                    name: names::SHELL_MUTES,
                    hotkey,
                    tray,
                    "a way to mute and unmute is missing",
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::Untrusted;

    use super::*;

    /// The hotkey and the tray as the log is told of them; `None` for no line.
    fn told(news: &News) -> Option<(String, String)> {
        let [unstarted, mutes, unshown] = news.learned().reports();
        assert_eq!((unstarted, unshown), (None, None), "news of the hotkey and the tray alone");
        let Some(ShellReport::Mutes(mutes)) = mutes else { return None };
        Some((hotkey_words(&mutes.hotkey), tray_words(&mutes.tray)))
    }

    /// The mute hotkey as the desktop bound it, with `trigger`.
    fn bound(trigger: &str) -> LinuxShellEvent {
        let id = ShortcutId::Hotkey(MUTE_HOTKEY);
        let trigger = Untrusted::new(trigger.to_owned());
        LinuxShellEvent::ShortcutsBound(vec![BoundHotkey { id, trigger }])
    }

    /// Each kind of error has words of its own, which hold nothing of the error's.
    #[test]
    fn each_reason_is_told_by_its_kind_and_never_in_the_errors_own_words() {
        const SECRET: &str = "/home/sam/:1.42";
        let detail = || SECRET.to_owned();
        let unavailable = PlatformError::Unavailable { what: SECRET };
        let late = PlatformError::DeadlineExceeded { call: SECRET };
        let refused = PlatformError::Refused { what: SECRET, reason: SECRET };
        let invalid = PlatformError::Invalid { what: SECRET, detail: detail() };
        let io = PlatformError::Io { what: SECRET, detail: detail() };
        let hotkey = |why: &PlatformError| hotkey_words(&Way::Missing(why.clone()));
        let tray = |why: &PlatformError| tray_words(&Way::Missing(why.clone()));
        let told = [
            (hotkey(&unavailable), "GNOME has it from version 48 on"),
            (hotkey(&late), "did not answer in time"),
            (hotkey(&io), "stopped serving it"),
            (hotkey(&refused), "start Eileen again to be asked again"),
            (hotkey(&NO_KEY), "choose one in its keyboard settings"),
            (hotkey(&LEFT_OUT), "start Eileen again to be asked again"),
            (hotkey(&invalid), "choose another"),
            (hotkey(&UNBOUND), "the settings name no chord"),
            (tray(&unavailable), "the AppIndicator extension must be on"),
            (tray(&late), "did not take the icon in time"),
            (unstarted_words(&unavailable).to_owned(), "start Eileen from the desktop session"),
            (unstarted_words(&late).to_owned(), "did not answer in time"),
            (unstarted_words(&io).to_owned(), "could not be used"),
            (unshown_words(&unavailable).to_owned(), "no notification service"),
            (unshown_words(&late).to_owned(), "did not answer in time"),
            (unshown_words(&refused).to_owned(), "did not take it"),
        ];
        for (words, says) in told {
            assert!(words.contains(says), "{words}: not {says}");
            assert!(!words.contains(SECRET), "{words}: the error's own words");
        }
    }

    #[test]
    fn there_is_no_line_before_both_have_answered_and_none_for_a_try_that_fails_again() {
        let news = Arc::new(News::default());
        let (hears, tray) = (news.hears(), news.tray_told());
        news.hotkey_failed(PlatformError::Unavailable { what: HOTKEY });
        assert_eq!(told(&news), None, "the tray has yet to answer");
        tray(true);
        let (hotkey, shown) = told(&news).expect("both have answered");
        assert!(hotkey.contains("is not there"), "{hotkey}");
        assert_eq!(shown, "ready", "the tray");
        for again in [
            PlatformError::Unavailable { what: HOTKEY },
            PlatformError::DeadlineExceeded { call: HOTKEY },
        ] {
            news.hotkey_failed(again.clone());
            assert_eq!(told(&news), None, "a try that failed again: {again}");
        }
        hears(bound("Press Ctrl+Alt+M"));
        let ready = || Some(("ready".to_owned(), "ready".to_owned()));
        assert_eq!(told(&news), ready(), "a later try worked");
        hears(bound("Press Ctrl+Alt+K"));
        tray(true);
        assert_eq!(told(&news), None, "another key, and a new watcher, change neither");
        tray(false);
        tray(true);
        assert_eq!(told(&news), None, "it came back before the task looked");
    }

    #[test]
    fn a_hotkey_with_no_key_is_missing_and_one_left_out_too() {
        for (event, says) in [
            (bound(""), "names no key"),
            (LinuxShellEvent::ShortcutsBound(Vec::new()), "refused it"),
        ] {
            let news = Arc::new(News::default());
            news.tray_told()(true);
            news.hears()(event);
            let (hotkey, _tray) = told(&news).expect("both have answered");
            assert!(hotkey.contains(says), "{hotkey}: not {says}");
        }
    }

    #[test]
    fn a_tray_call_that_failed_late_does_not_take_back_what_the_holder_told() {
        let news = Arc::new(News::default());
        news.unbound();
        news.tray_told()(true);
        news.tray_failed(PlatformError::DeadlineExceeded { call: "tray" });
        let (_hotkey, tray) = told(&news).expect("both have answered");
        assert_eq!(tray, "ready", "the item is there, though the call gave up");
    }
}
