//! [`Asks`], one rule at a time. `drawn` runs it in any order.

mod drawn;

use std::io::ErrorKind;

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{Want, WantCovers, WantText};
use eileen_mesh::agents::{ENDED, NO_AGENT, NOT_OPEN, NOT_YOURS};
use eileen_mesh::node::Refusal;
use eileen_platform::PlatformError;

use super::*;

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_mins(1);
/// How [`wanted`] is called.
const WHO: &str = "Claude on studio (fix-login)";

fn text(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

/// What an agent shows of a command.
pub(super) fn bash(command: &str) -> Vec<WantText> {
    vec![WantText { what: text("command"), text: text(command) }]
}

/// What the agent of this number wants, as its request of this number.
pub(super) fn wanted(agent: u8, number: u64, shows: Vec<WantText>) -> Request {
    Request {
        machine: MachineId::from_random([7; 16]),
        computer: "studio".to_owned(),
        agent: AgentId::from_parts(1, agent.into()),
        label: text("fix-login"),
        route: Route::CLAUDE,
        number,
        asked: WallTime(0),
        want: Want {
            tool: text("Bash"),
            folder: text("/home/kim/shop"),
            shows,
            needs: vec![WantNeed::Yes],
            covers: WantCovers::ThisCall,
            why: Vec::new(),
            waits_s: 1_800,
        },
    }
}

/// The request of this number, of the one agent that most tests have. Its command names it.
fn run(number: u64) -> Request {
    wanted(1, number, bash(&format!("run {number}")))
}

/// The same of another agent, whose name is its own.
fn run_of(agent: u8, number: u64) -> Request {
    let mut request = wanted(agent, number, bash(&format!("run {number}")));
    request.label = text(&format!("agent-{agent}"));
    request
}

/// These lines, to compare them with what [`Home`] tells.
fn all<const COUNT: usize>(lines: [&str; COUNT]) -> Vec<String> {
    lines.map(str::to_owned).to_vec()
}

/// The person's computer: what is open there, and what [`Asks`] does about it.
#[derive(Default)]
struct Home {
    asks: Asks,
    open: Vec<Request>,
    did: Did,
}

/// What [`Asks`] did since the last look, in words. A request that is shown whole is `asks 1`.
#[derive(Default)]
struct Did {
    now: Duration,
    all: Vec<String>,
    /// Whether nothing can be written any more.
    torn: bool,
    /// How long the terminal stands still when something is written next.
    stands_still: Duration,
    /// How wide it is, if it says so.
    columns: Option<usize>,
}

impl Out for Did {
    fn columns(&self) -> Option<usize> {
        self.columns
    }

    fn show(&mut self, lines: &str) -> bool {
        self.all.push(lines.replace('\n', " "));
        self.now += mem::take(&mut self.stands_still);
        !self.torn
    }

    fn pose(&mut self, lines: &str) -> Option<Duration> {
        let mut commands =
            lines.lines().filter_map(|line| line.strip_prefix("  command        | run "));
        self.all.push(format!("asks {}", commands.next().unwrap()));
        self.now += mem::take(&mut self.stands_still);
        (!self.torn).then_some(self.now)
    }

    fn ring(&mut self) {
        self.all.push("rings".to_owned());
    }

    fn check(&mut self, words: CheckWords, by: CheckBy) {
        self.all.push(format!("{by:?}: {}", words.as_str()));
    }

    fn take_back(&mut self) {
        self.all.push("takes back".to_owned());
    }

    fn send(&mut self, request: &Request, answer: Answer) {
        let number = request.number;
        self.all.push(match answer {
            Answer::Yes(Yes::Once) => format!("yes to {number}"),
            Answer::Yes(Yes::Always) => format!("always to {number}"),
            Answer::No(None) => format!("no to {number}"),
            Answer::No(Some(words)) => format!("no to {number}: {words}"),
            Answer::Rule(why) => format!("rule for {number}: {why}"),
        });
    }
}

impl Home {
    fn did(&mut self) -> Vec<String> {
        mem::take(&mut self.did.all)
    }

    fn look(&mut self) -> Vec<String> {
        self.asks.look(self.open.clone(), self.did.now, &mut self.did);
        self.did()
    }

    /// An agent wants this too.
    fn wants(&mut self, request: Request) -> Vec<String> {
        self.open.push(request);
        self.look()
    }

    /// Its computer closed the request of this number.
    fn closes(&mut self, number: u64) -> Vec<String> {
        self.open.retain(|request| request.number != number);
        self.look()
    }

    /// The person types a line, a while after the last one.
    fn types(&mut self, line: &str) -> Vec<String> {
        self.later(READ);
        self.types_at_once(line)
    }

    fn types_at_once(&mut self, line: &str) -> Vec<String> {
        self.asks.typed(line, self.did.now, self.did.now, &mut self.did);
        self.did()
    }

    fn checked(&mut self, ended: Result<CheckAnswer, Unasked>) -> Vec<String> {
        self.asks.checked(ended, self.did.now, &mut self.did);
        self.did()
    }

    /// The answer to the request of this number went so.
    fn went(&mut self, number: u64, went: Result<(), MeshError>) -> Vec<String> {
        let request = self.open.iter().find(|request| request.number == number);
        let key = Key::of(request.unwrap());
        let is_over = went.as_ref().map_or_else(is_over, |()| true);
        self.asks.settled(&key, went, self.did.now, &mut self.did);
        let mut did = self.did();
        if is_over {
            did.extend(self.closes(number));
        }
        did
    }

    /// Time passes, and with it whatever is due.
    fn later(&mut self, by: Duration) -> Vec<String> {
        let end = self.did.now + by;
        while let Some(due) = self.asks.due().filter(|due| *due <= end) {
            self.did.now = due.max(self.did.now);
            self.asks.tick(self.did.now, &mut self.did);
        }
        self.did.now = end;
        self.did()
    }

    /// Says no to the request of this number, which stands.
    fn says_no(&mut self, number: u64) -> Vec<String> {
        assert_eq!(self.types("no"), all([&format!("no to {number}")]));
        self.went(number, Ok(()))
    }
}

fn away() -> MeshError {
    MeshError::Away("it sleeps".to_owned())
}

fn refused(code: &str) -> MeshError {
    MeshError::Refused(Refusal::new(code, "it says why"))
}

#[test]
fn one_request_stands_at_a_time_in_the_order_in_which_they_came() {
    let mut home = Home::default();
    assert_eq!(home.wants(run(2)), all(["rings", "asks 2"]));
    // The node gives them by computer and agent, so one that came later may stand before it.
    home.open.insert(0, run(1));
    assert_eq!(
        home.look(),
        all(["rings", &format!("One more request waits behind that of {WHO}.")])
    );
    assert_eq!(home.look(), all([]), "nothing is said twice");
    let more = [run(1), run(3), run_of(2, 4)];
    home.open = [vec![run(2)], more.to_vec()].concat();
    assert_eq!(home.look(), all(["rings", &format!("3 more requests wait behind that of {WHO}.")]));
    // What waits may go before anybody has seen it.
    assert_eq!(home.closes(3), all([]));
    assert_eq!(home.types("no"), all(["no to 2"]));
    assert_eq!(home.look(), all([]), "the next one comes once this answer got there");
    assert_eq!(home.went(2, Ok(())), all([&format!("{WHO} was told no."), "asks 1"]));
    assert_eq!(home.says_no(1), all([&format!("{WHO} was told no."), "asks 4"]));
    assert_eq!(home.says_no(4), all(["Claude on studio (agent-2) was told no."]));
    assert_eq!(home.types("no"), all(["Nothing waits for your answer."]));
}

#[test]
fn a_yes_is_the_systems_check_for_the_request_that_stands() {
    for yes in ["yes", "y", "YES", " Yes. "] {
        let mut home = Home::default();
        home.wants(run(1));
        let opens = "Person: let Claude on studio run “run 1” in shop";
        assert_eq!(home.types(yes), all([opens, OPENS]), "{yes:?}");
        assert_eq!(home.types("yes"), all([IS_OPEN]));
        assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all(["yes to 1"]));
        let on_its_way = format!("Your answer is on its way to {WHO}.");
        assert_eq!(home.types("no"), all([&on_its_way]));
        assert_eq!(home.went(1, Ok(())), all([&format!("{WHO} was told yes.")]));
    }
}

