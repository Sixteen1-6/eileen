//! The conformance suite of `ShellHost` (BUILD.md section 3.4; docs/LINUX.md section 6): toasts,
//! keeping the session awake, the session's lock state and the request to lock it, the tray,
//! global hotkeys, the input watch and the sign-in entry. One case per rule of the trait's docs,
//! of the docs of the types it takes and gives (`TrayState`, `ShellInputEvent`, `Subscription`),
//! and of BUILD.md section 2.1 rule 2 for a call to another process that takes no deadline, each
//! named after its rule and citing its source, generic over the trait and run on a
//! [`ShellStage`], the place it runs in. It names no type of any one OS and takes and gives plain
//! data, so it moves to `eileen-platform` unchanged, for every implementation to run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks. A stage whose
//! services answer in their own time waits for the state a step expects, with no timer of its
//! own: a state that never comes holds the case until the test harness's timeout. The one case
//! that reads the clock times a call against the deadline its stage names, give or take
//! [`ANSWER_SLACK`].

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use eileen_contracts::core_io::{KeyEdge, Toast};
use eileen_platform::{ShellHost, ShellInputEvent, Subscription, TrayItem, TrayState, VirtualKey};
use eileen_stdx::clock::{Clock, system};

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// Where a case runs: the implementation, and the desktop's services around it, which the stage
/// reads, and drives as the session's own programs and its user would.
pub trait ShellStage {
    /// The implementation under test.
    type Shell: ShellHost;

    /// The implementation.
    fn shell(&self) -> &Self::Shell;

    /// The title and body of the last toast the desktop's notification surface took, `None`
    /// before any. A stage whose surface reports in its own time waits for the next one.
    fn last_toast(&mut self) -> Result<Option<(String, String)>, Lacks>;

    /// How many of Eileen's power requests keep the system from sleeping. A stage whose service
    /// counts in its own time waits until it reads `settled`; one that reads at once answers what
    /// it reads.
    fn system_holds(&mut self, settled: u32) -> Result<u32, Lacks>;

    /// How many of Eileen's power requests keep the display on, as [`Self::system_holds`] counts.
    fn display_holds(&mut self, settled: u32) -> Result<u32, Lacks>;

    /// The session locks, or unlocks, as its screen locker does.
    fn session_locks(&mut self, locked: bool) -> Result<(), Lacks>;

    /// How many times the session has been asked to lock.
    fn lock_asks(&mut self) -> Result<u32, Lacks>;

    /// The trays the desktop's tray host shows for the implementation, each by the name the host
    /// knows it by, with what it shows: the mute state, the tooltip and the menu, top to bottom,
    /// each item with its label, its check mark and the id a click on it reports.
    fn trays(&mut self) -> Result<Vec<(String, TrayState)>, Lacks>;

    /// The desktop's tray host stops answering, as one that has hung, before the implementation
    /// has shown it anything; answers the deadline the implementation gives a call meanwhile.
    fn tray_host_hangs(&mut self) -> Result<Duration, Lacks>;

    /// The desktop grants every global shortcut and input watch the implementation asks for, as
    /// its user does who accepts the desktop's dialog.
    fn shortcuts_granted(&mut self) -> Result<(), Lacks>;

    /// The user presses `chord` and lets it go, wherever the focus is; answers the id of the
    /// hotkey the implementation heard. A stage whose desktop binds in its own time waits for a
    /// bind that holds the chord, and then for the press to be heard.
    fn press_chord(&mut self, chord: &str) -> Result<u32, Lacks>;

    /// Another app takes `chord` as its own global hotkey.
    fn another_app_takes(&mut self, chord: &str) -> Result<(), Lacks>;

    /// The user presses the dictation key `key` (`KeyEdge::Down`) or lets it go (`Up`). A stage
    /// whose desktop binds in its own time first waits for a bind that holds the key.
    fn dictation_key(&mut self, key: VirtualKey, edge: KeyEdge) -> Result<(), Lacks>;

    /// The user moves a physical device, as a mouse.
    fn physical_input(&mut self) -> Result<(), Lacks>;

    /// Whether the OS starts Eileen when its user signs in, as it reads Eileen's entry.
    fn runs_at_sign_in(&mut self) -> Result<bool, Lacks>;
}

/// How a stage counts holds: [`ShellStage::system_holds`] or [`ShellStage::display_holds`].
type Holds<S> = fn(&mut S, u32) -> Result<u32, Lacks>;

/// The chord and id of the hotkey the cases register: mute, as BUILD.md section 2.9 has it.
const CHORD: &str = "ctrl+alt+m";
const HOTKEY: u32 = 7;

/// The dictation key the cases watch: Caps Lock (`VK_CAPITAL`).
const DICTATION_KEY: VirtualKey = VirtualKey(0x14);

