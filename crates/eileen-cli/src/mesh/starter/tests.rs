use std::num::NonZeroUsize;
use std::path::MAIN_SEPARATOR_STR;
use std::time::Duration;

use eileen_contracts::config::{ApprovalsConfig, KindRouting};
use eileen_contracts::core_io::{Content, Input, ShimRole, ToolCallRequest, ToolResult};
use eileen_contracts::harness::{
    HookDecision, HookReply, HookRequest, JobBinding, SessionSpec, WorkerCmd, WorkerEvent,
};
use eileen_contracts::ids::{AgentId, AgentInputId, WallTime};
use eileen_contracts::jobs::{Cost, Taint, Toolset};
use eileen_contracts::mesh::{
    AgentPage, AnswerAgent, MAX_WANT_BYTES, OneAgent, ReadAgent, TellAgent, name,
};
use eileen_contracts::tools::toolset_members;
use eileen_core::tiers::{self, Why, claude_tool_tier};
use eileen_harness::locate::ClaudeVersion;
use eileen_harness::session::{APPROVE_TOOL, HostEnv};
use eileen_mesh::agents::MAX_ANSWER_BYTES;
use eileen_mesh::host::{Host, STOP_DEADLINE};
use eileen_mesh::node::Body;
use eileen_rt::channel;
use eileen_runtime::cli::{NoOrigins, NoProbe};
use eileen_runtime::sessions::RandomFailed;
use eileen_stdx::clock::ManualClock;
use eileen_trace::names::HARNESS_UNSET;
use eileen_trace::test_support::capture;
use serde_json::{Value, json, to_value};
use tokio::task::yield_now;
use tokio::time::{sleep, timeout};

use super::*;
use crate::mesh::hub::tests::{Bench, call, call_id, next, shim};
use crate::mesh::question::LONGEST_WAIT;

/// Fills each half of what it is asked for with one number.
struct Halves;

impl TokenSource for Halves {
    fn fill(&self, bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        let (one, other) = bytes.split_at_mut(TOKEN_BYTES / 2);
        one.fill(1);
        other.fill(2);
        Ok(())
    }
}

struct NoRandom;

impl TokenSource for NoRandom {
    fn fill(&self, _bytes: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        Err(RandomFailed)
    }
}

/// One agent's node, whose harness and servers a test plays, and the home that started it.
struct Node {
    host: Host,
    parts: Bench,
}

impl Node {
    async fn new() -> Self {
        Self::with(Arc::new(Halves)).await
    }