#[test]
fn a_yes_is_for_the_same_again_only_where_that_can_be_given_and_is_typed() {
    let opens = "Person: let Claude on studio run “run 1” in shop";
    let often = format!("{opens}, as often as it wants until this agent ends");
    for (covers, needs, most) in [
        (WantCovers::SameCall, vec![WantNeed::Yes], Yes::Always),
        (WantCovers::ThisCall, vec![WantNeed::Yes], Yes::Once),
        // Something that this Eileen does not know. This once can still be allowed.
        (WantCovers::Other, vec![WantNeed::Yes], Yes::Once),
        // The finger is given each time.
        (WantCovers::SameCall, vec![WantNeed::Finger], Yes::Once),
        (WantCovers::SameCall, vec![WantNeed::Yes, WantNeed::Finger], Yes::Once),
    ] {
        let mut request = run(1);
        (request.want.covers, request.want.needs) = (covers, needs.clone());
        let mut home = Home::default();
        assert_eq!(home.wants(request.clone()), all(["rings", "asks 1"]), "{covers:?}");
        if most == Yes::Once {
            assert_eq!(home.types("always"), all([answers(Yes::Once)]), "{covers:?}, {needs:?}");
        } else {
            assert_eq!(home.types("Always."), all([&often, OPENS]));
            assert_eq!(home.types("yes"), all([IS_OPEN]), "what the window says is what counts");
            assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all(["always to 1"]));
            assert_eq!(home.went(1, Ok(())), all([&format!("{WHO} was told `always`.")]));
        }
        let mut home = Home::default();
        home.wants(request);
        assert!(home.types("yes")[0].ends_with(": let Claude on studio run “run 1” in shop"));
        assert_eq!(
            home.types("always").last().unwrap(),
            match most {
                Yes::Once => answers(Yes::Once),
                Yes::Always => IS_OPEN,
            }
        );
        assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all(["yes to 1"]), "{covers:?}");
    }
}

