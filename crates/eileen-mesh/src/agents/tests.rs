mod modes;
mod permits;

use std::time::Duration;

use eileen_contracts::mesh::{AgentEnd, InterruptAgent, MAX_TEXT_BYTES, QuestionPart};
use serde_json::json;

use super::*;
use crate::link::MAX_MESSAGE_BYTES;

const NOW: WallTime = WallTime(5);

fn id(number: u128) -> AgentId {
    AgentId::from_parts(1, number)
}

/// The computer that starts every agent here.
fn home() -> MachineId {
    MachineId::parse("desk").unwrap()
}

fn offers() -> Vec<RouteOffer> {
    vec![RouteOffer { route: Route::CLAUDE, version: None }]
}

fn start(number: u128) -> StartAgent {
    StartAgent {
        agent: id(number),
        route: Route::CLAUDE,
        label: "fixer".to_owned(),
        folder: "~/work".to_owned(),
        model: None,
        task: "fix it".to_owned(),
    }
}

fn tell(number: u128, input: u128, text: &str) -> TellAgent {
    let input = AgentInputId::from_parts(1, input);
    TellAgent { agent: id(number), input, text: text.to_owned() }
}

fn interrupt(number: u128, input: u128) -> InterruptAgent {
    InterruptAgent { agent: id(number), input: AgentInputId::from_parts(1, input) }
}

fn body(request: &impl Serialize) -> Body {
    serde_json::to_value(request).unwrap().as_object().unwrap().clone()
}

fn ask(agents: &mut Agents, name: &str, with: &impl Serialize) -> Result<Settled, Refusal> {
    agents.ask(Some(&home()), name, body(with), &offers(), NOW)
}

fn refused(agents: &mut Agents, name: &str, with: &impl Serialize) -> String {
    ask(agents, name, with).unwrap_err().code
}

fn state(agents: &mut Agents, number: u128) -> AgentState {
    let list = agents.ask(None, name::LIST, Body::new(), &offers(), NOW).unwrap();
    let list: AgentList = serde_json::from_value(Value::Object(list.answer)).unwrap();
    assert_eq!(list.routes, offers());
    list.agents.iter().find(|agent| agent.id == id(number)).unwrap().state
}

fn page(agents: &mut Agents, number: u128, after: u64, limit: u16) -> AgentPage {
    let read = ReadAgent { agent: id(number), after, limit };
    let settled = ask(agents, name::READ, &read).unwrap();
    serde_json::from_value(Value::Object(settled.answer)).unwrap()
}

fn numbers(entries: &[AgentEntry]) -> Vec<u64> {
    entries.iter().map(|entry| entry.seq).collect()
}

fn started() -> Agents {
    let mut agents = Agents::default();
    ask(&mut agents, name::START, &start(1)).unwrap();
    agents.record(id(1), AgentEvent::Started { model: None, folder: None }, NOW);
    agents
}

fn said(text: &str) -> AgentEvent {
    AgentEvent::Said { text: Untrusted::new(text.to_owned()) }
}

fn asked(parts: usize) -> AgentEvent {
    let part = QuestionPart { text: Untrusted::new("which?".to_owned()), choices: Vec::new() };
    AgentEvent::Asked { parts: vec![part; parts] }
}

fn turn_ended() -> AgentEvent {
    AgentEvent::TurnEnded { failed: false, summary: Untrusted::new("done".to_owned()) }
}

const GONE: AgentEvent = AgentEvent::Ended { reason: AgentEnd::Exited };

#[test]
fn a_start_that_comes_twice_starts_once() {
    let mut agents = Agents::default();
    let first = ask(&mut agents, name::START, &start(1)).unwrap();
    assert_eq!(first.order, Some(Order::Start(start(1))));
    assert_eq!(numbers(&first.news), [1], "its task is its first entry");
    let again = ask(&mut agents, name::START, &start(1)).unwrap();
    assert_eq!((again.order, again.news, again.answer), (None, Vec::new(), first.answer));
    let other = StartAgent { task: "break it".to_owned(), ..start(1) };
    assert_eq!(refused(&mut agents, name::START, &other), CONFLICT);
    assert_eq!(agents.running(), 1);
}

#[test]
fn a_message_that_comes_twice_is_told_once() {
    let mut agents = started();
    let words = tell(1, 1, "and the tests");
    let first = ask(&mut agents, name::TELL, &words).unwrap();
    assert_eq!(first.order, Some(Order::Tell(words.clone())));
    assert_eq!(numbers(&first.news), [3]);
    // Even once it has ended: it was told.
    agents.record(id(1), GONE, NOW);
    let again = ask(&mut agents, name::TELL, &words).unwrap();
    assert_eq!((again.order, again.news), (None, Vec::new()));
    assert_eq!(refused(&mut agents, name::TELL, &tell(1, 1, "other words")), CONFLICT);
    assert_eq!(refused(&mut agents, name::TELL, &tell(1, 2, "more")), ENDED);
    assert_eq!(refused(&mut agents, name::TELL, &tell(2, 1, "more")), NO_AGENT);
}

