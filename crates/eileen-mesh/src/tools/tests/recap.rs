//! What a recap makes of an agent's entries.

use super::needs::wants;
use super::*;
use crate::tools::fit::written;
use crate::tools::list::{Rooms, shown};
use crate::tools::recap::{Story, question};
use crate::tools::{Machines, spec};

fn words(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

fn told(text: &str) -> AgentEvent {
    AgentEvent::Told { input: Some(AgentInputId::from_parts(1, 1)), text: words(text) }
}

fn said(text: &str) -> AgentEvent {
    AgentEvent::Said { text: words(text) }
}

pub(super) fn turn_ended(failed: bool, summary: &str) -> AgentEvent {
    AgentEvent::TurnEnded { failed, summary: words(summary) }
}

pub(super) fn used(id: &str, tool: &str, input: Value) -> AgentEvent {
    AgentEvent::ToolUsed { id: words(id), tool: words(tool), input: Untrusted::new(input) }
}

pub(super) fn done(id: &str, ok: bool) -> AgentEvent {
    AgentEvent::ToolDone { id: words(id), ok }
}

/// The story of an agent that did this after its entry `after`.
fn story(after: u64, events: Vec<AgentEvent>) -> Story {
    let entries = (after + 1..).zip(events);
    let entries: Vec<_> =
        entries.map(|(seq, event)| AgentEntry { seq, at: WallTime(0), event }).collect();
    let last = entries.last().map_or(after, |entry| entry.seq);
    let asked = entries.iter().rfind(|entry| matches!(entry.event, AgentEvent::Asked { .. }));
    let asked = asked.cloned();
    let wanted = entries.iter().rfind(|entry| matches!(entry.event, AgentEvent::Wants(_)));
    let wanted = wanted.cloned();
    let agent = Agent {
        id: AgentId::from_parts(1, 1),
        route: Route::CLAUDE,
        label: words("notes"),
        folder: words("/home/me"),
        state: AgentState::Idle,
        since: None,
        question: asked.as_ref().map(|asked| asked.seq),
        wants: wanted.as_ref().map(|wanted| wanted.seq),
        home: None,
        last,
    };
    Story { agent, after, task: None, asked, wanted, entries, before: Vec::new() }
}

pub(super) fn recap(story: &Story, tokens: u16) -> MeshRecap {
    let (machines, machine) = (Machines(Vec::new()), MachineId::from_random([0; 16]));
    let agent = shown(&machines, &machine, &story.agent, WallTime(0), Rooms::FEW);
    let most = usize::from(tokens) * 2;
    let recap = story.recap(agent, WallTime(0), most);
    assert!(written(&recap) <= most, "{recap:?}");
    recap
}

#[test]
fn a_tool_is_shown_once_for_each_thing_it_was_used_on() {
    let events = vec![
        // Claude Code's.
        used("1", "Read", json!({"file_path": "a.md", "limit": 5})),
        used("2", "Read", json!({"file_path": "b.md"})),
        used("3", "Bash", json!({"description": "Runs the tests", "command": "cargo test\n"})),
        used("4", "Grep", json!({"path": "src", "pattern": "fn main"})),
        used("5", "WebFetch", json!({"prompt": "Why?", "url": "https://example.com"})),
        used("6", "TodoWrite", json!({"todos": [{"content": "one"}]})),
        done("3", false),
        // Codex's.
        used("7", "shell", json!({"command": ["bash", "-lc", "cargo  test"], "timeout_ms": 5})),
        used("8", "exec_command", json!({"cmd": "ls"})),
        used("9", "apply_patch", json!({"input": "*** Begin Patch"})),
        // Too long for its node to keep.
        used("10", "Write", json!("{\"content\":\"The")),
        used("11", "Read", json!({"file_path": "a.md"})),
        used("12", "Bash", json!({"command": "cargo test"})),
        done("12", false),
        done("11", true),
    ];
    let recap = recap(&story(0, events), spec::RECAP);
    let shown: Vec<_> = recap
        .tools
        .iter()
        .map(|used| {
            let on = used.on.as_ref().map(|on| on.get().as_str());
            (used.tool.get().as_str(), on, used.times, used.failed)
        })
        .collect();
    let expected = [
        ("Bash", Some("cargo test"), 2, 2),
        ("Read", Some("a.md"), 2, 0),
        ("Write", Some("{\"content\":\"The"), 1, 0),
        ("apply_patch", Some("*** Begin Patch"), 1, 0),
        ("exec_command", Some("ls"), 1, 0),
        ("shell", Some("bash -lc cargo test"), 1, 0),
        ("TodoWrite", None, 1, 0),
        ("WebFetch", Some("https://example.com"), 1, 0),
        ("Grep", Some("fn main"), 1, 0),
        ("Read", Some("b.md"), 1, 0),
    ];
    assert_eq!((shown.as_slice(), recap.more_tools), (expected.as_slice(), 0));
}

#[test]
fn a_recap_says_how_the_last_turn_went() {
    let task = AgentEvent::Told { input: None, text: words("write it") };
    let mut events = vec![task, said("I begin."), turn_ended(true, "The network is down.")];
    let now = |events: &Vec<AgentEvent>| recap(&story(0, events.clone()), spec::RECAP);
    let failed = now(&events);
    assert_eq!((failed.failed, failed.ended), (Some(true), None));
    assert_eq!((failed.task, failed.told), (Some(words("write it")), None));
    assert_eq!(failed.said, Some(words("The network is down.")));

    events.push(told("try again"));
    let again = now(&events);
    assert_eq!((again.failed, again.told), (Some(false), Some(words("try again"))));
    events.extend([said("It works now."), turn_ended(false, " \n")]);
    assert_eq!(now(&events).said, Some(words("It works now.")), "a turn may end without a word");
    events.extend([
        turn_ended(true, "Out of credit."),
        AgentEvent::Ended { reason: AgentEnd::Exited },
    ]);
    let ended = now(&events);
    assert_eq!((ended.failed, ended.ended), (Some(true), Some(AgentEnd::Exited)));
    // A tool may outlast the turn that used it.
    let events = vec![used("1", "Bash", json!({})), turn_ended(true, "No."), done("1", true)];
    assert_eq!(now(&events).failed, Some(true));
}

#[test]
fn a_recap_says_what_it_covers() {
    let all = recap(&story(0, vec![said("one"), said("two")]), spec::RECAP);
    assert_eq!((all.until, all.older), (2, 0));
    let new = recap(&story(7, vec![said("eight")]), spec::RECAP);
    assert_eq!((new.until, new.older), (8, 0));
    let nothing = recap(&story(7, Vec::new()), spec::RECAP);
    assert_eq!((nothing.until, nothing.older, nothing.said), (7, 0, None));

    // Entries 8 to 97 are gone.
    let mut gone = story(97, vec![said("98"), said("99")]);
    gone.after = 7;
    let gone = recap(&gone, spec::RECAP);
    assert_eq!((gone.until, gone.older), (99, 90));
    // It wrote on while it was read. The next recap covers that.
    let mut on = story(7, vec![said("eight")]);
    on.agent.last = 20;
    let on = recap(&on, spec::RECAP);
    assert_eq!((on.until, on.older), (8, 0));
    // Its caller is ahead of an agent that knows less than it told once.
    let mut ahead = story(3, Vec::new());
    ahead.after = 20;
    assert_eq!(recap(&ahead, spec::RECAP).until, 3);
}

#[test]
fn a_recap_of_an_agent_that_could_not_be_read_covers_nothing() {
    let mut agent = story(50, Vec::new()).agent;
    let unread = recap(&Story::unread(agent.clone()), spec::RECAP);
    assert_eq!((unread.until, unread.older, unread.ended), (0, 50, None));
    assert_eq!(unread.failed, None, "nobody knows how its last turn went");
    agent.state = AgentState::Ended;
    let ended = recap(&Story::unread(agent), spec::RECAP);
    assert_eq!(ended.ended, Some(AgentEnd::Other), "it is gone, for whatever reason");
}

#[test]
fn a_tool_that_failed_only_now_is_shown_though_it_began_before() {
    let mut late = story(7, vec![done("1", false), done("2", true), used("4", "Read", json!({}))]);
    let bash = |id| used(id, "Bash", json!({"command": "cargo test"}));
    let read = used("2", "Read", json!({"file_path": "a.md"}));
    late.before = story(4, vec![bash("1"), read, bash("3")]).entries;
    let shows = |story: &Story| {
        let recap = recap(story, spec::RECAP);
        let shown =
            recap.tools.into_iter().map(|used| (used.tool.into_inner(), used.times, used.failed));
        (shown.collect::<Vec<_>>(), recap.older)
    };
    let [read, bash] = ["Read", "Bash"].map(str::to_owned);
    assert_eq!(shows(&late), (vec![(read, 1, 0), (bash.clone(), 1, 1)], 0));

    // Told more while it ran.
    let events =
        vec![used("1", "Bash", json!({"command": "cargo test"})), told("two"), done("1", false)];
    assert_eq!(shows(&story(0, events).since_it_was_told()), (vec![(bash, 1, 1)], 0));
}

/// How the last turn went, what the agent said and why it is gone, by a recap of `events` with those
/// `before` them.
fn now(
    before: Vec<AgentEvent>,
    events: Vec<AgentEvent>,
) -> (Option<bool>, Option<String>, Option<AgentEnd>) {
    let mut story = story(7, events);
    story.before = self::story(0, before).entries;
    let recap = recap(&story, spec::RECAP);
    (recap.failed, recap.said.map(Untrusted::into_inner), recap.ended)
}

#[test]
fn how_the_last_turn_went_is_told_until_another_one_begins() {
    let error = turn_ended(true, "Out of credit.");
    let said = Some("Out of credit.".to_owned());
    let ended = AgentEvent::Ended { reason: AgentEnd::Exited };
    assert_eq!(now(vec![error.clone()], vec![]), (Some(true), said.clone(), None));
    assert_eq!(now(vec![error.clone()], vec![done("1", true)]), (Some(true), said.clone(), None));
    let gone = (Some(true), said, Some(AgentEnd::Exited));
    assert_eq!(now(vec![error.clone(), ended.clone()], vec![]), gone);
    assert_eq!(now(vec![error.clone()], vec![ended]), gone);
    assert_eq!(now(vec![error.clone()], vec![told("again")]), (Some(false), None, None));
    assert_eq!(now(vec![error, told("again")], vec![]), (Some(false), None, None));
    // A turn that went well has nothing new to say.
    assert_eq!(now(vec![turn_ended(false, "Done.")], vec![]), (Some(false), None, None));
    // A tool may end long after the turn that used it, and says nothing of the turn.
    assert_eq!(now(vec![], vec![done("1", true)]), (None, None, None));
}

#[test]
fn an_error_is_what_an_agent_said_until_another_turn_begins() {
    let error = || turn_ended(true, "Out of credit.");
    let quiet = |failed| turn_ended(failed, " \n");
    for (events, failed, said) in [
        (vec![told("one"), error(), done("1", true)], true, Some("Out of credit.")),
        (vec![error(), told("two")], false, None),
        (vec![error(), told("two"), used("1", "Bash", json!({})), quiet(false)], false, None),
        (vec![error(), told("two"), quiet(true)], true, None),
        // It was told while the first turn ran, and all there is of the next one is its end.
        (vec![told("two"), error(), quiet(false)], false, None),
        (vec![told("two"), error(), quiet(true)], true, None),
    ] {
        // However many of these its caller knows already.
        for known in 0..=events.len() {
            let (before, new) = events.split_at(known);
            let (is, says, _) = now(before.to_vec(), new.to_vec());
            assert_eq!((is, says.as_deref()), (Some(failed), said), "{known} of {events:?}");
        }
    }
    // What it wrote itself is still what it wrote last.
    let (failed, says, _) = now(vec![], vec![said("I begin."), error(), told("two")]);
    assert_eq!((failed, says.as_deref()), (Some(false), Some("I begin.")));
}

#[test]
fn how_the_last_turn_went_is_not_known_while_something_newer_is_unread() {
    let error = turn_ended(true, "Out of credit.");
    for (before, events) in [
        (vec![], vec![told("one"), used("1", "Bash", json!({}))]),
        (vec![], vec![told("one"), error.clone()]),
        (vec![told("one"), error], vec![done("1", true)]),
    ] {
        let mut story = story(7, events);
        story.before = self::story(0, before).entries;
        assert!(recap(&story, spec::RECAP).failed.is_some());
        story.agent.last += 1;
        let recap = recap(&story, spec::RECAP);
        assert_eq!((recap.failed, recap.said), (None, None), "{:?}", story.entries);
    }
}

#[test]
fn what_the_agent_asks_and_reports_gets_the_most_room() {
    let choice = "a choice ".repeat(100);
    let part = QuestionPart { text: words("Which?"), choices: vec![words(&choice); 3] };
    let mut events = vec![told(&"do this ".repeat(1_000))];
    events.extend((0..100).map(|file| {
        used(&format!("{file}"), "Read", json!({"file_path": format!("/src/{file}.rs")}))
    }));
    events.push(said(&"I did that ".repeat(1_000)));
    let quiet = recap(&story(0, events.clone()), spec::RECAP);
    events.push(AgentEvent::Asked { parts: vec![part] });
    let asks = recap(&story(0, events), spec::RECAP);

    let room = usize::from(spec::RECAP) * 2;
    for recap in [&quiet, &asks] {
        assert!(written(&recap.told) <= room / 8 + 2);
        let shown: u32 = recap.tools.iter().map(|used| used.times).sum();
        assert_eq!(shown + recap.more_tools, 100, "each is shown or counted");
        assert!(shown > 5 && recap.more_tools > 5, "{shown}");
        assert!(written(recap) > room - 40, "no room is left unused: {}", written(recap));
    }
    assert!(written(&quiet.said) > room / 2, "{}", written(&quiet.said));
    let question = asks.question.unwrap();
    assert_eq!((question.question, question.parts[0].text.get().as_str()), (103, "Which?"));
    assert_eq!(question.parts[0].choices.len(), 3);
    let choices = &question.parts[0].choices;
    assert!(choices.iter().all(|one| one.get().contains(" characters left out ")), "{choices:?}");
}

#[test]
fn what_one_part_of_a_recap_does_not_want_another_one_gets() {
    let edit = |file| {
        used(&format!("{file}"), "Edit", json!({"file_path": format!("/home/me/src/{file}.rs")}))
    };
    let mut events: Vec<_> = (0..30).map(edit).collect();
    events.push(turn_ended(false, "It is done."));
    let quiet = recap(&story(0, events), spec::RECAP);
    assert_eq!((quiet.tools.len(), quiet.more_tools), (30, 0));

    // In the room that each of twelve agents has, when all of them ask.
    let choice = "PostgreSQL, as the rest of the company does";
    let text = "Which database is the service to use for its own state?";
    let part = QuestionPart { text: words(text), choices: vec![words(choice); 4] };
    let asks = AgentEvent::Asked { parts: vec![part; 4] };
    let asks = recap(&story(0, vec![asks]), spec::WAIT / 12);
    let unused = usize::from(spec::WAIT / 12) * 2 - written(&asks);
    assert!(unused < 60, "{unused}");
    for part in asks.question.unwrap().parts {
        assert!(part.text.get().starts_with("Which") && part.text.get().ends_with("state?"));
        assert!(part.choices.iter().all(|one| one.get().starts_with("Postgre")), "{part:?}");
    }
}

#[test]
fn only_the_oldest_uses_of_tools_are_left_out() {
    let long = "a".repeat(150);
    let edits = ["one", "one", long.as_str(), "three", "four"]
        .map(|file| used(file, "Edit", json!({"file_path": file})));
    let story = story(0, edits.to_vec());
    let all = recap(&story, spec::RECAP).tools;
    let shown: Vec<_> = (200..400)
        .map(|tokens| {
            let recap = recap(&story, tokens);
            assert!(all.starts_with(&recap.tools), "none is missing between them");
            let times: u32 = recap.tools.iter().map(|used| used.times).sum();
            assert_eq!(times + recap.more_tools, 5, "each is shown or counted");
            recap.tools.len()
        })
        .collect();
    assert!((1..=4).all(|many| shown.contains(&many)), "{shown:?}");
}

#[test]
fn a_question_shows_as_many_of_its_parts_as_have_room() {
    let part = QuestionPart { text: words("Which?"), choices: vec![words("yes"); 20] };
    let event = AgentEvent::Asked { parts: vec![part; 20] };
    let asked = AgentEntry { seq: 3, at: WallTime(0), event };
    let parts = |most| {
        let question = question(&asked, most).unwrap();
        assert!(written(&question) <= most, "{most}: {}", written(&question));
        assert!(question.parts.iter().all(|part| part.choices.len() == 16), "{question:?}");
        question.parts.len()
    };
    assert_eq!(parts(4_000), 16, "no agent asks more at once");
    let few: Vec<_> = (30..1_500).map(parts).collect();
    assert_eq!((few.first(), few.is_sorted(), few.last()), (Some(&0), true, Some(&16)));
}

#[test]
fn a_story_begins_again_with_the_last_message() {
    let events = vec![told("one"), said("did one"), told("two"), said("did two")];
    let since = story(4, events).since_it_was_told();
    assert_eq!((since.after, since.entries.len()), (6, 2));
    let recap = recap(&since, spec::RECAP);
    assert_eq!((recap.told, recap.older), (Some(words("two")), 0));
    // The message came before what could be read, so all before that is not covered.
    let since = story(4, vec![said("did two")]).since_it_was_told();
    assert_eq!((since.after, since.entries.len()), (0, 1));
}

#[test]
fn what_the_agent_wants_takes_a_quarter_of_its_recap_at_most() {
    let long = "word ".repeat(9_000);
    let wants = wants(&long, "It writes outside.").event;
    let story = story(0, vec![told(&long), wants, said(&long)]);
    // One of sixteen that are ready at once has 500.
    for tokens in [spec::RECAP, 500] {
        let recap = recap(&story, tokens);
        let (all, room) = (usize::from(tokens) * 2, written(&recap.wants));
        assert!(room <= all / 4 && room > all / 8, "{room} of {all}");
        assert!(written(&recap.said) > room, "what it reports has more: {recap:?}");
    }
}