    async fn with(random: Arc<dyn TokenSource>) -> Self {
        let parts = Bench::new().await;
        let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(WallTime(5_000_000)));
        let lines = parts.lines.clone();
        let starter =
            Starter::new(lines, config(), Path::new("/there"), "mid", Arc::clone(&clock), random);
        Self { host: Host::new(Box::new(starter), clock), parts }
    }

    /// A node with an agent that works on its first task, and that agent's session.
    async fn working() -> (Self, WorkerSessionId) {
        let mut node = Self::new().await;
        node.start(start());
        let (session, _) = node.started().await;
        node.does(session, WorkerEvent::Ready { pid: 1 });
        let bound = node.command(session).await;
        assert!(matches!(bound, WorkerCmd::Bind(_)), "{bound:?}");
        node.does(session, init());
        assert_eq!(node.did(1).await, [started()]);
        (node, session)
    }

    fn ask(&self, asked: &str, with: serde_json::Result<Value>) -> Body {
        let Value::Object(with) = with.unwrap() else { panic!("a request is an object") };
        self.host.ask(asked, with).unwrap()
    }

    fn start(&self, start: StartAgent) {
        self.ask(name::START, to_value(start));
    }

    /// The start the harness is given.
    async fn started(&mut self) -> (WorkerSessionId, SessionSpec) {
        let (ctx, effect) = next(&mut self.parts.harness).await;
        let Effect::Worker(session, WorkerCmd::Start(spec)) = effect else { panic!("{effect:?}") };
        assert_eq!((spec.session, spec.trace), (session, ctx), "one session, and one job");
        (session, *spec)
    }

    /// The next command for `session`.
    async fn command(&mut self, session: WorkerSessionId) -> WorkerCmd {
        let (_, effect) = next(&mut self.parts.harness).await;
        let Effect::Worker(to, command) = effect else { panic!("{effect:?}") };
        assert_eq!(to, session);
        command
    }

    fn does(&self, session: WorkerSessionId, event: WorkerEvent) {
        self.parts.sends(Input::Worker(session, event)).unwrap();
    }

    /// `session` asks its home a question: about the use first, and then with the call.
    async fn asks(&mut self, session: WorkerSessionId) {
        let used = "a use".to_owned();
        let hook = HookRequest::PreToolUse {
            request: 1,
            tool_name: "mcp__eileen__ask_user".to_owned(),
            tool_input: Untrusted::new(Value::Null),
            tool_use_id: used.clone(),
            paths: vec![],
            git: vec![],
            urls: vec![],
        };
        self.parts.sends(Input::Hook(session, hook)).unwrap();
        let (_, effect) = next(&mut self.parts.servers).await;
        let passes = HookReply::PreToolUse { request: 1, decision: HookDecision::None };
        assert_eq!(effect, Effect::Hook(session, passes));
        let args = Untrusted::new(json!({"question": "Which one?", "options": ["Red", "Blue"]}));
        let call = call(shim(ShimRole::Worker(session)));
        let call = ToolCallRequest { args, tool_use_id: Some(used), ..call };
        self.parts.sends(Input::ToolCall(call)).unwrap();
    }

    /// What the agent did after it was told its task, once that is `count` entries.
    async fn did(&self, count: usize) -> Vec<AgentEvent> {
        self.entries(agent(), count).await
    }

    async fn entries(&self, of: AgentId, count: usize) -> Vec<AgentEvent> {
        let mut did = Vec::new();
        // No time passes while a task still has something to do.
        for _ in 0..1_000 {
            let page = self.ask(name::READ, to_value(ReadAgent { agent: of, after: 1, limit: 64 }));
            let page: AgentPage = serde_json::from_value(Value::Object(page)).unwrap();
            did = page.entries.into_iter().map(|entry| entry.event).collect();
            if did.len() >= count {
                return did;
            }
            yield_now().await;
        }
        panic!("it did no more than this: {did:?}")
    }

    /// The answer to the call.
    async fn reply(&mut self) -> ToolResult {
        let (_, effect) = next(&mut self.parts.servers).await;
        let Effect::ToolReply { result, call, .. } = effect else { panic!("{effect:?}") };
        assert_eq!(call, call_id());
        result
    }
}

/// A harness whose programs are both there.
fn config() -> HarnessConfig {
    let there = std::env::current_exe().unwrap();
    let mut config = HarnessConfig {
        claude_exe: there.clone(),
        shim_exe: there,
        claude_version: ClaudeVersion::parse("2.1.316"),
        data_dir: "/there".into(),
        ..HarnessConfig::default()
    };
    adapt(&mut config);
    config
}

fn agent() -> AgentId {
    AgentId::from_parts(1, 1)
}

fn start() -> StartAgent {
    StartAgent {
        agent: agent(),
        route: Route::CLAUDE,
        label: "fixer".to_owned(),
        folder: String::new(),
        model: None,
        task: "fix the test".to_owned(),
    }
}

fn init() -> WorkerEvent {
    WorkerEvent::Init {
        session_id: "s".to_owned(),
        model: "a-model".to_owned(),
        tools: vec![],
        mcp_servers: vec![],
        plugins: vec![],
        capabilities: vec![],
    }
}

/// The session of every agent whose ids [`Halves`] makes.
fn session() -> WorkerSessionId {
    WorkerSessionId::from_parts(5_000, u128::from_be_bytes([1; 16]))
}

/// What its [`init`] is to its home.
fn started() -> AgentEvent {
    let folder = ["", "there", "run", &session().to_string(), "cwd"].join(MAIN_SEPARATOR_STR);
    AgentEvent::Started { model: Some(words("a-model")), folder: Some(words(&folder)) }
}

