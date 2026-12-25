//! Reading an agent's entries page by page, and as many of them as fit in an answer.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::time::sleep;

use super::recap::{done, recap, turn_ended, used};
use super::*;
use crate::agents::NO_AGENT;
use crate::backend::{Carried, Carry};
use crate::node::{BUSY, Body};
use crate::tools::list::{Rooms, shown};
use crate::tools::read::{Reader, fit};
use crate::tools::{Machines, spec};

/// An agent that did something else than to write at some of its entries.
struct Script {
    events: BTreeMap<u64, AgentEvent>,
    question: Option<u64>,
    /// How many of its first entries its computer no longer has.
    gone: u64,
    last: AtomicU64,
    /// How many more entries it has after each page that is read.
    writes: u64,
    /// How many entries a page holds, when that is not how many are asked for.
    holds: Option<u64>,
    /// How long it takes to read a page.
    takes: Duration,
    /// Which page cannot be read, and why. After it its computer is away.
    fails: Option<(usize, MeshError)>,
    /// What was read.
    pages: Mutex<Vec<(u64, u16)>>,
}

impl Script {
    /// One that was told something at `told`.
    fn new(told: &[u64], last: u64) -> Self {
        let told = told.iter().map(|&seq| {
            let input = (seq > 1).then(|| AgentInputId::from_parts(1, seq.into()));
            (seq, AgentEvent::Told { input, text: Untrusted::new(seq.to_string()) })
        });
        Self {
            events: told.collect(),
            question: None,
            gone: 0,
            last: AtomicU64::new(last),
            writes: 0,
            holds: None,
            takes: Duration::ZERO,
            fails: None,
            pages: Mutex::default(),
        }
    }

    fn asks(&mut self, seq: u64) {
        let part = QuestionPart { text: Untrusted::new(seq.to_string()), choices: Vec::new() };
        self.events.insert(seq, AgentEvent::Asked { parts: vec![part] });
    }

    fn entry(&self, seq: u64) -> AgentEntry {
        let said = || AgentEvent::Said { text: Untrusted::new(seq.to_string()) };
        let event = self.events.get(&seq).cloned().unwrap_or_else(said);
        AgentEntry { seq, at: WallTime(0), event }
    }

    fn page(&self, read: &ReadAgent) -> AgentPage {
        let last = self.last.fetch_add(self.writes, Ordering::Relaxed);
        let holds = self.holds.unwrap_or_else(|| read.limit.into());
        let after = read.after.max(self.gone);
        let to = last.min(after.saturating_add(holds));
        let entries = (after.saturating_add(1)..=to).map(|seq| self.entry(seq)).collect();
        let first_kept = self.gone + 1;
        AgentPage { agent: agent(read.agent, self.question, last), first_kept, entries }
    }

    fn pages(&self) -> Vec<(u64, u16)> {
        std::mem::take(&mut *self.pages.lock().unwrap())
    }
}

fn agent(id: AgentId, question: Option<u64>, last: u64) -> Agent {
    let [label, folder] = ["notes", "/home/me"].map(|text| Untrusted::new(text.to_owned()));
    let (route, state) = (Route::CLAUDE, AgentState::Idle);
    let (since, wants, home) = (None, None, None);
    Agent { id, route, label, folder, state, since, question, wants, home, last }
}

impl Carry for &Script {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, _: &'a str, with: Body) -> Pending<'a, Body> {
        let read: ReadAgent = serde_json::from_value(Value::Object(with)).unwrap();
        let count = {
            let mut pages = self.pages.lock().unwrap();
            pages.push((read.after, read.limit));
            pages.len()
        };
        let fails = match &self.fails {
            Some((page, error)) if count == *page => Some(error.clone()),
            Some((page, _)) if count > *page => Some(MeshError::Away("it is off".to_owned())),
            Some(_) | None => None,
        };
        let Value::Object(page) = json!(self.page(&read)) else { panic!("a page is an object") };
        Box::pin(async {
            sleep(self.takes).await;
            fails.map_or(Ok(page), Err)
        })
    }