/// How many events a case's input sink keeps unread, at most: far more than any case causes.
const SINK_BOUND: usize = 16;

/// What a case finds when the input sink's channel ends: the implementation dropped the sink.
const ENDED: &str = "the input watch ended its sink while it was subscribed";

/// How long past its deadline a call may answer: one that gives up at its deadline, as BUILD.md
/// section 2.1 rule 2 lets it, answers a moment later, the time a loaded runner takes to wake the
/// caller's thread. Far less than any deadline a stage names.
const ANSWER_SLACK: Duration = Duration::from_millis(200);

/// `toast`: "Shows a toast." The desktop's notification surface takes it, with its title and its
/// body.
pub fn toast_shows_the_toast<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let toast = Toast {
            title: "Build finished".to_owned(),
            body: "All 12 tests passed".to_owned(),
            job: None,
        };
        stage.shell().toast(&toast).map_err(failed("toast"))?;
        let shown = stage.last_toast()?;
        let sent = (toast.title, toast.body);
        check(shown.as_ref() == Some(&sent), || format!("the surface took {shown:?}, not {sent:?}"))
    })
}

/// `keep_awake`: "a display-required and system-required power request", which `PowerRequest`
/// releases when it drops. The system does not sleep while it lives, and may once it drops.
pub fn keep_awake_holds_the_system_until_the_request_drops<S: ShellStage>(
    stage: &mut S,
) -> Verdict {
    held_until_dropped(stage, S::system_holds, "system holds")
}

/// `keep_awake`, display required: the display stays on while the request lives, and may turn
/// off once it drops.
pub fn keep_awake_holds_the_display_until_the_request_drops<S: ShellStage>(
    stage: &mut S,
) -> Verdict {
    held_until_dropped(stage, S::display_holds, "display holds")
}

/// `PowerRequest`: dropping it "releases the request", that one: a request taken beside it holds
/// on.
pub fn dropping_a_power_request_releases_it_alone<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let first = stage.shell().keep_awake().map_err(failed("keep_awake"))?;
        let second = stage.shell().keep_awake().map_err(failed("keep_awake"))?;
        holding(stage, S::system_holds, 2, "system holds with two requests")?;
        drop(first);
        holding(stage, S::system_holds, 1, "system holds once the first dropped")?;
        drop(second);
        holding(stage, S::system_holds, 0, "system holds once both dropped")
    })
}

/// `session_locked`: "Whether the session is locked." It reads the session's state as the session
/// changes it, unlocked and locked.
pub fn session_locked_reads_the_session_lock_state<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        for locked in [false, true] {
            stage.session_locks(locked)?;
            let read = stage.shell().session_locked().map_err(failed("session_locked"))?;
            check(read == locked, || format!("a session locked {locked} read locked {read}"))?;
        }
        Ok(())
    })
}

/// `lock_workstation`: "Locks the workstation." The session is asked to lock, once for the call;
/// its screen locker does the locking.
pub fn lock_workstation_asks_the_session_to_lock<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let before = stage.lock_asks()?;
        stage.shell().lock_workstation().map_err(failed("lock_workstation"))?;
        let after = stage.lock_asks()?;
        check(after == before + 1, || format!("{before} lock requests, then {after}"))
    })
}

/// `set_tray`: "Shows the tray state": `TrayState`'s mute state, its tooltip and its menu, "top to
/// bottom", each `TrayItem` with its label, its check mark and the id "a click reports back". The
/// desktop's tray host shows no tray of the implementation's before the call, and one after it,
/// showing that state.
pub fn set_tray_shows_the_state<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let sent = listening();
        let shown = shown_first(stage, &sent)?;
        check(matches!(shown.as_slice(), [(_, tray)] if *tray == sent), || {
            format!("the host shows {shown:?}, not one tray showing {sent:?}")
        })
    })
}

/// `set_tray`, once more: "Shows the tray state", in the tray the host already shows. The same
/// tray, by the host's name for it, shows the new state, with no other beside it.
pub fn set_tray_again_shows_the_new_state_in_the_same_tray<S: ShellStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let first = shown_first(stage, &listening())?;
        let [(name, _shown)] = first.as_slice() else {
            return Err(Verdict::Broken(format!("the host shows {first:?}, not one tray")));
        };
        let sent = muted();
        stage.shell().set_tray(sent.clone()).map_err(failed("set_tray again"))?;
        let shown = stage.trays()?;
        check(matches!(shown.as_slice(), [(again, tray)] if again == name && *tray == sent), || {
            format!("the host shows {shown:?}, not {name} alone showing {sent:?}")
        })
    })
}

