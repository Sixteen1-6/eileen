//! Reading an agent's entries page by page, and as many of them as fit in an answer.

use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::backend::{Carried, Carry};
use crate::node::Body;
use crate::tools::list::{Rooms, shown};
use crate::tools::read::{Reader, fit};
use crate::tools::{Machines, spec};

/// An agent that was told something at some of its entries, and wrote something at the others.
struct Script {
    told: Vec<u64>,
    /// Those that ask something, and the one of them that is open.
    asked: Vec<u64>,
    question: Option<u64>,
    last: AtomicU64,
    /// How many more entries it has after each page that is read.
    writes: u64,
    /// How many entries its computer sends, when that is not what it is asked for.
    sends: Option<u64>,
    /// What was read.
    pages: Mutex<Vec<(u64, u16)>>,
}

impl Script {
    fn new(told: &[u64], last: u64) -> Self {
        let (told, last) = (told.to_vec(), AtomicU64::new(last));
        let pages = Mutex::default();
        Self { told, asked: Vec::new(), question: None, last, writes: 0, sends: None, pages }
    }

    fn entry(&self, seq: u64) -> AgentEntry {
        let text = Untrusted::new(seq.to_string());
        let event = if self.asked.contains(&seq) {
            AgentEvent::Asked { parts: vec![QuestionPart { text, choices: Vec::new() }] }
        } else if self.told.contains(&seq) {
            let input = (seq > 1).then(|| AgentInputId::from_parts(1, seq.into()));
            AgentEvent::Told { input, text }
        } else {
            AgentEvent::Said { text }
        };
        AgentEntry { seq, at: WallTime(0), event }
    }

    fn page(&self, read: &ReadAgent) -> AgentPage {
        let last = self.last.fetch_add(self.writes, Ordering::Relaxed);
        let to = last.min(read.after.saturating_add(self.sends.unwrap_or(read.limit.into())));
        let entries = (read.after.saturating_add(1)..=to).map(|seq| self.entry(seq)).collect();
        AgentPage { agent: agent(read.agent, self.question, last), first_kept: 1, entries }
    }

    fn pages(&self) -> Vec<(u64, u16)> {
        std::mem::take(&mut *self.pages.lock().unwrap())
    }
}

fn agent(id: AgentId, question: Option<u64>, last: u64) -> Agent {
    let [label, folder] = ["notes", "/home/me"].map(|text| Untrusted::new(text.to_owned()));
    let (route, state) = (Route::CLAUDE, AgentState::Idle);
    Agent { id, route, label, folder, state, since: None, question, last }
}

impl Carry for &Script {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, _: &'a str, with: Body) -> Pending<'a, Body> {
        let read: ReadAgent = serde_json::from_value(Value::Object(with)).unwrap();
        self.pages.lock().unwrap().push((read.after, read.limit));
        let Value::Object(page) = json!(self.page(&read)) else { panic!("a page is an object") };
        Box::pin(async { Ok(page) })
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
        (None, None, 937..=1_000, 2),
        (None, Some(3), 998..=1_000, 2),
        (None, Some(0), 1_000..=1_000, 2),
        (None, Some(9_999), 745..=1_000, 2),
        (Some(10), None, 11..=266, 1),
        (Some(10), Some(2), 11..=12, 1),
        (Some(990), Some(9_999), 991..=1_000, 1),
    ] {
        let page = reader!(script).entries(after, limit).await.unwrap();
        assert_eq!(seqs(&page.entries), gives.collect::<Vec<_>>(), "{after:?} {limit:?}");
        assert_eq!(script.pages().len(), reads);
    }
}

#[tokio::test]
async fn no_more_entries_are_read_than_were_asked_for() {
    // The agent goes on while it is read.
    let mut script = Script::new(&[1], 1_000);
    script.writes = 10;
    let page = reader!(script).entries(None, Some(3)).await.unwrap();
    let newest = page.agent.last;
    assert_eq!(seqs(&page.entries), (newest - 2..=newest).collect::<Vec<_>>());

    // A computer that sends more than it was asked for.
    let mut script = Script::new(&[1], 1_000);
    script.sends = Some(9);
    let page = reader!(script).entries(Some(10), Some(2)).await.unwrap();
    assert_eq!(seqs(&page.entries), [11, 12]);
}

#[tokio::test]
async fn what_an_agent_did_since_its_last_message_is_found_with_few_pages() {
    for (told, last, reads, after, covers) in [
        // All in the first look.
        (vec![1, 35], 40, 1, 34, 6),
        (vec![1, 990], 1_000, 1, 989, 11),
        // Further back than the first look goes.
        (vec![1, 700], 1_000, 5, 699, 301),
        // Further back than anything looks: the rest counts as not covered.
        (vec![1], 5_000, 5, 0, 1_024),
    ] {
        let script = Script::new(&told, last);
        let story = reader!(script).latest(last).await.unwrap();
        let (pages, covered) = (script.pages(), seqs(&story.entries));
        assert_eq!((pages.len(), story.after), (reads, after), "{told:?}: {pages:?}");
        assert_eq!(covered, (last - covers + 1..=last).collect::<Vec<_>>(), "{told:?}");
    }
}

#[tokio::test]
async fn a_long_life_is_told_by_its_first_task_its_end_and_its_open_question() {
    let mut script = Script::new(&[1, 2_000], 5_000);
    (script.asked, script.question) = (vec![5], Some(5));
    let story = reader!(script).story(None).await.unwrap();
    assert_eq!(story.task, Some(Untrusted::new("1".to_owned())));
    assert_eq!(story.asked.map(|asked| asked.seq), Some(5));
    assert_eq!(seqs(&story.entries), (3_977..=5_000).collect::<Vec<_>>());
    assert_eq!(script.pages().len(), 6, "the first, four at the end and the question");

    let since = reader!(script).story(Some(4_990)).await.unwrap();
    assert_eq!((since.task, since.entries.len(), since.asked.is_some()), (None, 10, true));
}

#[tokio::test]
async fn the_question_that_is_open_is_shown_and_not_another_one() {
    // The first was answered, and the last waits for its turn.
    let mut script = Script::new(&[1], 40);
    (script.asked, script.question) = (vec![10, 20, 30], Some(20));
    for after in [None, Some(5), Some(25)] {
        let story = reader!(script).story(after).await.unwrap();
        assert_eq!(story.asked.map(|asked| asked.seq), Some(20), "{after:?}");
    }
    script.question = None;
    assert_eq!(reader!(script).story(None).await.unwrap().asked, None);
}

#[tokio::test]
async fn an_agent_that_writes_faster_than_it_is_read_is_read_to_an_end() {
    let mut script = Script::new(&[1], 300);
    script.writes = 300;
    let story = reader!(script).story(None).await.unwrap();
    let pages = script.pages();
    assert!(pages.len() <= 12, "{pages:?}");
    let covered = seqs(&story.entries);
    assert!(covered.windows(2).all(|two| two[0] + 1 == two[1]), "none is missing: {covered:?}");
    let behind = story.agent.last - covered.last().unwrap();
    assert!(behind < 300, "it ends near where the agent was then: {behind}");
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
