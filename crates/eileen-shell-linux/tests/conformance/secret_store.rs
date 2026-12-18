//! The conformance suite of `SecretStore` (BUILD.md sections 2.12 and 3.4; docs/LINUX.md section
//! 6): one case per rule of the trait's docs, of BUILD.md section 2.12 for a secret's text, which
//! is "never in config files, logs or model-visible text", and of section 2.1 rule 2 for a call to
//! another process that takes no deadline, each named after its rule and citing its source,
//! generic over the trait and run on a [`SecretStage`], the place it runs in. It names no type of
//! any one OS and takes and gives plain data and `SecretString`s, read through `secrecy`, which
//! `eileen-platform` depends on already, so it moves there unchanged, for every implementation to
//! run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks. The trait's docs do
//! not say which names a store takes (finding CS18 in docs/wp/WP10-linux.md), so no case asks for
//! an empty name or one an OS's service cannot hold: every name here is lowercase ASCII letters
//! and hyphens, as `deepseek` is. No verdict shows a value a store gave back unless it is one of
//! the suite's own: on a real service a broken store may give any. The one case that reads the
//! clock times each call against the deadline its stage names, give or take [`ANSWER_SLACK`].

use std::fmt::Debug;
use std::time::Duration;

use eileen_platform::{PlatformError, SecretStore, SecretString};
use eileen_stdx::clock::{Clock, system};
use secrecy::ExposeSecret;

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// Where a case runs: the implementation, the credential service behind it, which the stage drives
/// as the OS and its user would, and the log the implementation writes to, which the stage reads.
pub trait SecretStage {
    /// The implementation under test, with the `Debug` form a log line that names it shows.
    type Store: SecretStore + Debug;

    /// The implementation.
    fn store(&self) -> &Self::Store;

    /// Every span and event the implementation logged, on any thread, while `calls` ran on it,
    /// each as one line of text with its name and all its fields. A stage that cannot hear the
    /// implementation's log lacks it.
    fn logged(&mut self, calls: &mut dyn FnMut(&Self::Store)) -> Result<Vec<String>, Lacks>;

    /// The credential service refuses every call from now on, as a locked keyring does.
    fn service_refuses(&mut self) -> Result<(), Lacks>;

    /// The credential service stops answering, as one that has hung; answers the deadline the
    /// implementation gives a call meanwhile, at least [`SHORTEST_DEADLINE`].
    fn service_hangs(&mut self) -> Result<Duration, Lacks>;
}

/// The names the cases store under.
const NAME: &str = "eileen-conformance";
const OTHER_NAME: &str = "eileen-conformance-other";

/// A name no case stores under.
const NEVER_SET: &str = "eileen-conformance-never-set";

/// The values the cases store: text a user could paste as a key, with a space and letters outside
/// ASCII, so a store that keeps only part of a value is seen. Each is unlike the others and unlike
/// anything a log line or a `Debug` form holds of its own.
const VALUE: &str = "sk-conformance-7Qv2 \u{e9}t\u{e9}";
const NEW_VALUE: &str = "sk-conformance-Xr91 \u{fc}ber";
const OTHER_VALUE: &str = "sk-conformance-other-4Lm8";
const VALUES: [&str; 3] = [VALUE, NEW_VALUE, OTHER_VALUE];

/// How long past its deadline a call may answer: one that gives up at its deadline, as BUILD.md
/// section 2.1 rule 2 lets it, answers a moment later, the time a loaded runner takes to wake the
/// caller's thread.
const ANSWER_SLACK: Duration = Duration::from_millis(200);

/// The shortest deadline a stage may name for the hung service: five times [`ANSWER_SLACK`], so a
/// call that answers within the slack is at most a fifth late, never twice or three times its
/// deadline. The `ShellHost` suite's Linux stage times its hung tray host with the same 1 s.
const SHORTEST_DEADLINE: Duration = ANSWER_SLACK.saturating_mul(5);

/// A value as the trait takes it.
fn secret(value: &str) -> SecretString {
    SecretString::from(value)
}

/// The text of what `get` gave, if any.
fn exposed(got: Option<&SecretString>) -> Option<&str> {
    got.map(ExposeSecret::expose_secret)
}

