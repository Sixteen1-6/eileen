//! The suite on `LinuxSecretStore` through a bridge on the private bus, against the fake Secret
//! Service of the store's own tests (`it::secrets`): a default collection, empty at the start,
//! that takes `plain` sessions alone. The test's thread calls the store as the core does,
//! blocking; the store drops before the fake and the bus.
//!
//! The stage refuses as a locked keyring does: it locks the fake's collection, which then lists
//! its items as locked and allows no change. It hangs the service by having the fake's service
//! object answer no call, and names the deadline its store was given, 1 s for that case. It hears
//! the store's log on every thread: the calls run on the bridge's thread, which logs to the
//! process's default, so the stage makes its capture that default for the rest of the process,
//! as it can once in a process; nextest runs each test in one of its own. So every case is
//! checked here, the two the fake cannot run included.

use std::time::Duration;

use eileen_dbus_linux::DEFAULT_DEADLINE;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_platform::Deadline;
use eileen_shell_linux::LinuxSecretStore;
use eileen_trace::test_support::capture;

use super::lines;
use super::suite::{self, SecretStage};
use super::verdict::{Lacks, Verdict};
use crate::secrets::{Fake, State, store_on};

/// The deadline of the stage whose service hangs: the suite's shortest, as the `ShellHost`
/// stage's hung tray host has, so the case is short.
const HUNG: Deadline = Deadline::after(Duration::from_secs(1));

/// What the stage lacks when another capture was made the process's default before.
const NO_DEFAULT_LOG: &str = "the bridge thread's log: the process's default log was set before, \
                              so the stage's capture cannot hear that thread";

/// `LinuxSecretStore` on a private bus, with the fake Secret Service it calls. The fields drop in
/// order: the store, then the fake, then the bus.
struct OnFakeService {
    store: LinuxSecretStore,
    deadline: Deadline,
    fake: Fake,
    _bus: PrivateBus,
}

impl OnFakeService {
    /// A stage whose store has the deadline of any trait method that takes none.
    fn new() -> Self {
        Self::within(DEFAULT_DEADLINE)
    }

    /// A stage whose store has `deadline`.
    fn within(deadline: Deadline) -> Self {
        let bus = PrivateBus::start();
        let fake = Fake::start(&bus, State::default());
        let store = store_on(&bus, deadline);
        Self { store, deadline, fake, _bus: bus }
    }
}

impl SecretStage for OnFakeService {
    type Store = LinuxSecretStore;

    fn store(&self) -> &LinuxSecretStore {
        &self.store
    }

    fn logged(&mut self, calls: &mut dyn FnMut(&LinuxSecretStore)) -> Result<Vec<String>, Lacks> {
        let store = &self.store;
        let (heard, captured) = capture(|| {
            let made_default = tracing::dispatcher::get_default(|capture| {
                tracing::dispatcher::set_global_default(capture.clone())
            });
            made_default.map(|()| calls(store))
        });
        heard.map_err(|_set_before| Lacks(NO_DEFAULT_LOG))?;
        Ok(lines(&captured))
    }

    fn service_refuses(&mut self) -> Result<(), Lacks> {
        self.fake.state().locked = true;
        Ok(())
    }

    fn service_hangs(&mut self) -> Result<Duration, Lacks> {
        self.fake.state().hangs = true;
        Ok(self.deadline.budget())
    }
}

#[test]
fn get_gives_back_the_value_set() {
    let verdict = suite::get_gives_back_the_value_set(&mut OnFakeService::new());
    assert_eq!(verdict, Verdict::Kept, "the value's UTF-8 bytes, in a plain session each way");
}

#[test]
fn get_of_a_name_never_set_gives_none() {
    let verdict = suite::get_of_a_name_never_set_gives_none(&mut OnFakeService::new());
    assert_eq!(verdict, Verdict::Kept, "the search finds no item, so none");
}

#[test]
fn set_replaces_what_was_stored_under_the_name() {
    let verdict = suite::set_replaces_what_was_stored_under_the_name(&mut OnFakeService::new());
    assert_eq!(verdict, Verdict::Kept, "CreateItem with replace, on the same attributes");
}

#[test]
fn each_name_keeps_its_own_secret() {
    let verdict = suite::each_name_keeps_its_own_secret(&mut OnFakeService::new());
    assert_eq!(verdict, Verdict::Kept, "one item per username attribute");
}

#[test]
fn delete_removes_the_secret() {
    let verdict = suite::delete_removes_the_secret(&mut OnFakeService::new());
    assert_eq!(verdict, Verdict::Kept, "every match deleted");
}

#[test]
fn deleting_a_missing_secret_is_not_an_error() {
    let verdict = suite::deleting_a_missing_secret_is_not_an_error(&mut OnFakeService::new());
    assert_eq!(verdict, Verdict::Kept, "no match, so nothing to delete");
}

#[test]
fn no_secret_reaches_the_log() {
    let verdict = suite::no_secret_reaches_the_log(&mut OnFakeService::new());
    assert_eq!(verdict, Verdict::Kept, "the store logs no value, on any thread");
}

#[test]
fn the_stores_debug_shows_no_secret() {
    let verdict = suite::the_stores_debug_shows_no_secret(&mut OnFakeService::new());
    assert_eq!(verdict, Verdict::Kept, "the store holds its bridge and settings, no value");
}

#[test]
fn a_refused_call_answers_an_error_that_shows_no_secret() {
    let mut stage = OnFakeService::new();
    let verdict = suite::a_refused_call_answers_an_error_that_shows_no_secret(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "Refused, locked, for each call");
}

#[test]
fn every_call_answers_by_its_deadline_while_the_service_hangs() {
    let mut stage = OnFakeService::within(HUNG);
    let verdict = suite::every_call_answers_by_its_deadline_while_the_service_hangs(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the bridge gives up on each job at the store's deadline");
}