    fn events(&self) -> Receiver<MeshEvent> {
        broadcast::channel(1).1
    }
}

macro_rules! reader {
    ($script:expr) => {
        Reader {
            backend: &Carried(&$script),
            machine: &MachineId::from_random([0; 16]),
            agent: AgentId::from_parts(1, 1),
        }
    };
}

fn seqs(entries: &[AgentEntry]) -> Vec<u64> {
    entries.iter().map(|entry| entry.seq).collect()
}

#[tokio::test]
async fn the_newest_entries_are_read_unless_others_are_asked_for() {
    let script = Script::new(&[1], 1_000);
    for (after, limit, gives, reads) in [
        (None, Some(3), 998..=1_000, 2),
        (None, Some(0), 1_000..=1_000, 2),
        (None, Some(9_999), 745..=1_000, 2),
        (Some(10), None, 11..=266, 1),
        (Some(10), Some(2), 11..=12, 1),
        (Some(990), Some(9_999), 991..=1_000, 1),
    ] {
        let page = reader!(script).entries(after, limit, in_time()).await.unwrap();
        assert_eq!(seqs(&page.entries), gives.collect::<Vec<_>>(), "{after:?} {limit:?}");
        assert_eq!(script.pages().len(), reads);
    }
}

#[tokio::test]
async fn without_a_limit_an_answer_shows_as_many_of_the_newest_as_fit() {
    for (letters, reads) in [(0, 6), (30, 4), (200, 3), (1_000, 2)] {
        let mut script = Script::new(&[1], 900);
        let said = |seq| {
            let text = format!("{seq} {}", "a".repeat(letters));
            (seq, AgentEvent::Said { text: Untrusted::new(text) })
        };
        script.events.extend((2..=900).map(said));
        let page = reader!(script).entries(None, None, in_time()).await.unwrap();
        assert_eq!(script.pages().len(), reads, "{letters}");
        let all = (1..=900).map(|seq| script.entry(seq)).collect();
        assert_eq!(shows(page.entries, 1, None, 900), shows(all, 1, None, 900), "{letters}");
    }
}

#[tokio::test]
async fn no_more_entries_are_read_than_were_asked_for() {
    // The agent goes on while it is read.
    let mut script = Script::new(&[1], 1_000);
    script.writes = 10;
    let page = reader!(script).entries(None, Some(3), in_time()).await.unwrap();
    let newest = page.agent.last;
    assert_eq!(seqs(&page.entries), (newest - 2..=newest).collect::<Vec<_>>());

    // A computer that sends more than it was asked for.
    let mut script = Script::new(&[1], 1_000);
    script.holds = Some(9);
    let page = reader!(script).entries(Some(10), Some(2), in_time()).await.unwrap();
    assert_eq!(seqs(&page.entries), [11, 12]);
}

#[tokio::test]
async fn what_an_agent_did_since_its_last_message_is_found_with_few_pages() {
    for (told, last, reads, after, covers) in [
        // All in the first look.
        (vec![1, 35], 40, 1, 34, 6),
        (vec![1, 990], 1_000, 1, 989, 11),
        // Further back than the first look goes.
        (vec![1, 900], 1_000, 2, 899, 101),
        (vec![1, 700], 1_000, 3, 699, 301),
        // Further back than anything looks: the rest counts as not covered.
        (vec![1], 5_000, 6, 0, 1_024),
    ] {
        let script = Script::new(&told, last);
        let story = reader!(script).latest(last, in_time()).await.unwrap();
        let (pages, covered) = (script.pages(), seqs(&story.entries));
        assert_eq!((pages.len(), story.after), (reads, after), "{told:?}: {pages:?}");
        assert_eq!(covered, (last - covers + 1..=last).collect::<Vec<_>>(), "{told:?}");
    }
}

