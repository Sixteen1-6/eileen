//! Several agents of one name, and a computer whose agents never stop.

use super::share::{MAX_LEFT, MAX_REMARKS, MAX_WAITING};
use super::*;

/// What one of any number of agents wants. Nobody can tell them from real ones.
fn invented(agent: u128, number: u64, needs: WantNeed) -> Request {
    let mut request = run(number);
    request.agent = AgentId::from_parts(2, agent);
    request.label = text(&format!("invented-{agent}"));
    request.want.needs = vec![needs];
    request
}

/// Those of these lines that tell the person something, and no bell and no answer.
fn told(did: &[String]) -> Vec<&String> {
    did.iter().filter(|line| *line != "rings" && !line.starts_with("rule for ")).collect()
}

#[test]
fn an_agent_with_the_name_of_another_one_is_called_by_a_piece_of_its_id_too() {
    let mut home = Home::default();
    let who = |home: &Home| home.did.posed.lines().nth(1).unwrap().to_owned();
    home.wants(run(1));
    assert_eq!(who(&home), format!("{WHO} asks for your yes."));
    // While that stands, it is called as it was.
    let twin = |number| wanted(2, number, bash(&format!("run {number}")));
    let behind = format!("One more request waits behind that of {WHO}.");
    assert_eq!(home.wants(twin(2)), all(["rings", &behind]));
    assert_eq!(home.says_no(1)[0], format!("{WHO} was told no."));
    let second = "Claude on studio (fix-login #00002)";
    assert_eq!(who(&home), format!("{second} asks for your yes."));
    assert!(home.did.posed.contains(&format!("\nA yes lets {second} do this once.\n")));
    assert_eq!(home.says_no(2)[0], format!("{second} was told no."));
    home.wants(run(3));
    assert_eq!(who(&home), "Claude on studio (fix-login #00001) asks for your yes.");
    home.says_no(3);
    // Whoever is called otherwise needs none, by its own name, its AI or its computer.
    let (mut codex, mut laptop) = (twin(5), from_laptop(run_of(4, 6)));
    codex.route = Route::CODEX;
    laptop.label = text("fix-login");
    for (request, called) in [
        (run_of(3, 4), "Claude on studio (agent-3)"),
        (codex, "Codex on studio (fix-login)"),
        (laptop, "Claude on laptop (fix-login)"),
    ] {
        let number = request.number;
        home.wants(request);
        assert_eq!(who(&home), format!("{called} asks for your yes."));
        home.says_no(number);
    }
}

#[test]
fn a_piece_of_its_id_names_a_stopped_agent_in_any_way_that_is_shown() {
    for named in ["fix-login #0000c", "#0000C", "0000c"] {
        let mut home = Home::default();
        for (agent, first) in [(11, 1), (12, 4)] {
            for number in first..first + 3 {
                home.wants(wanted(agent, number, bash(&format!("run {number}"))));
                home.says_no(number);
            }
        }
        let again = "You are asked again about Claude on studio (fix-login #0000C).";
        assert_eq!(home.types(&format!("ask again {named}")), all([again]), "{named}");
        // The other one is not, and is the only one now.
        let rule = format!("rule for 7: {}", Rule::Stopped.for_the_agent());
        assert_eq!(home.wants(wanted(11, 7, bash("run 7"))), all([&rule]));
        assert_eq!(home.types("ask again").len(), 1);
        assert_eq!(home.wants(wanted(11, 8, bash("run 8"))), all(["rings", "asks 8"]));
    }
}

#[test]
fn an_agent_is_named_with_or_without_the_quotes_around_its_name() {
    for named in ["write docs", "“write docs”"] {
        let mut home = Home::default();
        for number in 1..=3 {
            let mut request = run(number);
            request.label = text("write docs");
            home.wants(request);
            home.says_no(number);
        }
        let again = "You are asked again about Claude on studio (“write docs”).";
        assert_eq!(home.types(&format!("ask again {named}")), all([again]), "{named}");
    }
}

/// Forty agents that nobody started want what Eileen blocks, ten times a second for ten seconds.
#[test]
fn a_computer_that_invents_agents_does_not_push_what_stands_off_the_screen() {
    let mut home = Home::default();
    home.wants(from_laptop(run_of(1, 1)));
    let (mut lines, mut answers) = (0, 0);
    for round in 0..100 {
        home.open.truncate(1);
        let agents = (round * 40)..(round * 40 + 40);
        home.open.extend(agents.map(|agent| invented(agent, 2, WantNeed::Bypass)));
        let did = home.look();
        lines += told(&did).len();
        answers += did.iter().filter(|line| line.starts_with("rule for ")).count();
        home.later(Duration::from_millis(100));
    }
    assert_eq!(answers, 4_000, "each is told no");
    assert_eq!(
        lines,
        usize::try_from(MAX_REMARKS).unwrap() + 1,
        "and one line says that more came"
    );
    assert!(home.yes_opens(), "what stands can be answered");
    // Somebody is there, so they hear of the next ones.
    home.open.truncate(1);
    home.open.extend((0..40).map(|agent| invented(agent, 3, WantNeed::Bypass)));
    let did = home.look();
    let blocks = |who: &str| {
        format!(
            "{who} wants something that Eileen blocks unless you allow everything, so it is told \
             no."
        )
    };
    assert_eq!(told(&did)[0], &blocks("Claude on studio (invented-0)"));
    let no_more = "Eileen says no more of this kind about studio until you press Enter, so that it \
                   cannot fill this window.";
    assert_eq!(*told(&did).last().unwrap(), no_more);
    // Another computer has a share of its own.
    let mut blocked = from_laptop(run_of(2, 4));
    blocked.want.needs = vec![WantNeed::Bypass];
    assert_eq!(home.wants(blocked)[0], blocks("Claude on laptop (agent-2)"));
}

