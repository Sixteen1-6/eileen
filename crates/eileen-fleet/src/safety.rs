//! Consent and desktop safety for attended and armed fleet runs (BUILD.md section 4.8).
//!
//! The caller supplies the approved settings and the desktop observations. No command line
//! is evidence of consent. A run grants no permission to spend model turns or upload results.

use std::time::Duration;

/// Two separate questions for the contributor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Opt in to running fleet scenarios.
    Fleet,
    /// Install the per-user nightly task.
    Nightly,
}

/// The contributor's settings and the interactive approval flow (section 2.11).
pub trait Consent {
    /// The saved value of `fleet.opt_in`.
    fn opted_in(&self) -> bool;
    /// Whether the contributor armed tonight or an approved schedule is due.
    fn armed(&self) -> bool;
    /// True only for the user's explicit approval of this question. Silence counts as no.
    fn confirm(&mut self, permission: Permission) -> bool;
    /// Persist the approved opt-in through the settings flow.
    fn save_opt_in(&mut self) -> Result<(), Refusal>;
    /// Create the approved Task Scheduler entry for this user.
    fn install_task(&mut self) -> Result<(), Refusal>;
}

/// Ask once, before an interactive request. A failed write cannot authorize a run.
pub fn opt_in(user: &mut impl Consent) -> Result<(), Refusal> {
    if user.opted_in() {
        return Ok(());
    }
    if !user.confirm(Permission::Fleet) {
        return Err(Refusal::NotOptedIn);
    }
    user.save_opt_in()
}

/// Request a nightly schedule. Joining the fleet alone leaves the scheduler untouched.
pub fn install_nightly(user: &mut impl Consent) -> Result<(), Refusal> {
    opt_in(user)?;
    if !user.confirm(Permission::Nightly) {
        return Err(Refusal::NightlyDeclined);
    }
    user.install_task()
}

/// What prompted a request to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// The user asked to run now.
    Attended,
    /// Tonight's run or a nightly task. Neither can prompt for consent.
    Armed,
}

/// A fresh desktop observation. Failed probes must return an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Default))]
#[expect(clippy::struct_excessive_bools, reason = "independent desktop signals can overlap")]
pub struct Conditions {
    /// Time since the last physical input.
    pub idle_for: Duration,
    /// The session is locked.
    pub locked: bool,
    /// A call is active.
    pub in_call: bool,
    /// Another app holds the microphone, even if no call was detected.
    pub mic_in_use_elsewhere: bool,
    /// A full-screen app owns the display.
    pub full_screen: bool,
}

/// The desktop and throwaway profile for this run.
pub trait Desktop {
    /// Keeps the display and system awake until dropped.
    type PowerRequest;

    /// Read the session and activity flags.
    fn conditions(&self) -> Result<Conditions, Refusal>;
    /// Count down with the "hands off for 10 minutes" notice, returning only when complete.
    fn countdown(&self) -> Result<(), Refusal>;
    /// Disable spoken approvals in the run's throwaway profile only.
    fn disable_voice_approval(&self) -> Result<(), Refusal>;
    /// Acquire both power requests together.
    fn keep_awake(&self) -> Result<Self::PowerRequest, Refusal>;
    /// Lock the workstation when an armed run ends.
    fn lock_workstation(&self) -> Result<(), Refusal>;
}

/// A decision to defer, skip or refuse a run, or a failed operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// No fleet consent.
    #[error("The contributor has not opted in to the fleet.")]
    NotOptedIn,
    /// No permission to register a recurring task.
    #[error("The contributor declined the nightly schedule.")]
    NightlyDeclined,
    /// No unattended run is due.
    #[error("The contributor has not armed this run.")]
    NotArmed,
    /// Try again with a fresh observation.
    #[error("Waiting for 30 minutes without physical input.")]
    WaitingForIdle,
    /// A locked desktop cannot run scenarios.
    #[error("skipped: locked")]
    Locked,
    /// The microphone is in use.
    #[error("A call is active or another app is using the microphone.")]
    InCall,
    /// Running would interrupt a full-screen app.
    #[error("An app is full screen.")]
    FullScreen,
    /// A required settings or desktop operation failed.
    #[error("Could not {0}.")]
    Unavailable(&'static str),
}

