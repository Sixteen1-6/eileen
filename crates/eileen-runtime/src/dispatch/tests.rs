//! The dispatcher's admission decisions on every OS, with the calling process's facts written
//! out by hand.

use std::sync::Arc;

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::core_io::ShimRole;
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::WorkerSessionId;
use eileen_contracts::tools::{DISPATCH_VERSION, ShimHello};
use eileen_supervisor::ipc::{JobKey, PeerFacts};

use super::{Claim, Refusal, claim, owner_claim, shim_caller};
use crate::paths::place::Grounds;
use crate::pipes::Image;
use crate::sessions::{OsRandom, Role, Sessions};

const SHIM: &str = r"C:\eileen\eileen-shim.exe";

fn ws(n: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1_790_000_000_000, n)
}

fn registry() -> Sessions {
    Sessions::new(47_615, "eileen-dispatch-test".to_owned(), Arc::new(OsRandom))
}

/// Opens a session and returns its shim token.
fn open(sessions: &Sessions, n: u128, role: ShimRole) -> SessionToken {
    sessions.open(ws(n), role, Grounds::default()).unwrap().1.token
}

fn hello(token: &SessionToken, role: ShimRole) -> ShimHello {
    ShimHello { v: DISPATCH_VERSION, token: token.clone(), role }
}

/// Every role a hello can name, with `ws(3)` and `ws(9)` as the workers.
const fn roles(own: WorkerSessionId, other: WorkerSessionId) -> [ShimRole; 6] {
    [
        ShimRole::Brain,
        ShimRole::Worker(own),
        ShimRole::Worker(other),
        ShimRole::Librarian,
        ShimRole::Session,
        ShimRole::Dev,
    ]
}

#[test]
fn a_token_opens_only_with_the_role_it_was_registered_with() {
    let sessions = registry();
    let table = [
        (1, ShimRole::Brain, Role::Brain),
        (2, ShimRole::Librarian, Role::Librarian),
        (3, ShimRole::Worker(ws(3)), Role::Worker),
    ];
    for (n, registered, role) in table {
        let token = open(&sessions, n, registered);
        for named in roles(ws(3), ws(9)) {
            let expected = if named == registered {
                Ok(Claim::Session { session: ws(n), role })
            } else {
                Err(Refusal::Role)
            };
            assert_eq!(
                claim(&hello(&token, named), &sessions),
                expected,
                "{registered:?} as {named:?}"
            );
        }
    }
}

#[test]
fn a_claim_carries_the_role_its_hello_named() {
    let sessions = registry();
    for (n, role) in [(1, ShimRole::Brain), (2, ShimRole::Librarian), (3, ShimRole::Worker(ws(3)))]
    {
        let token = open(&sessions, n, role);
        assert_eq!(claim(&hello(&token, role), &sessions).map(Claim::role), Ok(role));
    }
    assert_eq!(Claim::Owner.role(), ShimRole::Session);
}

#[test]
fn an_unknown_hook_or_closed_token_opens_nothing() {
    let sessions = registry();
    let (hook, shim) = sessions.open(ws(1), ShimRole::Brain, Grounds::default()).unwrap();
    for token in [SessionToken::new(String::new()), SessionToken::new("0".repeat(64)), hook.token] {
        assert_eq!(claim(&hello(&token, ShimRole::Brain), &sessions), Err(Refusal::Token));
    }
    let brain = hello(&shim.token, ShimRole::Brain);
    assert!(claim(&brain, &sessions).is_ok(), "open while its session is");
    sessions.close(ws(1));
    assert_eq!(claim(&brain, &sessions), Err(Refusal::Token), "closed with its session");
}