/// The agent would not hear them, and nobody means all of it who says "yes, but".
#[test]
fn a_yes_with_words_is_none_and_the_question_comes_again() {
    let mut home = Home::default();
    home.wants(run(1));
    home.wants(run_of(2, 2));
    for line in ["yes, but only the tests", "y go on", "always, please"] {
        assert_eq!(home.types(line), all([NO_WORDS, "asks 1"]), "{line:?}");
        assert_eq!(home.types_at_once("yes"), all([EARLY]), "it has to be read again");
    }
    // While the system's window has the question, that stays where it is.
    home.types("yes");
    assert_eq!(home.types("yes, but only the tests"), all([NO_WORDS]));
    assert_eq!(home.types("no, only the tests"), all(["takes back", "no to 1: only the tests"]));
    // A window that only has to close asks nothing any more.
    assert_eq!(home.went(1, Ok(())), all([&format!("{WHO} was told no."), "asks 2"]));
    assert_eq!(home.types("yes, but only the tests"), all([NO_WORDS, "asks 2"]));
}

#[test]
fn the_request_that_stands_comes_again_before_any_other() {
    let mut home = Home::default();
    for number in 1..=3 {
        home.wants(run(number));
        home.says_no(number);
    }
    // Its place is before that of the next, and it may be asked for again.
    home.wants(run(4));
    home.went(4, Err(away()));
    home.wants(run_of(2, 5));
    home.types("ask again");
    let one_more = "One more request waits behind that of Claude on studio (agent-2).";
    assert_eq!(home.later(AGAIN), all([one_more]));
    assert_eq!(home.types("yes, but only the tests"), all([NO_WORDS, "asks 5"]));
}

#[test]
fn a_no_is_the_answer_at_once_with_what_the_person_says() {
    let long = "é".repeat(MAX_LABEL_BYTES);
    let first = "é".repeat(MAX_LABEL_BYTES / 2);
    for (line, answer) in [
        ("no", "no to 1"),
        ("N", "no to 1"),
        ("No.", "no to 1"),
        ("no, use the tests", "no to 1: use the tests"),
        ("n   use  two \t", "no to 1: use  two"),
        ("no yes", "no to 1: yes"),
        (&format!("no {long}"), &format!("no to 1: {first}")),
    ] {
        let mut home = Home::default();
        home.wants(run(1));
        let mut did = home.types(line);
        assert_eq!(did.remove(0), answer);
        assert_eq!(did, if line.contains(&long) { vec![CUT] } else { vec![] });
    }
}

