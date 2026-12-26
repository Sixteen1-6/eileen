//! The bypass mode between two whole computers: on at home, shown where the agents work, and ended
//! by either of them.

use std::collections::BTreeSet;
use std::future::ready;

use eileen_contracts::ids::BypassId;
use eileen_contracts::mesh::{AgentEvent, Bypass, ModeNow, PermitAnswer, PermitBy};
use eileen_rt::task::spawn;

use super::world::{Fault, roster};
use super::*;
use crate::agents::{ENDED, NO_MODE};
use crate::host::Host;
use crate::host::tests::{body, events, id as agent, one as of_agent, tell};
use crate::mode::tests::{after, all, mode, one};
use crate::node::BAD_REQUEST;

/// Home, and the computer of its agents with what shows the mode there.
struct Two {
    wires: Wires,
    home: Computer,
    permits: Permits,
    node: Computer,
    modes: Modes,
}

fn starts_home(roster: Roster, wires: &Wires) -> (Computer, Permits) {
    let home = Computer::start(parts(roster, wires, 1), Some(wires.listen(HOME).1));
    // Nothing has run yet, so nobody was greeted.
    let permits = home.node.permits(true).unwrap();
    (home, permits)
}

fn starts_node(roster: Roster, wires: &Wires) -> (Computer, Modes) {
    let node = Computer::start(parts(roster, wires, 2), None);
    let modes = node.node.modes().unwrap();
    assert!(node.node.modes().is_none(), "one alone shows it");
    (node, modes)
}

/// Both, connected, and all that is on can be read where the agents work.
async fn two() -> Two {
    let two = unread().await;
    reads(&two.node.host);
    two
}

/// Both, connected, and nothing can be read there yet.
async fn unread() -> Two {
    let (wires, (desk, worker)) = (Wires::default(), paired());
    let (home, permits) = starts_home(desk, &wires);
    let (node, modes) = starts_node(worker, &wires);
    home.is_up().await;
    node.is_up().await;
    Two { wires, home, permits, node, modes }
}

/// Has whoever sits at this computer read what is on there, each as soon as it is.
fn reads(host: &Host) {
    let host = host.clone();
    drop(spawn("test.reads", async move {
        let mut read = BTreeSet::new();
        loop {
            let changed = host.changed();
            for (_, on, _) in host.shown() {
                if read.insert(on.id) {
                    host.modes(|modes| modes.stands(on.id));
                }
            }
            changed.await;
        }
    }));
}

impl Two {
    /// The user has these on at home.
    async fn on(&self, these: &[Bypass]) {
        self.permits.mode(&id(2), these.to_vec());
        settle().await;
    }

    /// What home knows of this one.
    fn knows(&self, number: u128) -> Shows {
        self.permits.shown(&id(2), mode(number))
    }

    /// Those that are shown where the agents work.
    fn shown(&self) -> Vec<BypassId> {
        self.modes.now().into_iter().map(|one| one.id).collect()
    }

    /// Home starts agent 1.
    async fn starts(&self, task: &str) {
        self.home.node.carry(&id(2), name::START, start(1, task)).await.unwrap();
        settle().await;
    }

    /// Home says yes by the mode to what agent 1 wants.
    async fn yes(&self) -> Result<(), MeshError> {
        let request = self.permits.open().remove(0);
        let (yes, by) = (PermitAnswer::AllowOnce, PermitBy::Bypass);
        let yes = self.permits.settle(&request, yes, by, None).await;
        settle().await;
        yes.map(drop)
    }

    fn cut(&self) {
        self.wires.dark(HOME, true);
        self.wires.all(HOME, Line::Cut);
    }

    async fn back(&self) {
        self.wires.dark(HOME, false);
        self.home.is_up().await;
        self.node.is_up().await;
        settle().await;
    }

    /// Both people pair the two again, by a code.
    async fn pairs(&self) {
        self.wires.dark(HOME, false);
        let invite = self.home.node.invite(None).unwrap();
        let code = invite.code().clone();
        let says_yes = async {
            let guest = invite.guest().await.expect("nobody came");
            guest.settle(ready(Some("worker".to_owned()))).await
        };
        let joins = self.node.node.join(HOME, &code, None, |_| ready(Some("desk".to_owned())));
        let (worker, desk) = tokio::join!(says_yes, joins);
        assert!(worker.is_ok() && desk.is_ok(), "{worker:?} {desk:?}");
        self.back().await;
    }