/// BUILD.md section 2.1 rule 2: "Every call to another process has a deadline", and `set_tray`,
/// which takes none, calls the desktop's tray host. While the host hangs, the call answers by the
/// deadline the stage names, give or take [`ANSWER_SLACK`], whatever it answers: one that gives
/// up at the deadline with `DeadlineExceeded` keeps the rule.
pub fn set_tray_answers_within_its_deadline_while_the_host_hangs<S: ShellStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let deadline = stage.tray_host_hangs()?;
        let clock = system();
        let start = clock.mono();
        let answer = stage.shell().set_tray(listening());
        let took = Duration::from_nanos(clock.mono().0.saturating_sub(start.0));
        check(took <= deadline.saturating_add(ANSWER_SLACK), || {
            format!(
                "set_tray answered {answer:?} after {took:?}, past its deadline of {deadline:?} \
                 and the suite's slack of {ANSWER_SLACK:?}"
            )
        })
    })
}

/// `register_hotkey`: "Registers a global hotkey." Once the desktop grants it, a press of its
/// chord, wherever the focus is, is heard as the hotkey's id.
pub fn register_hotkey_hears_a_press_of_its_chord<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.shortcuts_granted()?;
        stage.shell().register_hotkey(CHORD, HOTKEY).map_err(failed("register_hotkey"))?;
        let heard = stage.press_chord(CHORD)?;
        check(heard == HOTKEY, || format!("{CHORD} was heard as hotkey {heard}, not {HOTKEY}"))
    })
}

/// `register_hotkey`: it "fails if another app owns the chord".
pub fn register_hotkey_fails_for_a_chord_another_app_owns<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.another_app_takes(CHORD)?;
        let answer = stage.shell().register_hotkey(CHORD, HOTKEY);
        check(answer.is_err(), || {
            format!("registering {CHORD}, which another app owns, answered {answer:?}")
        })
    })
}

/// `watch_input`: its sink takes "edges of the configured dictation key", as
/// `ShellInputEvent::DictationKey`: a press goes down, and its release up.
pub fn watch_input_takes_the_dictation_keys_edges<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.shortcuts_granted()?;
        let (_watch, events) = watching(stage)?;
        for edge in [KeyEdge::Down, KeyEdge::Up] {
            stage.dictation_key(DICTATION_KEY, edge)?;
            let taken = next_edge(&events)?;
            check(taken == edge, || {
                format!("a key that went {edge:?} reached the sink {taken:?}")
            })?;
        }
        Ok(())
    })
}

/// `watch_input`: its sink takes "a timestamp of the last physical input", as
/// `ShellInputEvent::PhysicalActivity`: "The user moved a physical device".
pub fn watch_input_takes_physical_activity<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.shortcuts_granted()?;
        let (_watch, events) = watching(stage)?;
        stage.physical_input()?;
        loop {
            match events.recv() {
                Ok(ShellInputEvent::PhysicalActivity) => return Ok(()),
                Ok(ShellInputEvent::DictationKey(_)) => {}
                Err(_ended) => return Err(Verdict::Broken(ENDED.to_owned())),
            }
        }
    })
}

/// `watch_input`: its sink takes "edges of the configured dictation key and a timestamp of the
/// last physical input, nothing else" (`ShellHost::watch_input`; `ShellInputEvent`'s "nothing
/// else"). A registered hotkey's chord, pressed and let go while the dictation key is held,
/// brings the sink no edge: it takes the dictation key's Down, its Up, and the next press's Down
/// and Up, in that order and with none between, so a chord's edges that reach it show out of
/// turn, both of them or either one. Activity may come between: it is the sink's.
pub fn watch_input_takes_nothing_but_the_dictation_key_and_activity<S: ShellStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        stage.shortcuts_granted()?;
        stage.shell().register_hotkey(CHORD, HOTKEY).map_err(failed("register_hotkey"))?;
        let (_watch, events) = watching(stage)?;
        let mut chord_pressed = false;
        for edge in [KeyEdge::Down, KeyEdge::Up, KeyEdge::Down, KeyEdge::Up] {
            stage.dictation_key(DICTATION_KEY, edge)?;
            let taken = next_edge(&events)?;
            check(taken == edge, || {
                let after = if chord_pressed { ", the chord pressed before" } else { "" };
                format!("the sink took {taken:?} where the dictation key went {edge:?}{after}")
            })?;
            if !chord_pressed {
                // While the key is held; what the stage heard is the hotkey case's to judge.
                let _heard = stage.press_chord(CHORD)?;
                chord_pressed = true;
            }
        }
        Ok(())
    })
}