#[test]
fn anything_else_says_what_can_be_typed() {
    let mut home = Home::default();
    home.wants(run(1));
    // A key that is no letter stands in the line that it was typed in.
    let keys = ["yes\u{7}", "\u{7}yes", "always\u{7}", "y\u{1b}[D", "no\u{7}", "\u{fffd}"];
    for line in ["", "yesno", "not now", "ok", "ask", "ask agains"].into_iter().chain(keys) {
        assert_eq!(home.types(line), all([answers(Yes::Once)]), "{line:?}");
    }
    home.says_no(1);
    for line in ["", "yes", "yes please", "always", "no", "ok"] {
        assert_eq!(home.types(line), all(["Nothing waits for your answer."]), "{line:?}");
    }
}

#[test]
fn a_line_typed_before_a_request_could_be_read_counts_for_nothing() {
    for line in ["yes", "no", "ask again", "hm"] {
        let mut home = Home::default();
        home.wants(run(1));
        assert_eq!(home.types_at_once(line), all([EARLY]), "{line:?}");
        home.later(READ.checked_sub(Duration::from_nanos(1)).unwrap());
        assert_eq!(home.types_at_once(line), all([EARLY]), "{line:?}");
        home.later(Duration::from_nanos(1));
        assert_ne!(home.types_at_once(line), all([EARLY]), "{line:?}");
    }
    // A terminal that stands still takes lines all the same. They were meant for something else.
    let mut home = Home::default();
    home.did.stands_still = MINUTE;
    assert_eq!(home.wants(run(1)), all(["rings", "asks 1"]));
    let typed = MINUTE.checked_sub(SECOND).unwrap();
    home.did.now = 2 * MINUTE;
    home.asks.typed("yes", typed, home.did.now, &mut home.did);
    assert_eq!(home.did(), all([EARLY]));
    // The next one begins anew.
    home.wants(run(2));
    home.says_no(1);
    assert_eq!(home.types_at_once("yes"), all([EARLY]));
}

#[test]
fn only_a_check_that_is_passed_or_denied_answers() {
    let locked = PlatformError::Refused { what: "the check", reason: "the screen is locked" };
    let late = PlatformError::DeadlineExceeded { call: "the check" };
    for (ended, says) in [
        (Ok(CheckAnswer::NotRecognized), "This computer did not take that for you."),
        (Ok(CheckAnswer::Closed), "The window closed without an answer."),
        (Ok(CheckAnswer::Busy), "This computer asks you something else right now."),
        (Err(Unasked::Taken), "Another program of Eileen's asks you something right now."),
        (Err(Unasked::System(locked)), "This computer cannot ask you now: the screen is locked."),
        (Err(Unasked::System(late)), "Nobody answered this computer in time."),
        (Err(Unasked::Broke), "Eileen failed to ask you, and its log says why."),
        (
            Err(Unasked::Lock(ErrorKind::PermissionDenied)),
            "Eileen could not hold `person-check.lock` to ask you (permission denied).",
        ),
    ] {
        let mut home = Home::default();
        let mut request = run(1);
        request.want.covers = WantCovers::SameCall;
        home.wants(request);
        for word in ["yes", "always"] {
            assert_eq!(home.types(word).len(), 2, "it can be asked again");
            let still = format!("{says} {WHO} still waits: type `{word}` to try again, or `no`.");
            assert_eq!(home.checked(ended.clone()), all([&still]), "{ended:?}");
        }
        home.types("yes");
        assert_eq!(home.checked(Ok(CheckAnswer::Denied)), all(["no to 1"]));
    }
}

#[test]
fn a_no_takes_the_open_check_back_and_whatever_comes_of_it_counts_for_nothing() {
    let mut home = Home::default();
    home.wants(run(1));
    home.wants(run(2));
    home.types("yes");
    assert_eq!(home.types("no"), all(["takes back", "no to 1"]));
    assert_eq!(home.went(1, Ok(())), all([&format!("{WHO} was told no."), "asks 2"]));
    assert_eq!(home.types("yes"), all([&closing(Yes::Once)]), "its window is still there");
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all([]), "the yes was for the first one");
    let opens = "Person: let Claude on studio run “run 2” in shop";
    assert_eq!(home.types("yes"), all([opens, OPENS]));
}