/// What `got` holds, for a verdict: the value only when it is one of the suite's own.
fn said(got: Option<&SecretString>) -> String {
    match exposed(got) {
        None => "none".to_owned(),
        Some(value) if VALUES.contains(&value) => format!("{value:?}"),
        Some(value) => format!("a value of {} bytes the case did not set", value.len()),
    }
}

/// A step that holds when `get` of `name` gives `expected`, `None` for no secret at all.
fn holds<S: SecretStore>(store: &S, name: &str, expected: Option<&str>) -> Result<(), Verdict> {
    let got = store.get(name).map_err(failed("get"))?;
    check(exposed(got.as_ref()) == expected, || {
        format!("get of {name:?} gave {}, not {expected:?}", said(got.as_ref()))
    })
}

/// A step that holds when none of `texts`, which `what` names, holds a value the cases set.
fn none_shows_a_value(what: &str, texts: &[String]) -> Result<(), Verdict> {
    let shown = texts.iter().find(|text| VALUES.iter().any(|value| text.contains(value)));
    shown.map_or(Ok(()), |text| {
        Err(Verdict::Broken(format!("{what} holds a value the case set: {text}")))
    })
}

/// `set`: "Stores `value` under `name`", and `get`: "The secret stored under `name`". The value
/// got is the value set, every character of it.
pub fn get_gives_back_the_value_set<S: SecretStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let store = stage.store();
        store.set(NAME, &secret(VALUE)).map_err(failed("set"))?;
        holds(store, NAME, Some(VALUE))
    })
}

/// `get`: the secret stored under `name`, "if any". A name nothing was stored under gives none,
/// not an error.
pub fn get_of_a_name_never_set_gives_none<S: SecretStage>(stage: &mut S) -> Verdict {
    verdict(|| holds(stage.store(), NEVER_SET, None))
}

/// `set`: "Stores `value` under `name`, replacing what was there." The value set last is the one
/// got.
pub fn set_replaces_what_was_stored_under_the_name<S: SecretStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let store = stage.store();
        store.set(NAME, &secret(VALUE)).map_err(failed("set"))?;
        store.set(NAME, &secret(NEW_VALUE)).map_err(failed("set again"))?;
        holds(store, NAME, Some(NEW_VALUE))
    })
}

/// "Secrets by name": `set`, `get` and `delete` each reach the secret under the name they are
/// given, and no other. Two names keep their own values while one is set again and removed.
pub fn each_name_keeps_its_own_secret<S: SecretStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let store = stage.store();
        store.set(NAME, &secret(VALUE)).map_err(failed("set"))?;
        store.set(OTHER_NAME, &secret(OTHER_VALUE)).map_err(failed("set the other"))?;
        holds(store, NAME, Some(VALUE))?;
        holds(store, OTHER_NAME, Some(OTHER_VALUE))?;
        store.set(NAME, &secret(NEW_VALUE)).map_err(failed("set again"))?;
        holds(store, OTHER_NAME, Some(OTHER_VALUE))?;
        store.delete(NAME).map_err(failed("delete"))?;
        holds(store, OTHER_NAME, Some(OTHER_VALUE))
    })
}

/// `delete`: "Removes the secret under `name`". Once removed, `get` gives none.
pub fn delete_removes_the_secret<S: SecretStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let store = stage.store();
        store.set(NAME, &secret(VALUE)).map_err(failed("set"))?;
        store.delete(NAME).map_err(failed("delete"))?;
        holds(store, NAME, None)
    })
}

/// `delete`: "removing a missing one is not an error": neither a name nothing was stored under,
/// nor a secret removed already.
pub fn deleting_a_missing_secret_is_not_an_error<S: SecretStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let store = stage.store();
        store.delete(NEVER_SET).map_err(failed("delete of a name never set"))?;
        store.set(NAME, &secret(VALUE)).map_err(failed("set"))?;
        store.delete(NAME).map_err(failed("delete"))?;
        store.delete(NAME).map_err(failed("delete again"))
    })
}

/// BUILD.md section 2.12: secrets "are never in config files, logs or model-visible text". While
/// a value is stored, read, replaced and removed, no span or event the implementation logs holds
/// it.
pub fn no_secret_reaches_the_log<S: SecretStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let mut answered: Result<(), Verdict> = Ok(());
        let lines = stage.logged(&mut |store| answered = store_read_replace_remove(store))?;
        answered?;
        none_shows_a_value("the log", &lines)
    })
}

