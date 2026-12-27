//! Everything is allowed on the other computer: what the terminal shows of it, and what ends it.

use std::sync::OnceLock;

use eileen_contracts::mesh::{BypassCovers, BypassEnds};
use eileen_mesh::roster::Roster;

use super::*;
use crate::mesh::asks::PATIENCE;
use crate::mesh::asks::bypass::LOOKS;

/// What a terminal is sent for its window to have this title.
fn titled(title: &str) -> String {
    format!("\u{1b}]0;{title}\u{7}")
}

/// Another side of the same terminal, as where this computer runs the agents of another home too.
#[derive(Default)]
struct Other {
    /// What is on there, and what tells of it.
    there: Arc<(Mutex<Vec<On>>, Notify)>,
    shown: Vec<On>,
}

impl Side<Screen> for Other {
    fn news(&mut self) -> Later<'_, ()> {
        Box::pin(self.there.1.notified())
    }

    fn shows(&mut self, _talk: &mut Talk<Screen>) {
        self.shown.clone_from(&self.there.0.lock().unwrap());
    }

    fn on(&mut self) -> Vec<On> {
        self.shown.clone()
    }

    fn off(&mut self, _talk: &mut Talk<Screen>) -> bool {
        self.there.0.lock().unwrap().clear();
        !self.shown.is_empty()
    }
}