    /// Whether nothing rings at home for a while.
    async fn is_quiet(&self) -> bool {
        timeout(100 * SECOND, self.permits.turned()).await.is_err()
    }

    /// What home knows of the first one once that is something else.
    async fn turns(&self, from: Shows) -> Shows {
        while self.knows(1) == from {
            assert!(!self.is_quiet().await, "nobody was woken");
        }
        self.knows(1)
    }

    /// What agent 1 says that it heard.
    fn heard(&self) -> Vec<String> {
        heard(&self.node)
    }
}

fn heard(node: &Computer) -> Vec<String> {
    let said = |event| {
        if let AgentEvent::Said { text } = event { Some(text.get().clone()) } else { None }
    };
    events(&node.host, 1).into_iter().filter_map(said).collect()
}

const ON: &str = "everything is allowed";
const OVER: &str = "it is over";
const YES: &str = "Some(ThisCall) by Bypass: None";

fn is_no_mode(answer: &Result<(), MeshError>) -> bool {
    matches!(answer, Err(MeshError::Refused(refusal)) if refusal.code == NO_MODE)
}

#[tokio::test(start_paused = true)]
async fn home_turns_it_on_and_the_other_computer_shows_it_until_somebody_there_ends_it() {
    let mut two = two().await;
    two.starts("want the mode").await;
    assert_eq!((two.permits.open().len(), two.modes.now()), (1, vec![]));
    assert_eq!(two.knows(1), Shows::No, "nobody has turned it on");
    assert!(is_no_mode(&two.yes().await));

    let of_one = Bypass { ends: after(600), ..one(1, 1) };
    two.permits.mode(&id(2), vec![of_one]);
    assert_eq!(two.knows(1), Shows::NotYet);
    two.modes.changed().await;
    let shown = Shown {
        home: id(1),
        computer: "desk".to_owned(),
        id: mode(1),
        agent: Some((agent(1), Untrusted::new("fixer".to_owned()))),
        left: Some(600 * SECOND),
    };
    assert_eq!(two.modes.now(), std::slice::from_ref(&shown));
    settle().await;
    assert_eq!(two.knows(1), Shows::Yes);
    // It is over by itself some time. Until then nothing changes but what is left.
    assert!(timeout(100 * SECOND, two.modes.changed()).await.is_err());
    assert_eq!(two.modes.now(), [Shown { left: Some(500 * SECOND), ..shown }]);
    two.yes().await.unwrap();
    assert_eq!(two.heard(), [ON, YES]);

    two.modes.end(mode(1));
    settle().await;
    assert_eq!(
        (two.shown(), two.knows(1), two.heard()),
        (vec![], Shows::No, words(&[ON, YES, OVER]))
    );
    // Whatever home says of that one, it is over. Another one is not.
    two.on(&[of_one]).await;
    assert_eq!((two.shown(), two.knows(1)), (vec![], Shows::No));
    two.on(&[of_one, all(2, None)]).await;
    assert_eq!((two.shown(), two.knows(1), two.knows(2)), (vec![mode(2)], Shows::No, Shows::Yes));
    two.on(&[]).await;
    assert_eq!((two.shown(), two.knows(2)), (vec![], Shows::No));
    assert_eq!(two.heard(), [ON, YES, OVER, ON, OVER]);
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.to_owned()).collect()
}

#[tokio::test(start_paused = true)]
async fn one_for_an_agent_that_is_not_there_yet_waits_for_it() {
    let two = two().await;
    two.on(&[one(1, 1), all(2, 600)]).await;
    assert_eq!([two.knows(1), two.knows(2)], [Shows::NotYet, Shows::Yes]);
    assert_eq!(two.shown(), [mode(2)]);
    two.starts("want the mode").await;
    assert_eq!([two.knows(1), two.knows(2)], [Shows::Yes; 2]);
    assert_eq!(two.shown(), [mode(1), mode(2)]);
}

