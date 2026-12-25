//! What an agent needs the person's permission for, as the tools tell it.

use super::*;
use crate::permit;
use crate::tools::fit::written;
use crate::tools::needs::{Heard, WANT_ROOM, WANT_ROOM_AMONG_MANY, want};

const NOW: WallTime = WallTime(0);

fn words(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

/// The entry in which an agent wants to run `command`, which takes a permission because of `why`.
fn wants(command: &str, why: &str) -> AgentEntry {
    let shows = [("command", command), ("the agent says", "Builds it")];
    let shows = shows.map(|(what, text)| WantText { what: words(what), text: words(text) });
    let why = [why, "Another reason."];
    let why = why.map(|text| WantReason { rule: words("a rule"), text: words(text), about: None });
    let want = permit::tests::want(&[WantNeed::Yes]);
    let want = Want { shows: shows.to_vec(), why: why.to_vec(), waits_s: 1_800, ..want };
    AgentEntry { seq: 7, at: NOW, event: AgentEvent::Wants(want) }
}

#[test]
fn what_an_agent_wants_is_told_in_a_line_with_the_first_reason() {
    let entry = wants("cd site &&\n  make\tall", "It writes\noutside.");
    let shown = want(&entry, WallTime(60_000_000), WANT_ROOM).unwrap();
    assert_eq!((shown.entry, shown.tool, shown.waits_another_s), (7, words("Bash"), 1_740));
    assert_eq!(shown.on, Some(words("cd site && make all")));
    assert_eq!(shown.why, Some(words("It writes outside.")));
    let over = want(&entry, WallTime(i64::MAX), WANT_ROOM).unwrap();
    assert_eq!(over.waits_another_s, 0);

    let bare = Want { shows: Vec::new(), why: Vec::new(), ..permit::tests::want(&[]) };
    let bare = AgentEntry { event: AgentEvent::Wants(bare), ..entry.clone() };
    let shown = want(&bare, NOW, WANT_ROOM).unwrap();
    assert_eq!((shown.on, shown.why), (None, None));

    let said = AgentEntry { event: AgentEvent::Said { text: words("ls") }, ..entry };
    assert_eq!(want(&said, NOW, WANT_ROOM), None, "it wants nothing there");
}

#[test]
fn what_an_agent_wants_keeps_to_its_room() {
    let long = wants(&"\"word\" ".repeat(9_000), &"because ".repeat(900));
    for most in [WANT_ROOM, WANT_ROOM_AMONG_MANY] {
        let shown = want(&long, NOW, most).unwrap();
        let (on, why) = (shown.on.as_ref().unwrap().get(), shown.why.as_ref().unwrap().get());
        assert!(on.contains('…') && why.contains('…'), "{shown:?}");
        assert!(on.len() > why.len(), "what it is about tells more: {shown:?}");
        let room = written(&shown);
        assert!(room <= most && room + 10 > most, "{room} of {most}");
    }
    let short = want(&wants(&"word ".repeat(200), "Why."), NOW, WANT_ROOM).unwrap();
    assert_eq!(short.on.unwrap().get().len(), 999, "it has what the reason does not take");
    assert_eq!(want(&long, NOW, 60), None, "not even its form has room");
}

#[test]
fn it_is_forgotten_at_last_what_a_caller_was_told_of_the_oldest_agents() {
    let told = |number: u128, last| {
        let agent = MeshAgent {
            agent: AgentId::from_parts(1, number),
            name: words("notes"),
            machine: "Desk".to_owned(),
            route: Route::CLAUDE,
            folder: None,
            state: MeshState::NeedsPermission,
            for_s: None,
            asks: None,
            last,
        };
        let (ready, working, away, lost) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let needs_permission = vec![MeshNeed { agent, wants: None }];
        MeshWaitOutput { ready, needs_permission, working, away, lost }
    };
    let mut heard = Heard::default();
    assert_eq!(heard.of(AgentId::from_parts(1, 1)), 0);
    for (last, knows) in [(5, 5), (9, 9), (7, 9)] {
        heard.add(&told(1, last));
        assert_eq!(heard.of(AgentId::from_parts(1, 1)), knows, "{last}");
    }
    for number in 2..=1_024 {
        heard.add(&told(number, 3));
    }
    let knows =
        |heard: &Heard| [1, 2, 1_024, 1_025].map(|one| heard.of(AgentId::from_parts(1, one)));
    assert_eq!(knows(&heard), [9, 3, 3, 0]);
    heard.add(&told(1_025, 3));
    assert_eq!(knows(&heard), [0, 3, 3, 3]);
}
