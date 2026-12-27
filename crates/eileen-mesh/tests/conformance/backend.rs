//! The conformance suite of `MeshBackend` (BUILD.md section 6.13): what the tools, the core's jobs
//! and the HUD may rely on, whatever carries it. Each case takes a backend and one computer behind
//! it, whose agents a [`Player`] plays by the words they are given, so that a case says what the
//! agent does.
//!
//! The tests of a backend, in any package, take this file in as a module and run [`every_case`].

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, AgentInputId, Untrusted};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    Agent, AgentEnd, AgentEntry, AgentEvent, AgentNews, AgentState, AnswerAgent, InterruptAgent,
    QuestionPart, ReadAgent, RouteOffer, StartAgent, TellAgent,
};
use eileen_mesh::agents::{CONFLICT, ENDED, NO_AGENT, NOT_OPEN, WAITING};
use eileen_mesh::backend::{Happened, MeshBackend, MeshError, MeshEvent, Reach, needs_somebody};
use eileen_mesh::host::{Running, Session, SessionStarter, Told};
use eileen_mesh::node::{BAD_REQUEST, MachineId};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, timeout};

/// The longest any one step of a case may take, on a backend that is slow.
const PATIENCE: Duration = Duration::from_secs(20);
/// How much later than asked a wait may end there.
const SLACK: Duration = Duration::from_secs(6);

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
                        Some(
                            Told::Answer(..)
                            | Told::Permit { .. }
                            | Told::Interrupt
                            | Told::Mode(_),
                        ) => continue,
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
            told @ (Told::Message(..) | Told::Answer(..) | Told::Permit { .. } | Told::Mode(_)) => {
                panic!("{told:?}")
            }
        },
        "ask" => {
            let choices = ["red", "blue"].map(|word| Untrusted::new(word.to_owned())).to_vec();
            let parts = vec![part("Which colour?", choices), part("How many?", Vec::new())];
            let question = session.ask(parts)?;
            match session.next().await? {
                Told::Answer(number, answers) => {
                    assert_eq!(number, question);
                    Some(answers.join(" "))
                }
                Told::Interrupt => Some("interrupted".to_owned()),
                Told::Message(..) | Told::Permit { .. } | Told::Mode(_) => {
                    panic!("told while it waits")
                }
            }
        }
        "ask twice" => {
            let first = session.ask(vec![part("Which colour?", Vec::new())])?;
            let second = session.ask(vec![part("How many?", Vec::new())])?;
            let mut answers = BTreeMap::new();
            while answers.len() < 2 {
                match session.next().await? {
                    Told::Answer(number, words) => answers.insert(number, words.concat()),
                    told @ (Told::Message(..)
                    | Told::Permit { .. }
                    | Told::Interrupt
                    | Told::Mode(_)) => {
                        panic!("{told:?}")
                    }
                };
            }
            Some(format!("{} {}", answers.remove(&first)?, answers.remove(&second)?))
        }
        "leave" => None,
        words => {
            session.report(said(words));
            Some(format!("said {words}"))
        }
    }
}

fn part(text: &str, choices: Vec<Untrusted<String>>) -> QuestionPart {
    QuestionPart { text: Untrusted::new(text.to_owned()), choices }
}

fn said(words: &str) -> AgentEvent {
    AgentEvent::Said { text: Untrusted::new(words.to_owned()) }
}

fn agent(number: u128) -> AgentId {
    AgentId::from_parts(7, number)
}

fn start(number: u128, task: &str) -> StartAgent {
    StartAgent {
        agent: agent(number),
        route: Route::CLAUDE,
        label: "player".to_owned(),
        folder: String::new(),
        model: None,
        task: task.to_owned(),
    }
}

fn tell(number: u128, input: u128, text: &str) -> TellAgent {
    let input = AgentInputId::from_parts(7, number * 1000 + input);
    TellAgent { agent: agent(number), input, text: text.to_owned() }
}

fn interrupt(number: u128, input: u128) -> InterruptAgent {
    let input = AgentInputId::from_parts(7, number * 1000 + input);
    InterruptAgent { agent: agent(number), input }
}