/// Whoever sits there read once for which agents it is, and that it has an end.
#[tokio::test(start_paused = true)]
async fn one_that_means_something_else_now_is_over_at_both() {
    for (was, is) in [(one(1, 1), all(1, None)), (all(1, 60), all(1, None))] {
        let mut two = two().await;
        two.starts("want the mode").await;
        two.on(&[was]).await;
        two.modes.changed().await;
        assert_eq!((two.shown(), two.knows(1)), (vec![mode(1)], Shows::Yes));
        two.on(&[is]).await;
        timeout(SECOND, two.modes.changed()).await.expect("nobody there was told");
        assert_eq!((two.shown(), two.knows(1)), (vec![], Shows::No));
        assert!(is_no_mode(&two.yes().await));
        two.on(&[all(2, None)]).await;
        assert_eq!((two.shown(), two.knows(2)), (vec![mode(2)], Shows::Yes));
    }
}

/// Its screen may take its time.
#[tokio::test(start_paused = true)]
async fn nothing_is_allowed_before_whoever_sits_there_can_read_it() {
    let two = unread().await;
    two.starts("want the mode").await;
    two.on(&[all(1, None)]).await;
    assert_eq!((two.shown(), two.knows(1)), (vec![mode(1)], Shows::NotYet));
    let mut yes = pin!(two.yes());
    assert!(timeout(30 * SECOND, &mut yes).await.is_err(), "it waits");
    assert_eq!((two.knows(1), two.heard()), (Shows::NotYet, vec![]));
    two.modes.stands(mode(1));
    timeout(SECOND, yes).await.unwrap().unwrap();
    assert_eq!((two.knows(1), two.heard()), (Shows::Yes, words(&[ON, YES])));
}

/// Somebody marks text on it, say.
#[tokio::test(start_paused = true)]
async fn a_screen_that_takes_nothing_there_holds_up_nothing_else() {
    let two = unread().await;
    two.on(&[all(1, None)]).await;
    two.starts("want the mode").await;
    // What changes at home arrives at once, first of all that it is off.
    for (these, shown) in
        [(vec![all(2, None)], vec![mode(2)]), (vec![], vec![]), (vec![all(3, 60)], vec![mode(3)])]
    {
        two.on(&these).await;
        assert_eq!((two.shown(), two.knows(1)), (shown, Shows::No));
    }
    assert_eq!((two.knows(3), two.heard()), (Shows::NotYet, vec![]));
    // It ends as others do, and then its line comes to the screen.
    two.modes.end(mode(3));
    settle().await;
    two.modes.stands(mode(3));
    settle().await;
    assert_eq!((two.shown(), two.knows(3), two.heard()), (vec![], Shows::No, vec![]));
}

/// What the mode allows is one call, and only the person's own yes can be for more.
#[tokio::test(start_paused = true)]
async fn the_same_build_asks_again_once_the_mode_is_off() {
    let two = two().await;
    two.starts("want to repeat").await;
    two.on(&[all(1, None)]).await;
    let build = two.permits.open().remove(0);
    let (lasts, by) = (PermitAnswer::AllowSame, PermitBy::Bypass);
    let lasts = two.permits.settle(&build, lasts, by, None).await;
    let Err(MeshError::Refused(refusal)) = lasts else { panic!("it was taken: {lasts:?}") };
    assert_eq!(refusal.code, BAD_REQUEST);
    two.yes().await.unwrap();
    assert_eq!(two.heard(), [ON, YES]);

    two.on(&[]).await;
    let again = tell(1, 1, "want to repeat");
    two.home.node.carry(&id(2), name::TELL, again).await.unwrap();
    settle().await;
    let again = two.permits.open();
    assert_eq!(again.iter().map(|request| &request.want).collect::<Vec<_>>(), [&build.want]);
    assert!(is_no_mode(&two.yes().await));
    assert_eq!((two.permits.open(), two.heard()), (again, words(&[ON, YES, OVER])));
}