#[test]
fn a_request_that_its_computer_closes_leaves_the_terminal_and_takes_its_check_along() {
    let mut home = Home::default();
    home.wants(run(1));
    home.wants(run(2));
    home.types("yes");
    let gone = format!("{WHO} no longer waits for your answer.");
    assert_eq!(home.closes(1), all(["takes back", &gone, "asks 2"]));
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all([]));
    assert_eq!(home.closes(2), all([&gone]));
}

#[test]
fn what_this_eileen_cannot_show_or_blocks_is_a_no_at_once() {
    let unknown = format!(
        "{WHO} wants something that this Eileen cannot show you, so it is told no. Update Eileen \
         here."
    );
    let blocked = format!("{WHO} wants something that Eileen blocks, so it is told no.");
    for (needs, line, rule) in [
        (vec![WantNeed::Yes, WantNeed::Other], &unknown, Rule::Unknown),
        (vec![], &unknown, Rule::Unknown),
        (vec![WantNeed::Bypass], &blocked, Rule::Blocked),
        (vec![WantNeed::Bypass, WantNeed::Other], &unknown, Rule::Unknown),
        (vec![WantNeed::Finger, WantNeed::Bypass], &blocked, Rule::Blocked),
    ] {
        let mut home = Home::default();
        let asks = |number| {
            let mut request = run(number);
            request.want.needs.clone_from(&needs);
            request
        };
        let no = |number| format!("rule for {number}: {}", rule.for_the_agent());
        for number in 1..=3 {
            assert_eq!(home.wants(asks(number)), all([line, &no(number)]), "{needs:?}");
        }
        assert_eq!(home.wants(asks(4)), all([&no(4)]), "an agent cannot fill the terminal so");
        assert_eq!(home.went(1, Ok(())), all([]));
        // These are none of the person's noes, so they stop nothing.
        assert_eq!(home.wants(run(5)), all(["rings", "asks 5"]));
    }
}

#[test]
fn a_request_that_takes_the_finger_is_checked_by_it() {
    let mut home = Home::default();
    let mut request = run(1);
    request.want.needs = vec![WantNeed::Yes, WantNeed::Finger];
    home.wants(request);
    assert!(home.types("yes")[0].starts_with("Finger: let Claude on studio run “run 1”"));
}

#[test]
fn a_request_runs_out_here_too() {
    let mut home = Home::default();
    let mut second = run_of(2, 2);
    second.want.waits_s = 60;
    home.wants(run(1));
    home.wants(second);
    assert_eq!(home.later(MINUTE.checked_sub(SECOND).unwrap()), all([]));
    let unseen = "A request of Claude on studio (agent-2) ran out before its turn came.";
    assert_eq!(home.later(SECOND), all([unseen]));
    home.types("yes");
    let late = format!("You did not answer {WHO} in time, which is a no.");
    assert_eq!(home.later(30 * MINUTE), all(["takes back", &late]));
    assert_eq!(home.look(), all([]), "its computer is away, so it is still open there");
    assert_eq!(home.types("yes"), all(["Nothing waits for your answer."]));
    assert_eq!(home.asks.due(), None);
    // The other computer began to count a little earlier.
    home.wants(run(3));
    home.later((30 * MINUTE).checked_sub(NEAR).unwrap());
    assert_eq!(home.closes(3), all([&late]));
}