#[tokio::test]
async fn what_its_computer_still_has_of_an_agent_is_read_once() {
    // Asked for entries it no longer has, it gives the next ones, and is asked for no older ones.
    for (gone, reads) in [(700, 3), (900, 2), (936, 2), (950, 2)] {
        let mut script = Script::new(&[1], 1_000);
        script.gone = gone;
        let has: Vec<_> = (gone + 1..=1_000).collect();
        let latest = reader!(script).latest(1_000, in_time()).await.unwrap();
        assert_eq!((latest.after, seqs(&latest.entries)), (0, has.clone()), "{gone}");
        assert_eq!(script.pages().len(), reads, "{gone}");
        let newest = reader!(script).entries(None, None, in_time()).await.unwrap();
        assert_eq!(seqs(&newest.entries), has, "{gone}");
    }
}

#[tokio::test]
async fn pages_of_a_few_entries_tell_the_newest_and_leave_none_out() {
    // As over a slow connection. Entries before the end would tell an old text as the last words.
    for holds in [1, 2, 5, 8, 100] {
        let mut script = Script::new(&[1], 1_000);
        script.holds = Some(holds);
        let latest = reader!(script).latest(1_000, in_time()).await.unwrap().entries;
        let whole = reader!(script).story(None, in_time()).await.unwrap().entries;
        let new = reader!(script).story(Some(10), in_time()).await.unwrap().entries;
        let shown = reader!(script).entries(None, None, in_time()).await.unwrap().entries;
        for entries in [latest, whole, new, shown] {
            let (first, covered) = (entries[0].seq, entries.len() as u64);
            assert_eq!(seqs(&entries), (first..=1_000).collect::<Vec<_>>(), "{holds}");
            // About 700 of these fill an answer.
            assert!(covered >= 700.min(12 * holds), "each page but one adds to it: {covered}");
        }
        let few = reader!(script).entries(None, Some(3), in_time()).await.unwrap();
        assert_eq!(seqs(&few.entries), [998, 999, 1_000], "{holds}");
    }
}

#[tokio::test]
async fn of_long_entries_a_recap_covers_as_many_as_its_pages_hold() {
    // Its newest 1,024 entries would take 16 pages.
    let mut script = Script::new(&[1], 1_203);
    script.holds = Some(64);
    let covered: Vec<_> = (436..=1_203).collect();
    let whole = reader!(script).story(None, in_time()).await.unwrap();
    assert_eq!(whole.task, Some(Untrusted::new("1".to_owned())));
    assert_eq!((seqs(&whole.entries), script.pages().len()), (covered.clone(), 14));
    let latest = reader!(script).latest(1_203, in_time()).await.unwrap();
    assert_eq!((seqs(&latest.entries), script.pages().len()), (covered, 13));
    // Where all can be read, that is all, and nothing before it.
    let new = reader!(script).story(Some(800), in_time()).await.unwrap();
    assert_eq!(seqs(&new.entries), (801..=1_203).collect::<Vec<_>>());
}

#[tokio::test(start_paused = true)]
async fn what_was_read_when_the_time_is_over_counts() {
    let mut script = Script::new(&[1], 903);
    script.takes = Duration::from_millis(1_300);
    let asked = Instant::now();
    let latest = reader!(script).latest(903, in_time()).await.unwrap();
    assert_eq!(asked.elapsed(), Duration::from_secs(5));
    assert_eq!(seqs(&latest.entries), (520..=903).collect::<Vec<_>>(), "in three pages");
    let newest = reader!(script).entries(None, None, in_time()).await.unwrap();
    assert_eq!(seqs(&newest.entries), (776..=903).collect::<Vec<_>>(), "in three pages too");
    // The fourth page ends before those that are there, and would leave some out.
    (script.holds, script.takes) = (Some(64), Duration::from_millis(1_200));
    let story = reader!(script).story(None, in_time()).await.unwrap();
    assert_eq!(seqs(&story.entries), (776..=903).collect::<Vec<_>>());
}