/// Events the runner forwards as they arrive, including during a scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A tier-2 approval request.
    TierTwo,
    /// Activity from a physical device, excluding the runner's injected input.
    PhysicalInput,
    /// A policy locked the session.
    SessionLocked,
    /// The last scenario ended, either normally or after cancellation.
    Finished,
}

/// What the runner must do next, or the outcome to record on [`Event::Finished`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Deny the request immediately without opening an approval window.
    Deny,
    /// Cancel the scenario immediately and record `user_became_active`.
    UserBecameActive,
    /// Cancel the scenario immediately and record `skipped: locked`.
    SkippedLocked,
    /// End the run normally.
    Complete,
}

/// The run ended, but the shell failed to secure the workstation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FinishError {
    /// Keep the outcome so the runner can still record a skip or physical input.
    #[error("The fleet run ended without locking the workstation. {source}")]
    Lock {
        /// The action that ended the run.
        action: Action,
        /// The shell failure.
        source: Refusal,
    },
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    Running,
    Stopping(Action),
    Ended(Result<Action, FinishError>),
}

/// One admitted run. Keep it alive until the scenario stops. Dropping an armed run early
/// makes a best-effort lock request and releases power.
#[derive(Debug)]
#[must_use]
pub struct Run<'a, D: Desktop> {
    desktop: &'a D,
    power: Option<D::PowerRequest>,
    phase: Phase,
}

impl<'a, D: Desktop> Run<'a, D> {
    /// Check consent and the desktop at the point of use. Waiting never holds power.
    pub fn start(start: Start, user: &mut impl Consent, desktop: &'a D) -> Result<Self, Refusal> {
        if start == Start::Attended {
            opt_in(user)?;
        }
        start.check(user, desktop)?;
        let power = match start {
            Start::Attended => {
                desktop.countdown()?;
                None
            }
            Start::Armed => Some(desktop.keep_awake()?),
        };
        desktop.disable_voice_approval()?;
        // The user may have returned during setup. A refusal here drops the power request
        // without locking the workstation, because the run never started.
        start.check(user, desktop)?;
        Ok(Self { desktop, power, phase: Phase::Running })
    }

    /// On the first stop action, cancel the scenario immediately. Send [`Event::Finished`]
    /// only once it has stopped. That event locks an armed session, releases power and
    /// returns the original stop reason, even if the lock failed.
    pub fn event(&mut self, event: Event) -> Result<Action, FinishError> {
        let action = match (self.phase, event) {
            (Phase::Ended(result), _) => return result,
            (_, Event::TierTwo) => return Ok(Action::Deny),
            (Phase::Stopping(reason), _) => reason,
            (Phase::Running, Event::PhysicalInput) => Action::UserBecameActive,
            (Phase::Running, Event::SessionLocked) => Action::SkippedLocked,
            (Phase::Running, Event::Finished) => Action::Complete,
        };
        if event != Event::Finished {
            self.phase = Phase::Stopping(action);
            return Ok(action);
        }
        let ended =
            self.finish().map(|()| action).map_err(|source| FinishError::Lock { action, source });
        self.phase = Phase::Ended(ended);
        ended
    }

    fn finish(&mut self) -> Result<(), Refusal> {
        if let Some(_power) = self.power.take() {
            self.desktop.lock_workstation()?;
        }
        Ok(())
    }
}

impl<D: Desktop> Drop for Run<'_, D> {
    fn drop(&mut self) {
        // A normal end reports a lock failure through event. An early return is best effort.
        let _ignored = self.finish();
    }
}