#[test]
fn what_runs_out_unseen_is_told_only_so_often_too() {
    let mut home = Home::default();
    home.wants(from_laptop(run_of(1, 1)));
    let mut lines = 0;
    // Three of each agent, so that the third no in a row is told beside them.
    for number in 2..102 {
        let mut request = invented((number / 3).into(), number, WantNeed::Yes);
        request.want.waits_s = 1;
        home.wants(request);
        lines += told(&home.later(2 * SECOND)).len();
        home.closes(number);
    }
    assert_eq!(lines, usize::try_from(MAX_REMARKS).unwrap() + 1);
}

#[test]
fn as_many_wait_where_all_of_them_come_at_once() {
    let mut home = Home::default();
    let count = u64::try_from(MAX_WAITING).unwrap() + 8;
    home.open.extend((1..=count).map(|number| invented(number.into(), number, WantNeed::Yes)));
    let did = home.look();
    assert_eq!(did.iter().filter(|line| line.starts_with("rule for ")).count(), 8, "{did:?}");
    assert_eq!(did.last().unwrap(), "asks 1");
    assert!(home.did.posed.contains(" 31 more wait behind it."), "{}", home.did.posed);
}

#[test]
fn only_so_many_requests_of_one_computer_wait_for_the_person() {
    let mut home = Home::default();
    let count = u64::try_from(MAX_WAITING).unwrap() + 8;
    let mut did = Vec::new();
    for number in 1..=count {
        did.extend(home.wants(invented(number.into(), number, WantNeed::Yes)));
    }
    let rule = |number| format!("rule for {number}: {}", Rule::Crowd.for_the_agent());
    let refused: Vec<_> = did.iter().filter(|line| line.starts_with("rule for ")).collect();
    assert_eq!(refused, (33..=count).map(rule).collect::<Vec<_>>().iter().collect::<Vec<_>>());
    let crowd = "32 requests from studio wait for you, so any more of them are told no.";
    assert_eq!(did.iter().filter(|line| *line == crowd).count(), 1, "{did:?}");
    // How many wait is told at 1, 2, 4, 8 and 16, or these lines alone would fill the window.
    let waits = did.iter().filter(|line| line.contains(" that of Claude on studio (invented-1)"));
    assert_eq!(waits.count(), 5, "{did:?}");
    assert_eq!(told(&did).len(), 1 + 5 + 1);
    // Another computer's request still gets its turn.
    let mut other = home.wants(from_laptop(run_of(1, 100)));
    other.extend(home.says_no(1));
    assert!(!other.iter().any(|line| line.starts_with("rule for ")), "{other:?}");
    // And there is room again.
    assert_eq!(home.wants(invented(200, 200, WantNeed::Yes)), all([]));
}

#[test]
fn requests_that_come_and_go_while_nobody_types_do_not_ring_all_night() {
    let mut home = Home::default();
    let mut did = Vec::new();
    for number in 1..=100 {
        did.extend(home.wants(invented(number.into(), number, WantNeed::Yes)));
        did.extend(home.closes(number));
    }
    let rings = did.iter().filter(|line| *line == "rings").count();
    assert_eq!(rings, usize::try_from(MAX_LEFT).unwrap());
    let rests = "8 requests from studio have come and gone while nobody typed here. Press Enter to \
                 be shown its next ones.";
    assert_eq!(told(&did).last().unwrap().as_str(), rests);
    assert_eq!(told(&did).len(), 2 * rings + 1);
    // One of another computer is shown, and does not wait for those that are not.
    home.wants(run(200));
    assert_eq!(home.wants(from_laptop(run_of(1, 201))), all(["rings", "asks 201"]));
    assert!(home.did.posed.contains("One more waits behind it."), "{}", home.did.posed);
    home.closes(201);
    assert_eq!(home.look(), all([]));
    // Whoever types is there, and sees what waits.
    assert_eq!(home.types(""), all(["rings", "asks 200"]));
}

#[test]
fn no_computer_makes_eileen_forget_an_agent_of_another_one() {
    let mut home = Home::default();
    for number in 1..=3 {
        home.wants(from_laptop(run_of(1, number)));
        home.says_no(number);
    }
    for number in 4..=6 {
        home.wants(run(number));
        home.says_no(number);
    }
    for agent in 0..400 {
        home.wants(invented(agent, 7, WantNeed::Bypass));
        home.closes(7);
    }
    let studio = run(1).machine;
    let known = home.asks.noes.keys().filter(|(machine, _)| *machine == studio).count();
    assert_eq!(known, 128, "as many as it can have itself");
    // Its own agent that was stopped stays so as well: one that was not goes first.
    let rule = |number| format!("rule for {number}: {}", Rule::Stopped.for_the_agent());
    assert_eq!(home.wants(from_laptop(run_of(1, 8))), all([&rule(8)]));
    assert_eq!(home.wants(run(9)), all([&rule(9)]));
}

#[test]
fn a_list_of_stopped_agents_has_an_end() {
    let mut home = Home::default();
    for agent in 0..20 {
        for number in 0..3 {
            let mut request = invented(agent, 1, WantNeed::Yes);
            request.number = u64::try_from(agent).unwrap() * 3 + number;
            home.wants(request.clone());
            home.says_no(request.number);
            home.later(SECOND);
        }
    }
    let [list] = home.types("ask again").try_into().unwrap();
    assert!(list.starts_with("Type `ask again` and one of these names: invented-19, invented-18,"));
    assert!(list.ends_with(", invented-12, 12 more."), "{list}");
}