/// `Subscription`: "dropping it unsubscribes". The dictation key's edges after the drop reach a
/// watch still there, and the watch that dropped has taken none of them.
pub fn dropping_the_input_watch_ends_its_calls<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.shortcuts_granted()?;
        let (dropped, gone) = watching(stage)?;
        let (_kept, events) = watching(stage)?;
        drop(dropped);
        // The second edge reaches the kept watch once the first has reached every watch there.
        for edge in [KeyEdge::Down, KeyEdge::Up] {
            stage.dictation_key(DICTATION_KEY, edge)?;
            let taken = next_edge(&events)?;
            check(taken == edge, || {
                format!("a key that went {edge:?} reached the sink {taken:?}")
            })?;
        }
        let late: Vec<ShellInputEvent> = gone
            .try_iter()
            .filter(|event| matches!(event, ShellInputEvent::DictationKey(_)))
            .collect();
        check(late.is_empty(), || format!("the dropped watch's sink still took {late:?}"))
    })
}

/// `set_run_at_sign_in`: "Adds or removes the `HKCU` Run entry", on Linux "the XDG autostart entry
/// under the home folder" (BUILD.md section 3.4). After a call with `on` the OS starts Eileen when
/// its user signs in, and after one without it does not, whatever it did before.
pub fn set_run_at_sign_in_adds_and_removes_the_entry<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        for on in [true, true, false, false] {
            stage.shell().set_run_at_sign_in(on).map_err(failed("set_run_at_sign_in"))?;
            let runs = stage.runs_at_sign_in()?;
            check(runs == on, || {
                format!("after set_run_at_sign_in({on}), runs at sign-in: {runs}")
            })?;
        }
        Ok(())
    })
}

/// The hold case's steps: none held, one while a request lives, none once it drops.
fn held_until_dropped<S: ShellStage>(stage: &mut S, holds: Holds<S>, what: &str) -> Verdict {
    verdict(|| {
        holding(stage, holds, 0, &format!("{what} before any request"))?;
        let request = stage.shell().keep_awake().map_err(failed("keep_awake"))?;
        holding(stage, holds, 1, &format!("{what} while the request lives"))?;
        drop(request);
        holding(stage, holds, 0, &format!("{what} once the request dropped"))
    })
}

/// A step that holds when the stage counts `expected` holds.
fn holding<S: ShellStage>(
    stage: &mut S,
    holds: Holds<S>,
    expected: u32,
    what: &str,
) -> Result<(), Verdict> {
    let counted = holds(stage, expected)?;
    check(counted == expected, || format!("{counted} {what}, not {expected}"))
}

/// The tray while Eileen listens: a mute toggle, off, and a plain item.
fn listening() -> TrayState {
    TrayState {
        muted: false,
        tooltip: "Listening".to_owned(),
        menu: vec![item("mute", "Mute", Some(false)), item("quit", "Quit", None)],
    }
}

/// The tray once muted: each field changed, the toggle on, an item added and a label changed.
fn muted() -> TrayState {
    TrayState {
        muted: true,
        tooltip: "Muted".to_owned(),
        menu: vec![
            item("mute", "Unmute", Some(true)),
            item("about", "About Eileen", None),
            item("quit", "Quit Eileen", None),
        ],
    }
}

/// A menu item.
fn item(id: &str, label: &str, checked: Option<bool>) -> TrayItem {
    TrayItem { id: id.to_owned(), label: label.to_owned(), checked }
}

/// The trays the host shows once the first `set_tray` has shown `sent`, after a step that holds
/// when it showed none before.
fn shown_first<S: ShellStage>(
    stage: &mut S,
    sent: &TrayState,
) -> Result<Vec<(String, TrayState)>, Verdict> {
    let before = stage.trays()?;
    check(before.is_empty(), || format!("the host showed {before:?} before any call"))?;
    stage.shell().set_tray(sent.clone()).map_err(failed("set_tray"))?;
    Ok(stage.trays()?)
}

/// An input watch on the cases' dictation key, and where its sink sends each event.
fn watching<S: ShellStage>(
    stage: &S,
) -> Result<(Subscription, Receiver<ShellInputEvent>), Verdict> {
    let (sender, events) = sync_channel(SINK_BOUND);
    let sink = Box::new(move |event| {
        // A full channel drops the event: no case causes that many.
        let _ignored = sender.try_send(event);
    });
    let watch = stage.shell().watch_input(DICTATION_KEY, sink).map_err(failed("watch_input"))?;
    Ok((watch, events))
}

/// The next dictation-key edge `events` takes, passing over physical activity, which a key's
/// press may bring beside it.
fn next_edge(events: &Receiver<ShellInputEvent>) -> Result<KeyEdge, Verdict> {
    loop {
        match events.recv() {
            Ok(ShellInputEvent::DictationKey(edge)) => return Ok(edge),
            Ok(ShellInputEvent::PhysicalActivity) => {}
            Err(_ended) => return Err(Verdict::Broken(ENDED.to_owned())),
        }
    }
}