/// Its agent does not listen for 100 s, and most of what happens at home nobody can tell there.
#[tokio::test(start_paused = true)]
async fn a_yes_that_waits_there_while_the_mode_ends_at_home_is_a_no() {
    let over = "The bypass mode ended before this could run.";
    let late = "This was allowed, but the yes came too late, so it did not run. Try it again.";
    for (how, why) in [
        ("it is off", over),
        ("it is off over a cut link", late),
        ("home has ended", late),
        ("home forgot that computer", late),
    ] {
        let two = two().await;
        two.starts("want the mode while busy").await;
        two.on(&[all(1, None)]).await;
        two.yes().await.unwrap();
        match how {
            "home has ended" => two.home.crash(&two.wires),
            "home forgot that computer" => {
                two.home.node.forget(key(2)).await.unwrap();
            }
            _ => {
                if why == late {
                    two.cut();
                }
                settle().await;
                two.on(&[]).await;
                assert_eq!(two.knows(1), Shows::No, "{how}");
            }
        }
        sleep(200 * SECOND).await;
        let heard = heard(&two.node);
        assert_eq!(heard.last(), Some(&format!("None by Bypass: Some({why:?})")), "{how}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_was_ended_there_over_a_cut_link_is_over_once_the_two_meet() {
    let two = two().await;
    two.starts("want the mode").await;
    two.on(&[all(1, 600), all(2, 600)]).await;
    two.cut();
    settle().await;
    assert_eq!([two.knows(1), two.knows(2)], [Shows::NotYet; 2]);
    assert_eq!(two.shown(), [mode(1), mode(2)], "home may be back at any time");
    two.modes.end(mode(1));
    settle().await;
    assert_eq!(two.heard(), [ON], "the other one covers it still");
    two.modes.end(mode(2));
    // Home says yes meanwhile, by what it knows.
    let (yes, ()) = tokio::join!(two.yes(), async {
        sleep(SECOND).await;
        two.back().await;
    });
    assert!(is_no_mode(&yes), "{yes:?}");
    assert_eq!((two.shown(), two.knows(1), two.knows(2)), (vec![], Shows::No, Shows::No));
    assert_eq!((two.permits.open().len(), two.heard()), (1, words(&[ON, OVER])));
}

#[tokio::test(start_paused = true)]
async fn an_id_that_was_ended_there_stays_so_when_home_names_it_again() {
    let two = two().await;
    two.starts("want the mode").await;
    two.on(&[all(1, None)]).await;
    two.modes.end(mode(1));
    settle().await;
    for these in [vec![], vec![all(1, None)], vec![all(1, None), all(2, 1)]] {
        two.on(&these).await;
        assert_eq!(two.knows(1), Shows::No);
        assert!(!two.shown().contains(&mode(1)));
        sleep(2 * SECOND).await;
        assert!(is_no_mode(&two.yes().await));
    }
}

/// The one who sits there forgets home while it is away, and it is on at home meanwhile.
#[tokio::test(start_paused = true)]
async fn nothing_comes_back_with_a_home_that_was_forgotten_and_is_paired_again() {
    for ended_first in [true, false] {
        let two = two().await;
        two.starts("want the mode").await;
        two.on(&[all(1, None)]).await;
        two.cut();
        settle().await;
        if ended_first {
            two.modes.end(mode(1));
        }
        two.node.node.forget(key(1)).await.unwrap();
        settle().await;
        assert_eq!((two.shown(), two.knows(1)), (vec![], Shows::NotYet));
        two.pairs().await;
        assert_eq!((two.shown(), two.knows(1)), (vec![], Shows::No), "{ended_first}");
        assert!(is_no_mode(&two.yes().await), "{ended_first}");
        // Another one is on there as before.
        two.on(&[all(2, None)]).await;
        two.yes().await.unwrap();
        assert_eq!((two.shown(), two.heard()), (vec![mode(2)], words(&[ON, OVER, ON, YES])));
    }
}

/// What it was told before, home knows no more.
#[tokio::test(start_paused = true)]
async fn a_computer_that_home_forgot_and_paired_again_shows_nothing_of_before() {
    let two = two().await;
    two.starts("want the mode").await;
    two.on(&[all(1, None)]).await;
    two.home.node.forget(key(2)).await.unwrap();
    settle().await;
    assert_eq!((two.shown(), two.knows(1)), (vec![mode(1)], Shows::No), "nothing tells it so");
    two.pairs().await;
    assert_eq!((two.shown(), two.heard()), (vec![], words(&[ON, OVER])));
    assert!(is_no_mode(&two.yes().await));
    two.on(&[all(2, None)]).await;
    assert_eq!((two.shown(), two.knows(2)), (vec![mode(2)], Shows::Yes));
}

/// That computer's Eileen started again meanwhile, so home alone knows that it was on.
#[tokio::test(start_paused = true)]
async fn an_id_is_on_once_however_often_the_two_are_paired() {
    let Two { wires, home, permits, node, modes } = two().await;
    permits.mode(&id(2), vec![all(1, None)]);
    settle().await;
    assert_eq!(modes.now().len(), 1);
    home.node.forget(key(2)).await.unwrap();
    let roster = node.disk.last();
    node.crash(&wires);
    let (node, modes) = starts_node(roster, &wires);
    reads(&node.host);
    let two = Two { wires, home, permits, node, modes };
    two.pairs().await;
    two.on(&[all(1, None), all(2, None)]).await;
    assert_eq!((two.shown(), two.knows(1), two.knows(2)), (vec![mode(2)], Shows::No, Shows::Yes));
}

/// Home would take the refusal for one of the mode, and end it for all its agents there.
#[tokio::test(start_paused = true)]
async fn the_mode_stays_on_when_an_agent_is_stopped_that_wants_something() {
    let two = two().await;
    two.starts("want and hang").await;
    two.on(&[all(1, None)]).await;
    two.home.node.carry(&id(2), name::STOP, of_agent(1)).await.unwrap();
    // It takes its time to end, and its request is open until then.
    let Err(MeshError::Refused(refusal)) = two.yes().await else { panic!("it was taken") };
    assert_eq!((refusal.code.as_str(), two.knows(1)), (ENDED, Shows::Yes));
}

#[tokio::test(start_paused = true)]
async fn what_home_turned_off_over_a_cut_link_is_off_once_the_two_meet() {
    let two = two().await;
    two.starts("want the mode").await;
    two.on(&[all(1, None)]).await;
    two.cut();
    two.on(&[]).await;
    assert_eq!((two.shown(), two.knows(1)), (vec![mode(1)], Shows::No));
    two.back().await;
    assert_eq!((two.shown(), two.heard()), (vec![], words(&[ON, OVER])));

    // On and off again while it is away: that computer never hears of it.
    two.cut();
    two.on(&[all(2, None)]).await;
    two.on(&[]).await;
    two.on(&[all(3, None)]).await;
    two.back().await;
    assert_eq!((two.shown(), two.knows(2), two.knows(3)), (vec![mode(3)], Shows::No, Shows::Yes));
    two.yes().await.unwrap();
    assert_eq!(two.heard(), [ON, OVER, ON, YES]);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_on_where_nothing_shows_it() {
    let (wires, (desk, worker)) = (Wires::default(), paired());
    let (home, permits) = starts_home(desk, &wires);
    let node = Computer::start(parts(worker, &wires, 2), None);
    home.is_up().await;
    node.is_up().await;
    let on = |number| {
        permits.mode(&id(2), vec![all(number, None)]);
        settle()
    };
    let knows = |number| permits.shown(&id(2), mode(number));
    home.node.carry(&id(2), name::START, start(1, "want the mode")).await.unwrap();
    on(1).await;
    assert_eq!((knows(1), heard(&node)), (Shows::No, vec![]));

    let modes = node.node.modes().unwrap();
    reads(&node.host);
    on(2).await;
    assert_eq!((knows(2), modes.now().len()), (Shows::Yes, 1));
    drop(modes);
    settle().await;
    assert_eq!((knows(2), heard(&node)), (Shows::No, words(&[ON, OVER])));
    on(3).await;
    assert_eq!((knows(3), node.node.modes().is_none()), (Shows::No, true));
}

#[tokio::test(start_paused = true)]
async fn another_run_of_home_has_none_on() {
    let Two { wires, home, permits, node, mut modes } = two().await;
    home.node.carry(&id(2), name::START, start(1, "want the mode")).await.unwrap();
    permits.mode(&id(2), vec![all(1, None)]);
    modes.changed().await;
    let roster = home.disk.last();
    drop(permits);
    home.crash(&wires);
    assert!(timeout(3 * SECOND, modes.changed()).await.is_err(), "it may have lost the link alone");
    let (home, permits) = starts_home(roster, &wires);
    modes.changed().await;
    assert_eq!(modes.now(), []);
    home.is_up().await;
    settle().await;
    assert_eq!(permits.shown(&id(2), mode(1)), Shows::No);
    assert_eq!(heard(&node), [ON, OVER]);
    // Its agents are its own as before.
    permits.mode(&id(2), vec![all(2, None)]);
    settle().await;
    assert_eq!(permits.shown(&id(2), mode(2)), Shows::Yes);
    assert_eq!(heard(&node), [ON, OVER, ON]);
}

#[tokio::test(start_paused = true)]
async fn another_run_of_the_other_computer_shows_none_that_was_on_before() {
    let Two { wires, home, permits, node, modes } = two().await;
    permits.mode(&id(2), vec![all(1, None)]);
    settle().await;
    let knows = |number| permits.shown(&id(2), mode(number));
    assert_eq!((knows(1), modes.now().len()), (Shows::Yes, 1));
    let roster = node.disk.last();
    node.crash(&wires);
    settle().await;
    assert_eq!(knows(1), Shows::NotYet);
    // Somebody there may have ended it before the crash, and nothing knows that any more.
    let (node, modes) = starts_node(roster, &wires);
    reads(&node.host);
    home.is_up().await;
    node.is_up().await;
    settle().await;
    assert_eq!((knows(1), modes.now()), (Shows::No, vec![]));
    permits.mode(&id(2), vec![all(1, None), all(2, None)]);
    settle().await;
    let shown: Vec<_> = modes.now().iter().map(|one| one.id).collect();
    assert_eq!((knows(1), knows(2), shown), (Shows::No, Shows::Yes, vec![mode(2)]));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_left_of_a_home_that_was_forgotten() {
    let mut two = two().await;
    two.starts("want the mode").await;
    two.permits.mode(&id(2), vec![all(1, None)]);
    two.modes.changed().await;
    // Also over a cut link, where nothing else tells that computer anything.
    two.cut();
    settle().await;
    two.node.node.forget(key(1)).await.unwrap();
    timeout(SECOND, two.modes.changed()).await.unwrap();
    settle().await;
    assert_eq!((two.modes.now(), two.heard()), (vec![], words(&[ON, OVER])));
}

#[tokio::test(start_paused = true)]
async fn each_home_has_its_own() {
    let wires = Wires::default();
    let ((desk, mut worker), mut laptop) = (paired(), roster(3));
    laptop.pair(key(2), "worker", None).unwrap();
    worker.pair(key(3), "laptop", Some("laptop:1")).unwrap();
    let (desk, desk_permits) = starts_home(desk, &wires);
    let laptop = Computer::start(parts(laptop, &wires, 3), Some(wires.listen("laptop:1").1));
    let laptop_permits = laptop.node.permits(true).unwrap();
    let (node, modes) = starts_node(worker, &wires);
    reads(&node.host);
    desk.is_up().await;
    laptop.is_up().await;
    desk.node.carry(&id(2), name::START, start(1, "want the mode")).await.unwrap();
    laptop_permits.mode(&id(2), vec![all(1, None)]);
    settle().await;
    assert_eq!(heard(&node), [""; 0], "it is on for the other one's agents");

    desk_permits.mode(&id(2), vec![all(2, None)]);
    settle().await;
    let mut shown: Vec<_> = modes.now().into_iter().map(|one| (one.computer, one.id)).collect();
    shown.sort_unstable();
    assert_eq!(shown, [("desk".to_owned(), mode(2)), ("laptop".to_owned(), mode(1))]);
    let knows = || {
        let homes = [(&desk_permits, 2), (&laptop_permits, 1)];
        homes.map(|(permits, number)| permits.shown(&id(2), mode(number)))
    };
    assert_eq!(knows(), [Shows::Yes; 2]);
    modes.end(mode(2));
    settle().await;
    assert_eq!((knows(), heard(&node)), ([Shows::No, Shows::Yes], words(&[ON, OVER])));
    laptop_permits.mode(&id(2), vec![]);
    settle().await;
    assert_eq!(modes.now(), []);
}

#[tokio::test(start_paused = true)]
async fn a_time_that_is_over_is_over_at_both_also_after_a_sleep() {
    let mut two = two().await;
    two.starts("want the mode").await;
    two.permits.mode(&id(2), vec![all(1, 600)]);
    two.modes.changed().await;
    let began = Instant::now();
    two.modes.changed().await;
    assert_eq!((two.modes.now(), began.elapsed()), (vec![], 600 * SECOND));
    settle().await;
    assert_eq!((two.knows(1), two.heard()), (Shows::No, words(&[ON, OVER])));

    // The other computer sleeps through the end of one.
    two.permits.mode(&id(2), vec![all(2, 600)]);
    two.modes.changed().await;
    settle().await;
    two.node.host.sleep(700 * SECOND);
    timeout(2 * SECOND, two.modes.changed()).await.unwrap();
    settle().await;
    assert_eq!((two.modes.now(), two.knows(2)), (vec![], Shows::No));

    // Home does.
    two.on(&[all(3, 600)]).await;
    assert_eq!(two.knows(3), Shows::Yes);
    two.home.node.remote(&id(2)).unwrap().sleep(700 * SECOND);
    assert_eq!((two.knows(3), two.shown()), (Shows::No, vec![mode(3)]));
    assert!(is_no_mode(&two.yes().await), "it does not go out");
    assert_eq!(two.heard(), [ON, OVER, ON, OVER, ON]);
}

#[tokio::test(start_paused = true)]
async fn on_and_off_arrive_wherever_the_connection_is_lost() {
    let faults = [Fault::Cut, Fault::CutAfter, Fault::Silence, Fault::Late(10 * SECOND)];
    for before in 0..12 {
        for fault in faults {
            let two = two().await;
            for (on, knows, shown) in
                [(vec![all(1, None)], Shows::Yes, vec![mode(1)]), (vec![], Shows::No, vec![])]
            {
                let strike = two.wires.strike(HOME, before, fault);
                two.wires.all(HOME, Line::Cut);
                two.permits.mode(&id(2), on);
                sleep(100 * SECOND).await;
                assert!(strike.when().is_some(), "{before} {fault:?}");
                assert_eq!((two.knows(1), two.shown()), (knows, shown), "{before} {fault:?}");
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn whoever_allows_by_it_is_woken_when_it_is_shown_and_when_it_is_not() {
    let two = two().await;
    assert!(two.is_quiet().await, "nothing is on");
    two.permits.mode(&id(2), vec![all(1, None)]);
    assert_eq!(two.turns(Shows::NotYet).await, Shows::Yes);
    assert!(two.is_quiet().await, "nothing else changed");
    two.cut();
    assert_eq!(two.turns(Shows::Yes).await, Shows::NotYet);
    two.wires.dark(HOME, false);
    assert_eq!(two.turns(Shows::NotYet).await, Shows::Yes);
    two.modes.end(mode(1));
    assert_eq!(two.turns(Shows::Yes).await, Shows::No);
}

/// The terminal has an answer on its way in a task of its own meanwhile.
#[tokio::test(start_paused = true)]
async fn one_hears_that_it_was_ended_while_an_answer_is_on_its_way() {
    let Two { wires, home, permits, node: _node, modes } = two().await;
    home.node.carry(&id(2), name::START, start(1, "want the mode")).await.unwrap();
    permits.mode(&id(2), vec![all(1, None)]);
    settle().await;
    let permits = Arc::new(permits);
    permits.turned().await;
    let (answers, request) = (Arc::clone(&permits), permits.open().remove(0));
    wires.all(HOME, Line::Held);
    let answer = spawn("test.answer", async move {
        answers.settle(&request, PermitAnswer::AllowOnce, PermitBy::Bypass, None).await.map(drop)
    });
    modes.end(mode(1));
    assert!(timeout(5 * SECOND, permits.turned()).await.is_err());
    assert_eq!(permits.shown(&id(2), mode(1)), Shows::Yes, "it has not heard yet");
    wires.all(HOME, Line::Open);
    timeout(SECOND, permits.turned()).await.unwrap();
    assert_eq!(permits.shown(&id(2), mode(1)), Shows::No);
    assert!(is_no_mode(&answer.await.unwrap()));
}

#[tokio::test(start_paused = true)]
async fn what_a_tool_can_send_turns_nothing_on() {
    let two = two().await;
    let on = body(&ModeNow { bypass: vec![all(1, None)] });
    let sent = two.home.node.carry(&id(2), name::MODE, on).await;
    let Err(MeshError::Refused(refusal)) = sent else { panic!("it was taken: {sent:?}") };
    assert_eq!(refusal.code, NOT_ALLOWED);
    settle().await;
    assert_eq!(two.modes.now(), []);
    // Nor does it reach a computer that is no agent's.
    two.permits.mode(&id(3), vec![all(1, None)]);
    assert_eq!(two.permits.shown(&id(3), mode(1)), Shows::No);
}