#[tokio::test]
async fn what_explains_the_new_entries_is_looked_for_before_them() {
    let mut script = Script::new(&[1], 400);
    script.events.extend([
        (100, used("a", "Bash", json!({"command": "cargo test"}))),
        (395, done("a", false)),
        (399, turn_ended(true, "Out of credit.")),
        (400, done("b", true)),
    ]);
    for (after, reads, begins) in [
        // The use that failed is among them, or none failed.
        (99, 2, None),
        (395, 1, None),
        // It began 290 entries before.
        (390, 3, Some(71)),
        // They do not say how the turn went, and neither does nothing at all.
        (399, 2, Some(336)),
        (400, 2, Some(337)),
        (9_000, 2, Some(337)),
    ] {
        let story = reader!(script).story(Some(after), in_time()).await.unwrap();
        let before = story.before.first().map(|entry| entry.seq);
        assert_eq!((script.pages().len(), before), (reads, begins), "{after}");
    }

    // Told more while the tool ran.
    let input = Some(AgentInputId::from_parts(1, 390));
    let told = AgentEvent::Told { input, text: Untrusted::new("go on".to_owned()) };
    script.events.insert(390, told);
    let story = reader!(script).latest(400, in_time()).await.unwrap();
    assert_eq!(seqs(&story.entries), (390..=400).collect::<Vec<_>>());
    // The last 64, 64 before those, and as many as a page holds.
    assert_eq!((script.pages().len(), seqs(&story.before)), (3, (17..390).collect::<Vec<_>>()));
}

#[tokio::test(start_paused = true)]
async fn how_the_last_turn_went_is_looked_for_first_and_not_guessed() {
    // Its pages are short, and each takes a second.
    let mut script = Script::new(&[1], 1_203);
    (script.holds, script.takes) = (Some(64), Duration::from_secs(1));
    script.events.insert(950, used("a", "Bash", json!({"command": "cargo test"})));
    script.events.insert(1_190, done("a", false));
    let within = |millis| Instant::now() + Duration::from_millis(millis);
    // Two pages for the newest entries, four back to the use that failed, and one for more. It
    // covers them all.
    let story = reader!(script).story(Some(10), within(8_500)).await.unwrap();
    assert_eq!(seqs(&story.entries), (884..=1_203).collect::<Vec<_>>());
    // Without the time to find that use, all else is still told.
    let story = reader!(script).story(Some(10), within(5_500)).await.unwrap();
    assert_eq!(seqs(&story.entries), (1_012..=1_203).collect::<Vec<_>>());

    // Tools that ended long after the turn, and say nothing of it.
    script.events.extend((1_000..=1_203).map(|seq| (seq, done("b", true))));
    script.events.insert(999, turn_ended(true, "Out of credit."));
    let story = reader!(script).story(Some(1_190), within(6_500)).await.unwrap();
    assert!(seqs(&story.before).contains(&999));
    let story = reader!(script).story(Some(1_190), within(4_500)).await.unwrap();
    assert!(!seqs(&story.before).contains(&999));
    let recap = recap(&story, spec::RECAP);
    assert_eq!((recap.failed, recap.until, recap.older), (None, 1_203, 0));
}

/// One whose pages are short. Its last 64 entries are read at first, then the start of a tool that
/// failed among them, then those before, and last the start of a tool that failed among these.
fn read_in_parts() -> Script {
    let mut script = Script::new(&[1], 1_203);
    script.holds = Some(64);
    script.events.extend([
        (300, used("early", "Bash", json!({"command": "cargo test"}))),
        (400, done("early", false)),
        (1_100, used("late", "Bash", json!({"command": "cargo fmt"}))),
        (1_190, done("late", false)),
    ]);
    script
}

#[tokio::test]
async fn what_a_recap_covers_is_explained_however_late_it_was_read() {
    let script = read_in_parts();
    let story = reader!(script).story(None, in_time()).await.unwrap();
    let from = story.entries[0].seq;
    assert!((301..400).contains(&from), "it covers the failure and not its start: {from}");
    assert_eq!(story.before.last().map(|entry| entry.seq), Some(from - 1), "none is there twice");
    assert!(seqs(&story.before).contains(&300));
}