impl Start {
    fn check(self, user: &impl Consent, desktop: &impl Desktop) -> Result<(), Refusal> {
        if !user.opted_in() {
            return Err(Refusal::NotOptedIn);
        }
        if self == Self::Armed && !user.armed() {
            return Err(Refusal::NotArmed);
        }
        let state = desktop.conditions()?;
        if state.locked {
            Err(Refusal::Locked)
        } else if state.in_call || state.mic_in_use_elsewhere {
            Err(Refusal::InCall)
        } else if state.full_screen {
            Err(Refusal::FullScreen)
        } else if self == Self::Armed && state.idle_for < Duration::from_mins(30) {
            Err(Refusal::WaitingForIdle)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use super::{
        Action, Conditions, Consent, Desktop, Event, FinishError, Permission, Refusal, Run, Start,
        install_nightly, opt_in,
    };

    #[derive(Default)]
    struct Contributor {
        opted_in: bool,
        armed: bool,
        questions: Vec<Permission>,
        answers: Vec<Permission>,
        saves: usize,
        save_error: Option<Refusal>,
        tasks: usize,
    }

    impl Consent for Contributor {
        fn opted_in(&self) -> bool {
            self.opted_in
        }

        fn armed(&self) -> bool {
            self.armed
        }

        fn confirm(&mut self, permission: Permission) -> bool {
            self.questions.push(permission);
            self.answers.contains(&permission)
        }

        fn save_opt_in(&mut self) -> Result<(), Refusal> {
            self.saves += 1;
            if let Some(error) = self.save_error {
                return Err(error);
            }
            self.opted_in = true;
            Ok(())
        }

        fn install_task(&mut self) -> Result<(), Refusal> {
            self.tasks += 1;
            Ok(())
        }
    }

    #[test]
    fn opt_in_is_saved_once_and_nightly_needs_its_own_yes() {
        let mut user = Contributor::default();
        assert_eq!(install_nightly(&mut user), Err(Refusal::NotOptedIn));
        assert_eq!(user.questions, [Permission::Fleet]);
        assert_eq!((user.saves, user.tasks), (0, 0));

        user.answers.push(Permission::Fleet);
        opt_in(&mut user).unwrap();
        assert_eq!(install_nightly(&mut user), Err(Refusal::NightlyDeclined));
        assert_eq!((user.saves, user.tasks), (1, 0));

        user.answers.push(Permission::Nightly);
        install_nightly(&mut user).unwrap();
        assert_eq!((user.saves, user.tasks), (1, 1));
        assert_eq!(
            user.questions,
            [Permission::Fleet, Permission::Fleet, Permission::Nightly, Permission::Nightly]
        );
    }

    #[test]
    fn failed_opt_in_write_blocks_attended_runs_and_nightly_installation() {
        let error = Refusal::Unavailable("save fleet consent");
        let mut user = Contributor {
            answers: vec![Permission::Fleet, Permission::Nightly],
            save_error: Some(error),
            ..Contributor::default()
        };
        let screen = Screen::default();

        assert_eq!(Run::start(Start::Attended, &mut user, &screen).unwrap_err(), error);
        assert_eq!(screen.countdowns.get(), 0);
        assert!(!screen.voice_disabled.get());
        assert!(!user.opted_in());

        assert_eq!(install_nightly(&mut user), Err(error));
        assert_eq!(user.questions, [Permission::Fleet, Permission::Fleet]);
        assert_eq!((user.saves, user.tasks), (2, 0));
        assert!(!user.opted_in());
    }

    #[derive(Debug, Default)]
    struct Screen {
        conditions: Cell<Conditions>,
        after_setup: Cell<Option<Conditions>>,
        countdowns: Cell<u32>,
        voice_disabled: Cell<bool>,
        voice_error: Option<Refusal>,
        power: Rc<Cell<bool>>,
        locks: Cell<u32>,
        lock_error: Option<Refusal>,
    }

    impl Screen {
        fn finish_setup(&self) {
            if let Some(next) = self.after_setup.take() {
                self.conditions.set(next);
            }
        }
    }

    #[derive(Debug)]
    struct Power(Rc<Cell<bool>>);

    impl Drop for Power {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }

    impl Desktop for Screen {
        type PowerRequest = Power;

        fn conditions(&self) -> Result<Conditions, Refusal> {
            Ok(self.conditions.get())
        }

        fn countdown(&self) -> Result<(), Refusal> {
            self.countdowns.update(|count| count + 1);
            self.finish_setup();
            Ok(())
        }

        fn disable_voice_approval(&self) -> Result<(), Refusal> {
            if let Some(error) = self.voice_error {
                return Err(error);
            }
            self.voice_disabled.set(true);
            Ok(())
        }

        fn keep_awake(&self) -> Result<Self::PowerRequest, Refusal> {
            assert!(!self.power.replace(true), "one power request at a time");
            self.finish_setup();
            Ok(Power(Rc::clone(&self.power)))
        }

        fn lock_workstation(&self) -> Result<(), Refusal> {
            self.locks.update(|count| count + 1);
            self.lock_error.map_or(Ok(()), Err)
        }
    }

    fn armed_user() -> Contributor {
        Contributor { opted_in: true, armed: true, ..Contributor::default() }
    }

    fn idle_screen() -> Screen {
        let idle = Conditions { idle_for: Duration::from_mins(30), ..Conditions::default() };
        Screen { conditions: Cell::new(idle), ..Screen::default() }
    }

    #[test]
    fn armed_runs_never_prompt_or_start_on_opt_in_alone() {
        let mut user = Contributor::default();
        let screen = Screen::default();
        assert_eq!(Run::start(Start::Armed, &mut user, &screen).unwrap_err(), Refusal::NotOptedIn);
        user.opted_in = true;
        assert_eq!(Run::start(Start::Armed, &mut user, &screen).unwrap_err(), Refusal::NotArmed);
        assert!(user.questions.is_empty(), "no interactive consent while unattended");
        assert!(!screen.power.get(), "no power request before admission");
        assert_eq!(screen.locks.get(), 0);
    }

    #[test]
    fn attended_runs_recheck_after_the_countdown() {
        let mut user = Contributor::default();
        let screen = Screen::default();
        assert_eq!(
            Run::start(Start::Attended, &mut user, &screen).unwrap_err(),
            Refusal::NotOptedIn
        );
        assert_eq!(screen.countdowns.get(), 0);
        user.answers.push(Permission::Fleet);
        let mut run = Run::start(Start::Attended, &mut user, &screen).unwrap();
        assert_eq!(screen.countdowns.get(), 1);
        assert!(!screen.power.get(), "only armed runs request power");
        assert_eq!(run.event(Event::Finished), Ok(Action::Complete));
        assert_eq!(screen.locks.get(), 0);

        screen.after_setup.set(Some(Conditions { locked: true, ..Conditions::default() }));
        assert_eq!(Run::start(Start::Attended, &mut user, &screen).unwrap_err(), Refusal::Locked);
        assert_eq!(screen.countdowns.get(), 2);
        assert_eq!(user.saves, 1);
    }

    #[test]
    fn locked_or_busy_desktops_block_both_starts() {
        let screen = Screen::default();
        let idle = Conditions { idle_for: Duration::from_mins(30), ..Conditions::default() };
        for (conditions, reason) in [
            (Conditions { locked: true, ..idle }, Refusal::Locked),
            (Conditions { in_call: true, ..idle }, Refusal::InCall),
            (Conditions { mic_in_use_elsewhere: true, ..idle }, Refusal::InCall),
            (Conditions { full_screen: true, ..idle }, Refusal::FullScreen),
        ] {
            screen.conditions.set(conditions);
            for start in [Start::Attended, Start::Armed] {
                assert_eq!(Run::start(start, &mut armed_user(), &screen).unwrap_err(), reason);
            }
        }
        assert_eq!(screen.countdowns.get(), 0);
        assert_eq!(screen.locks.get(), 0);
        assert!(!screen.power.get(), "a refusal leaves the desktop alone");
    }

    #[test]
    fn armed_runs_wait_thirty_minutes_and_lock_on_exit() {
        let screen = Screen::default();
        let mut user = armed_user();
        let mut conditions =
            Conditions { idle_for: Duration::from_millis(1_799_999), ..Conditions::default() };
        screen.conditions.set(conditions);
        assert_eq!(
            Run::start(Start::Armed, &mut user, &screen).unwrap_err(),
            Refusal::WaitingForIdle
        );
        assert!(!screen.power.get(), "waiting holds no power request");
        assert_eq!(screen.locks.get(), 0);

        conditions.idle_for += Duration::from_millis(1);
        screen.conditions.set(conditions);
        let mut run = Run::start(Start::Armed, &mut user, &screen).unwrap();
        assert!(screen.power.get(), "power held during the run");
        assert_eq!(screen.countdowns.get(), 0);
        assert_eq!(run.event(Event::Finished), Ok(Action::Complete));
        assert!(!screen.power.get(), "power released on completion");
        drop(run);
        assert_eq!(screen.locks.get(), 1);

        drop(Run::start(Start::Armed, &mut user, &screen).unwrap());
        assert!(!screen.power.get(), "power released on early return");
        assert_eq!(screen.locks.get(), 2);
    }

    #[test]
    fn input_during_power_setup_defers_the_run() {
        let screen = idle_screen();
        screen.after_setup.set(Some(Conditions::default()));
        let start = Run::start(Start::Armed, &mut armed_user(), &screen);
        assert_eq!(start.unwrap_err(), Refusal::WaitingForIdle);
        assert!(!screen.power.get(), "a deferred run lets go of the request");
        assert_eq!(screen.locks.get(), 0);
    }

    #[test]
    fn voice_setup_failure_blocks_both_starts() {
        let error = Refusal::Unavailable("disable voice approval");
        let screen = Screen { voice_error: Some(error), ..idle_screen() };
        for start in [Start::Attended, Start::Armed] {
            assert_eq!(Run::start(start, &mut armed_user(), &screen).unwrap_err(), error);
            assert!(!screen.power.get(), "no power held on failure");
            assert_eq!(screen.locks.get(), 0);
        }
    }

    #[test]
    fn armed_abort_holds_power_and_defers_lock_until_the_scenario_stops() {
        for (event, action) in [
            (Event::PhysicalInput, Action::UserBecameActive),
            (Event::SessionLocked, Action::SkippedLocked),
        ] {
            let screen = idle_screen();
            let mut run = Run::start(Start::Armed, &mut armed_user(), &screen).unwrap();

            assert_eq!(run.event(event), Ok(action));
            assert_eq!(screen.locks.get(), 0, "the runner must get the stop action first");
            assert!(screen.power.get(), "the scenario is still stopping");
            assert_eq!(run.event(Event::TierTwo), Ok(Action::Deny));
            assert_eq!(run.event(Event::SessionLocked), Ok(action));
            assert_eq!(screen.locks.get(), 0);
            assert!(screen.power.get());

            assert_eq!(run.event(Event::Finished), Ok(action));
            assert!(!screen.power.get());
            assert_eq!(run.event(Event::Finished), Ok(action));
            drop(run);
            assert_eq!(screen.locks.get(), 1);
        }
    }

    #[test]
    fn a_failed_lock_keeps_the_stop_reason() {
        let error = Refusal::Unavailable("lock the workstation");
        let screen = Screen { lock_error: Some(error), ..idle_screen() };
        let mut run = Run::start(Start::Armed, &mut armed_user(), &screen).unwrap();
        assert_eq!(run.event(Event::PhysicalInput), Ok(Action::UserBecameActive));
        assert!(screen.power.get());
        assert_eq!(screen.locks.get(), 0);
        let stopped = run.event(Event::Finished);
        assert_eq!(
            stopped,
            Err(FinishError::Lock { action: Action::UserBecameActive, source: error })
        );
        assert_eq!(run.event(Event::Finished), stopped);
        assert!(!screen.power.get(), "release power even when the lock fails");
        assert_eq!(screen.locks.get(), 1);
        let mut other = Run::start(Start::Armed, &mut armed_user(), &screen).unwrap();
        assert_ne!(other.event(Event::Finished), stopped, "completion differs from a user abort");
    }

    #[test]
    fn tier_two_is_denied_and_stops_are_final() {
        for start in [Start::Attended, Start::Armed] {
            for (event, action) in [
                (Event::PhysicalInput, Action::UserBecameActive),
                (Event::SessionLocked, Action::SkippedLocked),
            ] {
                let screen = idle_screen();
                let mut run = Run::start(start, &mut armed_user(), &screen).unwrap();
                assert!(screen.voice_disabled.get(), "no spoken approval in a fleet run");
                assert_eq!(run.event(Event::TierTwo), Ok(Action::Deny));
                assert_eq!(run.event(Event::TierTwo), Ok(Action::Deny));
                assert_eq!(run.event(event), Ok(action));
                assert_eq!(run.event(Event::Finished), Ok(action));
                assert!(!screen.power.get(), "stopping releases power");
                assert_eq!(screen.locks.get(), u32::from(start == Start::Armed));
            }
        }
    }
}
