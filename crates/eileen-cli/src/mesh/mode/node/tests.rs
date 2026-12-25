//! What a person reads at a computer whose homes turned the mode on, and what becomes of it there.
//! A test plays the homes. `serve`'s tests have it over two real nodes.

use std::io;
use std::sync::Mutex;

use eileen_contracts::ids::{AgentId, Untrusted};
use eileen_mesh::node::MachineId;
use eileen_rt::task::spawn;
use tokio::task::{JoinHandle, yield_now};
use tokio::time::{advance, timeout};

use super::*;
use crate::mesh::asks::terminal::tests::{HANG, Reader};

const HOUR: Duration = Duration::from_hours(1);

/// The mode with this number, for all the agents from desk.
pub(in crate::mesh) fn on(number: u128, left: Option<Duration>) -> Shown {
    let (home, computer) = (MachineId::from_random([7; 16]), "desk".to_owned());
    Shown { home, computer, id: BypassId::from_parts(1, number), agent: None, left }
}

fn for_one(number: u128, label: &str, left: Option<Duration>) -> Shown {
    let agent = (AgentId::from_parts(1, number), Untrusted::new(label.to_owned()));
    Shown { agent: Some(agent), ..on(number, left) }
}

/// What the homes say is on.
#[derive(Debug, Clone, Default)]
pub(in crate::mesh) struct Homes(Arc<(Mutex<Vec<Shown>>, Notify)>);

impl Homes {
    /// They say this from now on.
    pub(in crate::mesh) fn say(&self, on: Vec<Shown>) {
        *self.0.0.lock().unwrap() = on;
        self.0.1.notify_one();
    }
}

impl Source for Homes {
    fn now(&self) -> Vec<Shown> {
        self.0.0.lock().unwrap().clone()
    }

    async fn changed(&mut self) {
        self.0.1.notified().await;
    }

    fn end(&self, id: BypassId) {
        let left = self.now().into_iter().filter(|one| one.id != id).collect();
        self.say(left);
    }
}

#[test]
fn a_person_reads_when_it_begins_and_ends_and_every_five_minutes_between() {
    let mut board = Board::default();
    let start = Instant::now();
    let mut reads = |minutes: u64, on: &[Shown], can_type| {
        let now = start + Duration::from_mins(minutes);
        let lines = board.tells(on.to_vec(), now, can_type).join("\n");
        (lines, title(&board.on()).unwrap_or_default())
    };
    let left = |minutes| Some(Duration::from_mins(minutes));
    let begins = "The bypass mode is on for the agents from desk, for 1 hour from now. It was turned \
                  on at desk.\nEverything is allowed for them on this computer, and nobody is asked.";
    let and_off = " Type `off` to end it.";
    let allowed = "everything allowed for the agents from desk";
    assert_eq!(reads(0, &[], true), (String::new(), String::new()));
    assert_eq!(
        reads(1, &[on(1, left(60))], true),
        (format!("{begins}{and_off}"), format!("1 hour left: {allowed}"))
    );
    assert_eq!(
        reads(5, &[on(1, left(56))], true),
        (String::new(), format!("56 minutes left: {allowed}"))
    );
    let still = "The bypass mode is still on for the agents from desk, for 55 minutes from now.";
    assert_eq!(reads(6, &[on(1, left(55))], true).0, format!("{still}{and_off}"));

    // Another one is told at once, and both of them when the first is due again.
    let one = |left| for_one(2, "fix-login", left);
    let (said, title) = reads(9, &[on(1, left(52)), one(None)], false);
    let begins = "The bypass mode is on for the agent fix-login from desk, until somebody turns it \
                  off. It was turned on at desk.\nEverything is allowed for them on this computer, and \
                  nobody is asked.";
    assert_eq!(said, begins, "nobody can type here");
    assert_eq!(title, format!("until you turn it off: {allowed} and 1 more"));
    assert_eq!(reads(10, &[on(1, left(51)), one(None)], false).0, "");
    let still = "The bypass mode is still on for the agents from desk, for 50 minutes from now.\nThe \
                 bypass mode is still on for the agent fix-login from desk, until somebody turns it off.";
    assert_eq!(reads(11, &[on(1, left(50)), one(None)], false).0, still);

    let over = "The bypass mode is over for the agents from desk. What already runs goes on.";
    let (said, title) = reads(12, &[one(None)], true);
    let last = "until you turn it off: everything allowed for the agent fix-login from desk";
    assert_eq!((&*said, &*title), (over, last));
    // Turned on anew it is another one, and what holds now stands last.
    let (said, _) = reads(13, &[on(3, left(60))], true);
    assert!(
        said.starts_with("The bypass mode is over for the agent fix-login from desk."),
        "{said}"
    );
    assert!(
        said.contains(".\nThe bypass mode is on for the agents from desk, for 1 hour"),
        "{said}"
    );
    assert_eq!(reads(14, &[], true), (over.to_owned(), String::new()));
    // After a while without any it begins to count anew.
    reads(60, &[on(4, None)], true);
    assert_eq!(reads(64, &[on(4, None)], true).0, "");
    assert!(reads(65, &[on(4, None)], true).0.contains("still on"));
}

