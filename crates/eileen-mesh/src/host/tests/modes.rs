//! What a session knows of the bypass mode, and hears of it.

use eileen_contracts::mesh::ModeNow;
use tokio::time::advance;

use super::*;
use crate::mode::tests::{all, mode};

const SECOND: Duration = Duration::from_secs(1);

/// A host where something shows the mode, and its home, which has started agent 1.
fn shows(task: &str) -> (Host, MachineId) {
    let host = host();
    let desk = home(&host, &[can::PERMITS, can::BYPASS]);
    assert!(host.modes(Modes::show));
    host.ask_by(Some(&desk), name::START, start(1, task)).unwrap();
    (host, desk)
}

/// `desk` has these on, and whoever sits here can read so. Gives how many are shown.
fn say(host: &Host, desk: &MachineId, these: &[Bypass]) -> usize {
    names(host, desk, these);
    for (_, on, _) in host.shown() {
        host.modes(|modes| modes.stands(on.id));
    }
    host.book().agents.modes.answer(desk).unwrap().len()
}

fn names(host: &Host, desk: &MachineId, these: &[Bypass]) {
    let now = body(&ModeNow { bypass: these.to_vec() });
    host.ask_by(Some(desk), name::MODE, now).unwrap();
}

/// Agent 1's session, in the hands of the test.
fn held(host: &Host) -> Session {
    let (tells, told) = channel::bounded("test", MAX_ORDERS);
    host.book().live.get_mut(&id(1)).unwrap().told = tells;
    Session { host: host.clone(), agent: id(1), told, covered: false }
}

/// Agent 1 wants something that needs `need`, and `desk` says yes to it for one call.
fn yes(session: &Session, desk: &MachineId, need: WantNeed, by: PermitBy) -> Result<u64, Refusal> {
    let what = want(&[need]);
    let yes = permit(&what, PermitAnswer::AllowOnce, by);
    let request = session.want(what).unwrap();
    let yes = PermitAgent { agent: id(1), request, ..yes };
    session.host.ask_by(Some(desk), name::PERMIT, body(&yes)).map(|_| request)
}

