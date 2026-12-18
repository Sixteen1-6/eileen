//! The suite on `FakeSecretStore`, which keeps its secrets in memory, calls no credential service
//! and logs nothing. It does all its work on the calling thread, so the stage hears its log there.
//! It has no service to refuse, and no error a test can give it (CS18), nor one to hang, so the
//! cases of a refused call and of the deadline are unchecked here.

use std::time::Duration;

use eileen_platform::FakeSecretStore;
use eileen_trace::test_support::capture;

use super::suite::{self, SecretStage};
use super::verdict::{Lacks, Verdict};

/// What the fake lacks for the refused call (CS18).
const NO_REFUSAL: &str = "a service to refuse: FakeSecretStore keeps its secrets in memory, and \
                          no call of its fails";

/// What the fake lacks for the deadline.
const NO_SERVICE: &str = "a service to hang: FakeSecretStore calls no other process";

/// `FakeSecretStore`, as the stage's implementation and its service at once.
#[derive(Debug, Default)]
struct OnTheFake {
    store: FakeSecretStore,
}

impl SecretStage for OnTheFake {
    type Store = FakeSecretStore;

    fn store(&self) -> &FakeSecretStore {
        &self.store
    }

    fn logged(&mut self, calls: &mut dyn FnMut(&FakeSecretStore)) -> Result<Vec<String>, Lacks> {
        let ((), captured) = capture(|| calls(&self.store));
        let spans =
            captured.spans.iter().map(|span| format!("span {} {:?}", span.name, span.fields));
        let events = captured.events.iter().map(|event| {
            format!("{} {} {} {:?}", event.level, event.target, event.name, event.fields)
        });
        Ok(spans.chain(events).collect())
    }

    fn service_refuses(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_REFUSAL))
    }

    fn service_hangs(&mut self) -> Result<Duration, Lacks> {
        Err(Lacks(NO_SERVICE))
    }
}

#[test]
fn get_gives_back_the_value_set() {
    let verdict = suite::get_gives_back_the_value_set(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "a copy of the value, kept in memory");
}

#[test]
fn get_of_a_name_never_set_gives_none() {
    let verdict = suite::get_of_a_name_never_set_gives_none(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "no entry, so none");
}

#[test]
fn set_replaces_what_was_stored_under_the_name() {
    let verdict = suite::set_replaces_what_was_stored_under_the_name(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the map's entry replaced");
}

#[test]
fn each_name_keeps_its_own_secret() {
    let verdict = suite::each_name_keeps_its_own_secret(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "one entry per name");
}

#[test]
fn delete_removes_the_secret() {
    let verdict = suite::delete_removes_the_secret(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the entry removed");
}

#[test]
fn deleting_a_missing_secret_is_not_an_error() {
    let verdict = suite::deleting_a_missing_secret_is_not_an_error(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "removing no entry answers Ok");
}

#[test]
fn no_secret_reaches_the_log() {
    let verdict = suite::no_secret_reaches_the_log(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the fake logs nothing");
}

#[test]
fn the_stores_debug_shows_no_secret() {
    let verdict = suite::the_stores_debug_shows_no_secret(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "a SecretString's Debug is redacted");
}

#[test]
fn a_refused_call_answers_an_error_that_shows_no_secret() {
    let mut stage = OnTheFake::default();
    let verdict = suite::a_refused_call_answers_an_error_that_shows_no_secret(&mut stage);
    // FIXME(CS18): checked once the fake can be given an error to answer.
    assert_eq!(verdict, Verdict::Unchecked(NO_REFUSAL), "the value stored, then nothing refuses");
}

#[test]
fn every_call_answers_by_its_deadline_while_the_service_hangs() {
    let mut stage = OnTheFake::default();
    let verdict = suite::every_call_answers_by_its_deadline_while_the_service_hangs(&mut stage);
    assert_eq!(verdict, Verdict::Unchecked(NO_SERVICE), "the fake calls no other process");
}
