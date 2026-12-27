//! An agent here asks the person at another computer before it does something, or has their bypass
//! mode. Both computers are nodes in this process, paired and joined over loopback. The test is the
//! agent's claude CLI on the one, as in the tests beside this module, and the person at both.

use std::io;
use std::sync::Arc;

use eileen_cli::mesh::MeshError;
use eileen_cli::mesh::folder::Held;
use eileen_cli::mesh::pairing::{Nobody, listen};
use eileen_contracts::ids::BypassId;
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    Bypass, BypassCovers, BypassEnds, PermitAnswer, PermitBy, StartAgent, WantNeed,
};
use eileen_contracts::ports::ShutdownSignal as _;
use eileen_mesh::backend::{Carried, Carry as _, MeshBackend as _, MeshEvent, Reach};
use eileen_mesh::host::Host;
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::{self, Listener, Modes, Parts, Permits, Request, Service, Shows, Tcp};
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
    /// What shows the bypass mode at the agent's computer.
    modes: Modes,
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
        let permits = home.permits(true).unwrap();
        let (there, agents) = made(&laptop, Some(&node.host));
        let modes = there.modes().unwrap();
        let shutdown = Shutdown::new();
        let listener = Some(listen(at, MeshError::TheirPortTaken).unwrap());
        let runs = [run(service, listener, &shutdown), run(agents, None, &shutdown)];
        let mut home = Self { events: home.events(), node: home, permits, modes, shutdown, runs };
        home.once(|home| matches!(home.node.paired()[0].1, Reach::Up { .. }).then_some(())).await;
        home
    }

    /// The agent's computer.
    fn there(&self) -> MachineId {
        self.node.paired()[0].0.machine().cloned().unwrap()
    }

    /// What `there` gives, once it gives something.
    async fn once<T>(&mut self, there: impl Fn(&Self) -> Option<T>) -> T {
        let wait = async {
            loop {
                if let Some(there) = there(self) {
                    return there;
                }
                tokio::select! {
                    // That some events were missed is an event too.
                    _ = self.events.recv() => {}
                    () = self.permits.turned() => {}
                }
            }
        };
        timeout(HANG, wait).await.expect("a hang")
    }

    /// The person turns on the bypass mode for all their agents there, for the `number`th time. Then
    /// that computer shows it.
    async fn allows_all(&mut self, number: u128) -> BypassId {
        let id = BypassId::from_parts(1, number);
        let ends = BypassEnds::After { seconds: 3_600 };
        self.permits.mode(&self.there(), vec![Bypass { id, covers: BypassCovers::All, ends }]);
        let there = async {
            while !self.modes.now().iter().any(|shown| shown.id == id) {
                self.modes.changed().await;
            }
        };
        timeout(HANG, there).await.expect("a hang");
        // Whoever sits there can read it.
        self.modes.stands(id);
        self.once(|home| home.shows(id, Shows::Yes)).await;
        id
    }

    /// Whether that computer says this of the bypass mode `id`.
    fn shows(&self, id: BypassId, says: Shows) -> Option<()> {
        (self.permits.shown(&self.there(), id) == says).then_some(())
    }

    /// Starts the agent there.
    async fn starts(&self, task: &str) {
        let there = self.there();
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
        self.once(|home| home.permits.open().pop()).await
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

#[tokio::test]
async fn under_the_bypass_mode_what_no_yes_allows_runs_until_somebody_there_ends_it() {
    let name =
        "permits::under_the_bypass_mode_what_no_yes_allows_runs_until_somebody_there_ends_it";
    let Some(place) = place(name).await else { return };
    let node = Node::new(place, HOLD);
    let mut home = Home::of(&node).await;
    let first = home.allows_all(1).await;
    // Its session starts in the CLI's own bypass, or not at all.
    home.starts("Look at the logs.").await;
    node.until("said", 1).await;
    let mut shim = node.shim();

    let sudo = json!({"command": "sudo ls"});
    let request = home.reads(&node, &mut shim, &sudo, "toolu_01Sudo").await;
    assert_eq!(request.want.needs, [WantNeed::Bypass], "a yes of the person does not do");
    let (yes, by) = (PermitAnswer::AllowOnce, PermitBy::Bypass);
    home.permits.settle(&request, yes, by, None).await.unwrap();
    assert_eq!(shim.permission().await, json!({"behavior": "allow", "updatedInput": sudo}));

    // The model hears of each change with its next call, whatever that is.
    let question = json!({"question": "Which log?"});
    let hears = async |used| {
        let hears = node.hooks("mcp__eileen__ask_user", &question, used).await;
        assert_eq!(hears.0, "none");
        hears.1
    };
    assert_eq!(hears("toolu_02Asks").await, "", "it knows since its task");
    home.modes.end(first);
    home.once(|home| home.shows(first, Shows::No)).await;
    let words = hears("toolu_03Asks").await;
    assert!(words.contains("the bypass mode is over."), "{words}");

    let request = home.reads(&node, &mut shim, &sudo, "toolu_04Sudo").await;
    assert!(home.permits.settle(&request, yes, by, None).await.is_err(), "nobody sees it there");
    home.permits.settle(&request, PermitAnswer::Deny, PermitBy::Rule, None).await.unwrap();
    let denied = shim.permission().await;
    assert_eq!(denied["behavior"], "deny");
    let why = denied["message"].as_str().unwrap();
    assert!(why.starts_with("An agent may not do this."), "{why}");

    home.allows_all(2).await;
    let words = hears("toolu_05Asks").await;
    assert!(
        words.contains("has turned on the bypass mode for you, for 1 hour from now."),
        "{words}"
    );
    drop(shim);
    home.close().await;
    node.close().await;
}