/// Reads all that a recap is made of, or as many of the newest entries as an answer holds.
async fn read(script: &Script, for_a_recap: bool) -> Result<(), MeshError> {
    if for_a_recap {
        reader!(*script).story(None, in_time()).await.map(drop)
    } else {
        reader!(*script).entries(None, None, in_time()).await.map(drop)
    }
}

#[tokio::test]
async fn an_agent_that_is_lost_while_it_is_read_is_not_shown_as_there() {
    let refused = |code| MeshError::Refused(Refusal::new(code, "no"));
    for for_a_recap in [true, false] {
        let whole = read_in_parts();
        read(&whole, for_a_recap).await.unwrap();
        let pages = whole.pages().len();
        for (error, lost) in [
            (MeshError::Restarted, true),
            (MeshError::NoMachine, true),
            (refused(NO_AGENT), true),
            (MeshError::Away("it is asleep".to_owned()), false),
            (MeshError::NoAnswer, false),
            (MeshError::Unreadable, false),
            (refused(BUSY), false),
        ] {
            for page in 1..=pages {
                let mut script = read_in_parts();
                script.fails = Some((page, error.clone()));
                // The newest entries take two pages. An answer can do without the others.
                let is = if lost || page <= 2 { Err(error.clone()) } else { Ok(()) };
                assert_eq!(read(&script, for_a_recap).await, is, "page {page} of {pages}");
            }
        }
    }
    // What ended a wait is told all the same.
    let mut script = read_in_parts();
    script.fails = Some((2, MeshError::Restarted));
    let story = reader!(script).latest(1_203, in_time()).await.unwrap();
    assert_eq!(seqs(&story.entries), (1_140..=1_203).collect::<Vec<_>>());
}

#[tokio::test]
async fn an_agent_that_outruns_its_reader_is_not_said_to_have_gone_well() {
    // Each page brings one entry, and it writes another one meanwhile. The one after the last page
    // is an error.
    let mut script = Script::new(&[1], 10);
    (script.holds, script.writes) = (Some(1), 1);
    script.events.insert(21, turn_ended(true, "Out of credit."));
    let story = reader!(script).story(None, in_time()).await.unwrap();
    let first = recap(&story, spec::RECAP);
    assert_eq!((story.agent.last, first.until, first.failed), (21, 20, None));

    (script.last, script.writes) = (AtomicU64::new(21), 0);
    let story = reader!(script).story(Some(first.until), in_time()).await.unwrap();
    let next = recap(&story, spec::RECAP);
    assert_eq!((next.until, next.failed), (21, Some(true)));
}

#[tokio::test]
async fn a_long_life_is_told_by_its_first_task_its_end_and_its_open_question() {
    let mut script = Script::new(&[1, 2_000], 5_000);
    script.asks(5);
    script.question = Some(5);
    let story = reader!(script).story(None, in_time()).await.unwrap();
    assert_eq!(story.task, Some(Untrusted::new("1".to_owned())));
    assert_eq!(story.asked.map(|asked| asked.seq), Some(5));
    assert_eq!(seqs(&story.entries), (3_977..=5_000).collect::<Vec<_>>());
    assert_eq!(script.pages().len(), 7, "the first, five at the end and the question");

    let since = reader!(script).story(Some(4_990), in_time()).await.unwrap();
    assert_eq!((since.task, since.entries.len(), since.asked.is_some()), (None, 10, true));
}

#[tokio::test]
async fn the_question_that_is_open_is_shown_and_not_another_one() {
    // The first was answered, and the last waits for its turn.
    let mut script = Script::new(&[1], 40);
    for seq in [10, 20, 30] {
        script.asks(seq);
    }
    script.question = Some(20);
    for after in [None, Some(5), Some(25)] {
        let story = reader!(script).story(after, in_time()).await.unwrap();
        assert_eq!(story.asked.map(|asked| asked.seq), Some(20), "{after:?}");
    }
    script.question = None;
    assert_eq!(reader!(script).story(None, in_time()).await.unwrap().asked, None);
}

