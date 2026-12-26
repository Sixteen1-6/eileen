//! The session registry and the caller decisions, on every OS, with tokens from a counter and
//! the calling process's facts written out by hand.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::core_io::ShimRole;
use eileen_contracts::ids::WorkerSessionId;
use eileen_supervisor::ipc::{JobKey, PeerFacts};

use crate::paths::place::Grounds;

use super::{
    CALL_ID_BYTES, CallerRefusal, LET_THROUGH, OpenError, OsRandom, RandomFailed, Role, Sessions,
    TOKEN_BYTES, TokenSource, hook_caller, other_caller,
};

const PIPE: &str = "eileen-dispatch-test";

/// Gives the nth token the bytes `32 n`, `32 n + 1` and so on, so every position differs and
/// two tokens never match.
#[derive(Default)]
struct Counter(AtomicU8);

impl TokenSource for Counter {
    fn fill(&self, bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        let first = self.0.fetch_add(1, Ordering::Relaxed).wrapping_mul(32);
        for (byte, n) in bytes.iter_mut().zip(first..) {
            *byte = n;
        }
        Ok(())
    }
}

/// A generator that always fails.
struct Broken;

impl TokenSource for Broken {
    fn fill(&self, _bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        Err(RandomFailed)
    }
}

fn ws(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

fn registry() -> Sessions {
    Sessions::new(47_615, PIPE.to_owned(), Arc::new(Counter::default()))
}

#[test]
fn an_open_session_gets_both_endpoints_with_distinct_hex_tokens() {
    let sessions = registry();
    let (hook, shim) = sessions.open(ws(1), ShimRole::Worker(ws(1)), Grounds::default()).unwrap();
    assert_eq!(hook.port, 47_615);
    assert_eq!(hook.path, format!("v1/hooks/claude/{}", ws(1)), "the path names the ws_ id");
    assert_eq!(shim.pipe, PIPE, "every session shares the one dispatcher pipe");
    for token in [hook.token.expose(), shim.token.expose()] {
        assert_eq!(token.len(), 64, "32 bytes as hex");
        assert!(token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    }
    let hex = |from: u8| {
        (from..from + 32).fold(String::new(), |mut text, b| {
            write!(text, "{b:02x}").unwrap();
            text
        })
    };
    assert_eq!(hook.token.expose(), hex(0), "each byte in order, high digit first");
    assert_eq!(shim.token.expose(), hex(32));
    assert_eq!(sessions.len(), 1);
}

#[test]
fn each_role_a_spec_gives_registers_and_no_other_does() {
    let sessions = registry();
    sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap();
    sessions.open(ws(2), ShimRole::Librarian, Grounds::default()).unwrap();
    sessions.open(ws(3), ShimRole::Worker(ws(3)), Grounds::default()).unwrap();
    for (n, role) in [(4, ShimRole::Worker(ws(5))), (6, ShimRole::Session), (7, ShimRole::Dev)] {
        assert_eq!(
            sessions.open(ws(n), role, Grounds::default()),
            Err(OpenError::Role),
            "{role:?}"
        );
    }
    assert_eq!(sessions.len(), 3, "a refused role registers nothing");
}

#[test]
fn a_hook_token_opens_only_its_own_session_with_its_role() {
    let sessions = registry();
    let (brain, brain_shim) = sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap();
    let (worker, _) = sessions.open(ws(2), ShimRole::Worker(ws(2)), Grounds::default()).unwrap();
    let (librarian, _) = sessions.open(ws(3), ShimRole::Librarian, Grounds::default()).unwrap();

    assert_eq!(sessions.hook_role(ws(1), brain.token.expose()), Some(Role::Brain));
    assert_eq!(sessions.hook_role(ws(2), worker.token.expose()), Some(Role::Worker));
    assert_eq!(sessions.hook_role(ws(3), librarian.token.expose()), Some(Role::Librarian));

    assert_eq!(sessions.hook_role(ws(1), worker.token.expose()), None, "another session's token");
    assert_eq!(sessions.hook_role(ws(1), brain_shim.token.expose()), None, "the shim's token");
    assert_eq!(sessions.hook_role(ws(1), ""), None, "no token");
    assert_eq!(
        sessions.hook_role(ws(1), brain.token.expose().get(..63).unwrap()),
        None,
        "a prefix"
    );
    assert_eq!(sessions.hook_role(ws(9), brain.token.expose()), None, "a session never opened");
}

#[test]
fn a_shim_token_names_its_own_session_and_role() {
    let sessions = registry();
    let (hook, brain) = sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap();
    let (_, librarian) = sessions.open(ws(2), ShimRole::Librarian, Grounds::default()).unwrap();
    let (_, worker) = sessions.open(ws(3), ShimRole::Worker(ws(3)), Grounds::default()).unwrap();
    assert_eq!(sessions.shim_session(brain.token.expose()), Some((ws(1), Role::Brain)));
    assert_eq!(sessions.shim_session(librarian.token.expose()), Some((ws(2), Role::Librarian)));
    assert_eq!(sessions.shim_session(worker.token.expose()), Some((ws(3), Role::Worker)));
    assert_eq!(sessions.shim_session(hook.token.expose()), None, "the hook's token");
    assert_eq!(sessions.shim_session(""), None, "no token");
}

#[test]
fn the_os_generator_mints_tokens_that_differ() {
    let sessions = Sessions::new(47_615, PIPE.to_owned(), Arc::new(OsRandom));
    let (hook, shim) = sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap();
    let (hook, shim) = (hook.token.expose().to_owned(), shim.token.expose().to_owned());
    assert_ne!(hook, shim, "two mints differ");
    for token in [&hook, &shim] {
        assert_eq!(token.len(), 64);
        assert_ne!(token.as_str(), "0".repeat(64), "the generator filled the bytes");
    }
}

#[test]
fn a_closed_session_s_tokens_open_nothing_and_it_can_open_again() {
    let sessions = registry();
    let grounds = Grounds { cwd: r"C:\job".to_owned(), ..Grounds::default() };
    let (hook, shim) = sessions.open(ws(1), ShimRole::Worker(ws(1)), grounds.clone()).unwrap();
    let kept = sessions.hook_session(ws(1), hook.token.expose()).map(|(_, kept)| kept);
    assert_eq!(kept.as_deref(), Some(&grounds), "kept beside its tokens");
    assert_eq!(
        sessions.open(ws(1), ShimRole::Worker(ws(1)), Grounds::default()),
        Err(OpenError::AlreadyOpen)
    );
    sessions.close(ws(1));
    sessions.close(ws(1));
    assert!(sessions.is_empty(), "closing twice, or a session holding nothing, does nothing");
    assert_eq!(sessions.hook_role(ws(1), hook.token.expose()), None);
    assert_eq!(sessions.shim_session(shim.token.expose()), None);
    assert_eq!(sessions.hook_session(ws(1), hook.token.expose()), None, "nor its grounds");

    let (again, _) = sessions.open(ws(1), ShimRole::Worker(ws(1)), Grounds::default()).unwrap();
    assert_ne!(again.token.expose(), hook.token.expose(), "a recycle gets fresh tokens");
    assert_eq!(sessions.hook_role(ws(1), hook.token.expose()), None, "the old one stays dead");
}

#[test]
fn a_call_that_was_let_through_is_told_of_once_and_only_for_its_session() {
    let sessions = registry();
    let open = |n: u128| {
        sessions.open(ws(n), ShimRole::Worker(ws(n)), Grounds::default()).unwrap().1.token
    };
    let (one, two) = (open(1), open(2));
    assert!(sessions.guarded(ws(1), two.expose()).is_none(), "another session's token");
    let (_grounds, record) = sessions.guarded(ws(1), one.expose()).unwrap();
    for call in ["call_1", "call_2", "call_1"] {
        assert!(record.note(call.to_owned()));
    }
    assert!(!sessions.let_through(ws(2), "call_1"), "another session's");
    assert!(!sessions.let_through(ws(3), "call_1"), "a session that is not open");
    assert!(sessions.let_through(ws(1), "call_2"), "in any order");
    let twice = [(); 3].map(|()| sessions.let_through(ws(1), "call_1"));
    assert_eq!(twice, [true, true, false], "as often as it was let through");

    assert!(record.note("call_3".to_owned()));
    sessions.close(ws(1));
    assert!(!sessions.let_through(ws(1), "call_3"), "closed");
    let _again = open(1);
    assert!(record.note("call_4".to_owned()), "a connection of the session's that is ending");
    for call in ["call_3", "call_4"] {
        assert!(!sessions.let_through(ws(1), call), "nothing of it counts for the next");
    }
}

#[test]
fn the_record_of_calls_has_a_maximum_in_both_directions() {
    let sessions = registry();
    let shim = sessions.open(ws(1), ShimRole::Worker(ws(1)), Grounds::default()).unwrap().1;
    let (_grounds, record) = sessions.guarded(ws(1), shim.token.expose()).unwrap();
    let longest = "c".repeat(CALL_ID_BYTES);
    assert!(!record.note(format!("{longest}c")), "too long to keep");
    assert!(record.note(longest.clone()));
    for call in 1..LET_THROUGH {
        assert!(record.note(call.to_string()));
    }
    assert!(record.note("one more".to_owned()));
    assert!(!sessions.let_through(ws(1), &longest), "the oldest made room");
    assert!(sessions.let_through(ws(1), "1") && sessions.let_through(ws(1), "one more"));
}

#[tokio::test(start_paused = true)]
async fn waiting_for_a_session_to_close_ends_with_that_session_only() {
    use std::time::Duration;
    use tokio::time::timeout;

    let sessions = registry();
    let first = sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap().1.token;
    let _second = sessions.open(ws(2), ShimRole::Brain, Grounds::default()).unwrap();
    let waiting = sessions.shim_closed(first.expose());
    tokio::pin!(waiting);
    let brief = Duration::from_secs(1);
    assert!(timeout(brief, &mut waiting).await.is_err(), "while it is open");
    sessions.close(ws(2));
    assert!(timeout(brief, &mut waiting).await.is_err(), "when another closes");
    sessions.close(ws(1));
    let _again = sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap();
    assert!(timeout(brief, &mut waiting).await.is_ok(), "even opened again under a new token");
    assert!(timeout(brief, sessions.shim_closed("0")).await.is_ok(), "a token nobody holds");
}

#[test]
fn a_failed_generator_registers_nothing() {
    let sessions = Sessions::new(47_615, PIPE.to_owned(), Arc::new(Broken));
    assert_eq!(sessions.open(ws(1), ShimRole::Brain, Grounds::default()), Err(OpenError::Random));
    assert!(sessions.is_empty());
}

#[test]
fn the_registry_s_debug_shows_no_token() {
    let sessions = registry();
    let (hook, shim) = sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap();
    let shown = format!("{sessions:?}");
    assert!(!shown.contains(hook.token.expose()) && !shown.contains(shim.token.expose()));
}

fn facts(jobs: &[JobKey], in_any_job: bool) -> PeerFacts {
    PeerFacts {
        image: Some(r"C:\eileen\eileen-shim.exe".to_owned()),
        jobs: jobs.to_vec(),
        in_any_job,
    }
}

#[test]
fn a_hook_is_taken_only_from_inside_its_own_session_s_job() {
    let own = JobKey::Session(ws(1));
    let table = [
        (facts(&[own], true), Ok(())),
        (facts(&[JobKey::Session(ws(2))], true), Err(CallerRefusal::NotInSessionJob)),
        (facts(&[JobKey::Sidecar(SidecarId::Speech)], true), Err(CallerRefusal::NotInSessionJob)),
        (facts(&[], true), Err(CallerRefusal::NotInSessionJob)),
        (facts(&[], false), Err(CallerRefusal::NotInSessionJob)),
    ];
    for (caller, expected) in table {
        assert_eq!(hook_caller(&caller, ws(1)), expected, "{caller:?}");
    }
}

#[test]
fn every_other_endpoint_refuses_a_process_inside_any_eileen_job() {
    assert_eq!(other_caller(&facts(&[], false)), Ok(()));
    assert_eq!(other_caller(&facts(&[], true)), Err(CallerRefusal::InsideEileenJob), "a tool run");
    assert_eq!(
        other_caller(&facts(&[JobKey::Session(ws(1))], true)),
        Err(CallerRefusal::InsideEileenJob),
        "a worker holding bus.json"
    );
}