#[test]
fn an_answer_goes_only_to_the_question_it_names_and_once() {
    let mut agents = started();
    let answer = |question, words: &[&str]| AnswerAgent {
        agent: id(1),
        question,
        answers: words.iter().map(|&word| word.to_owned()).collect(),
    };
    assert_eq!(refused(&mut agents, name::ANSWER, &answer(1, &[])), NOT_OPEN, "no question");
    let news = agents.record(id(1), asked(2), NOW);
    let question = news[0].seq;
    assert_eq!(state(&mut agents, 1), AgentState::Waiting);
    assert_eq!(refused(&mut agents, name::TELL, &tell(1, 1, "blue")), WAITING, "no answer");
    assert_eq!(refused(&mut agents, name::ANSWER, &answer(question, &["blue"])), BAD_REQUEST);
    assert_eq!(refused(&mut agents, name::ANSWER, &answer(question + 1, &["a", "b"])), NOT_OPEN);

    let good = answer(question, &["blue", "two"]);
    let first = ask(&mut agents, name::ANSWER, &good).unwrap();
    assert_eq!(first.order, Some(Order::Answer(good.clone())));
    assert_eq!(first.news[0].event, AgentEvent::Settled { question, answered: true });
    assert_eq!(state(&mut agents, 1), AgentState::Working);
    let again = ask(&mut agents, name::ANSWER, &good).unwrap();
    assert_eq!((again.order, again.news), (None, Vec::new()));
    for changed in [["red", "two"], ["bluetwo", ""]] {
        let changed = answer(question, &changed);
        assert_eq!(refused(&mut agents, name::ANSWER, &changed), NOT_OPEN, "it is answered");
    }
    let next = agents.record(id(1), asked(2), NOW)[0].seq;
    let same = answer(next, &["blue", "two"]);
    let second = ask(&mut agents, name::ANSWER, &same).unwrap();
    assert_eq!(second.order, Some(Order::Answer(same)), "the same words, for another question");
}

#[test]
fn an_answer_that_comes_twice_is_taken_once_also_after_a_later_one() {
    let mut agents = started();
    let answers = [asked(1), asked(1)].map(|asks| {
        let question = agents.record(id(1), asks, NOW)[0].seq;
        AnswerAgent { agent: id(1), question, answers: vec!["yes".to_owned()] }
    });
    for answer in &answers {
        assert!(ask(&mut agents, name::ANSWER, answer).unwrap().order.is_some());
    }
    // The connection was cut before either was known to be there.
    for answer in &answers {
        let again = ask(&mut agents, name::ANSWER, answer).unwrap();
        assert_eq!((again.order, again.news), (None, Vec::new()));
    }
}

#[test]
fn only_the_latest_messages_answers_and_interrupts_of_an_agent_are_remembered() {
    let mut agents = started();
    let last = u128::try_from(REMEMBERED).unwrap();
    for input in 0..=last {
        ask(&mut agents, name::TELL, &tell(1, input, "more")).unwrap();
        ask(&mut agents, name::INTERRUPT, &interrupt(1, input)).unwrap();
        let question = agents.record(id(1), asked(1), NOW)[0].seq;
        let answer = AnswerAgent { agent: id(1), question, answers: vec!["yes".to_owned()] };
        ask(&mut agents, name::ANSWER, &answer).unwrap();
    }
    let Record { told, answered, interrupted, .. } = &agents.records[&id(1)];
    assert_eq!([told.len(), answered.len(), interrupted.len()], [REMEMBERED; 3]);
    let mut known =
        |input| ask(&mut agents, name::INTERRUPT, &interrupt(1, input)).unwrap().order.is_none();
    assert!((0..=last).all(|_| known(last)) && known(1), "coming again it takes no second place");
    assert!(!known(0), "the oldest is the one forgotten");
}

#[test]
fn a_question_is_withdrawn_when_its_turn_or_its_agent_ends() {
    for (end, after) in [(turn_ended(), AgentState::Idle), (GONE, AgentState::Ended)] {
        let mut agents = started();
        let question = agents.record(id(1), asked(1), NOW)[0].seq;
        let news = agents.record(id(1), end.clone(), NOW);
        assert_eq!(news[0].event, AgentEvent::Settled { question, answered: false });
        assert_eq!(news[1].event, end);
        assert_eq!(state(&mut agents, 1), after);
        let late = AnswerAgent { agent: id(1), question, answers: vec!["yes".to_owned()] };
        assert_eq!(refused(&mut agents, name::ANSWER, &late), NOT_OPEN);
    }
}

#[test]
fn an_interrupt_withdraws_what_the_agent_asks() {
    let mut agents = started();
    let questions = [(); 2].map(|()| agents.record(id(1), asked(1), NOW)[0].seq);
    let interrupt = ask(&mut agents, name::INTERRUPT, &interrupt(1, 1)).unwrap();
    assert_eq!(interrupt.order, Some(Order::Interrupt(id(1))));
    let withdrawn = questions.map(|question| AgentEvent::Settled { question, answered: false });
    assert_eq!(interrupt.news.into_iter().map(|entry| entry.event).collect::<Vec<_>>(), withdrawn);
    let agent = page(&mut agents, 1, 0, 1).agent;
    assert_eq!((agent.state, agent.question), (AgentState::Working, None), "until its turn ends");
}