#[test]
fn three_noes_in_a_row_stop_an_agents_questions() {
    let stops = format!(
        "That was the third no in a row for {WHO}, so from now on it is told no without asking \
         you. Type `ask again` to be asked."
    );
    let told_no = format!("{WHO} was told no.");
    let mut home = Home::default();
    // One typed, one said in the system's window, and one that ran out.
    home.wants(run(1));
    assert_eq!(home.says_no(1), all([&told_no]));
    home.wants(run(2));
    home.types("yes");
    assert_eq!(home.checked(Ok(CheckAnswer::Denied)), all(["no to 2"]));
    assert_eq!(home.went(2, Ok(())), all([&told_no]));
    home.wants(run(3));
    let late = format!("You did not answer {WHO} in time, which is a no.");
    assert_eq!(home.later(30 * MINUTE), all([&late, &stops]));
    let rule = |number| format!("rule for {number}: {}", Rule::Stopped.for_the_agent());
    assert_eq!(home.wants(run(4)), all([&rule(4)]));
    assert_eq!(
        home.wants(run_of(2, 5)),
        all(["rings", "asks 5"]),
        "another agent is still asked for"
    );
    assert_eq!(home.types("ask again"), all([&format!("You are asked again about {WHO}.")]));
    home.says_no(5);
    // Its count begins anew, and a yes sets it back.
    for number in 6..=7 {
        assert_eq!(home.wants(run(number)), all(["rings", &format!("asks {number}")]));
        assert_eq!(home.says_no(number), all([&told_no]));
    }
    home.wants(run(8));
    home.types("yes");
    home.checked(Ok(CheckAnswer::Allowed));
    home.went(8, Ok(()));
    for number in 9..=10 {
        home.wants(run(number));
        assert_eq!(home.says_no(number), all([&told_no]));
    }
    home.wants(run(11));
    assert_eq!(home.says_no(11), all([&told_no, &stops]));
}

#[test]
fn the_person_says_which_agent_may_ask_again() {
    let mut home = Home::default();
    let none = "You are asked about every agent already.";
    assert_eq!(home.types("ask again"), all([none]));
    let labels = ["fix-login", "write docs", "fix-login"];
    for (agent, label) in (1..).zip(labels) {
        for number in 1..=3 {
            let mut request = wanted(agent, number, bash(&format!("run {number}")));
            request.label = text(label);
            home.wants(request);
            home.says_no(number);
        }
    }
    let names = "Type `ask again` and one of these names: fix-login, “write docs”, fix-login.";
    assert_eq!(home.types("ask again"), all([names]));
    assert_eq!(home.types("Ask Again tests"), all([names]));
    let docs = "You are asked again about Claude on studio (“write docs”).";
    assert_eq!(home.types("ask again write docs"), all([docs]));
    let both = format!("You are asked again about {WHO} and {WHO}.");
    assert_eq!(home.types("ask again fix-login"), all([&both]));
    assert_eq!(home.types("ask again"), all([none]));
}

#[test]
fn a_request_whose_answer_does_not_get_there_is_shown_again_whole() {
    let why = "  why            | that computer cannot be reached: it sleeps";
    let failed = |said: &str, again: &str| {
        format!(
            "Your {said} did not get through to {WHO}, which still waits. You are asked {again}."
        )
    };
    let mut home = Home::default();
    home.wants(run(1));
    home.types("yes");
    home.checked(Ok(CheckAnswer::Allowed));
    assert_eq!(home.went(1, Err(away())), all([&failed("yes", "again"), why, "asks 1"]));
    assert_eq!(home.types_at_once("yes"), all([EARLY]));
    // Another one comes first, whether it waits or stands by then.
    home.wants(run_of(2, 2));
    home.types("no");
    let behind = failed("no", "again after the others");
    assert_eq!(home.went(1, Err(away())), all([&behind, why, "asks 2"]));
    assert_eq!(home.says_no(2), all(["Claude on studio (agent-2) was told no.", "asks 1"]));
    home.wants(run_of(2, 3));
    home.types("no");
    home.later(PATIENCE);
    let one_more = "One more request waits behind that of Claude on studio (agent-2).";
    assert_eq!(home.went(1, Err(away())), all([&behind, why, one_more]));
}

#[test]
fn an_answer_on_its_way_holds_the_others_up_for_a_moment_only() {
    let mut home = Home::default();
    home.wants(run(1));
    home.wants(run_of(2, 2));
    assert_eq!(home.types("no"), all(["no to 1"]));
    let moment = Duration::from_nanos(1);
    assert_eq!(home.later(PATIENCE.checked_sub(moment).unwrap()), all([]));
    assert_eq!(home.later(moment), all(["asks 2"]));
    assert_eq!(home.types("no"), all(["no to 2"]), "the first one is still on its way");
    assert_eq!(home.went(1, Ok(())), all([&format!("{WHO} was told no.")]));
}

