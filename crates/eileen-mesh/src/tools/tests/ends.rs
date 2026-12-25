//! An agent whose end was not seen, and the words beside it.

use eileen_contracts::mesh::name;

use super::*;
use crate::backend::{Carried, Carry};
use crate::node::Body;

/// A computer that does what it is asked, but never says how its agent is. What it says is as long
/// as it can be, and more.
struct Wordy(Agent);

fn long(letters: usize) -> String {
    "漢".repeat(letters)
}

impl Carry for Wordy {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        let reach = Reach::Up { since: WallTime(0), release: Untrusted::new(String::new()) };
        let id = Some(MachineId::from_random([1; 16]));
        // A name has 128 bytes at most.
        let machine = Machine { id, label: long(42), reach };
        Box::pin(async { Ok(vec![machine]) })
    }

    fn carry<'a>(&'a self, _: &'a MachineId, asks: &'a str, _: Body) -> Pending<'a, Body> {
        let agent = self.0.clone();
        let answer = match asks {
            name::LIST => {
                serde_json::to_value(AgentList { routes: Vec::new(), agents: vec![agent] })
            }
            name::READ => return Box::pin(async { Err(MeshError::Away(long(2_000))) }),
            _ => serde_json::to_value(agent),
        };
        Box::pin(async move { Ok(answer.unwrap().as_object().unwrap().clone()) })
    }

    fn events(&self) -> Receiver<MeshEvent> {
        broadcast::channel(1).1
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_and_the_words_beside_it_fit_the_budget_together() {
    let id = AgentId::from_parts(1, 1);
    let backend = Carried(Wordy(Agent {
        id,
        route: Route::CLAUDE,
        label: Untrusted::new(long(2_000)),
        folder: Untrusted::new(long(2_000)),
        state: AgentState::Working,
        since: None,
        question: None,
        last: 1,
    }));
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    let tools = MeshTools::new(Arc::new(backend), clock, Arc::new(SeqIds::new(1)));
    let ends = ["mesh_interrupt", "mesh_stop"];
    let specs = specs().unwrap().into_iter().filter(|spec| ends.contains(&spec.name.as_str()));
    for ToolSpec { name, budget, .. } in specs {
        let args = Untrusted::new(json!({"agent": id}));
        let result = tools.call(name.as_str(), &args).await;
        let [Content::Text(_), Content::Text(words)] = result.content.as_slice() else {
            panic!("{result:?}")
        };
        assert!(words.get().contains("The end was not seen: "), "{}", words.get());
        assert!(budget.holds(&result.content), "{name:?}: {result:?}");
    }
}