#[test]
fn an_agent_waits_until_its_last_question_is_settled() {
    let mut agents = started();
    let one = agents.record(id(1), asked(1), NOW)[0].seq;
    let two = agents.record(id(1), asked(1), NOW)[0].seq;
    let settle = |question| AgentEvent::Settled { question, answered: false };
    assert_eq!(page(&mut agents, 1, 0, 1).agent.question, Some(one), "the oldest");
    agents.record(id(1), settle(one), NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Waiting);
    assert_eq!(page(&mut agents, 1, 0, 1).agent.question, Some(two));
    agents.record(id(1), settle(two), NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Working);
    assert_eq!(page(&mut agents, 1, 0, 1).agent.question, None);
    assert_eq!(agents.record(id(1), settle(two), NOW), [], "it is settled already");
}

#[test]
fn the_state_follows_what_the_session_does() {
    let mut agents = Agents::default();
    ask(&mut agents, name::START, &start(1)).unwrap();
    assert_eq!(state(&mut agents, 1), AgentState::Starting);
    ask(&mut agents, name::TELL, &tell(1, 1, "early")).unwrap();
    assert_eq!(state(&mut agents, 1), AgentState::Starting, "it is told once it is ready");
    agents.record(id(1), AgentEvent::Started { model: None, folder: None }, NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Working);
    agents.record(id(1), turn_ended(), NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Working, "the early message is next");
    agents.record(id(1), turn_ended(), NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Idle);
    ask(&mut agents, name::TELL, &tell(1, 2, "next")).unwrap();
    assert_eq!(state(&mut agents, 1), AgentState::Working);
    agents.record(id(1), GONE, NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Ended);
    assert_eq!(agents.record(id(1), said("a ghost"), NOW), []);
    assert_eq!(agents.record(id(7), said("nobody"), NOW), []);
}

#[test]
fn an_agent_says_since_when_it_is_in_its_state() {
    let mut agents = Agents::default();
    let mut since = |event: Option<AgentEvent>, at| {
        if let Some(event) = event {
            drop(agents.record(id(1), event, WallTime(at)));
        } else {
            let (home, start) = (Some(home()), body(&start(1)));
            let offers = offers();
            drop(agents.ask(home.as_ref(), name::START, start, &offers, WallTime(at)).unwrap());
        }
        page(&mut agents, 1, 0, 1).agent.since
    };
    assert_eq!(since(None, 10), Some(WallTime(10)));
    assert_eq!(
        since(Some(AgentEvent::Started { model: None, folder: None }), 20),
        Some(WallTime(20))
    );
    assert_eq!(since(Some(said("still at it")), 30), Some(WallTime(20)));
    assert_eq!(since(Some(asked(1)), 40), Some(WallTime(40)));
    assert_eq!(since(Some(turn_ended()), 50), Some(WallTime(50)));
    assert_eq!(since(Some(turn_ended()), 60), Some(WallTime(50)));
}

#[test]
fn an_agent_that_is_being_ended_takes_no_more_words() {
    // Because a home asked for it, and because this computer ends it by itself.
    for asked_for in [true, false] {
        let mut agents = started();
        let question = agents.record(id(1), asked(1), NOW)[0].seq;
        let one = OneAgent { agent: id(1) };
        assert!(!agents.did(name::STOP, &body(&one)));
        if asked_for {
            let stop = ask(&mut agents, name::STOP, &one).unwrap();
            assert_eq!(stop.order, Some(Order::Stop(id(1))));
        } else {
            agents.ends(id(1));
        }
        assert!(agents.did(name::STOP, &body(&one)), "a host that closes says so");
        let answer = AnswerAgent { agent: id(1), question, answers: vec!["blue".to_owned()] };
        assert_eq!(refused(&mut agents, name::ANSWER, &answer), ENDED);
        for again in [
            ask(&mut agents, name::STOP, &one).unwrap(),
            ask(&mut agents, name::INTERRUPT, &interrupt(1, 1)).unwrap(),
        ] {
            // What it would record nobody would be told, since there is nothing to do.
            assert_eq!((again.order, again.news), (None, Vec::new()));
        }
        let settles = AgentEvent::Settled { question, answered: false };
        agents.record(id(1), settles, NOW);
        assert_eq!(refused(&mut agents, name::TELL, &tell(1, 1, "one more thing")), ENDED);
        assert_ne!(state(&mut agents, 1), AgentState::Ended, "it is not gone yet");
        assert_eq!(numbers(&agents.record(id(1), GONE, NOW)), [question + 2], "nor told that");
    }
}