#[test]
fn the_owner_s_pipe_takes_only_the_session_role_with_this_boot_s_token() {
    let sessions = registry();
    let expected = SessionToken::new("a".repeat(64));
    for role in roles(ws(3), ws(9)) {
        let answer = if role == ShimRole::Session { Ok(Claim::Owner) } else { Err(Refusal::Role) };
        assert_eq!(owner_claim(&hello(&expected, role), &expected), answer, "{role:?}");
    }
    for (n, role) in [(1, ShimRole::Brain), (2, ShimRole::Librarian), (3, ShimRole::Worker(ws(3)))]
    {
        let token = open(&sessions, n, role);
        for named in [role, ShimRole::Session] {
            let answer = owner_claim(&hello(&token, named), &expected);
            assert_eq!(answer, Err(Refusal::Token), "{role:?} as {named:?}");
        }
    }
    let unset = SessionToken::new(String::new());
    let empty = owner_claim(&hello(&unset, ShimRole::Session), &unset);
    assert_eq!(empty, Err(Refusal::Token), "no token is no match for none");
    let on_the_other_pipe = claim(&hello(&expected, ShimRole::Session), &sessions);
    assert_eq!(on_the_other_pipe, Err(Refusal::Token), "the session token on the sessions' pipe");
}

#[test]
fn another_protocol_version_is_refused_on_both_pipes() {
    let sessions = registry();
    let token = open(&sessions, 1, ShimRole::Brain);
    for v in [0, DISPATCH_VERSION + 1, u16::MAX] {
        let brain = ShimHello { v, token: token.clone(), role: ShimRole::Brain };
        assert_eq!(claim(&brain, &sessions), Err(Refusal::Version), "version {v}");
        let owner = ShimHello { v, token: token.clone(), role: ShimRole::Session };
        assert_eq!(owner_claim(&owner, &token), Err(Refusal::Version), "version {v}");
    }
}

fn facts(jobs: &[JobKey], in_any_job: bool) -> PeerFacts {
    PeerFacts { image: Some(SHIM.to_owned()), jobs: jobs.to_vec(), in_any_job }
}

#[test]
fn every_role_is_admitted_only_from_its_own_place() {
    let shim = Image::new(SHIM.to_owned());
    let places = [
        ("its own job", facts(&[JobKey::Session(ws(1))], true), Ok(()), false),
        (
            "another session's job",
            facts(&[JobKey::Session(ws(2))], true),
            Err(Refusal::NotInSessionJob),
            false,
        ),
        (
            "a sidecar's job",
            facts(&[JobKey::Sidecar(SidecarId::Speech)], true),
            Err(Refusal::NotInSessionJob),
            false,
        ),
        ("an unkeyed job", facts(&[], true), Err(Refusal::NotInSessionJob), false),
        ("no job", facts(&[], false), Err(Refusal::NotInSessionJob), true),
    ];
    for (place, caller, session, owner) in places {
        for role in [Role::Brain, Role::Worker, Role::Librarian] {
            let claim = Claim::Session { session: ws(1), role };
            assert_eq!(shim_caller(&caller, claim, &shim), session, "{role:?} from {place}");
        }
        let owner = if owner { Ok(()) } else { Err(Refusal::InsideEileenJob) };
        assert_eq!(shim_caller(&caller, Claim::Owner, &shim), owner, "the owner from {place}");
    }
}

#[test]
fn only_the_installed_shim_is_admitted() {
    let shim = Image::new(SHIM.to_owned());
    let own = Claim::Session { session: ws(1), role: Role::Worker };
    let image = |image: Option<&str>| PeerFacts {
        image: image.map(str::to_owned),
        ..facts(&[JobKey::Session(ws(1))], true)
    };
    for other in [
        None,
        Some(""),
        Some("eileen-shim.exe"),
        Some(r"C:\eileen\eileen.exe"),
        Some(r"C:\Users\a\eileen-shim.exe"),
        Some(r"C:\eileen\eileen-shim.exe.exe"),
        Some(r"C:\eileen\x\..\eileen-shim.exe"),
    ] {
        assert_eq!(shim_caller(&image(other), own, &shim), Err(Refusal::Image), "{other:?}");
        let owner = PeerFacts { jobs: Vec::new(), in_any_job: false, ..image(other) };
        assert_eq!(shim_caller(&owner, Claim::Owner, &shim), Err(Refusal::Image), "{other:?}");
    }
    let respelled = shim_caller(&image(Some(r"c:\EILEEN\Eileen-Shim.EXE")), own, &shim);
    let expected = if cfg!(windows) { Ok(()) } else { Err(Refusal::Image) };
    assert_eq!(respelled, expected, "case matters only where the OS says it does");
}