fn words(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

fn ended(reason: AgentEnd) -> AgentEvent {
    AgentEvent::Ended { reason }
}

#[tokio::test(start_paused = true)]
async fn an_agent_gets_its_task_and_then_each_message_and_ends_when_it_is_stopped() {
    let mut node = Node::new().await;
    node.start(start());
    let (session, spec) = node.started().await;
    let job = spec.trace.job.unwrap();
    assert_eq!(session, self::session());
    assert_eq!(job, JobId::from_parts(5_000, u128::from_be_bytes([2; 16])));
    let mut policy = session_spec(Worker {
        session,
        folder: &WorkFolder::Session(session),
        kind: JobKind::Coding,
        route: Route::CLAUDE,
        model: "mid",
        trace: spec.trace,
    });
    for tools in [&mut policy.builtin_tools, &mut policy.allowed_tools] {
        tools.extend(TOOLS.iter().map(|tool| (*tool).to_owned()));
    }
    // It is told first how to write lines that nobody has to be asked about.
    policy.append_system_prompt = format!("{FOR_AGENTS}\n\n{}", policy.append_system_prompt);
    assert_eq!(spec, policy, "no other session than a worker of the core gets, but for that");

    node.does(session, WorkerEvent::Ready { pid: 1 });
    let WorkerCmd::Bind(JobBinding { job: bound, task, .. }) = node.command(session).await else {
        panic!("its task comes first");
    };
    assert_eq!((bound, task.as_str()), (job, "fix the test"));
    node.does(session, init());
    let summary = words("Fixed.");
    let done = WorkerEvent::TurnDone { cost: Cost::default(), is_error: false, summary };
    node.does(session, done);
    let fixed = AgentEvent::TurnEnded { failed: false, summary: words("Fixed.") };
    assert_eq!(node.did(2).await, [started(), fixed]);

    let input = AgentInputId::from_parts(1, 1);
    let more = TellAgent { agent: agent(), input, text: "and now?".to_owned() };
    node.ask(name::TELL, to_value(more));
    assert_eq!(node.command(session).await, WorkerCmd::Prompt { text: "and now?".to_owned() });
    node.ask(name::STOP, to_value(OneAgent { agent: agent() }));
    assert_eq!(node.command(session).await, WorkerCmd::Cancel);
    node.does(session, WorkerEvent::Exited { code: None });
    assert_eq!(node.did(4).await.pop(), Some(ended(AgentEnd::Stopped)));
    let hook = Input::Hook(session, HookRequest::SubagentStop);
    node.parts.sends(hook).expect_err("its line is gone with it");
}

#[tokio::test(start_paused = true)]
async fn a_busy_session_holds_up_no_word_of_its_home() {
    let (mut node, session) = Node::working().await;
    for _ in 0..8 {
        node.does(session, WorkerEvent::Text { delta: words("and so on") });
    }
    node.ask(name::STOP, to_value(OneAgent { agent: agent() }));
    assert_eq!(node.command(session).await, WorkerCmd::Cancel);
    assert_eq!(node.did(1).await, [started()], "what it still says comes after that");
}

#[tokio::test(start_paused = true)]
async fn a_question_goes_to_the_home_and_its_answer_to_the_session() {
    let (mut node, session) = Node::working().await;
    node.asks(session).await;
    let asked = node.did(2).await.pop().unwrap();
    let AgentEvent::Asked { parts } = asked else { panic!("{asked:?}") };
    let choices = vec![words("Red"), words("Blue")];
    assert_eq!(parts, [QuestionPart { text: words("Which one?"), choices }]);
    let answers = vec!["Blue".to_owned()];
    // Its task is the first entry, and that it started the second.
    node.ask(name::ANSWER, to_value(AnswerAgent { agent: agent(), question: 3, answers }));
    let reply = node.reply().await;
    assert_eq!((reply.content, reply.is_error), (vec![Content::Text(words("Blue"))], false));
}

#[tokio::test(start_paused = true)]
async fn a_question_nobody_answers_is_closed_once_its_time_is_over() {
    let (mut node, session) = Node::working().await;
    node.asks(session).await;
    node.did(2).await;
    sleep(LONGEST_WAIT.saturating_sub(Duration::from_secs(1))).await;
    assert_eq!(node.did(2).await.len(), 2, "it still waits");
    sleep(Duration::from_secs(2)).await;
    assert!(node.reply().await.is_error, "the session goes on");
    let settled = AgentEvent::Settled { question: 3, answered: false };
    assert_eq!(node.did(3).await.pop(), Some(settled));
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_does_not_end_in_time_is_dropped_and_its_session_cancelled() {
    let (mut node, session) = Node::working().await;
    node.ask(name::STOP, to_value(OneAgent { agent: agent() }));
    assert_eq!(node.command(session).await, WorkerCmd::Cancel);
    sleep(STOP_DEADLINE).await;
    assert_eq!(node.did(2).await.pop(), Some(ended(AgentEnd::Stopped)));
    assert_eq!(node.command(session).await, WorkerCmd::Cancel, "the one its line kept a place for");
}

#[tokio::test(start_paused = true)]
async fn no_agent_outlives_the_components_it_works_through() {
    let (node, _) = Node::working().await;
    node.parts.shutdown.trigger();
    assert_eq!(node.did(2).await.pop(), Some(ended(AgentEnd::NodeClosed)));
    let late = AgentId::from_parts(1, 2);
    node.start(StartAgent { agent: late, ..start() });
    let did = node.entries(late, 1).await;
    assert_eq!(did, [ended(AgentEnd::NodeClosed)], "nor does one start any more");
}

/// What the home reads of an agent that does not start, once nothing was asked of the harness.
async fn refused(mut node: Node, start: StartAgent) -> String {
    node.start(start);
    let did = node.did(2).await;
    let [AgentEvent::TurnEnded { failed: true, summary }, last] = did.as_slice() else {
        panic!("{did:?}");
    };
    assert_eq!(*last, ended(AgentEnd::NotStarted));
    let given = timeout(Duration::from_secs(60), node.parts.harness.recv()).await;
    assert!(given.is_err(), "nothing is started for it: {given:?}");
    summary.get().clone()
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_cannot_start_says_why() {
    let elsewhere = StartAgent { folder: "/home/me/project".to_owned(), ..start() };
    let why = refused(Node::new().await, elsewhere).await;
    assert!(why.contains("a new folder of its own"), "{why}");
    let unknown = StartAgent { model: Some("best".to_owned()), ..start() };
    let why = refused(Node::new().await, unknown).await;
    assert_eq!(
        why,
        "The agent's computer knows no model \"best\". Name one of fast, haiku, mid, opus, \
         sonnet, strong, or a full id."
    );
    let why = refused(Node::with(Arc::new(NoRandom)).await, start()).await;
    assert!(why.contains("random generator"), "{why}");
}

#[tokio::test(start_paused = true)]
async fn a_model_is_asked_for_by_eileens_name_the_vendors_or_a_full_id() {
    for (asked, given) in [
        (None, "mid"),
        (Some("strong"), "strong"),
        (Some("opus"), "opus"),
        (Some("claude-haiku-5-5"), "claude-haiku-5-5"),
    ] {
        let mut node = Node::new().await;
        node.start(StartAgent { model: asked.map(str::to_owned), ..start() });
        assert_eq!(node.started().await.1.model, given, "{asked:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_node_offers_claude_once_both_of_its_programs_are_there() {
    let parts = Bench::new().await;
    // What a node with `config` offers, and which parts the log says are not there.
    let offers = |config: &HarnessConfig| {
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let lines = parts.lines.clone();
        let (config, eileens) = (config.clone(), Path::new("/"));
        let starter =
            || Starter::new(lines, config, eileens, "mid", clock, Arc::new(Halves)).offers();
        let (offers, log) = capture(starter);
        let unset = log.events_named(HARNESS_UNSET).into_iter();
        let unset = unset.map(|line| line.fields["part"].as_str().unwrap().to_owned());
        (offers, unset.collect::<Vec<_>>())
    };
    let offer = |version: Option<&str>| {
        vec![RouteOffer { route: Route::CLAUDE, version: version.map(words) }]
    };
    let none = |unset: &[&str]| (vec![], unset.iter().map(|part| (*part).to_owned()).collect());
    assert_eq!(offers(&config()), (offer(Some("2.1.316")), vec![]));
    let unversioned = HarnessConfig { claude_version: None, ..config() };
    assert_eq!(offers(&unversioned), (offer(None), vec![]));
    let gone = config().claude_exe.with_file_name("no-such-program");
    let no_claude = HarnessConfig { claude_exe: gone.clone(), ..config() };
    assert_eq!(offers(&no_claude), none(&["claude"]));
    assert_eq!(offers(&HarnessConfig { shim_exe: gone.clone(), ..no_claude }), {
        none(&["claude", "shim"])
    });
    assert_eq!(offers(&HarnessConfig { shim_exe: gone, ..config() }), none(&["shim"]));
    let unnamed = HarnessConfig { shim_exe: "".into(), ..config() };
    assert_eq!(offers(&unnamed), none(&[]), "whoever looked for it has said so");
}

#[test]
fn a_nodes_harness_has_no_brain_and_knows_a_model_by_both_names() {
    let mut config = HarnessConfig {
        brain: Some(crate::wiring::harness::brain(&RoutingConfig::default())),
        models: [("best", "opus"), ("opus", "an-older-one")]
            .map(|(name, model)| (name.to_owned(), model.to_owned()))
            .into(),
        ..HarnessConfig::default()
    };
    adapt(&mut config);
    assert_eq!(config.brain, None);
    let models: Vec<_> = config.models.iter().map(|(n, m)| (n.as_str(), m.as_str())).collect();
    // A name of the person's own keeps its meaning.
    let older = ("an-older-one", "an-older-one");
    assert_eq!(models, [older, ("best", "opus"), ("opus", "an-older-one")]);
}

/// What a node's servers are made of with this `door` at the pipe `a-pipe`, and what takes the calls
/// that come by it.
fn fitted(door: Option<Door>) -> (ServerParts, Option<Sender<OwnersCall>>) {
    let mut brings = ServerParts {
        probe: Arc::new(NoProbe),
        origins: Arc::new(NoOrigins),
        tools: vec![],
        owner_pipe: OWNER_PIPE.to_owned(),
        session_file: None,
    };
    let calls = fit(&mut brings, "a-pipe".to_owned(), door).unwrap();
    assert_eq!(brings.owner_pipe, "a-pipe", "also without a door, for what the name is for");
    (brings, calls)
}

#[test]
fn only_a_door_lets_the_persons_own_sessions_in() {
    let names = |brings: &ServerParts| {
        brings.tools.iter().map(|tool| tool.name.as_str().to_owned()).collect::<Vec<_>>()
    };
    let (shut, calls) = fitted(None);
    assert!(calls.is_none(), "so the hub refuses a call of theirs at once");
    assert_eq!(names(&shut), [ASK_USER, APPROVE], "none of their tools is served");
    assert_eq!(shut.session_file, None, "nobody is told of it");

    let theirs = Tool {
        name: "mesh_list",
        description: "Lists agents.",
        ops: vec![Op::new("", TierRule::Fixed(Tier::Observe), ObservesRule::None)],
        timeout_ms: 1_000,
        budget: 100,
        rung: Rung::AppApi,
    };
    let tools = specs(&ConnectorId::new(CONNECTOR).unwrap(), vec![theirs]).unwrap();
    let (calls, mut taken) = channel::bounded("test.calls", NonZeroUsize::MIN);
    let session_file = Some(PathBuf::from("a-file"));
    let (open, calls) = fitted(Some(Door { session_file, tools, calls }));
    assert_eq!(names(&open), [ASK_USER, APPROVE, "mesh_list"]);
    assert_eq!(open.session_file, Some("a-file".into()));
    let asks = (call_id(), call(shim(ShimRole::Session)));
    calls.unwrap().try_send(asks.clone()).unwrap();
    assert_eq!(taken.try_recv(), Ok(asks));
}

#[test]
fn on_windows_alone_a_node_and_eileen_run_have_one_name_for_the_owners_pipe() {
    let [one, other] = [1, 2].map(|run| owner_pipe(SessionId::from_parts(1, run)));
    assert_eq!(one == OWNER_PIPE, cfg!(windows));
    assert_eq!(one == other, cfg!(windows), "each run of a node has its own elsewhere");
    assert!(one.len() <= 64, "a longer name may not fit a socket's address on macOS");
}

#[test]
fn an_agent_gets_one_tool_whose_answer_everything_waits_for_and_has_room_for() {
    let [ask_user, approve] = tools().unwrap().try_into().unwrap();
    assert_eq!([ask_user.name.as_str(), approve.name.as_str()], [ASK_USER, APPROVE]);
    let served = toolset_members(Toolset::Worker);
    assert!(served.contains(&ASK_USER) && served.contains(&APPROVE), "a worker is served both");
    let asked_for = format!("mcp__eileen__{APPROVE}");
    assert_eq!(APPROVE_TOOL, asked_for, "every session's CLI is told to ask with this one");
    assert_eq!(Duration::from_millis(ask_user.timeout_ms.into()), LONGEST_WAIT);
    assert_eq!(Duration::from_secs(config().hook_hold_s.into()), LONGEST_WAIT);
    for letter in ["a", "é", "語", "😀"] {
        let answer = letter.repeat(MAX_ANSWER_BYTES / letter.len());
        assert!(ask_user.budget.holds(&[Content::Text(Untrusted::new(answer))]), "{letter}");
    }
}

#[test]
fn a_permission_has_as_much_time_as_the_person_and_room_for_the_whole_call() {
    let [_, approve] = tools().unwrap().try_into().unwrap();
    let persons = Duration::from_mins(ApprovalsConfig::default().deadline_min.into());
    assert_eq!(Duration::from_millis(approve.timeout_ms.into()), persons);
    for letter in ["a", "é", "語", "😀", "\"", "\u{1}"] {
        // A request is measured as JSON, whose quotes are no part of the letter.
        let long = json!(letter).to_string().len() - 2;
        let input = json!({ "command": letter.repeat(MAX_WANT_BYTES / long) });
        let reply = json!({ "behavior": "allow", "updatedInput": input }).to_string();
        assert!(approve.budget.holds(&[Content::Text(Untrusted::new(reply))]), "{letter:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_has_each_tool_of_a_coding_job_once_and_the_rule_knows_them_all() {
    let mut node = Node::new().await;
    node.start(start());
    let (_, spec) = node.started().await;
    let job = ["Bash", "Edit", "Glob", "Grep", "PowerShell", "Read", "WebFetch", "WebSearch"];
    let job = job.into_iter().filter(|tool| cfg!(windows) || *tool != "PowerShell");
    let job: Vec<_> = job.chain(["Write"]).collect();
    for tools in [&spec.builtin_tools, &spec.allowed_tools] {
        let names = tools.iter().map(String::as_str);
        let mut builtin: Vec<_> = names.filter(|tool| !tool.starts_with("mcp__")).collect();
        builtin.sort_unstable();
        assert_eq!(builtin, job, "each once");
    }
    let variables = BTreeMap::new();
    let here = tiers::Here {
        home: "",
        folder: "",
        variables: &variables,
        data: &[],
        work: &[],
        program: &[],
        reads_as_judged: true,
    };
    for tool in &spec.builtin_tools {
        let verdict = claude_tool_tier(&tiers::Call {
            kind: JobKind::Coding,
            tool,
            input: &json!({}),
            paths: &[],
            repositories: &[],
            free: &[],
            taint: &Taint::default(),
            here: &here,
        });
        let refused = verdict.reasons.iter().any(|reason| reason.why == Why::NotItsTool);
        assert!(!refused, "{tool}: {verdict:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn only_an_old_cli_on_windows_may_read_a_shell_line_itself() {
    let parts = Bench::new().await;
    let version = |text| Some(ClaudeVersion::parse(text).unwrap());
    let versions = [
        (None, true),
        (version("1.9.999"), true),
        (version("2.0.400"), true),
        (version("2.1.332"), true),
        (version("2.1.333"), false),
        (version("2.2.0"), false),
        (version("3.0.0"), false),
    ];
    for (version, may) in versions {
        assert_eq!(reads_lines(true, version), may, "{version:?}");
        assert!(!reads_lines(false, version), "{version:?} on another system");
        let config = HarnessConfig { claude_version: version, ..config() };
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let lines = parts.lines.clone();
        let mut starter =
            Starter::new(lines, config, Path::new("/"), "mid", clock, Arc::new(Halves));
        assert_eq!(starter.reads_lines, may && cfg!(windows), "{version:?}");
        starter.reads_lines = may;
        let place = starter.begin(start()).unwrap().place;
        assert_eq!(place.reads_as_judged, !may, "the rule hears of it");
    }
}

/// The rule reads all of it to see what a line would wipe or reach.
#[tokio::test(start_paused = true)]
async fn an_agent_knows_its_home_its_environment_and_what_is_eileens() {
    let parts = Bench::new().await;
    let home = if cfg!(windows) { "UserProfile" } else { "HOME" };
    let vars = [(home, "/home/u"), ("mine", "/home/u/x"), ("OTHER_TOKEN", "secret")];
    let vars = vars.map(|(name, value)| (name.to_owned(), value.to_owned())).to_vec();
    let host = HostEnv { vars, names_ignore_case: cfg!(windows), ..HostEnv::default() };
    let config = HarnessConfig { host, data_dir: "/data/mesh".into(), ..config() };
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    let eileens = Path::new("/link/to/data");
    let starter = Starter::new(parts.lines, config, eileens, "mid", clock, Arc::new(Halves));
    let place = starter.begin(start()).unwrap().place;
    assert_eq!(place.home, "/home/u");
    assert_eq!(place.variables[if cfg!(windows) { "MINE" } else { "mine" }], "/home/u/x");
    assert!(!place.variables.values().any(|value| value == "secret"), "no secret is kept here");
    // As the person's variable names it, and as the harness has it.
    assert_eq!(place.data, ["/data", "/link/to/data"]);
    assert_eq!(place.work, std::slice::from_ref(&place.folder), "nothing else of a run is open");
    for program in ["eileen", "eileen-shim", "eileen-speech"] {
        let own = std::env::current_exe().unwrap().with_file_name(format!("{program}{EXE_SUFFIX}"));
        let own = own.to_string_lossy();
        let is_there = place.program.iter().filter(|one| **one == own).count();
        assert_eq!(is_there, 1, "{program} is there once, though two of them name its folder");
    }
    assert_eq!(format!("{place:?}"), "Place { .. }");
}

/// A looked-up path has its links followed, and a line may name the link.
#[cfg(unix)]
#[test]
fn what_is_eileens_is_known_by_its_links_and_by_where_they_lead() {
    let made = std::env::temp_dir().join(format!("eileen-starter-links-{}", std::process::id()));
    std::fs::create_dir_all(&made).unwrap();
    let root = made.canonicalize().unwrap();
    let (real, link) = (root.join("real"), root.join("link"));
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let text = |path: &Path| path.to_str().unwrap().to_owned();
    assert_eq!(known_as([Some(&link)]), [text(&link), text(&real)]);
    assert_eq!(known_as([Some(&real), Some(Path::new("")), None]), [text(&real)]);
    let programs = programs([Some(&link.join("eileen")), None]);
    for folder in [&link, &real] {
        for name in PROGRAMS.iter().chain(&LIBRARIES) {
            assert!(programs.contains(&text(&folder.join(name))), "{name} in {programs:?}");
        }
    }
    std::fs::remove_dir_all(&made).unwrap();
}

#[test]
fn the_persons_own_model_for_coding_counts_only_on_its_route() {
    let given = |route, name: Option<&str>| {
        let coding = KindRouting { route, model: name.map(str::to_owned), depth: None };
        let kinds = [(JobKind::Coding, coding)].into();
        model(&RoutingConfig { kinds, ..RoutingConfig::default() }).to_owned()
    };
    assert_eq!(model(&RoutingConfig::default()), "mid");
    assert_eq!(given(None, None), "mid");
    assert_eq!(given(None, Some("strong")), "strong");
    assert_eq!(given(Some(Route::CLAUDE), Some("strong")), "strong");
    assert_eq!(given(Some(Route::CODEX), Some("strong")), "mid", "it is a model of Codex's");
}