#[test]
fn an_agent_that_is_being_ended_counts_as_working_until_it_is_gone() {
    let shows = |agent: &Agent| (agent.state, agent.since, agent.question);
    let ending = (AgentState::Working, None, None);
    for does in [turn_ended(), asked(1)] {
        let mut agents = started();
        agents.record(id(1), does.clone(), NOW);
        let before = shows(&page(&mut agents, 1, 0, 1).agent);
        assert_ne!(before.0, AgentState::Working);
        let stop = ask(&mut agents, name::STOP, &OneAgent { agent: id(1) }).unwrap();
        let answer: Agent = serde_json::from_value(Value::Object(stop.answer)).unwrap();
        assert_eq!(shows(&answer), ending, "{does:?}");
        // Whatever it still does, it takes neither words nor an answer.
        for still in [turn_ended(), asked(1)] {
            agents.record(id(1), still, NOW);
            assert_eq!(shows(&page(&mut agents, 1, 0, 1).agent), ending);
        }
        agents.record(id(1), GONE, WallTime(60));
        let gone = shows(&page(&mut agents, 1, 0, 1).agent);
        assert_eq!(gone, (AgentState::Ended, Some(WallTime(60)), None));
    }
}

#[test]
fn an_interrupt_reaches_an_agent_that_is_yet_to_begin() {
    let mut agents = Agents::default();
    ask(&mut agents, name::START, &start(1)).unwrap();
    let interrupt = ask(&mut agents, name::INTERRUPT, &interrupt(1, 1)).unwrap();
    assert_eq!(interrupt.order, Some(Order::Interrupt(id(1))));
    assert_eq!(state(&mut agents, 1), AgentState::Starting, "until its first turn ends");
}

#[test]
fn an_interrupt_that_comes_twice_ends_nothing_that_was_given_after_it() {
    let mut agents = started();
    // The first ends a turn. The second finds nothing to end, and still never ends anything.
    for (input, order) in [(1, Some(Order::Interrupt(id(1)))), (2, None)] {
        let first = ask(&mut agents, name::INTERRUPT, &interrupt(1, input)).unwrap();
        assert_eq!(first.order, order);
        agents.record(id(1), turn_ended(), NOW);
        ask(&mut agents, name::TELL, &tell(1, input, "do this instead")).unwrap();
        let question = agents.record(id(1), asked(1), NOW)[0].seq;
        let again = ask(&mut agents, name::INTERRUPT, &interrupt(1, input)).unwrap();
        assert_eq!((again.order, again.news), (None, Vec::new()));
        let agent = page(&mut agents, 1, 0, 1).agent;
        assert_eq!((agent.state, agent.question), (AgentState::Waiting, Some(question)));
        agents.record(id(1), turn_ended(), NOW);
    }
    agents.record(id(1), GONE, NOW);
    let last = ask(&mut agents, name::INTERRUPT, &interrupt(1, 1)).unwrap();
    assert_eq!((last.order, last.news), (None, Vec::new()));
}

#[test]
fn stopping_and_interrupting_ask_nothing_of_an_agent_that_does_nothing() {
    let mut agents = started();
    let interrupts = |agents: &mut Agents, input| {
        ask(agents, name::INTERRUPT, &interrupt(1, input)).unwrap().order
    };
    let stops =
        |agents: &mut Agents| ask(agents, name::STOP, &OneAgent { agent: id(1) }).unwrap().order;
    assert_eq!(interrupts(&mut agents, 1), Some(Order::Interrupt(id(1))));
    agents.record(id(1), turn_ended(), NOW);
    assert_eq!(interrupts(&mut agents, 2), None);
    assert_eq!(stops(&mut agents), Some(Order::Stop(id(1))));
    assert_eq!(stops(&mut agents), None, "it ends already");
    agents.record(id(1), GONE, NOW);
    assert_eq!(stops(&mut agents), None);
}

#[test]
fn a_reader_goes_on_from_the_last_number_it_has() {
    let mut agents = started();
    for text in ["a", "b", "c", "d"] {
        agents.record(id(1), said(text), NOW);
    }
    assert_eq!(numbers(&page(&mut agents, 1, 0, 100).entries), [1, 2, 3, 4, 5, 6]);
    let two = page(&mut agents, 1, 3, 2);
    assert_eq!((numbers(&two.entries), two.agent.last, two.first_kept), (vec![4, 5], 6, 1));
    assert_eq!(two.entries[0].event, said("b"));
    assert_eq!(numbers(&page(&mut agents, 1, 5, 0).entries), [6], "at least one");
    assert_eq!(page(&mut agents, 1, 6, 9).entries, []);
    assert_eq!(page(&mut agents, 1, u64::MAX, 9).entries, []);
}

