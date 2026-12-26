//! An agent whose end was not seen, and the words beside it.

use eileen_contracts::core_io::ToolResult;
use eileen_contracts::mesh::name;

use super::*;
use crate::agents::NO_AGENT;
use crate::backend::{Carried, Carry};
use crate::node::{BUSY, Body};
use crate::tools::ends::End;

/// A computer that does what it is asked. Whoever looks at its agent then sees that it works, or
/// gets this error.
struct Desk {
    label: String,
    agent: Agent,
    look: Option<MeshError>,
}

impl Desk {
    /// One whose name, and its agent's name and folder, are these.
    fn new(label: String, text: &str, look: Option<MeshError>) -> Self {
        let agent = Agent {
            id: AgentId::from_parts(1, 1),
            route: Route::CLAUDE,
            label: Untrusted::new(text.to_owned()),
            folder: Untrusted::new(text.to_owned()),
            state: AgentState::Working,
            since: None,
            question: None,
            wants: None,
            home: None,
            last: 1,
        };
        Self { label, agent, look }
    }

    /// What `tool` says of the agent.
    async fn hears(self, tool: &str) -> ToolResult {
        let args = Untrusted::new(json!({"agent": self.agent.id}));
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let tools = MeshTools::new(Arc::new(Carried(self)), clock, Arc::new(SeqIds::new(1)));
        tools.call(tool, &args).await
    }
}

impl Carry for Desk {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        let reach = Reach::Up { since: WallTime(0), release: Untrusted::new(String::new()) };
        let id = Some(MachineId::from_random([1; 16]));
        let machine = Machine { id, label: self.label.clone(), reach };
        Box::pin(async { Ok(vec![machine]) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, name: &'a str, _: Body) -> Pending<'a, Body> {
        let agent = self.agent.clone();
        let answer = match (name, &self.look) {
            (name::LIST, _) => json!(AgentList { routes: Vec::new(), agents: vec![agent] }),
            (name::READ, Some(error)) => return Box::pin(async move { Err(error.clone()) }),
            (name::READ, None) => json!(AgentPage { agent, first_kept: 1, entries: Vec::new() }),
            _ => json!(agent),
        };
        Box::pin(async move { Ok(answer.as_object().unwrap().clone()) })
    }

    fn events(&self) -> Receiver<MeshEvent> {
        broadcast::channel(1).1
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_takes_longer_to_end_is_not_said_to_have_ended() {
    let turn = "The agent was told to end its turn. The end was not seen yet. Call again within five \
                minutes to ask about the same turn.";
    let agent = "The agent was told to end. The end was not seen yet. Call again to see whether it \
                 has ended.";
    for (tool, words) in [("mesh_interrupt", turn), ("mesh_stop", agent)] {
        let began = Instant::now();
        let result = Desk::new("Desk".to_owned(), "one", None).hears(tool).await;
        assert_eq!(began.elapsed(), Duration::from_secs(12), "{tool}");
        let [Content::Text(agent), Content::Text(beside)] = result.content.as_slice() else {
            panic!("{result:?}")
        };
        assert!(agent.get().contains(r#""state":"working""#), "{tool}: {}", agent.get());
        assert_eq!(beside.get(), words);
    }
}

#[test]
fn only_an_agent_that_is_gone_makes_an_error_of_an_end_that_nobody_saw() {
    let refused = |code: &str| MeshError::Refused(Refusal::new(code, "no"));
    for error in [MeshError::NoMachine, MeshError::Restarted, refused(NO_AGENT)] {
        assert_eq!(End::unseen(error.clone()), Err(error));
    }
    let away = MeshError::Away("asleep".to_owned());
    for error in [away, MeshError::NoAnswer, MeshError::Unreadable, refused(BUSY)] {
        assert_eq!(End::unseen(error.clone()), Ok(End::Unseen(error)));
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_and_the_words_beside_it_fit_the_budget_together() {
    let long = |letters: usize| "漢".repeat(letters);
    let ends = ["mesh_interrupt", "mesh_stop"];
    let specs = specs().unwrap().into_iter().filter(|spec| ends.contains(&spec.name.as_str()));
    for ToolSpec { name, budget, .. } in specs {
        // The person gives a computer its name, which has 128 bytes at most.
        let look = Some(MeshError::Away(long(2_000)));
        let result = Desk::new(long(42), &long(2_000), look).hears(name.as_str()).await;
        let [Content::Text(_), Content::Text(words)] = result.content.as_slice() else {
            panic!("{result:?}")
        };
        assert!(words.get().contains("The end was not seen: "), "{}", words.get());
        assert!(budget.holds(&result.content), "{name:?}: {result:?}");
    }
}