#[tokio::test(start_paused = true)]
async fn one_title_says_what_is_on_and_one_off_ends_it_on_every_side() {
    let other = Other::default();
    let there = Arc::clone(&other.there);
    let mut table = Table::in_a_window(vec![Box::new(other)]);
    for (is_on_here, is_on_there, title, line) in [
        (true, false, "5 minutes left: everything allowed on studio", "off"),
        (false, true, "until you turn it off: everything allowed for desk", "off"),
        (true, true, "until you turn it off: everything allowed for desk and 1 more", "off"),
        (false, false, "", "off"),
        // A question came up while it was typed.
        (true, false, "5 minutes left: everything allowed on studio", "ff"),
        (false, true, "until you turn it off: everything allowed for desk", "f"),
        // This is about the agents that ask here.
        (true, false, "5 minutes left: everything allowed on studio", "ask again"),
    ] {
        if is_on_there {
            let what = "everything allowed for desk".to_owned();
            there.0.lock().unwrap().push(On { what, left: None });
            there.1.notify_one();
        }
        if is_on_here {
            table.allows_everything().await;
        }
        if !title.is_empty() {
            table.until(&titled(title)).await;
        }
        table.types(line).await;
        table.types("Hello?").await;
        let read = table.until(NOTHING_WAITS).await;
        let ends_here = read.contains("Everything is no longer allowed on studio.");
        let is_any = is_on_here || is_on_there;
        assert_eq!((ends_here, read.contains(IS_OFF)), (is_on_here, !is_any), "{title}: {read}");
        assert_eq!(read.contains(&titled("")), is_any, "{title}: {read}");
        assert_eq!(table.agents.allowed(), []);
        assert!(there.0.lock().unwrap().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn the_mode_lets_a_call_through_once_its_computer_shows_it_and_that_is_on_record() {
    let mut table = Table::in_a_window(Vec::new());
    table.allows_everything().await;
    let id = BypassId::from_parts(1, 1);
    let ends = BypassEnds::After { seconds: 5 * 60 };
    assert_eq!(table.agents.allowed(), [Bypass { id, covers: BypassCovers::All, ends }]);
    let title = titled("5 minutes left: everything allowed on studio");
    table.until(&title).await;

    table.wants(run(1));
    for _ in 0..100 {
        yield_now().await;
    }
    assert_eq!(table.agents.told(), [], "nothing shows it there yet");
    // No event says that this changed, and the next look at the clock is a second away.
    let before = Instant::now();
    table.agents.says(Shows::Yes);
    assert_eq!(table.told().await, [Answer::Mode(id)]);
    assert_eq!(Instant::now(), before);

    let screen = table.person.screen.clone();
    let (agents, asked) = table.ends().await;
    assert_eq!(agents.allowed(), [], "it ends there too");
    assert_eq!(agents.folder.rows(), ["began", "allowed 1", "ended stopped"]);
    let [(_, CheckBy::Finger, _)] = asked.check.asked()[..] else { panic!("one finger for all") };
    let shown = screen.shown();
    assert!(shown.rfind(&titled("")) > shown.rfind(&title), "the old title is not back: {shown:?}");
}

/// Each of these comes at the very moment at which the terminal would look at the mode again, which
/// begins to cover the request just then.
#[tokio::test(start_paused = true)]
async fn what_the_person_types_comes_before_whatever_is_due() {
    let begins = |table: &Table| *table.agents.shows.lock().unwrap() = Shows::Yes;
    let mut table = Table::new(Vec::new());
    table.allows_everything().await;
    table.agents.says(Shows::NotYet);
    table.wants(run(1));
    table.until("a few words for the agent.").await;
    sleep(READ).await;
    begins(&table);
    let no = Typed { line: "no".to_owned(), at: Instant::now() + LOOKS };
    table.keys.as_ref().unwrap().try_send(no).unwrap();
    advance(LOOKS).await;
    assert_eq!(table.told().await, [Answer::No(None)]);
    // Nobody can end it any more.
    let mut table = Table::new(Vec::new());
    table.allows_everything().await;
    table.agents.says(Shows::NotYet);
    table.wants(run(1));
    sleep(LOOKS).await;
    begins(&table);
    drop(table.keys.take());
    advance(LOOKS).await;
    assert_eq!(table.told().await, [Answer::Rule(Rule::Nobody)]);
}

/// The same with a no in the system's window. What is new comes by hand here, since a thread of its
/// own waits for that window.
#[tokio::test(start_paused = true)]
async fn a_no_in_the_systems_window_comes_before_whatever_is_due() {
    let (agents, asked, person) =
        (Arc::new(Agents::new(Vec::new())), Asked::new(), Reader::default());
    // Those windows go at once.
    asked.check.set_person(FakePerson::Answers(CheckAnswer::Closed));
    let (_keys, typed) = channel::bounded("test.typed", ROOM);
    let mut talk = Talk::new(typed, person.screen.clone());
    let mut side = agents.asking(asked.person());
    let mut comes = async |line: Option<&str>, ended: Option<Done>, then: Duration| {
        if let Some(line) = line {
            side.types(&Typed::now(line), &mut talk);
        } else {
            side.ended = ended;
            side.shows(&mut talk);
        }
        advance(then).await;
    };
    let shows = |shows| *agents.shows.lock().unwrap() = shows;
    let checked = |answer| Some(Done::Checked(Ok(answer)));
    comes(Some("allow everything on studio"), None, READ).await;
    comes(None, None, Duration::ZERO).await;
    comes(None, checked(CheckAnswer::Allowed), Duration::ZERO).await;
    shows(Shows::NotYet);
    agents.open.lock().unwrap().push(run(1));
    comes(None, None, PATIENCE).await;
    comes(None, None, Duration::ZERO).await;
    comes(None, Some(Done::Looked(Ok(()))), READ).await;
    comes(Some("yes"), None, LOOKS).await;
    shows(Shows::Yes);
    comes(None, checked(CheckAnswer::Denied), Duration::ZERO).await;
    assert_eq!(agents.hear().await, [Answer::No(None)]);
}

/// Another side of the terminal, which counts in each of its turns what these agents have on record.
#[derive(Clone, Default)]
struct Turns {
    agents: Arc<OnceLock<Arc<Agents>>>,
    counts: Arc<Mutex<Vec<usize>>>,
}

impl Side<Screen> for Turns {
    fn news(&mut self) -> Later<'_, ()> {
        Box::pin(pending())
    }

    fn shows(&mut self, _talk: &mut Talk<Screen>) {
        if let Some(agents) = self.agents.get() {
            self.counts.lock().unwrap().push(agents.folder.rows().len());
        }
    }

    fn on(&mut self) -> Vec<On> {
        Vec::new()
    }

    fn off(&mut self, _talk: &mut Talk<Screen>) -> bool {
        false
    }
}

/// So `off` is heard before each of them, whatever else happens meanwhile.
#[tokio::test(start_paused = true)]
async fn one_call_goes_through_in_each_turn_however_many_wait() {
    let turns = Turns::default();
    let mut table = Table::in_a_window(vec![Box::new(turns.clone())]);
    table.allows_everything().await;
    turns.agents.set(Arc::clone(&table.agents)).ok().unwrap();
    *table.agents.shows.lock().unwrap() = Shows::Yes;
    // Each brings an event, and all of these are there at once.
    for number in 1..=6 {
        table.wants(run(number));
    }
    let before = Instant::now();
    let all_run = async {
        while table.agents.told().len() < 6 {
            yield_now().await;
        }
    };
    timeout(HANG, all_run).await.unwrap();
    assert_eq!(Instant::now(), before, "none waits for the next look at the clock");
    let counts = turns.counts.lock().unwrap().clone();
    // The first row says that it began.
    assert_eq!(counts.first(), Some(&1));
    assert!(counts.is_sorted_by(|one, next| *one == *next || one + 1 == *next), "{counts:?}");
}

#[tokio::test(start_paused = true)]
async fn the_mode_ends_with_its_time_although_nothing_else_happens() {
    let mut table = Table::in_a_window(Vec::new());
    table.agents.says(Shows::Yes);
    let before = Instant::now();
    table.allows_everything().await;
    for left in ["4 minutes", "1 minute", "less than a minute"] {
        table.until(&titled(&format!("{left} left: everything allowed on studio"))).await;
    }
    table.until("no longer allowed on studio: the time is over.").await;
    let took = before.elapsed().checked_sub(Duration::from_mins(5)).unwrap();
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(table.agents.allowed(), []);
    assert_eq!(table.agents.folder.rows(), ["began", "ended time"]);
    table.wants(run(1));
    table.until("asks for your yes.").await;
}

/// The reader's thread takes the line while this terminal stands still, and then all is due at once.
#[tokio::test(start_paused = true)]
async fn off_comes_before_a_yes_that_would_go_again() {
    let mut table = Table::new(Vec::new());
    table.agents.says(Shows::Yes);
    table.allows_everything().await;
    table.agents.ways.lock().unwrap().push_back(MeshError::NoAnswer);
    table.wants(run(1));
    let told = table.told().await;
    // The news that it did not get there.
    for _ in 0..100 {
        yield_now().await;
    }
    table.sends(Typed::now("off")).await;
    advance(SOON).await;
    table.until("Everything is no longer allowed on studio").await;
    table.until("asks for your yes.").await;
    assert_eq!(table.agents.told(), told, "it goes again after `off`");
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_put_on_record_is_not_allowed() {
    let mut table = Table::new(Vec::new());
    std::fs::remove_dir(&table.agents.folder.0).unwrap();
    table.types("allow everything").await;
    table.until("nothing changed.").await;
    // Nor is what comes after the record is lost.
    std::fs::create_dir_all(&table.agents.folder.0).unwrap();
    table.agents.says(Shows::Yes);
    table.allows_everything().await;
    std::fs::remove_dir_all(&table.agents.folder.0).unwrap();
    table.wants(run(1));
    table.until("asks for your yes.").await;
    assert_eq!((table.agents.told(), table.agents.allowed()), (Vec::new(), Vec::new()));
}

#[test]
fn everything_can_be_allowed_on_those_computers_alone_that_take_orders_from_here() {
    let mut roster = Roster::new([1; 16], [1; 32]).unwrap();
    for (number, label, reach, was_there) in [
        (2, "gives orders", Some("desk:46370"), true),
        (3, "takes orders", None, true),
        (4, "was never there", None, false),
    ] {
        let other = Roster::new([number; 16], [number; 32]).unwrap();
        let key = other.keys().public();
        roster.pair(key, label, reach).unwrap();
        if was_there {
            roster.met(key, other.machine()).unwrap();
        }
    }
    let there = take_orders(roster.paired().iter());
    let labels: Vec<_> = there.iter().map(|one| one.label.as_str()).collect();
    assert_eq!(labels, ["takes orders"]);
}