#[test]
fn what_is_dropped_shows_and_a_page_always_fits_a_message() {
    let mut agents = started();
    // The worst text for JSON: each byte becomes six.
    let long = said(&"\u{1}".repeat(MAX_TEXT_BYTES));
    for _ in 0..200 {
        agents.record(id(1), long.clone(), NOW);
    }
    let first = page(&mut agents, 1, 0, u16::MAX);
    assert!(first.first_kept > 1, "the oldest are gone, and it says so");
    assert_eq!(first.entries[0].seq, first.first_kept);
    let (mut after, mut read) = (0, 0);
    loop {
        let page = page(&mut agents, 1, after, u16::MAX);
        assert!(serde_json::to_vec(&page).unwrap().len() < MAX_MESSAGE_BYTES / 2);
        let Some(last) = page.entries.last() else { break };
        after = last.seq;
        read += page.entries.len();
    }
    assert_eq!(after, 202, "a reader gets to the end");
    assert_eq!(u64::try_from(read).unwrap(), 202 - first.first_kept + 1);
    for _ in 0..KEPT_ENTRIES + 5 {
        agents.record(id(1), said("x"), NOW);
    }
    let last = page(&mut agents, 1, 0, 1).agent.last;
    let kept = usize::try_from(last - page(&mut agents, 1, 0, 1).first_kept + 1).unwrap();
    assert_eq!(kept, KEPT_ENTRIES);
}

#[test]
fn an_open_question_is_kept_until_it_is_settled() {
    let mut agents = started();
    let [first, second] = [1, 2].map(|parts| agents.record(id(1), asked(parts), NOW).remove(0));
    // Another part of it works on meanwhile, and says more than is kept.
    for _ in 0..KEPT_ENTRIES {
        agents.record(id(1), said("still at it"), NOW);
    }
    let all = page(&mut agents, 1, 0, 3);
    assert_eq!(all.agent.question, Some(first.seq));
    assert_eq!(all.first_kept, second.seq + 1, "from here on nothing is missing");
    assert_eq!(all.entries[..2], [first.clone(), second.clone()]);
    assert_eq!(numbers(&all.entries[2..]), [all.first_kept]);
    assert_eq!(page(&mut agents, 1, first.seq, 1).entries, std::slice::from_ref(&second));

    let answer = AnswerAgent { agent: id(1), question: first.seq, answers: vec!["blue".into()] };
    ask(&mut agents, name::ANSWER, &answer).unwrap();
    assert_eq!(page(&mut agents, 1, 0, 1).entries, [second], "a settled one goes as the rest do");
    agents.record(id(1), turn_ended(), NOW);
    let rest = page(&mut agents, 1, 0, 1);
    assert_eq!(numbers(&rest.entries), [rest.first_kept]);

    // A question that is still kept is there once.
    let third = agents.record(id(1), asked(1), NOW)[0].seq;
    assert_eq!(numbers(&page(&mut agents, 1, third - 1, 9).entries), [third]);
}

#[test]
fn an_agent_asks_only_so_many_questions_at_once() {
    let mut agents = started();
    // Each as long as one can be, so that a message carries only one.
    let text = Untrusted::new("\u{1}".repeat(MAX_TEXT_BYTES));
    let long = AgentEvent::Asked { parts: vec![QuestionPart { text, choices: Vec::new() }; 9] };
    for _ in 0..MAX_OPEN_QUESTIONS {
        assert_eq!(agents.record(id(1), long.clone(), NOW).len(), 1);
    }
    assert_eq!(agents.record(id(1), long.clone(), NOW), [], "one too many is not asked");
    for _ in 0..KEPT_ENTRIES {
        agents.record(id(1), said("still at it"), NOW);
    }
    let (mut after, mut read) = (0, 0);
    while read < MAX_OPEN_QUESTIONS {
        let page = page(&mut agents, 1, after, u16::MAX);
        assert!(serde_json::to_vec(&page).unwrap().len() < MAX_MESSAGE_BYTES);
        after = page.entries.last().unwrap().seq;
        read += page.entries.len();
    }
    let settles = AgentEvent::Settled { question: 3, answered: false };
    agents.record(id(1), settles, NOW);
    assert_eq!(agents.record(id(1), long, NOW).len(), 1, "there is room again");
}

#[test]
fn long_words_are_kept_whole_in_several_entries_and_the_rest_is_cut() {
    let mut agents = started();
    let words = "é".repeat(MAX_TEXT_BYTES);
    let news = agents.record(id(1), said(&words), NOW);
    let mut read = String::new();
    for entry in &news {
        let AgentEvent::Said { text } = &entry.event else { panic!("{entry:?}") };
        assert!(text.get().len() <= MAX_TEXT_BYTES);
        read += text.get();
    }
    assert_eq!((news.len(), read), (2, words));
    assert_eq!(agents.record(id(1), said(""), NOW), [], "nothing was said");

    let question = agents.record(id(1), asked(99), NOW);
    let AgentEvent::Asked { parts } = &question[0].event else { panic!() };
    let answers = vec!["yes".to_owned(); parts.len()];
    let answer = AnswerAgent { agent: id(1), question: question[0].seq, answers };
    assert!(ask(&mut agents, name::ANSWER, &answer).is_ok(), "one answer to each part it shows");
}