#[tokio::test]
async fn an_agent_that_writes_faster_than_it_is_read_is_read_to_an_end() {
    let mut script = Script::new(&[1], 300);
    script.writes = 300;
    let story = reader!(script).story(None, in_time()).await.unwrap();
    let pages = script.pages();
    assert!(pages.len() <= 24, "{pages:?}");
    let covered = seqs(&story.entries);
    assert!(covered.windows(2).all(|two| two[0] + 1 == two[1]), "none is missing: {covered:?}");
    let behind = story.agent.last - covered.last().unwrap();
    assert!(behind <= 300, "it ends where the agent was a page before: {behind}");
}

/// When the recaps of a wait are to be read.
fn in_time() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

/// What an answer shows of these entries of an agent that has `last`.
fn shows(
    entries: Vec<AgentEntry>,
    first_kept: u64,
    after: Option<u64>,
    last: u64,
) -> MeshReadOutput {
    within(entries, first_kept, after, last, usize::from(spec::ENTRIES) * 2)
}

fn within(
    entries: Vec<AgentEntry>,
    first_kept: u64,
    after: Option<u64>,
    last: u64,
    most: usize,
) -> MeshReadOutput {
    let agent = agent(AgentId::from_parts(1, 1), None, last);
    let (machines, machine) = (Machines(Vec::new()), MachineId::from_random([0; 16]));
    let shown = shown(&machines, &machine, &agent, WallTime(0), Rooms::FEW);
    let page = AgentPage { agent, first_kept, entries };
    let out = fit(shown, page, after, WallTime(0), most);
    assert!(crate::tools::fit::written(&out) <= most, "{most}");
    out
}

fn long(seq: u64, letter: &str) -> AgentEntry {
    let text = Untrusted::new(format!("{seq} {}", letter.repeat(6_000)));
    AgentEntry { seq, at: WallTime(0), event: AgentEvent::Said { text } }
}

fn shown_entries(out: &MeshReadOutput) -> Vec<u64> {
    out.entries.iter().map(|entry| entry.entry).collect()
}

#[test]
fn an_answer_holds_the_entries_that_fit_and_says_where_to_read_on() {
    let entries: Vec<_> = (1..=5).map(|seq| long(seq, "a")).collect();
    let on = shows(entries.clone(), 1, Some(0), 9);
    assert_eq!((shown_entries(&on), on.next, on.cut), (vec![1, 2, 3], Some(3), false));
    let newest = shows(entries.clone(), 1, None, 5);
    assert_eq!((shown_entries(&newest), newest.next), (vec![3, 4, 5], None));
    let some = shows(entries[..2].to_vec(), 1, Some(0), 2);
    assert_eq!((shown_entries(&some), some.next), (vec![1, 2], None));
    let nothing = shows(Vec::new(), 1, Some(5), 5);
    assert_eq!((shown_entries(&nothing), nothing.next, nothing.gone), (vec![], None, 0));
}

#[test]
fn many_short_entries_keep_to_the_room_with_all_that_is_between_them() {
    let entry = |seq| AgentEntry { seq, at: WallTime(0), event: AgentEvent::Other };
    let entries: Vec<_> = (100..300).map(entry).collect();
    let room = crate::tools::fit::written(&within(entries.clone(), 1, Some(99), 299, 20_000));
    for left_out in 1..200 {
        let out = within(entries.clone(), 1, Some(99), 299, room - left_out);
        assert!(out.entries.len() < 200 && !out.cut, "{left_out}");
    }
}

#[test]
fn an_answer_with_nothing_newer_keeps_to_the_room_too() {
    let entries = vec![long(1, "a"), long(2, "b")];
    let whole = crate::tools::fit::written(&shows(entries.clone(), 1, None, 2));
    for most in whole - 9..whole + 9 {
        for after in [None, Some(0)] {
            // `within` sees to the room.
            let out = within(entries.clone(), 1, after, 2, most);
            assert_eq!(out.entries.len() == 2, most > whole, "{most} of {whole}");
        }
    }
}