#[test]
fn an_answer_that_may_have_got_there_is_never_told_as_a_sure_one() {
    for error in [MeshError::NoAnswer, MeshError::Restarted, MeshError::Unreadable] {
        let mut home = Home::default();
        home.wants(run(1));
        home.types("no");
        let failed = format!("Your no may not have got through to {WHO}. You are asked again.");
        assert_eq!(home.went(1, Err(error.clone())).first(), Some(&failed), "{error}");
    }
    let stops = format!("That was the third no in a row for {WHO}, so");
    for (said, word) in [(CheckAnswer::Allowed, "yes"), (CheckAnswer::Denied, "no")] {
        for end in ["closed", "over", "slow", "late", "failed and closed"] {
            let mut home = Home::default();
            for number in 1..=3 {
                home.wants(run(number));
                home.types("yes");
                home.checked(Ok(said));
                if end == "slow" {
                    home.later(30 * MINUTE);
                }
                let failed = home.went(number, Err(MeshError::NoAnswer));
                if end == "late" || end == "failed and closed" {
                    assert_eq!(home.types("no"), all([&format!("no to {number}")]));
                }
                let did = match end {
                    "closed" => home.closes(number),
                    "over" => home.later(30 * MINUTE),
                    "slow" => failed,
                    "late" => home.went(number, Err(refused(NOT_OPEN))),
                    _ => {
                        home.went(number, Err(away()));
                        home.closes(number)
                    }
                };
                let told = format!(
                    "{WHO} no longer waits for your answer. Your {word} may have got through."
                );
                assert_eq!(did.first(), Some(&told), "{end}");
                // A yes is no no, whatever came after it.
                let is_third = did.get(1).is_some_and(|line| line.starts_with(&stops));
                assert_eq!(is_third, word == "no" && number == 3, "{end}: {did:?}");
            }
        }
    }
}

#[test]
fn of_two_answers_that_may_have_got_there_the_one_that_allows_more_is_told() {
    for (first, second, told) in [
        ("always", "yes", "`always`"),
        ("yes", "always", "`always`"),
        ("always", "no", "`always`"),
        ("no", "yes", "yes"),
        ("no", "no", "no"),
    ] {
        let mut home = Home::default();
        let mut request = run(1);
        request.want.covers = WantCovers::SameCall;
        home.wants(request);
        for line in [first, second] {
            home.types(line);
            if line != "no" {
                home.checked(Ok(CheckAnswer::Allowed));
            }
            home.went(1, Err(MeshError::NoAnswer));
        }
        let told =
            format!("{WHO} no longer waits for your answer. Your {told} may have got through.");
        assert_eq!(home.closes(1), all([&told]), "{first}, {second}");
    }
}

#[test]
fn an_answer_to_what_is_over_says_so() {
    let late = format!("Your no came too late: {WHO} no longer waits for it.");
    for over in [ENDED, NO_AGENT, NOT_OPEN, NOT_YOURS] {
        let mut home = Home::default();
        home.wants(run(1));
        home.types("no");
        assert_eq!(home.went(1, Err(refused(over))), all([&late]), "{over}");
        assert_eq!(home.asks.due(), None, "{over}");
    }
    // One that its computer closed meanwhile is over too, and one whose time is, whatever becomes
    // of the answer.
    let key = Key::of(&run(1));
    for closes in [true, false] {
        let mut home = Home::default();
        home.wants(run(1));
        home.types("no");
        let meanwhile = if closes { home.closes(1) } else { home.later(30 * MINUTE) };
        assert_eq!(meanwhile, all([]), "how the answer went is yet to come");
        home.asks.settled(&key, Err(away()), home.did.now, &mut home.did);
        assert_eq!(home.did(), all([&late]));
    }
}

#[test]
fn what_is_over_here_is_not_asked_again_until_its_computer_closes_it() {
    for went in [Ok(()), Err(refused(NOT_OPEN))] {
        let mut home = Home::default();
        home.wants(run(1));
        home.types("no");
        home.asks.settled(&Key::of(&run(1)), went, home.did.now, &mut home.did);
        assert_eq!(home.did().len(), 1);
        assert_eq!(home.look(), all([]), "the news of it is still on its way");
        assert_eq!(home.closes(1), all([]));
    }
}

