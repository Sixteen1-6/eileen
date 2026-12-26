//! An agent here asks the person at another computer before it does something. Both computers are
//! nodes in this process, paired and joined over loopback. The test is the agent's claude CLI on
//! the one, as in the tests beside this module, and the person at the other.

use std::io;
use std::sync::Arc;

use eileen_cli::mesh::MeshError;
use eileen_cli::mesh::folder::Held;
use eileen_cli::mesh::pairing::{Nobody, listen};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{PermitAnswer, PermitBy, StartAgent};
use eileen_contracts::ports::ShutdownSignal as _;
use eileen_mesh::backend::{Carried, Carry as _, MeshBackend as _, MeshEvent, Reach};
use eileen_mesh::host::Host;
use eileen_mesh::serve::{self, Listener, Parts, Permits, Request, Service, Tcp};
use eileen_rt::task;
use eileen_runtime::driver::Shutdown;
use eileen_runtime::sessions::{OsRandom, TOKEN_BYTES, TokenSource as _};
use eileen_stdx::clock::{Clock, SystemClock};
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::pairing::{computer, pair};
use super::{HANG, HOLD, MODEL, Node, Shim, agent, called, place};

/// The person's computer, which starts the agent on that of a [`Node`].
struct Home {
    node: serve::Node,
    permits: Permits,
    events: Receiver<MeshEvent>,
    shutdown: Shutdown,
    runs: [JoinHandle<()>; 2],
}

impl Home {
    /// The home of `node`, once each has the other.
    async fn of(node: &Node) -> Self {
        let (desk, laptop) = (computer(&node.place, "desk"), computer(&node.place, "laptop"));
        let at = pair(&desk, &laptop, "laptop").await;
        let (home, service) = made(&desk, None);
        // Before it runs, so that the other one hears that somebody answers here.
        let permits = home.permits(false).unwrap();
        let (_, agents) = made(&laptop, Some(&node.host));
        let shutdown = Shutdown::new();
        let listener = Some(listen(at, MeshError::TheirPortTaken).unwrap());
        let runs = [run(service, listener, &shutdown), run(agents, None, &shutdown)];
        let mut home = Self { events: home.events(), node: home, permits, shutdown, runs };
        let up = async {
            while !matches!(home.node.paired()[0].1, Reach::Up { .. }) {
                home.changed().await;
            }
        };
        timeout(HANG, up).await.expect("a hang");
        home
    }

    /// Waits until something else may be open than at the last look.
    async fn changed(&mut self) {
        // That some events were missed is an event too.
        let _missed = self.events.recv().await;
    }

    /// Starts the agent there.
    async fn starts(&self, task: &str) {
        let there = self.node.paired()[0].0.machine().cloned().unwrap();
        let start = StartAgent {
            agent: agent(),
            route: Route::CLAUDE,
            label: "writer".to_owned(),
            folder: String::new(),
            model: Some(MODEL.to_owned()),
            task: task.to_owned(),
        };
        Carried(self.node.clone()).start(&there, start).await.unwrap();
    }

    /// The CLI there is about to run `input` in its shell, for the use `used`. It hears that it has
    /// to ask, and asks. Gives what the person reads.
    async fn reads(&mut self, node: &Node, shim: &mut Shim, input: &Value, used: &str) -> Request {
        assert_eq!(node.decides("Bash", input, used).await, "ask", "{input}");
        let asks = json!({"tool_name": "Bash", "input": input, "tool_use_id": used});
        shim.asks("tools/call", called("approve", &asks, used)).await;
        let asked = async {
            loop {
                if let Some(request) = self.permits.open().pop() {
                    return request;
                }
                self.changed().await;
            }
        };
        timeout(HANG, asked).await.expect("a hang")
    }

    async fn close(self) {
        self.shutdown.trigger();
        for run in self.runs {
            timeout(HANG, run).await.expect("a hang").unwrap();
        }
    }
}

/// The node of the computer that `held` is the folder of. It runs the agents of `host`, or none.
fn made(held: &Held, host: Option<&Host>) -> (serve::Node, Service) {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let runs_none = || Host::new(Box::new(Nobody), Arc::clone(&clock));
    let parts = Parts {
        roster: held.roster().unwrap(),
        keep: held.keep(),
        host: host.cloned().unwrap_or_else(runs_none),
        release: "test".to_owned(),
        random: Box::new(draw),
        clock: Arc::clone(&clock),
        network: Box::new(Tcp::default()),
    };
    serve::Node::new(parts).unwrap()
}

/// Runs a node until `shutdown`.
fn run(
    service: Service,
    listener: Option<Box<dyn Listener>>,
    shutdown: &Shutdown,
) -> JoinHandle<()> {
    let shutdown = shutdown.clone();
    task::spawn("test.mesh", async move { service.run(listener, shutdown.wait()).await })
}

fn draw(bytes: &mut [u8]) -> io::Result<()> {
    for some in bytes.chunks_mut(TOKEN_BYTES) {
        let mut drawn = [0; TOKEN_BYTES];
        OsRandom.fill(&mut drawn).map_err(io::Error::other)?;
        some.copy_from_slice(&drawn[..some.len()]);
    }
    Ok(())
}

#[tokio::test]
async fn a_call_waits_for_the_person_at_the_computer_that_started_the_agent() {
    let name = "permits::a_call_waits_for_the_person_at_the_computer_that_started_the_agent";
    let Some(place) = place(name).await else { return };
    let node = Node::new(place, HOLD);
    let mut home = Home::of(&node).await;
    home.starts("Push the fix.").await;
    node.until("said", 1).await;
    let mut shim = node.shim();

    let push = json!({"command": "git push", "description": "Pushes the fix"});
    let request = home.reads(&node, &mut shim, &push, "toolu_01Push").await;
    assert_eq!((&*request.computer, &**request.label.get()), ("laptop", "writer"));
    let shown = request.want.shows.iter().map(|part| &**part.text.get());
    assert!(shown.eq(["git push", "Pushes the fix"]), "{request:?}");
    let yes = PermitAnswer::AllowOnce;
    home.permits.settle(&request, yes, PermitBy::Person, None).await.unwrap();
    let runs = json!({"behavior": "allow", "updatedInput": push});
    assert_eq!(shim.permission().await, runs);

    let force = json!({"command": "git push --force"});
    let request = home.reads(&node, &mut shim, &force, "toolu_02Push").await;
    let words = "Not over the work of somebody else.";
    let says = Some(words.to_owned());
    home.permits.settle(&request, PermitAnswer::Deny, PermitBy::Person, says).await.unwrap();
    let denied = shim.permission().await;
    assert_eq!(denied["behavior"], "deny");
    let why = denied["message"].as_str().unwrap();
    assert!(why.starts_with("The person said no") && why.ends_with(words), "{why}");

    let did = node.did();
    let settled = did.iter().filter(|event| event["kind"] == "permitted");
    assert!(settled.map(|event| &event["how"]).eq(["allowed", "denied"]), "{did:?}");
    assert_eq!(home.permits.open(), []);
    drop(shim);
    home.close().await;
    node.close().await;
}