#[test]
fn a_text_that_a_node_cuts_keeps_its_start_and_its_end_and_says_so() {
    let kept = |text: &str| {
        let input = kept_input(json!(text));
        let text = Untrusted::new(text.to_owned());
        let ended = AgentEvent::TurnEnded { failed: false, summary: text.clone() };
        let kept = started().record(id(1), ended, NOW).remove(0).event;
        let AgentEvent::TurnEnded { summary, .. } = kept else { panic!("{kept:?}") };
        let told = started().record(id(1), AgentEvent::Told { input: None, text }, NOW).remove(0);
        assert_eq!(told.event, AgentEvent::Told { input: None, text: summary.clone() });
        assert_eq!(input, json!(summary.get()), "what a tool is given may be one text");
        summary.into_inner()
    };
    let whole = "é".repeat(MAX_TEXT_BYTES / 2);
    assert_eq!(kept(&whole), whole);
    let report = format!("I begin. {whole} It works.");
    let cut = kept(&report);
    assert!((MAX_TEXT_BYTES - 5..=MAX_TEXT_BYTES).contains(&cut.len()), "{}", cut.len());
    let (start, rest) = cut.split_once(" [... ").unwrap();
    let (left_out, end) = rest.split_once(" characters left out ...] ").unwrap();
    assert!(start.starts_with("I begin. é") && end.ends_with("é It works."));
    let shown = start.chars().count() + end.chars().count();
    assert_eq!(shown + left_out.parse::<usize>().unwrap(), report.chars().count());
}

#[test]
fn a_long_question_is_cut_so_that_a_message_can_carry_it() {
    let mut agents = started();
    let part = |text: String, choices| QuestionPart {
        text: Untrusted::new(text.clone()),
        choices: vec![Untrusted::new(text); choices],
    };
    let long = AgentEvent::Asked { parts: vec![part("\u{1}".repeat(MAX_TEXT_BYTES), 16); 16] };
    let entry = agents.record(id(1), long, NOW).remove(0);
    assert!(serde_json::to_vec(&entry).unwrap().len() < MAX_MESSAGE_BYTES * 9 / 10);
    let AgentEvent::Asked { parts } = entry.event else { panic!() };
    assert_eq!((parts.len(), parts[0].choices.len()), (16, 16));
    assert_eq!(parts[0].text.get().len(), MAX_TEXT_BYTES, "the first is whole");
    assert_eq!(parts[15].choices[15].get(), "…", "there is no room for the last");

    let usual = AgentEvent::Asked { parts: vec![part("x".repeat(1000), 4); 4] };
    assert_eq!(agents.record(id(1), usual.clone(), NOW)[0].event, usual);
}

/// What is kept of the input of a tool.
fn kept_input(input: Value) -> Value {
    let id_ = Untrusted::new("t".repeat(9999));
    let tool = Untrusted::new("Write".to_owned());
    let used = AgentEvent::ToolUsed { id: id_, tool, input: Untrusted::new(input) };
    let AgentEvent::ToolUsed { id: id_, input, .. } =
        started().record(id(1), used, NOW).remove(0).event
    else {
        panic!("not a tool")
    };
    assert!(id_.get().len() < 1000);
    let input = input.get().clone();
    let bytes = input.as_str().map_or_else(|| input.to_string().len(), str::len);
    assert!(bytes <= MAX_TEXT_BYTES, "{bytes}");
    input
}

#[test]
fn a_tools_long_input_still_says_what_the_tool_was_used_on() {
    let short = json!({"content": "x".repeat(9_000), "file_path": "/home/me/a.md"});
    assert_eq!(kept_input(short.clone()), short, "all of it, while the whole is short enough");

    let kept = kept_input(json!({"content": "é".repeat(MAX_TEXT_BYTES), "file_path": "/a.md"}));
    assert_eq!(kept["file_path"], "/a.md");
    assert_eq!(kept["content"], format!("{}…", "é".repeat(2048)), "as much as is of use");

    // Many texts, each a little long.
    let edit = json!({"old": "x".repeat(900), "new": "y".repeat(2000)});
    let kept = kept_input(json!({"edits": vec![edit.clone(); 7], "file_path": "/a.md"}));
    assert_eq!(kept["file_path"], "/a.md");
    assert_eq!(kept["edits"][6]["old"], edit["old"], "the short ones whole");
    assert_eq!(kept["edits"][6]["new"], format!("{}…", "y".repeat(1024)));
    let kept = kept_input(json!({"edits": vec![edit; 40], "file_path": "/a.md"}));
    assert_eq!(
        (&kept["file_path"], kept["edits"].as_array().unwrap().len()),
        (&json!("/a.md"), 40)
    );

    // So many that cutting each is not enough.
    let edit = json!({"old": "x".repeat(60), "new": "y".repeat(60)});
    let kept = kept_input(json!({"edits": vec![edit.clone(); 120], "file_path": "/a.md"}));
    assert_eq!(kept["file_path"], "/a.md");
    let edits = kept["edits"].as_array().unwrap();
    assert_eq!((edits.len(), &edits[31], &edits[32]), (33, &edit, &json!("…")), "and a mark");
    let kept = kept_input(json!({"edits": vec![vec![edit; 9]; 120], "file_path": "/a.md"}));
    assert_eq!((&kept["file_path"], &kept["edits"][4]), (&json!("/a.md"), &json!("…")));
}