#[test]
fn a_window_that_is_too_narrow_shows_no_request() {
    let mut home = Home::default();
    home.did.columns = Some(LEAST_COLUMNS - 1);
    assert_eq!(home.wants(run(1)), all(["rings", TOO_NARROW]));
    assert_eq!(home.look(), all([]), "it is said once");
    assert_eq!(home.types("yes"), all([TOO_NARROW]), "nothing stands that this could answer");
    home.did.columns = Some(LEAST_COLUMNS);
    assert_eq!(home.types(""), all(["asks 1"]));
    home.did.columns = Some(LEAST_COLUMNS - 1);
    assert_eq!(home.says_no(1), all([&format!("{WHO} was told no.")]));
    home.wants(run(2));
    home.later(30 * MINUTE);
    assert_eq!(home.types(""), all(["Nothing waits for your answer."]));
}

#[test]
fn a_yes_to_what_could_not_be_shown_becomes_a_no() {
    let mut home = Home::default();
    home.wants(run(1));
    home.types("yes");
    home.checked(Ok(CheckAnswer::Allowed));
    let line = format!(
        "Your yes does not count: {WHO} runs on a newer Eileen, and this one cannot show you all \
         of what it wants. So it is told no. Update Eileen here."
    );
    let rule = format!("rule for 1: {}", Rule::Unknown.for_the_agent());
    assert_eq!(home.went(1, Err(refused(NOT_SHOWN))), all([&line, &rule]));
    assert_eq!(home.went(1, Ok(())), all([]));
}

#[test]
fn a_no_of_eileens_own_goes_again_until_it_got_there() {
    let mut home = Home::default();
    let mut request = run(1);
    (request.want.needs, request.want.waits_s) = (vec![WantNeed::Bypass], 70);
    let rule = format!("rule for 1: {}", Rule::Blocked.for_the_agent());
    assert_eq!(home.wants(request).last(), Some(&rule));
    assert_eq!(home.went(1, Err(away())), all([]), "the person has nothing to do about it");
    assert_eq!(home.later(AGAIN.checked_sub(SECOND).unwrap()), all([]));
    assert_eq!(home.later(SECOND), all([&rule]));
    home.went(1, Err(away()));
    assert_eq!(home.later(AGAIN), all([&rule]));
    home.went(1, Err(away()));
    assert_eq!(home.later(MINUTE), all([]), "its time is over");
    assert_eq!((home.asks.due(), home.look().len()), (None, 0));
}

#[test]
fn an_agent_that_may_ask_again_is_asked_for_what_it_still_wants() {
    let mut home = Home::default();
    for number in 1..=3 {
        home.wants(run(number));
        home.says_no(number);
    }
    home.wants(run(4));
    home.went(4, Err(away()));
    home.types("ask again");
    assert_eq!(home.later(AGAIN), all(["asks 4"]));
}

#[test]
fn once_nobody_can_type_or_read_every_request_is_a_no() {
    let rule = |number| format!("rule for {number}: {}", Rule::Nobody.for_the_agent());
    let mut home = Home::default();
    home.wants(run(1));
    home.wants(run(2));
    home.types("yes");
    home.asks.leave(home.did.now, &mut home.did);
    assert_eq!(home.did(), all([LEFT, "takes back", &rule(1), &rule(2)]));
    assert_eq!(home.wants(run(3)), all([&rule(3)]));
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all([]));

    let mut home = Home::default();
    home.did.torn = true;
    assert_eq!(home.wants(run(1)), all(["rings", "asks 1", &rule(1)]));
}

#[test]
fn the_end_takes_an_open_check_back_once() {
    let mut home = Home::default();
    home.asks.take_back(&mut home.did);
    assert_eq!(home.did(), all([]));
    home.wants(run(1));
    home.types("yes");
    home.asks.take_back(&mut home.did);
    home.asks.take_back(&mut home.did);
    assert_eq!(home.did(), all(["takes back"]));
}

#[test]
fn the_noes_of_too_many_agents_are_not_kept() {
    let mut home = Home::default();
    for agent in 0..=MAX_COUNTED {
        let mut request = run(1);
        request.agent = AgentId::from_parts(2, agent.try_into().unwrap());
        home.wants(request);
        home.says_no(1);
        assert!(home.asks.noes.len() <= MAX_COUNTED);
    }
    let first = (MachineId::from_random([7; 16]), AgentId::from_parts(2, 0));
    assert!(!home.asks.noes.contains_key(&first), "the one that heard its last the longest ago");
}