/// A backend and the computer it is tried on. Each case takes agent ids of its own, so all of them
/// can run on one computer.
pub(super) struct Bench<'a> {
    pub(super) backend: &'a dyn MeshBackend,
    pub(super) machine: MachineId,
    /// Takes the computer away (`false`) and brings it back, where that can be done at will.
    pub(super) reach: Option<&'a dyn Fn(bool)>,
}

/// Runs every case, one after the other.
pub(super) async fn every_case(bench: &Bench<'_>) {
    bench.the_computer_is_there_and_says_what_it_can_start().await;
    bench.a_request_made_twice_is_carried_out_once().await;
    bench.each_message_gets_a_turn_and_a_wait_ends_after_the_last().await;
    bench.a_question_is_found_and_answered_once().await;
    bench.the_older_of_two_questions_comes_first().await;
    bench.an_interrupt_ends_the_turn_and_withdraws_its_question().await;
    bench.an_interrupt_made_twice_ends_nothing_that_was_given_after_it().await;
    bench.an_agent_that_is_gone_is_still_read_but_told_nothing().await;
    bench.an_agent_that_is_stopped_waits_for_nobody().await;
    bench.a_wait_ends_with_its_time().await;
    bench.what_is_not_there_is_refused().await;
    bench.each_entry_is_told_once_and_in_order().await;
    if let Some(reach) = bench.reach {
        bench.a_computer_that_is_away_is_waited_for_but_not_for_ever(reach).await;
    }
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
        let start = start(1, "one");
        let first = self.backend.start(&self.machine, start.clone()).await.unwrap();
        assert_eq!((first.id, first.label.get().as_str()), (start.agent, "player"));
        self.backend.start(&self.machine, start.clone()).await.unwrap();
        let other = StartAgent { task: "another".to_owned(), ..start.clone() };
        assert_eq!(refused(self.backend.start(&self.machine, other).await), CONFLICT);

        let tell = tell(1, 1, "two");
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
            self.backend.tell(&self.machine, tell(2, input, words)).await.unwrap();
        }
        assert_eq!(self.settled(2).await, AgentState::Idle);
        let turns = |entry: AgentEntry| {
            let AgentEvent::TurnEnded { failed: false, summary } = entry.event else { return None };
            Some(summary.get().clone())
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

        let tell = tell(3, 1, "blue");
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

    async fn the_older_of_two_questions_comes_first(&self) {
        let agent = self.start(9, "ask twice").await;
        // Its task, its start and both questions.
        self.reaches(9, |agent| agent.last == 4).await;
        for (text, words) in [("Which colour?", "blue"), ("How many?", "2")] {
            let question = self.backend.question(&self.machine, agent).await.unwrap().unwrap();
            assert_eq!(question.parts[0].text.get(), text);
            let (question, answers) = (question.number, vec![words.to_owned()]);
            let answer = AnswerAgent { agent, question, answers };
            self.backend.answer(&self.machine, answer).await.unwrap();
        }
        assert_eq!(self.settled(9).await, AgentState::Idle);
        let last = self.all(9).await.pop().unwrap().event;
        let summary = Untrusted::new("blue 2".to_owned());
        assert_eq!(last, AgentEvent::TurnEnded { failed: false, summary });
    }

    async fn an_interrupt_ends_the_turn_and_withdraws_its_question(&self) {
        for (number, task) in [(4, "work"), (5, "ask")] {
            let agent = self.start(number, task).await;
            self.reaches(number, |agent| {
                agent.state == if task == "ask" { AgentState::Waiting } else { AgentState::Working }
            })
            .await;
            self.backend.interrupt(&self.machine, interrupt(number, 2)).await.unwrap();
            assert_eq!(self.settled(number).await, AgentState::Idle, "{task}");
            assert_eq!(self.backend.question(&self.machine, agent).await.unwrap(), None);
            // It stays, and takes the next message.
            self.backend.tell(&self.machine, tell(number, 1, "on")).await.unwrap();
            assert_eq!(self.settled(number).await, AgentState::Idle);
            let words: Vec<_> = self.all(number).await.into_iter().filter_map(words_of).collect();
            assert_eq!(words, ["on"]);
        }
    }

    async fn an_interrupt_made_twice_ends_nothing_that_was_given_after_it(&self) {
        let agent = self.start(15, "one").await;
        assert_eq!(self.settled(15).await, AgentState::Idle);
        // The first finds nothing to end, and the second ends a turn.
        for input in [1, 2] {
            let interrupt = interrupt(15, input);
            self.backend.interrupt(&self.machine, interrupt).await.unwrap();
            assert_eq!(self.settled(15).await, AgentState::Idle);
            self.backend.tell(&self.machine, tell(15, 10 + input, "work")).await.unwrap();
            self.backend.interrupt(&self.machine, interrupt).await.unwrap();
            let second = Duration::from_secs(1);
            let seen = self.backend.wait(&self.machine, agent, second).await.unwrap();
            assert_eq!(seen.state, AgentState::Working, "it was given this after the interrupt");
        }
        self.backend.stop(&self.machine, agent).await.unwrap();
    }

    async fn an_agent_that_is_gone_is_still_read_but_told_nothing(&self) {
        let stopped = self.start(6, "work").await;
        self.backend.stop(&self.machine, stopped).await.unwrap();
        self.start(7, "leave").await;
        for (number, reason) in [(6, AgentEnd::Stopped), (7, AgentEnd::Exited)] {
            assert_eq!(self.settled(number).await, AgentState::Ended);
            let last = self.all(number).await.pop().unwrap().event;
            assert_eq!(last, AgentEvent::Ended { reason });
            let tell = tell(number, 1, "still there?");
            assert_eq!(refused(self.backend.tell(&self.machine, tell).await), ENDED);
            self.backend.stop(&self.machine, agent(number)).await.unwrap();
        }
    }

    async fn an_agent_that_is_stopped_waits_for_nobody(&self) {
        for (number, task, state) in
            [(12, "one", AgentState::Idle), (13, "ask", AgentState::Waiting)]
        {
            let agent = self.start(number, task).await;
            assert_eq!(self.settled(number).await, state);
            let stopped = self.backend.stop(&self.machine, agent).await.unwrap();
            assert!(!needs_somebody(&stopped) || stopped.state == AgentState::Ended, "{stopped:?}");
            assert_eq!(self.backend.question(&self.machine, agent).await.unwrap(), None);
            assert_eq!(self.settled(number).await, AgentState::Ended);
        }
    }

    async fn a_wait_ends_with_its_time(&self) {
        let agent = self.start(8, "work").await;
        self.reaches(8, |agent| agent.state == AgentState::Working).await;
        for within in [Duration::from_secs(1), Duration::ZERO] {
            let asked = Instant::now();
            let seen = self.backend.wait(&self.machine, agent, within).await.unwrap();
            assert_eq!((seen.id, seen.state), (agent, AgentState::Working));
            let took = asked.elapsed();
            assert!(took >= within && took < within + SLACK, "{took:?}");
        }
        self.backend.stop(&self.machine, agent).await.unwrap();
    }

    async fn what_is_not_there_is_refused(&self) {
        let nobody = agent(999);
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
        let numbers = [10, 11];
        let more = 20;
        // From the start on, since a receiver that falls behind may miss some.
        let told = self.told(numbers.map(agent), 1 + more);
        let work = async {
            for number in numbers {
                self.start(number, "one").await;
                for input in 1..=more {
                    let tell = tell(number, u128::try_from(input).unwrap(), "more");
                    self.backend.tell(&self.machine, tell).await.unwrap();
                }
            }
            let mut read = BTreeMap::new();
            for number in numbers {
                assert_eq!(self.settled(number).await, AgentState::Idle);
                read.insert(agent(number), self.all(number).await);
            }
            read
        };
        let (told, read) = tokio::join!(timeout(PATIENCE * 3, told), work);
        assert_eq!(told.unwrap(), read, "what is told is what is read");
    }

    /// What is told of `agents` from now on, until each has had so many turns.
    fn told(
        &self,
        agents: [AgentId; 2],
        turns: usize,
    ) -> impl Future<Output = BTreeMap<AgentId, Vec<AgentEntry>>> {
        let mut events = self.backend.events();
        let mut told = BTreeMap::from(agents.map(|agent| (agent, Vec::new())));
        let mut left = agents.len() * turns;
        async move {
            while left > 0 {
                let MeshEvent { machine, what } = events.recv().await.unwrap();
                // An agent of an earlier case may still be ending.
                if let Happened::News(AgentNews { agent, entry }) = what
                    && machine == self.machine
                    && let Some(told) = told.get_mut(&agent)
                {
                    left -= usize::from(matches!(entry.event, AgentEvent::TurnEnded { .. }));
                    told.push(entry);
                }
            }
            told
        }
    }

    async fn a_computer_that_is_away_is_waited_for_but_not_for_ever(&self, reach: &dyn Fn(bool)) {
        let second = Duration::from_secs(1);
        let agent = self.start(14, "work").await;
        self.reaches(14, |agent| agent.state == AgentState::Working).await;
        reach(false);
        self.is_there(false).await;
        // What was seen of the agent before says nothing now.
        let waited = self.backend.wait(&self.machine, agent, second).await.unwrap_err();
        assert!(waited.may_pass(), "{waited:?}");
        let asked = self.backend.agents(&self.machine).await.unwrap_err();
        assert!(matches!(asked, MeshError::Away(_)), "{asked:?}");

        let returns = async {
            // A shorter wait ends with its time.
            self.backend.wait(&self.machine, agent, second).await.unwrap_err();
            reach(true);
            self.is_there(true).await;
            self.backend.interrupt(&self.machine, interrupt(14, 1)).await.unwrap();
        };
        let (state, ()) = tokio::join!(self.settled(14), returns);
        assert_eq!(state, AgentState::Idle, "the wait outlasted it, and the agent worked on");
    }

    /// Looks until `wanted` is so, again when something happens and each second.
    async fn until(&self, wanted: impl AsyncFn() -> bool) {
        // Before the first look, so that nothing happens unseen between the two.
        let mut events = self.backend.events();
        let looks = async {
            while !wanted().await {
                // An event only says when to look, and may come before what it is about.
                let heard = timeout(Duration::from_secs(1), events.recv()).await;
                assert_ne!(heard, Ok(Err(RecvError::Closed)), "nothing is told any more");
            }
        };
        timeout(PATIENCE, looks).await.unwrap();
    }

    /// Waits until the computer is there, or is not.
    async fn is_there(&self, wanted: bool) {
        self.until(async || {
            let machines = self.backend.machines().await.unwrap();
            let one = machines.iter().find(|one| one.id.as_ref() == Some(&self.machine));
            matches!(one.unwrap().reach, Reach::Up { .. }) == wanted
        })
        .await;
    }

    async fn start(&self, number: u128, task: &str) -> AgentId {
        self.backend.start(&self.machine, start(number, task)).await.unwrap().id
    }

    /// Waits for the agent, and gives the state that ended the wait.
    async fn settled(&self, number: u128) -> AgentState {
        let asked = Instant::now();
        let agent = self.backend.wait(&self.machine, agent(number), PATIENCE).await.unwrap();
        assert!(asked.elapsed() < PATIENCE, "{:?} did not end the wait", agent.state);
        agent.state
    }

    /// Waits until the agent is as it is wanted.
    async fn reaches(&self, number: u128, wanted: impl Fn(&Agent) -> bool) {
        let read = ReadAgent { agent: agent(number), after: 0, limit: 1 };
        self.until(async || wanted(&self.backend.read(&self.machine, read).await.unwrap().agent))
            .await;
    }

    /// Everything an agent did, read three entries at a time.
    async fn all(&self, number: u128) -> Vec<AgentEntry> {
        let mut all: Vec<AgentEntry> = Vec::new();
        loop {
            let after = all.last().map_or(0, |entry| entry.seq);
            let read = ReadAgent { agent: agent(number), after, limit: 3 };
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