/// The calls whose log [`no_secret_reaches_the_log`] reads.
fn store_read_replace_remove<S: SecretStore>(store: &S) -> Result<(), Verdict> {
    store.set(NAME, &secret(VALUE)).map_err(failed("set"))?;
    holds(store, NAME, Some(VALUE))?;
    store.set(NAME, &secret(NEW_VALUE)).map_err(failed("set again"))?;
    holds(store, NAME, Some(NEW_VALUE))?;
    store.delete(NAME).map_err(failed("delete"))
}

/// BUILD.md section 2.12: secrets are never in logs, and a log line that names the store shows its
/// `Debug` form. With a value stored, neither form of the store's `Debug` holds it.
pub fn the_stores_debug_shows_no_secret<S: SecretStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.store().set(NAME, &secret(VALUE)).map_err(failed("set"))?;
        let store = stage.store();
        none_shows_a_value("the store's Debug", &[format!("{store:?}"), format!("{store:#?}")])
    })
}

/// BUILD.md section 2.12: secrets are never in logs, and a caller logs the errors it is given.
/// While the credential service refuses, `set` answers an error, since nothing is stored, and no
/// error `set`, `get` or `delete` answers holds the value set before or the one refused, in its
/// `Display` or its `Debug` form.
pub fn a_refused_call_answers_an_error_that_shows_no_secret<S: SecretStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        stage.store().set(NAME, &secret(VALUE)).map_err(failed("set"))?;
        stage.service_refuses()?;
        let store = stage.store();
        let set = store.set(NAME, &secret(NEW_VALUE));
        check(set.is_err(), || "set answered Ok while the service refused every call".to_owned())?;
        let errors = [set.err(), store.get(NAME).err(), store.delete(NAME).err()];
        let shown: Vec<String> = errors
            .iter()
            .flatten()
            .flat_map(|error| [error.to_string(), format!("{error:?}")])
            .collect();
        none_shows_a_value("an error", &shown)
    })
}

/// BUILD.md section 2.1 rule 2: "Every call to another process has a deadline", and `get`, `set`
/// and `delete`, which take none, call the OS's credential service (section 3.4). While the
/// service hangs, each answers by the deadline the stage names, give or take [`ANSWER_SLACK`],
/// with `DeadlineExceeded`: "The call passed its deadline; the implementation abandoned it"
/// (`PlatformError`). Any other answer would say what a service that never answered did not. A
/// stage that names a deadline under [`SHORTEST_DEADLINE`] breaks the case, since the slack would
/// then let a call answer twice its deadline or later.
pub fn every_call_answers_by_its_deadline_while_the_service_hangs<S: SecretStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let deadline = stage.service_hangs()?;
        check(deadline >= SHORTEST_DEADLINE, || {
            format!(
                "the stage names a deadline of {deadline:?}, under the suite's shortest of \
                 {SHORTEST_DEADLINE:?}, so its slack of {ANSWER_SLACK:?} would let a late call pass"
            )
        })?;
        let store = stage.store();
        by_its_deadline("get", deadline, || store.get(NAME).map(drop))?;
        by_its_deadline("set", deadline, || store.set(NAME, &secret(VALUE)))?;
        by_its_deadline("delete", deadline, || store.delete(NAME))
    })
}

/// A step that holds when `call`, which `run` makes while the service hangs, answers
/// `DeadlineExceeded` by `deadline`, give or take [`ANSWER_SLACK`].
fn by_its_deadline(
    call: &str,
    deadline: Duration,
    run: impl FnOnce() -> Result<(), PlatformError>,
) -> Result<(), Verdict> {
    let clock = system();
    let start = clock.mono();
    let answer = run();
    let took = Duration::from_nanos(clock.mono().0.saturating_sub(start.0));
    check(took <= deadline.saturating_add(ANSWER_SLACK), || {
        format!(
            "{call} answered {answer:?} after {took:?}, past its deadline of {deadline:?} and the \
             suite's slack of {ANSWER_SLACK:?}"
        )
    })?;
    check(matches!(answer, Err(PlatformError::DeadlineExceeded { .. })), || {
        format!("{call} answered {answer:?} by its deadline, not DeadlineExceeded")
    })
}