/// The entries that say what came of request `request` of agent 1.
fn ends(host: &Host, request: u64) -> Vec<PermitEnd> {
    let end = |event| {
        if let AgentEvent::Permitted { request: of, how } = event { Some((of, how)) } else { None }
    };
    let ends = events(host, 1).into_iter().filter_map(end);
    ends.filter(|(of, _)| *of == request).map(|(_, how)| how).collect()
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_starts_while_it_is_on_knows_and_hears_when_it_is_over() {
    let (host, desk) = shows("work");
    assert_eq!(say(&host, &desk, &[all(1, None)]), 1);
    host.ask_by(Some(&desk), name::START, start(2, "work")).unwrap();
    // It is not for one that nobody is known to have started.
    host.ask(name::START, start(3, "work")).unwrap();
    settle().await;
    let heard = |number| events(&host, number)[2..].to_vec();
    let (on, over) = (hears(Covered::UntilOff), hears(Covered::No));
    assert_eq!([heard(1), heard(2), heard(3)], [vec![on.clone()], vec![on.clone()], vec![]]);
    assert_eq!(say(&host, &desk, &[]), 0);
    settle().await;
    assert_eq!([heard(1), heard(2)], [vec![on.clone(), over.clone()], vec![on, over]]);
}

#[tokio::test(start_paused = true)]
async fn a_session_that_does_not_look_hears_what_is_on_and_of_nothing_that_never_was() {
    let (host, desk) = shows("heedless");
    settle().await;
    let heard = |number| events(&host, number)[2..].to_vec();
    assert_eq!(heard(1), []);
    say(&host, &desk, &[all(1, None)]);
    host.ask_by(Some(&desk), name::START, start(2, "heedless")).unwrap();
    settle().await;
    let on = vec![hears(Covered::UntilOff)];
    assert_eq!([heard(1), heard(2)], [on.clone(), on]);
}

#[tokio::test(start_paused = true)]
async fn a_session_hears_of_it_ahead_of_all_else_and_nothing_once_it_must_end() {
    let (host, desk) = shows("hang");
    let (tells, told) = channel::bounded("test", MAX_ORDERS);
    let mut session = Session { host: host.clone(), agent: id(1), told, covered: false };
    assert_eq!(session.covered(), Covered::No);
    tells.try_send(Passed { told: Told::Interrupt, at: Duration::ZERO }).unwrap();
    say(&host, &desk, &[all(1, 600)]);
    let ten_minutes = Covered::For(600 * SECOND);
    assert_eq!(session.next().await, Some(Told::Mode(ten_minutes)));
    assert_eq!(session.next().await, Some(Told::Interrupt));
    // For how long yet is no news, nor that another one covers it too.
    say(&host, &desk, &[all(1, 60), all(2, None)]);
    assert!(timeout(SECOND, session.next()).await.is_err());
    assert_eq!(session.covered(), Covered::UntilOff);
    // On and off, with nobody to hear it.
    say(&host, &desk, &[]);
    say(&host, &desk, &[all(3, None)]);
    assert!(timeout(SECOND, session.next()).await.is_err());
    say(&host, &desk, &[]);
    assert_eq!(session.next().await, Some(Told::Mode(Covered::No)));
    // Nor is what it saw by itself.
    say(&host, &desk, &[all(4, None)]);
    assert_eq!(session.covered(), Covered::UntilOff);
    assert!(timeout(SECOND, session.next()).await.is_err());

    say(&host, &desk, &[]);
    drop(tells);
    assert_eq!(session.next().await, None);
}

#[tokio::test(start_paused = true)]
async fn a_home_that_was_forgotten_or_is_another_run_has_none_on() {
    let (host, desk) = shows("work");
    say(&host, &desk, &[all(1, None)]);
    settle().await;
    // The same run greets over another connection, and then another run.
    let mut peer = peer(&[can::PERMITS, can::BYPASS]);
    host.greeted(&peer);
    assert_eq!(host.shown().len(), 1);
    peer.run = RunId::from_random([9; 16]);
    host.greeted(&peer);
    assert_eq!(host.shown().len(), 0);

    assert_eq!(say(&host, &desk, &[all(2, None)]), 1);
    host.keep_homes(|home| *home == desk);
    assert_eq!(host.shown().len(), 1);
    host.keep_homes(|_| false);
    assert_eq!(host.shown().len(), 0);
    // What it still says over the connection that is being closed counts for nothing.
    assert_eq!(say(&host, &desk, &[all(3, None)]), 0);
    settle().await;
    let (on, over) = (hears(Covered::UntilOff), hears(Covered::No));
    assert_eq!(events(&host, 1)[2..], [on, over]);
}

/// The session has not come to it yet when the mode ends, however that comes about.
#[tokio::test(start_paused = true)]
async fn a_yes_by_the_mode_that_is_heard_after_it_is_a_no() {
    for how in ["ended here", "off at home", "time over", "home forgotten", "nothing shows it"] {
        let (host, desk) = shows("hang");
        settle().await;
        let mut session = held(&host);
        let ends_by_itself = (how == "time over").then_some(600);
        assert_eq!(say(&host, &desk, &[all(1, ends_by_itself)]), 1);
        assert_ne!(session.covered(), Covered::No);
        let request = yes(&session, &desk, WantNeed::Bypass, PermitBy::Bypass).unwrap();
        assert_eq!(ends(&host, request), [PermitEnd::Allowed]);
        let mut news = host.news();
        match how {
            "ended here" => assert!(host.modes(|modes| modes.end(|_| true))),
            "off at home" => assert_eq!(say(&host, &desk, &[]), 0),
            "time over" => host.sleep(700 * SECOND),
            "home forgotten" => host.keep_homes(|_| false),
            _ => host.modes(Modes::hide),
        }
        assert_eq!(session.next().await, Some(Told::Mode(Covered::No)), "{how}");
        let words = Some("The bypass mode ended before this could run.".to_owned());
        let no = Told::Permit { request, allowed: None, by: PermitBy::Bypass, words };
        assert_eq!(session.next().await, Some(no), "{how}");
        // The entries say so too, and whoever is connected hears that one.
        assert_eq!(ends(&host, request), [PermitEnd::Allowed, PermitEnd::Denied], "{how}");
        let AgentNews { agent, entry } = news.try_recv().unwrap();
        let undone = AgentEvent::Permitted { request, how: PermitEnd::Denied };
        assert_eq!((agent, entry.event), (id(1), undone), "{how}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_that_waits_counts_while_a_mode_covers_the_agent_or_the_person_gave_it() {
    let (host, desk) = shows("hang");
    settle().await;
    let mut session = held(&host);
    assert_eq!(say(&host, &desk, &[all(1, None), all(2, None)]), 2);
    let by_mode = yes(&session, &desk, WantNeed::Bypass, PermitBy::Bypass).unwrap();
    let by_person = yes(&session, &desk, WantNeed::Yes, PermitBy::Person).unwrap();
    assert!(host.modes(|modes| modes.end(|on| on.id == mode(1))));
    let hears = |request, by| {
        let allowed = Some(WantCovers::ThisCall);
        Some(Told::Permit { request, allowed, by, words: None })
    };
    let Some(Told::Mode(Covered::UntilOff)) = session.next().await else { panic!("it is on") };
    assert_eq!(session.next().await, hears(by_mode, PermitBy::Bypass), "the other one covers it");
    assert_eq!(say(&host, &desk, &[]), 0);
    assert_eq!(session.next().await, Some(Told::Mode(Covered::No)));
    assert_eq!(session.next().await, hears(by_person, PermitBy::Person));
    for request in [by_mode, by_person] {
        assert_eq!(ends(&host, request), [PermitEnd::Allowed]);
    }
}

/// Its home may have turned the mode off meanwhile over a cut link, and nothing here knows of that.
#[tokio::test(start_paused = true)]
async fn a_yes_by_the_mode_that_waits_for_more_than_five_seconds_comes_too_late() {
    let (moment, night) = (Duration::from_millis(1), 8 * 3600 * SECOND);
    for (by, awake, asleep, counts) in [
        (PermitBy::Bypass, 5 * SECOND, Duration::ZERO, true),
        (PermitBy::Bypass, 5 * SECOND + moment, Duration::ZERO, false),
        (PermitBy::Bypass, Duration::ZERO, night, false),
        (PermitBy::Person, night, night, true),
    ] {
        let (host, desk) = shows("hang");
        settle().await;
        let mut session = held(&host);
        assert_eq!(say(&host, &desk, &[all(1, None)]), 1);
        assert_ne!(session.covered(), Covered::No);
        let request = yes(&session, &desk, WantNeed::Yes, by).unwrap();
        advance(awake).await;
        host.sleep(asleep);
        let why = "This was allowed, but the yes came too late, so it did not run. Try it again.";
        let (allowed, words) =
            if counts { (Some(WantCovers::ThisCall), None) } else { (None, Some(why.to_owned())) };
        let hears = Told::Permit { request, allowed, by, words };
        assert_eq!(session.next().await, Some(hears), "{by:?} {awake:?} {asleep:?}");
        let late = (!counts).then_some(PermitEnd::Expired);
        let says: Vec<_> = [PermitEnd::Allowed].into_iter().chain(late).collect();
        assert_eq!(ends(&host, request), says, "{by:?} {awake:?} {asleep:?}");
        // The mode is on still, so the next one counts.
        let request = yes(&session, &desk, WantNeed::Yes, by).unwrap();
        let hears = Told::Permit { request, allowed: Some(WantCovers::ThisCall), by, words: None };
        assert_eq!(session.next().await, Some(hears), "{by:?} {awake:?} {asleep:?}");
    }
}

/// Its home sees by the refusal whether the mode is over there, so it must not say so here.
#[tokio::test(start_paused = true)]
async fn an_agent_that_is_being_stopped_takes_no_yes_whoever_gives_it() {
    for by in [PermitBy::Bypass, PermitBy::Person] {
        let (host, desk) = shows("hang");
        settle().await;
        let session = held(&host);
        assert_eq!(say(&host, &desk, &[all(1, None)]), 1);
        let what = want(&[WantNeed::Yes]);
        let request = session.want(what.clone()).unwrap();
        host.ask_by(Some(&desk), name::STOP, one(1)).unwrap();
        let yes = permit(&what, PermitAnswer::AllowOnce, by);
        let yes = body(&PermitAgent { agent: id(1), request, ..yes });
        let refusal = host.ask_by(Some(&desk), name::PERMIT, yes).unwrap_err();
        assert_eq!((refusal.code.as_str(), host.shown().len()), (ENDED, 1), "{by:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_hears_that_it_is_on_once_whoever_sits_here_can_read_it() {
    let (host, desk) = shows("hang");
    settle().await;
    let mut session = held(&host);
    names(&host, &desk, &[all(1, 600)]);
    assert_eq!(host.shown().len(), 1, "it is to be shown");
    assert!(timeout(SECOND, session.next()).await.is_err());
    assert_eq!(session.covered(), Covered::No);
    host.modes(|modes| modes.stands(mode(1)));
    let left = Covered::For(599 * SECOND);
    assert_eq!(session.next().await, Some(Told::Mode(left)));
}