#[test]
fn an_answer_says_how_many_entries_are_gone() {
    let entries = vec![long(3, "a"), long(10, "a"), long(11, "a")];
    // Entry 3 asks an open question, so it was kept.
    let out = shows(entries.clone(), 10, Some(1), 11);
    assert_eq!((shown_entries(&out), out.gone), (vec![3, 10, 11], 7), "2 and 4 to 9");
    assert_eq!(shows(entries[1..].to_vec(), 10, Some(9), 11).gone, 0);
    assert_eq!(shows(entries[1..].to_vec(), 10, None, 11).gone, 0, "nobody asked for those");
}

#[test]
fn an_entry_that_is_too_long_by_itself_is_cut() {
    let words = |text: &str| Untrusted::new(text.to_owned());
    let long = "\n\"".repeat(8_000);
    let texts = [
        AgentEvent::Told { input: None, text: words(&long) },
        AgentEvent::Said { text: words(&long) },
        AgentEvent::TurnEnded { failed: true, summary: words(&long) },
        AgentEvent::Started { model: Some(words(&long)), folder: Some(words("/home/me")) },
        AgentEvent::ToolUsed {
            id: words("1"),
            tool: words("Write"),
            input: Untrusted::new(json!({"content": long})),
        },
        // No node keeps ids and names this long, but another computer may send anything.
        AgentEvent::ToolUsed {
            id: words(&long),
            tool: words(&long),
            input: Untrusted::new(json!({"content": "x"})),
        },
        AgentEvent::ToolDone { id: words(&long), ok: true },
        AgentEvent::Asked {
            parts: vec![QuestionPart { text: words(&long), choices: vec![words("yes")] }],
        },
    ];
    for event in texts {
        let kind = json!(event)["kind"].clone();
        let entry = |seq| AgentEntry { seq, at: WallTime(0), event: event.clone() };
        let out = shows(vec![entry(1), entry(2)], 1, Some(0), 2);
        assert_eq!((shown_entries(&out), out.cut, out.next), (vec![1], true, Some(1)));
        let shown = json!(out.entries[0].event);
        assert_eq!(shown["kind"], kind);
        let text = shown.to_string();
        assert!(text.contains(" characters left out ") || text.contains('…'), "{text}");
        assert_eq!(shows(vec![entry(1), entry(2)], 1, None, 2).next, None, "the newest one");
    }
}

#[test]
fn of_a_call_that_is_too_long_every_part_is_shown() {
    // Only `mesh_read` cuts it, for a model that can permit nothing. A person reads all of it.
    let words = |text: &str| Untrusted::new(text.to_owned());
    let part = |what: &str, text: &str| WantText { what: words(what), text: words(text) };
    let long = |letter: &str| format!("starts {} ends", letter.repeat(15_000));
    let reason =
        WantReason { rule: words("outside"), text: words("It is not its own."), about: None };
    let want = Want {
        tool: words("Edit"),
        folder: words("/home/me/notes"),
        shows: vec![part("file", "a.md"), part("old", &long("o")), part("new", &long("n"))],
        needs: vec![WantNeed::Yes],
        covers: WantCovers::ThisCall,
        why: vec![reason],
        waits_s: 1_800,
    };
    let entry = AgentEntry { seq: 1, at: WallTime(0), event: AgentEvent::Wants(want.clone()) };
    let out = shows(vec![entry], 1, Some(0), 1);
    assert!(out.cut);
    let AgentEvent::Wants(shown) = &out.entries[0].event else { panic!("{out:?}") };
    assert_eq!(shown.shows[0], want.shows[0], "what is short is whole");
    for (part, whole) in shown.shows.iter().zip(&want.shows).skip(1) {
        let text = part.text.get();
        assert_eq!(part.what, whole.what);
        assert!(text.starts_with("starts ") && text.ends_with(" ends"), "{text}");
        assert!(text.contains(" characters left out "), "{text}");
    }
    let rest = |want: &Want| Want { shows: Vec::new(), why: Vec::new(), ..want.clone() };
    assert_eq!((rest(shown), shown.why.len()), (rest(&want), 0));
}
