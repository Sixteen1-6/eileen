//! The conformance suite of `MeshBackend` (BUILD.md section 6.13): what the tools, the core's jobs
//! and the HUD may rely on, whatever carries it. Each case takes a backend and one computer behind
//! it, whose agents a [`Player`] plays by the words they are given, so that a case says what the
//! agent does.
//!
//! `eileen-cli` runs the same file over its local door.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, AgentInputId, Untrusted};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEntry, AgentEvent, AgentState, AnswerAgent, QuestionPart, ReadAgent, RouteOffer,
    StartAgent, TellAgent,
};
use eileen_mesh::agents::{CONFLICT, ENDED, NO_AGENT, NOT_OPEN, WAITING};
use eileen_mesh::backend::{Happened, MeshBackend, MeshError, MeshEvent, Reach};
use eileen_mesh::host::{Running, Session, SessionStarter, Told};
use eileen_mesh::node::{BAD_REQUEST, MachineId};
use tokio::sync::broadcast::Receiver;
use tokio::time::{Instant, sleep, timeout};

/// The longest any one step of a case may take, on a backend that is slow.
const PATIENCE: Duration = Duration::from_secs(20);

/// Plays agents: each message is a turn, and its first word says what happens in it.
pub(super) struct Player;

impl SessionStarter for Player {
    fn offers(&self) -> Vec<RouteOffer> {
        vec![RouteOffer { route: Route::CLAUDE, version: Some(Untrusted::new("1.0".to_owned())) }]
    }

    fn run(&self, start: StartAgent, mut session: Session) -> Running {
        Box::pin(async move {
            session.report(AgentEvent::Started { model: None, folder: None });
            let mut task = Some(start.task);
            loop {
                let words = match task.take() {
                    Some(task) => task,
                    None => match session.next().await {
                        Some(Told::Message(_, words)) => words,
                        Some(Told::Answer(..) | Told::Interrupt) => continue,
                        None => return AgentEnd::Exited,
                    },
                };
                match turn(&words, &mut session).await {
                    Some(summary) => session.report(AgentEvent::TurnEnded {
                        failed: words == "fail",
                        summary: Untrusted::new(summary),
                    }),
                    None => return AgentEnd::Exited,
                }
            }
        })
    }
}

/// One turn. Gives its last words, or nothing when the agent is to end.
async fn turn(words: &str, session: &mut Session) -> Option<String> {
    match words {
        // Works until it is interrupted or stopped.
        "work" => match session.next().await? {
            Told::Interrupt => Some("interrupted".to_owned()),
            told @ (Told::Message(..) | Told::Answer(..)) => panic!("{told:?}"),
        },
        "ask" => {
            let choices = ["red", "blue"].map(|word| Untrusted::new(word.to_owned())).to_vec();
            let part = |text: &str, choices| QuestionPart {
                text: Untrusted::new(text.to_owned()),
                choices,
            };
            let parts = vec![part("Which colour?", choices), part("How many?", Vec::new())];
            let question = session.ask(parts)?;
            match session.next().await? {
                Told::Answer(number, answers) => {
                    assert_eq!(number, question);
                    Some(answers.join(" "))
                }
                Told::Interrupt => Some("interrupted".to_owned()),
                Told::Message(..) => panic!("told while it waits"),
            }
        }
        "leave" => None,
        words => {
            session.report(said(words));
            Some(format!("said {words}"))
        }
    }
}

fn said(words: &str) -> AgentEvent {
    AgentEvent::Said { text: Untrusted::new(words.to_owned()) }
}

/// A backend and the computer it is tried on. Each case takes agent ids of its own, so all of them
/// can run on one computer.
pub(super) struct Bench<'a> {
    pub(super) backend: &'a dyn MeshBackend,
    pub(super) machine: MachineId,
}