/// Whoever starts an agent chooses its name, and may have a model do it.
#[test]
fn no_name_can_look_like_a_line_of_eileens_own() {
    let label = "x\nThe bypass mode is over for the agents from desk.";
    let one = for_one(1, label, None);
    let lines = Board::default().tells(vec![one.clone()], Instant::now(), false).join("\n");
    assert_eq!(lines.lines().count(), 2, "{lines}");
    assert!(whom(&one).starts_with("the agent “x") && !whom(&one).contains('\n'), "{}", whom(&one));
    assert_eq!(whom(&for_one(1, " ", None)), "an agent from desk");
    let odd = Shown { computer: "Kim's desk".to_owned(), ..on(1, None) };
    assert_eq!(whom(&odd), "the agents from “Kim's desk”");
}

/// The half beside the node, which runs.
fn running() -> (Homes, Board, JoinHandle<()>) {
    let homes = Homes::default();
    let (link, board) = halves(homes.clone());
    (homes, board, spawn("test.modes", link.runs()))
}

/// Shows what there is to show until all is quiet.
async fn settles(board: &mut Board, talk: &mut Talk<impl Write>) {
    for _ in 0..20 {
        tokio::select! {
            biased;
            () = board.news() => board.shows(talk),
            () = yield_now() => {}
        }
    }
}

#[tokio::test(start_paused = true)]
async fn what_the_terminal_does_not_take_in_time_ends() {
    let (homes, mut board, _runs) = running();
    let mut person = Reader::default();
    let mut talk = Talk::nobody(person.screen.clone());
    homes.say(vec![on(1, Some(HOUR))]);
    settles(&mut board, &mut talk).await;
    person.until("The bypass mode is on").await;
    // From now on somebody holds the terminal. What stands there goes on, and the next one ends.
    homes.say(vec![on(1, Some(HOUR)), on(2, None)]);
    let ids = |homes: &Homes| homes.now().iter().map(|one| one.id).collect::<Vec<_>>();
    for _ in 0..9 {
        sleep(LOOK_EVERY).await;
    }
    assert_eq!(ids(&homes).len(), 2, "it may still take a line");
    for _ in 0..3 {
        sleep(LOOK_EVERY).await;
    }
    assert_eq!(ids(&homes), [on(1, None).id]);
    sleep(HOUR).await;
    assert_eq!(ids(&homes), [on(1, None).id], "it was seen");

    // One that comes late, but not too late, goes on.
    homes.say(vec![on(3, None)]);
    for _ in 0..9 {
        sleep(LOOK_EVERY).await;
    }
    settles(&mut board, &mut talk).await;
    sleep(HOUR).await;
    assert_eq!(ids(&homes), [on(3, None).id]);
}

/// A terminal whose window has gone.
struct Gone;

impl Write for Gone {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn all_of_it_ends_with_the_terminal() {
    let (homes, board, runs) = running();
    homes.say(vec![on(1, None)]);
    drop(board);
    timeout(HANG, runs).await.unwrap().unwrap();

    let (homes, mut board, runs) = running();
    let mut talk = Talk::nobody(Gone);
    settles(&mut board, &mut talk).await;
    advance(LOOK_EVERY).await;
    assert!(!runs.is_finished(), "there was nothing to show");
    homes.say(vec![on(1, None)]);
    settles(&mut board, &mut talk).await;
    timeout(HANG, runs).await.unwrap().unwrap();
    assert!(board.shown.is_empty() && !board.takes("off"));
}

#[tokio::test(start_paused = true)]
async fn whoever_types_off_ends_all_of_it() {
    let (homes, mut board, _runs) = running();
    let mut person = Reader::default();
    let mut talk = Talk::nobody(person.screen.clone());
    // Nothing is on yet, so this ends nothing later.
    assert!(!board.takes("off"));
    homes.say(vec![on(1, Some(HOUR)), for_one(2, "fix-login", None)]);
    settles(&mut board, &mut talk).await;
    person.until("for the agent fix-login from desk").await;
    assert!(!board.takes("no") && homes.now().len() == 2);
    assert!(board.takes("Turn it off."));
    settles(&mut board, &mut talk).await;
    person.until("over for the agents from desk").await;
    person.until("over for the agent fix-login from desk").await;
    assert_eq!(homes.now(), []);
}

#[tokio::test(start_paused = true)]
async fn the_time_that_is_left_is_passed_on_each_second() {
    let (homes, mut board, _runs) = running();
    let mut person = Reader::default();
    let mut talk =
        Talk::nobody(person.screen.clone()).titled(|name| (name == "TERM").then(|| "xterm".into()));
    let minutes = |minutes: u64| Some(Duration::from_mins(minutes));
    homes.say(vec![on(1, minutes(60))]);
    settles(&mut board, &mut talk).await;
    person.until("]0;1 hour left: everything allowed").await;
    // Nobody hears of this, since nothing began or ended.
    *homes.0.0.lock().unwrap() = vec![on(1, minutes(42))];
    timeout(LOOK_EVERY * 2, board.news()).await.unwrap();
    board.shows(&mut talk);
    person.until("]0;42 minutes left: everything allowed").await;
}