#[test]
fn a_tools_input_with_nothing_long_in_it_becomes_text_when_it_is_too_long() {
    let many: Body = (0..4_000).map(|field| (field.to_string(), json!(1))).collect();
    let text = json!(many).to_string();
    let Value::String(kept) = kept_input(json!(many)) else { panic!("its text") };
    let (start, _) = kept.split_once(" [... ").expect("a mark that it is cut");
    assert!(text.starts_with(start), "{start}");
}

#[test]
fn what_was_cut_once_is_not_cut_again_by_its_reader() {
    // Of these a cut can fall within a character, an escape or a quote.
    let long = |unit: &str| Untrusted::new(unit.repeat(MAX_TEXT_BYTES));
    let used = |input: Value| AgentEvent::ToolUsed {
        id: long("é"),
        tool: long("\u{1}"),
        input: Untrusted::new(input),
    };
    let nested = (0..60).fold(json!("x"), |inner, _| json!([inner]));
    let part = QuestionPart { text: long("é\""), choices: vec![long("€"); MAX_OPEN_QUESTIONS] };
    let events = [
        AgentEvent::Started { model: Some(long("é")), folder: Some(long("\"")) },
        said(long("é\"\u{1}").get()),
        AgentEvent::Told { input: Some(AgentInputId::from_parts(1, 9)), text: long("€") },
        used(json!(long("\"").get())),
        used(json!({ "text": long("é").get() })),
        used(nested),
        AgentEvent::ToolDone { id: long("€"), ok: true },
        AgentEvent::Asked { parts: vec![part; MAX_OPEN_QUESTIONS] },
        AgentEvent::Other,
        AgentEvent::TurnEnded { failed: true, summary: long("€\u{1}") },
        GONE,
    ];
    let mut agents = started();
    let entries: Vec<_> =
        events.into_iter().flat_map(|event| agents.record(id(1), event, NOW)).collect();
    assert!(entries.len() > 11, "the long words are in parts, and the question was settled");
    for entry in entries {
        assert_eq!(within(entry.event.clone()), entry.event);
    }
}

#[test]
fn a_tools_input_nested_deeper_than_a_reader_takes_becomes_text() {
    let nested = |levels| (0..levels).fold(json!("x"), |inner, _| json!({"in": [inner]}));
    assert_eq!(kept_input(nested(16)), nested(16), "as it is");
    assert_eq!(kept_input(nested(60)), Value::String(nested(60).to_string()));
}

#[test]
fn a_node_takes_only_so_many_agents_and_never_starts_an_old_one_again() {
    let mut agents = Agents::default();
    let most = u128::try_from(MAX_RUNNING).unwrap();
    for number in 1..=most {
        ask(&mut agents, name::START, &start(number)).unwrap();
    }
    assert_eq!(refused(&mut agents, name::START, &start(most + 1)), BUSY);
    assert!(ask(&mut agents, name::START, &start(1)).is_ok(), "it runs already");
    let total = u128::try_from(MAX_AGENTS).unwrap() + 3;
    for number in most + 1..=total {
        // The third ends first, then the fourth, and so on. The second is among the last.
        agents.record(id(number - most + 2), GONE, NOW);
        if number == total {
            agents.record(id(2), GONE, NOW);
        }
        ask(&mut agents, name::START, &start(number)).unwrap();
    }
    assert_eq!(agents.records.len(), MAX_AGENTS);
    assert_eq!(agents.order.len(), MAX_AGENTS);
    assert_eq!(state(&mut agents, 1), AgentState::Starting, "a running one is never dropped");
    assert_eq!(refused(&mut agents, name::READ, &OneAgentRead::of(5)), NO_AGENT);
    assert_eq!(refused(&mut agents, name::START, &start(5)), ENDED, "a late request");
    for still_here in [2, 6] {
        assert_eq!(state(&mut agents, still_here), AgentState::Ended, "others ended before it");
    }
}

/// A read from the beginning.
#[derive(Serialize)]
struct OneAgentRead {
    agent: AgentId,
    after: u64,
    limit: u16,
}

impl OneAgentRead {
    fn of(number: u128) -> Self {
        Self { agent: id(number), after: 0, limit: 1 }
    }
}