/// Runs every case, one after the other.
pub(super) async fn every_case(bench: &Bench<'_>) {
    bench.the_computer_is_there_and_says_what_it_can_start().await;
    bench.a_request_made_twice_is_carried_out_once().await;
    bench.each_message_gets_a_turn_and_a_wait_ends_after_the_last().await;
    bench.a_question_is_found_and_answered_once().await;
    bench.an_interrupt_ends_the_turn_and_withdraws_its_question().await;
    bench.an_agent_that_is_gone_is_still_read_but_told_nothing().await;
    bench.a_wait_ends_with_its_time().await;
    bench.what_is_not_there_is_refused().await;
    bench.each_entry_is_told_once_and_in_order().await;
}

impl Bench<'_> {
    async fn the_computer_is_there_and_says_what_it_can_start(&self) {
        let machines = self.backend.machines().await.unwrap();
        let here = machines.iter().find(|one| one.id.as_ref() == Some(&self.machine)).unwrap();
        assert!(matches!(here.reach, Reach::Up { .. }), "{here:?}");
        let list = self.backend.agents(&self.machine).await.unwrap();
        assert!(list.routes.iter().any(|offer| offer.route == Route::CLAUDE));
    }

    async fn a_request_made_twice_is_carried_out_once(&self) {
        let start = self.task(1, "one");
        let first = self.backend.start(&self.machine, start.clone()).await.unwrap();
        assert_eq!((first.id, first.label.get().as_str()), (start.agent, "player"));
        self.backend.start(&self.machine, start.clone()).await.unwrap();
        let other = StartAgent { task: "another".to_owned(), ..start.clone() };
        assert_eq!(refused(self.backend.start(&self.machine, other).await), CONFLICT);

        let tell = self.words(1, 1, "two");
        self.backend.tell(&self.machine, tell.clone()).await.unwrap();
        self.backend.tell(&self.machine, tell.clone()).await.unwrap();
        let other = TellAgent { text: "another".to_owned(), ..tell };
        assert_eq!(refused(self.backend.tell(&self.machine, other).await), CONFLICT);

        assert_eq!(self.settled(1).await, AgentState::Idle);
        let words: Vec<_> = self.all(1).await.into_iter().filter_map(words_of).collect();
        assert_eq!(words, ["one", "two"], "each was said once");
        let listed = self.backend.agents(&self.machine).await.unwrap().agents;
        assert_eq!(listed.iter().filter(|agent| agent.id == start.agent).count(), 1);
    }

    async fn each_message_gets_a_turn_and_a_wait_ends_after_the_last(&self) {
        self.start(2, "one").await;
        for (input, words) in [(1, "two"), (2, "three")] {
            self.backend.tell(&self.machine, self.words(2, input, words)).await.unwrap();
        }
        assert_eq!(self.settled(2).await, AgentState::Idle);
        let turns = |entry: AgentEntry| match entry.event {
            AgentEvent::TurnEnded { failed: false, summary } => Some(summary.get().clone()),
            _ => None,
        };
        let turns: Vec<_> = self.all(2).await.into_iter().filter_map(turns).collect();
        assert_eq!(turns, ["said one", "said two", "said three"]);
    }

    async fn a_question_is_found_and_answered_once(&self) {
        let agent = self.start(3, "ask").await;
        assert_eq!(self.settled(3).await, AgentState::Waiting);
        let question = self.backend.question(&self.machine, agent).await.unwrap().unwrap();
        assert_eq!(question.parts.len(), 2);
        assert_eq!(question.parts[0].text.get(), "Which colour?");
        assert_eq!(question.parts[0].choices.len(), 2);

        let tell = self.words(3, 1, "blue");
        assert_eq!(refused(self.backend.tell(&self.machine, tell).await), WAITING);
        let answer = |number, words: &[&str]| AnswerAgent {
            agent,
            question: number,
            answers: words.iter().map(|&word| word.to_owned()).collect(),
        };
        let wrong = [
            (answer(question.number, &["blue"]), BAD_REQUEST),
            (answer(9999, &["blue", "2"]), NOT_OPEN),
        ];
        for (wrong, code) in wrong {
            assert_eq!(refused(self.backend.answer(&self.machine, wrong).await), code);
        }
        let right = answer(question.number, &["blue", "2"]);
        self.backend.answer(&self.machine, right.clone()).await.unwrap();
        self.backend.answer(&self.machine, right).await.unwrap();
        assert_eq!(self.settled(3).await, AgentState::Idle);
        assert_eq!(self.backend.question(&self.machine, agent).await.unwrap(), None);
        let last = self.all(3).await.pop().unwrap().event;
        let summary = Untrusted::new("blue 2".to_owned());
        assert_eq!(last, AgentEvent::TurnEnded { failed: false, summary });
    }

    async fn an_interrupt_ends_the_turn_and_withdraws_its_question(&self) {
        for (number, task) in [(4, "work"), (5, "ask")] {
            let agent = self.start(number, task).await;
            self.reaches(number, |state| {
                state == if task == "ask" { AgentState::Waiting } else { AgentState::Working }
            })
            .await;
            self.backend.interrupt(&self.machine, agent).await.unwrap();
            assert_eq!(self.settled(number).await, AgentState::Idle, "{task}");
            assert_eq!(self.backend.question(&self.machine, agent).await.unwrap(), None);
            // It stays, and takes the next message.
            self.backend.tell(&self.machine, self.words(number, 1, "on")).await.unwrap();
            assert_eq!(self.settled(number).await, AgentState::Idle);
            let words: Vec<_> = self.all(number).await.into_iter().filter_map(words_of).collect();
            assert_eq!(words, ["on"]);
        }
    }

    async fn an_agent_that_is_gone_is_still_read_but_told_nothing(&self) {
        let stopped = self.start(6, "work").await;
        self.backend.stop(&self.machine, stopped).await.unwrap();
        self.start(7, "leave").await;
        for (number, reason) in [(6, AgentEnd::Stopped), (7, AgentEnd::Exited)] {
            assert_eq!(self.settled(number).await, AgentState::Ended);
            let last = self.all(number).await.pop().unwrap().event;
            assert_eq!(last, AgentEvent::Ended { reason });
            let tell = self.words(number, 1, "still there?");
            assert_eq!(refused(self.backend.tell(&self.machine, tell).await), ENDED);
            self.backend.stop(&self.machine, self.agent(number)).await.unwrap();
        }
    }

    async fn a_wait_ends_with_its_time(&self) {
        let agent = self.start(8, "work").await;
        let (asked, within) = (Instant::now(), Duration::from_secs(1));
        let seen = self.backend.wait(&self.machine, agent, within).await.unwrap();
        assert_eq!((seen.id, seen.state), (agent, AgentState::Working));
        assert!(asked.elapsed() >= within);
        self.backend.stop(&self.machine, agent).await.unwrap();
    }

    async fn what_is_not_there_is_refused(&self) {
        let nobody = self.agent(999);
        let read = ReadAgent { agent: nobody, after: 0, limit: 1 };
        assert_eq!(refused(self.backend.read(&self.machine, read).await), NO_AGENT);
        assert_eq!(refused(self.backend.stop(&self.machine, nobody).await), NO_AGENT);
        let waited = Instant::now();
        assert_eq!(refused(self.backend.wait(&self.machine, nobody, PATIENCE).await), NO_AGENT);
        assert!(waited.elapsed() < PATIENCE, "nothing would come of waiting");
        let nowhere = MachineId::from_random([99; 16]);
        assert_eq!(self.backend.agents(&nowhere).await.unwrap_err(), MeshError::NoMachine);
    }

    async fn each_entry_is_told_once_and_in_order(&self) {
        let events = self.backend.events();
        let numbers = [10, 11];
        for number in numbers {
            self.start(number, "one").await;
            for input in 1..=20 {
                self.backend.tell(&self.machine, self.words(number, input, "more")).await.unwrap();
            }
        }
        let mut wanted = BTreeMap::new();
        for number in numbers {
            assert_eq!(self.settled(number).await, AgentState::Idle);
            wanted.insert(self.agent(number), self.all(number).await);
        }
        let told = timeout(PATIENCE, self.told(events, &wanted)).await.unwrap();
        assert_eq!(told, wanted, "what is told is what is read");
    }

    /// The first entries told of the agents in `wanted`, as many as it has. An agent of an
    /// earlier case may still be ending.
    async fn told(
        &self,
        mut events: Receiver<MeshEvent>,
        wanted: &BTreeMap<AgentId, Vec<AgentEntry>>,
    ) -> BTreeMap<AgentId, Vec<AgentEntry>> {
        let mut told: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut missing: usize = wanted.values().map(Vec::len).sum();
        while missing > 0 {
            let MeshEvent { machine, what } = events.recv().await.unwrap();
            if let Happened::News(news) = what
                && machine == self.machine
                && wanted.contains_key(&news.agent)
            {
                told.entry(news.agent).or_default().push(news.entry);
                missing -= 1;
            }
        }
        told
    }

    fn agent(&self, number: u128) -> AgentId {
        AgentId::from_parts(7, number)
    }

    fn task(&self, number: u128, task: &str) -> StartAgent {
        StartAgent {
            agent: self.agent(number),
            route: Route::CLAUDE,
            label: "player".to_owned(),
            folder: String::new(),
            model: None,
            task: task.to_owned(),
        }
    }

    fn words(&self, number: u128, input: u128, text: &str) -> TellAgent {
        let input = AgentInputId::from_parts(7, number * 1000 + input);
        TellAgent { agent: self.agent(number), input, text: text.to_owned() }
    }

    async fn start(&self, number: u128, task: &str) -> AgentId {
        self.backend.start(&self.machine, self.task(number, task)).await.unwrap().id
    }

    /// Waits for the agent, and gives the state that ended the wait.
    async fn settled(&self, number: u128) -> AgentState {
        let asked = Instant::now();
        let agent = self.backend.wait(&self.machine, self.agent(number), PATIENCE).await.unwrap();
        assert!(asked.elapsed() < PATIENCE, "{:?} did not end the wait", agent.state);
        agent.state
    }

    /// Looks until the agent is in a state.
    async fn reaches(&self, number: u128, wanted: impl Fn(AgentState) -> bool) {
        let looks = async {
            let read = ReadAgent { agent: self.agent(number), after: 0, limit: 1 };
            while !wanted(self.backend.read(&self.machine, read).await.unwrap().agent.state) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(PATIENCE, looks).await.unwrap();
    }

    /// Everything an agent did, read three entries at a time.
    async fn all(&self, number: u128) -> Vec<AgentEntry> {
        let mut all: Vec<AgentEntry> = Vec::new();
        loop {
            let after = all.last().map_or(0, |entry| entry.seq);
            let read = ReadAgent { agent: self.agent(number), after, limit: 3 };
            let page = self.backend.read(&self.machine, read).await.unwrap();
            if page.entries.is_empty() {
                let numbers: Vec<_> = all.iter().map(|entry| entry.seq).collect();
                assert_eq!(numbers, (1..=page.agent.last).collect::<Vec<_>>(), "no gap");
                return all;
            }
            all.extend(page.entries);
        }
    }
}

fn words_of(entry: AgentEntry) -> Option<String> {
    let AgentEvent::Said { text } = entry.event else { return None };
    Some(text.get().clone())
}

fn refused<T: std::fmt::Debug>(answer: Result<T, MeshError>) -> String {
    let MeshError::Refused(refusal) = answer.unwrap_err() else { panic!("not refused") };
    refusal.code
}
