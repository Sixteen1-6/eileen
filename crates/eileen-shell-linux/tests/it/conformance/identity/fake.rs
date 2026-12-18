//! The suite on `FakeMachineIdentity`, which reads no OS: it answers the id a test sets, so the
//! stage stands in for an OS by setting it, and a kept case here shows only that the fake gives
//! back what it was given on every read. It has no error to answer (CS17), so the unreadable
//! store's case is unchecked.

use eileen_platform::FakeMachineIdentity;

use super::suite::{self, IdentityStage};
use super::verdict::{Lacks, Verdict};

/// The id the stage gives the fake.
const ID: &str = "0123456789abcdef0123456789abcdef";

/// What the fake lacks for the unreadable store (CS17).
const NO_ERROR: &str = "an unreadable store: FakeMachineIdentity has no error to answer";

/// `FakeMachineIdentity`, whose id is what the OS holds.
#[derive(Debug, Default)]
struct OnTheFake {
    identity: FakeMachineIdentity,
}

impl IdentityStage for OnTheFake {
    type Identity = FakeMachineIdentity;

    fn identity(&self) -> &FakeMachineIdentity {
        &self.identity
    }

    fn holds_an_id(&mut self) -> Result<(), Lacks> {
        self.identity.id = Some(ID.to_owned());
        Ok(())
    }

    fn store_unreadable(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_ERROR))
    }
}

#[test]
fn every_read_gives_the_same_id() {
    let verdict = suite::every_read_gives_the_same_id(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the id the stage set, on each read");
}

#[test]
fn an_unreadable_store_answers_an_error_never_none() {
    let mut stage = OnTheFake::default();
    let verdict = suite::an_unreadable_store_answers_an_error_never_none(&mut stage);
    // FIXME(CS17): checked once the fake can answer an error.
    assert_eq!(verdict, Verdict::Unchecked(NO_ERROR), "the id read, and nothing to spoil");
}