#[test]
fn a_request_past_a_limit_or_out_of_form_is_refused_and_changes_nothing() {
    let mut agents = Agents::default();
    let long = "x".repeat(MAX_WORDS_BYTES + 1);
    let cases = [
        (StartAgent { task: long.clone(), ..start(1) }, TOO_LARGE),
        (StartAgent { label: "x".repeat(MAX_LABEL_BYTES + 1), ..start(1) }, TOO_LARGE),
        (StartAgent { folder: "x".repeat(MAX_LABEL_BYTES + 1), ..start(1) }, TOO_LARGE),
        (StartAgent { model: Some("x".repeat(MAX_LABEL_BYTES + 1)), ..start(1) }, TOO_LARGE),
        (StartAgent { label: "two\nlines".to_owned(), ..start(1) }, BAD_REQUEST),
        (StartAgent { folder: "\u{1b}[2J".to_owned(), ..start(1) }, BAD_REQUEST),
        (StartAgent { model: Some("\0".to_owned()), ..start(1) }, BAD_REQUEST),
        (StartAgent { route: Route::CODEX, ..start(1) }, NO_ROUTE),
    ];
    for (start, code) in cases {
        assert_eq!(refused(&mut agents, name::START, &start), code);
    }
    assert_eq!(refused(&mut agents, name::START, &json!({"agent": "x"})), BAD_REQUEST);
    assert_eq!(refused(&mut agents, "agent.dance", &json!({})), NOT_SUPPORTED);
    assert!(agents.records.is_empty());

    let mut agents = started();
    let refusal = ask(&mut agents, name::TELL, &tell(1, 1, &long)).unwrap_err();
    assert_eq!(refusal.code, TOO_LARGE);
    assert_eq!(refusal.text, "a text has 65537 bytes, and 65536 is the most");
    let question = agents.record(id(1), asked(1), NOW)[0].seq;
    let answer = |bytes| AnswerAgent { agent: id(1), question, answers: vec!["x".repeat(bytes)] };
    assert_eq!(refused(&mut agents, name::ANSWER, &answer(MAX_ANSWER_BYTES + 1)), TOO_LARGE);
    assert_eq!(state(&mut agents, 1), AgentState::Waiting, "the question is still open");
    ask(&mut agents, name::ANSWER, &answer(MAX_ANSWER_BYTES)).unwrap();
}

#[test]
fn the_longest_list_of_agents_fits_in_a_message() {
    let mut agents = Agents::default();
    for number in 0..MAX_AGENTS as u128 {
        let long = "\"".repeat(MAX_LABEL_BYTES);
        let start = StartAgent { label: long.clone(), folder: long.clone(), ..start(number) };
        ask(&mut agents, name::START, &start).unwrap();
        let folder = Some(Untrusted::new(long.repeat(9)));
        agents.record(id(number), AgentEvent::Started { model: None, folder }, NOW);
        agents.record(id(number), GONE, NOW);
    }
    // What a program prints when it is asked for its version may be anything.
    let version = Some(Untrusted::new("\u{1}".repeat(100_000)));
    let offers = vec![RouteOffer { route: Route::CLAUDE, version }; MAX_ROUTES * 2];
    let list = agents.ask(None, name::LIST, Body::new(), &offers, NOW).unwrap().answer;
    assert_eq!(list["agents"].as_array().unwrap().len(), MAX_AGENTS);
    assert_eq!(list["routes"].as_array().unwrap().len(), MAX_ROUTES);
    assert!(serde_json::to_vec(&list).unwrap().len() < MAX_MESSAGE_BYTES * 9 / 10);
}

#[test]
fn an_agent_is_shown_in_the_folder_it_says_it_works_in() {
    let shown = |told: Option<&str>| {
        let mut agents = Agents::default();
        ask(&mut agents, name::START, &start(1)).unwrap();
        let folder = told.map(|path| Untrusted::new(path.to_owned()));
        agents.record(id(1), AgentEvent::Started { model: None, folder }, NOW);
        page(&mut agents, 1, 0, 1).agent.folder.get().clone()
    };
    assert_eq!(shown(None), start(1).folder, "the one it was asked for");
    assert_eq!(shown(Some("/home/player/new")), "/home/player/new");
    // A start in one of these must not find another folder than the agent's.
    assert_eq!(shown(Some("/home/a\nb")), "/home/a\u{fffd}b");
    let long = "/a".repeat(MAX_LABEL_BYTES / 2);
    assert_eq!(shown(Some(&long)), long);
    let cut = shown(Some(&(long + "/b")));
    assert!(cut.ends_with('…') && cut.len() == MAX_LABEL_BYTES, "{cut}");
}

#[test]
fn an_agent_is_idle_only_once_every_message_had_its_turn() {
    let mut agents = started();
    ask(&mut agents, name::TELL, &tell(1, 1, "and the tests")).unwrap();
    // Asked twice after a lost connection, told once.
    ask(&mut agents, name::TELL, &tell(1, 1, "and the tests")).unwrap();
    agents.record(id(1), turn_ended(), NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Working, "the second message is next");
    agents.record(id(1), turn_ended(), NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Idle);
    // A turn the agent began by itself owes nothing.
    agents.record(id(1), turn_ended(), NOW);
    ask(&mut agents, name::TELL, &tell(1, 2, "once more")).unwrap();
    assert_eq!(state(&mut agents, 1), AgentState::Working);
    agents.record(id(1), turn_ended(), NOW);
    assert_eq!(state(&mut agents, 1), AgentState::Idle);
}
