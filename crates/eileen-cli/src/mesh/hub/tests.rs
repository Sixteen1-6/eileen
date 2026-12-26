use std::pin::pin;
use std::task::{Context, Wake, Waker};

use eileen_contracts::core_io::{Content, TimerId, ToolResult};
use eileen_contracts::harness::{HookRequest, WorkerEvent};
use eileen_contracts::ids::{JobId, ToolName, Untrusted};
use eileen_contracts::jobs::CallOrigin;
use eileen_stdx::thread::spawn_named;
use eileen_trace::test_support::capture;
use serde_json::Value;
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep};

use super::*;

type Ending = Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>>;
/// What a component is given to hear and to say.
type Given = (Box<dyn InputSink>, Box<dyn EffectSource>);

/// A component that does what a test says.
struct Part {
    name: &'static str,
    accepts: &'static [EffectFamily],
    does: Box<dyn FnOnce(ComponentCtx) -> Ending + Send>,
}

impl Component for Part {
    fn name(&self) -> &'static str {
        self.name
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        self.accepts
    }

    fn start(self: Box<Self>, ctx: ComponentCtx) -> Ending {
        (self.does)(ctx)
    }
}

pub(in crate::mesh) fn part<E>(
    name: &'static str,
    accepts: &'static [EffectFamily],
    does: impl FnOnce(ComponentCtx) -> E + Send + 'static,
) -> Box<dyn Component>
where
    E: Future<Output = Result<(), ComponentError>> + Send + 'static,
{
    Box::new(Part { name, accepts, does: Box::new(|ctx| Box::pin(does(ctx))) })
}

/// A component that does nothing until it is told to end.
pub(in crate::mesh) fn quiet(
    name: &'static str,
    accepts: &'static [EffectFamily],
) -> Box<dyn Component> {
    part(name, accepts, |ctx| async move {
        ctx.shutdown.wait().await;
        Ok(())
    })
}

/// A component that hands its inputs and its effects to the test, and ends when it is told to.
fn held(
    name: &'static str,
    accepts: &'static [EffectFamily],
) -> (Box<dyn Component>, oneshot::Receiver<Given>) {
    let (give, given) = oneshot::channel();
    let component = part(name, accepts, |ctx| async move {
        assert_eq!((ctx.data_dir.as_path(), ctx.session), (folder(), run_id()));
        give.send((ctx.inputs, ctx.effects)).ok().unwrap();
        ctx.shutdown.wait().await;
        Ok(())
    });
    (component, given)
}

/// Says when it is dropped.
struct Alive(Option<oneshot::Sender<()>>);

impl Drop for Alive {
    fn drop(&mut self) {
        self.0.take().unwrap().send(()).unwrap();
    }
}

/// A component that never ends by itself, and what hears that it is gone.
fn stuck(
    name: &'static str,
    accepts: &'static [EffectFamily],
) -> (Box<dyn Component>, oneshot::Receiver<()>) {
    let (alive, gone) = oneshot::channel();
    let alive = Alive(Some(alive));
    let component = part(name, accepts, |_| async move {
        let _alive = alive;
        std::future::pending().await
    });
    (component, gone)
}

const HARNESS: &[EffectFamily] = &[EffectFamily::Brain, EffectFamily::Worker];
const SERVERS: &[EffectFamily] = &[EffectFamily::Hook, EffectFamily::ToolReply];
/// How many calls of the person's own sessions wait in these tests.
const CALLS: NonZeroUsize = NonZeroUsize::new(2).unwrap();

/// A hub that runs, and what its two components were given.
pub(in crate::mesh) struct Bench {
    pub(in crate::mesh) lines: Lines,
    /// Both components send to the same place.
    inputs: Box<dyn InputSink>,
    pub(in crate::mesh) harness: Box<dyn EffectSource>,
    pub(in crate::mesh) servers: Box<dyn EffectSource>,
    calls: Receiver<OwnersCall>,
    pub(in crate::mesh) shutdown: Shutdown,
    run: JoinHandle<Result<(), HubError>>,
}

impl Bench {
    pub(in crate::mesh) async fn new() -> Self {
        let (harness, harness_given) = held("harness", HARNESS);
        let (servers, servers_given) = held("servers", SERVERS);
        let (sender, calls) = channel::bounded("test.calls", CALLS);
        let hub = Hub::new(vec![harness, servers], Some(sender)).unwrap();
        let lines = hub.lines();
        let shutdown = Shutdown::new();
        let run = run(hub, &shutdown);
        let (inputs, harness) = soon(harness_given).await.unwrap();
        let (_, servers) = soon(servers_given).await.unwrap();
        Self { lines, inputs, harness, servers, calls, shutdown, run }
    }

    async fn open(&self, number: u128) -> Line {
        soon(self.lines.open(session(number), ctx(number))).await.unwrap()
    }

    /// Sends an input as a component does.
    pub(in crate::mesh) fn sends(&self, body: Input) -> Result<(), Backpressure> {
        self.inputs.send(input(Some(call_id()), body))
    }
}

/// An input as a component sends it. The answer to a call comes under `call`.
fn input(call: Option<CallId>, body: Input) -> Envelope<Input> {
    let ctx = TraceCtx { call, ..TraceCtx::default() };
    Envelope { seq: 0, at: WallTime(0), mono: MonoTime(0), ctx, body }
}

fn run(hub: Hub, shutdown: &Shutdown) -> JoinHandle<Result<(), HubError>> {
    let shutdown = shutdown.clone();
    eileen_rt::task::spawn("test.hub", async move { hub.run(folder(), run_id(), shutdown).await })
}

/// Waits for what has to come without any time passing.
pub(in crate::mesh) async fn soon<T>(what: impl Future<Output = T>) -> T {
    timeout(Duration::from_millis(1), what).await.expect("this comes at once")
}

/// The next effect a component is given, and what it came with.
pub(in crate::mesh) async fn next(effects: &mut Box<dyn EffectSource>) -> (TraceCtx, Effect) {
    let envelope = soon(effects.recv()).await.unwrap();
    (envelope.ctx, envelope.body)
}

fn folder() -> &'static Path {
    Path::new("a-folder")
}

fn run_id() -> SessionId {
    SessionId::from_parts(1, 1)
}

fn session(number: u128) -> WorkerSessionId {
    WorkerSessionId::from_parts(1, number)
}

fn ctx(number: u128) -> TraceCtx {
    TraceCtx { job: Some(JobId::from_parts(1, number)), ..TraceCtx::default() }
}

pub(in crate::mesh) fn call_id() -> CallId {
    CallId::from_parts(1, 7)
}

const fn ready() -> WorkerEvent {
    WorkerEvent::Ready { pid: 1 }
}

fn did(number: u128) -> Input {
    Input::Worker(session(number), ready())
}

fn hook(number: u128) -> Input {
    Input::Hook(session(number), HookRequest::SubagentStop)
}

pub(in crate::mesh) const fn shim(role: ShimRole) -> Caller {
    Caller::Shim { connection: 3, role }
}

pub(in crate::mesh) fn call(caller: Caller) -> ToolCallRequest {
    ToolCallRequest {
        caller,
        origin: CallOrigin::Session,
        tool: ToolName::new("ask_user").unwrap(),
        args: Untrusted::new(Value::Null),
        paths: vec![],
        urls: vec![],
        traceparent: None,
        tool_use_id: None,
    }
}

fn command(number: u128, command: WorkerCmd) -> Effect {
    Effect::Worker(session(number), command)
}

fn reply() -> Effect {
    let result = ToolResult {
        content: vec![Content::Text(Untrusted::new("Yes".to_owned()))],
        is_error: false,
        verification: None,
        output: None,
        duration_ms: 1,
        rung: None,
    };
    Effect::ToolReply { caller: shim(ShimRole::Session), call: call_id(), result }
}

#[tokio::test(start_paused = true)]
async fn each_agent_hears_its_own_session() {
    let bench = Bench::new().await;
    let (mut one, mut two) = (bench.open(1).await, bench.open(2).await);
    let asks = call(shim(ShimRole::Worker(session(1))));
    bench.sends(did(1)).unwrap();
    bench.sends(hook(2)).unwrap();
    bench.sends(Input::ToolCall(asks.clone())).unwrap();
    assert_eq!(soon(one.next()).await, Some(Heard::Did(ready())));
    assert_eq!(soon(one.next()).await, Some(Heard::Call(call_id(), asks)));
    assert_eq!(soon(two.next()).await, Some(Heard::Hook(HookRequest::SubagentStop)));
    assert!(one.heard.is_empty() && two.heard.is_empty(), "nothing went to both");
}

#[tokio::test(start_paused = true)]
async fn an_effect_goes_to_the_component_that_takes_it_and_says_whose_it_is() {
    let mut bench = Bench::new().await;
    let line = bench.open(1).await;
    soon(line.send(command(1, WorkerCmd::Interrupt))).await;
    soon(line.send(reply())).await;
    assert_eq!(next(&mut bench.harness).await, (ctx(1), command(1, WorkerCmd::Interrupt)));
    assert_eq!(next(&mut bench.servers).await, (ctx(1), reply()));
}

#[tokio::test(start_paused = true)]
async fn a_dropped_line_cancels_its_session_last_and_needs_no_room_for_it() {
    let mut bench = Bench::new().await;
    let (line, other) = (bench.open(1).await, bench.open(2).await);
    // Two places are kept, one for each line's cancel.
    for _ in 2..MAX_EFFECTS {
        soon(line.send(command(1, WorkerCmd::Interrupt))).await;
    }
    let more = line.send(command(1, WorkerCmd::Interrupt));
    assert!(timeout(Duration::from_secs(60), more).await.is_err(), "no place is left for others");
    drop(line);
    for _ in 2..MAX_EFFECTS {
        assert_eq!(next(&mut bench.harness).await, (ctx(1), command(1, WorkerCmd::Interrupt)));
    }
    assert_eq!(next(&mut bench.harness).await, (ctx(1), command(1, WorkerCmd::Cancel)));
    drop(other);
    assert_eq!(next(&mut bench.harness).await, (ctx(2), command(2, WorkerCmd::Cancel)));
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_falls_behind_holds_up_only_its_own_session() {
    let bench = Bench::new().await;
    let (mut one, _two) = (bench.open(1).await, bench.open(2).await);
    for _ in 0..MAX_HEARD.get() {
        bench.sends(did(1)).unwrap();
    }
    let full = Err(Backpressure { capacity: MAX_HEARD.get() });
    assert_eq!(bench.sends(did(1)), full, "the harness offers it again later");
    assert_eq!(bench.sends(hook(1)), full, "a hook is answered by its server");
    bench.sends(did(2)).unwrap();
    soon(one.next()).await.unwrap();
    bench.sends(did(1)).unwrap();
}

#[tokio::test(start_paused = true)]
async fn what_nobody_can_take_is_refused_at_once() {
    let mut bench = Bench::new().await;
    let line = bench.open(1).await;
    assert_eq!(bench.sends(hook(9)), Err(NOBODY), "a hook of a session without an agent");
    for caller in [
        shim(ShimRole::Worker(session(9))),
        shim(ShimRole::Brain),
        shim(ShimRole::Librarian),
        shim(ShimRole::Dev),
        Caller::Internal,
    ] {
        assert_eq!(bench.sends(Input::ToolCall(call(caller.clone()))), Err(NOBODY), "{caller:?}");
    }
    let unnumbered = input(None, Input::ToolCall(call(shim(ShimRole::Worker(session(1))))));
    assert_eq!(bench.inputs.send(unnumbered), Err(NOBODY), "a call nobody could answer");
    // Neither of these waits for anything.
    assert_eq!(bench.sends(did(9)), Ok(()), "what a session without an agent still does");
    assert_eq!(bench.sends(Input::Timer(TimerId(1))), Ok(()));
    assert!(line.heard.is_empty(), "none of it went to an agent");
    assert!(bench.calls.try_recv().is_err(), "nor to the person's own sessions");
    drop(line);
    assert_eq!(bench.sends(hook(1)), Err(NOBODY), "nor is there anybody once its agent is gone");
}

#[tokio::test(start_paused = true)]
async fn the_persons_own_calls_go_to_who_made_the_hub() {
    let mut bench = Bench::new().await;
    let asks = call(shim(ShimRole::Session));
    for _ in 0..CALLS.get() {
        bench.sends(Input::ToolCall(asks.clone())).unwrap();
    }
    let full = Err(Backpressure { capacity: CALLS.get() });
    assert_eq!(bench.sends(Input::ToolCall(asks.clone())), full);
    assert_eq!(soon(bench.calls.recv()).await, Some((call_id(), asks)));
    soon(bench.lines.send(ctx(5), reply())).await;
    assert_eq!(next(&mut bench.servers).await, (ctx(5), reply()));
}

#[tokio::test(start_paused = true)]
async fn the_persons_own_calls_are_refused_at_once_where_nobody_takes_them() {
    let (component, given) = held("all", &SENT);
    let shutdown = Shutdown::new();
    let run = run(Hub::new(vec![component], None).unwrap(), &shutdown);
    let (inputs, _effects) = soon(given).await.unwrap();
    let asks = Input::ToolCall(call(shim(ShimRole::Session)));
    assert_eq!(inputs.send(input(Some(call_id()), asks)), Err(NOBODY));
    shutdown.trigger();
    assert_eq!(soon(run).await.unwrap(), Ok(()));
}

#[tokio::test(start_paused = true)]
async fn no_more_agents_have_a_line_than_the_harness_runs_sessions() {
    let bench = Bench::new().await;
    let mut lines = Vec::new();
    for number in 0..u128::try_from(MAX_LINES).unwrap() {
        lines.push(bench.open(number).await);
    }
    assert!(soon(bench.lines.open(session(99), ctx(99))).await.is_none(), "one too many");
    drop(lines.pop());
    bench.open(99).await;
}

#[tokio::test(start_paused = true)]
async fn a_shutdown_ends_the_components_and_closes_every_line() {
    let bench = Bench::new().await;
    let mut line = bench.open(1).await;
    bench.shutdown.trigger();
    assert_eq!(soon(bench.run).await.unwrap(), Ok(()));
    assert_eq!(soon(line.next()).await, None);
    assert!(soon(bench.lines.open(session(2), ctx(2))).await.is_none(), "none opens any more");
    // What is said now goes nowhere, and nobody waits for it.
    soon(line.send(command(1, WorkerCmd::Interrupt))).await;
}

/// Runs `test` on a paused clock, and gives how each component ended as the log says it.
fn logged<T>(test: impl Future<Output = T>) -> (T, Vec<(String, String)>) {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_time().start_paused(true).build().unwrap();
    let (out, log) = capture(|| runtime.block_on(test));
    let field = |value: &Value| value.as_str().unwrap().to_owned();
    let ended = log.events_named(names::COMPONENT_ENDED).into_iter();
    let ended =
        ended.map(|line| (field(&line.fields["component"]), field(&line.fields["outcome"])));
    (out, ended.collect())
}

/// Runs a hub in which one component ends as `ends` does, and gives what the run says.
async fn broken(ends: impl FnOnce() -> Result<(), ComponentError> + Send + 'static) -> HubError {
    let (now, told) = oneshot::channel();
    let broken = part("broken", HARNESS, |_| async move {
        told.await.unwrap();
        ends()
    });
    let hub = Hub::new(vec![quiet("servers", SERVERS), broken], None).unwrap();
    let (lines, shutdown) = (hub.lines(), Shutdown::new());
    let mut line = soon(lines.open(session(1), ctx(1))).await.unwrap();
    let mut run = run(hub, &shutdown);
    let runs = timeout(Duration::from_secs(60), &mut run).await;
    assert!(runs.is_err() && !shutdown.is_triggered(), "nothing has ended yet");
    now.send(()).unwrap();
    let ended = soon(run).await.unwrap().unwrap_err();
    assert!(shutdown.is_triggered(), "whoever made the hub hears of it");
    assert_eq!(soon(line.next()).await, None);
    ended
}

fn an_error(component: &'static str) -> ComponentError {
    ComponentError { component, message: "it broke".to_owned() }
}

#[test]
fn a_component_that_ends_by_itself_ends_the_run_with_its_name_and_the_log_says_how() {
    let says = |outcome: &str| {
        (HubError::Ended("broken"), vec![("broken".to_owned(), outcome.to_owned())])
    };
    assert_eq!(logged(broken(|| Err(an_error("broken")))), says("error"));
    assert_eq!(logged(broken(|| Ok(()))), says("returned"));
    assert_eq!(logged(broken(|| panic!("it broke"))), says("panicked"));
}

/// When it is first woken, it ends a component, says that it was woken, and then holds up whoever
/// woke it until the run is over.
struct HoldsUp(Mutex<Option<HeldUp>>);

struct HeldUp {
    ends: oneshot::Sender<()>,
    woken: oneshot::Sender<()>,
    over: oneshot::Receiver<()>,
}

impl Wake for HoldsUp {
    fn wake(self: Arc<Self>) {
        let first = self.0.lock().unwrap().take();
        if let Some(HeldUp { ends, woken, over }) = first {
            _ = ends.send(());
            woken.send(()).unwrap();
            _ = over.blocking_recv();
        }
    }
}

/// A shutdown wakes those who wait for it one after the other, and here it gets no further than the
/// first of them. So a component ends that heard of it, while the run did not hear of it yet.
#[test]
fn a_component_that_is_told_to_end_before_the_run_hears_of_it_did_not_end_by_itself() {
    let once = |end: Result<(), ComponentError>| {
        logged(async {
            let shutdown = Shutdown::new();
            let (ends, told) = oneshot::channel();
            let harness = part("harness", &SENT, |ctx| async move {
                tokio::select! {
                    _ = told => {}
                    () = ctx.shutdown.wait() => {}
                }
                end
            });
            let ((woken, holds), (ended, over)) = (oneshot::channel(), oneshot::channel());
            let held_up = HoldsUp(Mutex::new(Some(HeldUp { ends, woken, over })));
            let waker = Waker::from(Arc::new(held_up));
            let mut others: Vec<_> = (0..64).map(|_| shutdown.wait()).collect();
            for other in &mut others {
                assert!(other.as_mut().poll(&mut Context::from_waker(&waker)).is_pending());
            }
            let hub = Hub::new(vec![harness], None).unwrap();
            let mut run =
                pin!(hub.run_and_stop(folder().to_path_buf(), run_id(), shutdown.clone()));
            assert!(poll_fn(|cx| Poll::Ready(run.as_mut().poll(cx))).await.is_pending());
            let triggers = shutdown.clone();
            let triggers = spawn_named("test.triggers", move || triggers.trigger()).unwrap();
            // The run triggers it too in the end, and must not be the one that is held up.
            holds.await.unwrap();
            let says = run.await;
            _ = ended.send(());
            triggers.join().unwrap();
            says
        })
    };
    // Who is woken first is up to chance: in one of eight times it is the run.
    for _ in 0..16 {
        assert_eq!(once(Ok(())), (Ok(()), vec![]));
        let fault = vec![("harness".to_owned(), "error".to_owned())];
        assert_eq!(once(Err(an_error("harness"))), (Ok(()), fault));
    }
}

/// The hub's own task ends without a result only when this file has a fault. Here a component does
/// it, by a panic where only its future is guarded.
#[tokio::test(start_paused = true)]
async fn a_hub_whose_own_task_fails_says_so_and_ends_the_components_in_order() {
    let (tidied, tidy) = oneshot::channel();
    let orderly = part("servers", SERVERS, |ctx| async move {
        ctx.shutdown.wait().await;
        tidied.send(()).unwrap();
        Ok(())
    });
    let faulty =
        Part { name: "faulty", accepts: HARNESS, does: Box::new(|_| panic!("a fault on purpose")) };
    let hub = Hub::new(vec![orderly, Box::new(faulty)], None).unwrap();
    let mut line = soon(hub.lines().open(session(1), ctx(1))).await.unwrap();
    let shutdown = Shutdown::new();
    let ended = soon(hub.run(folder(), run_id(), shutdown.clone())).await;
    assert_eq!(ended, Err(HubError::Ended("hub")));
    assert!(shutdown.is_triggered(), "the node's other parts end too");
    assert_eq!(soon(line.next()).await, None);
    soon(tidy).await.unwrap();
}

#[test]
fn a_component_that_does_not_end_is_aborted_and_no_agent_waits_for_it() {
    let ((), log) = logged(async {
        let (stuck, mut gone) = stuck("stuck", HARNESS);
        let servers = part("servers", SERVERS, |ctx| async move {
            ctx.shutdown.wait().await;
            Err(an_error("servers"))
        });
        let hub = Hub::new(vec![stuck, servers, quiet("other", &[])], None).unwrap();
        let mut line = soon(hub.lines().open(session(1), ctx(1))).await.unwrap();
        let shutdown = Shutdown::new();
        let start = Instant::now();
        let told = async {
            shutdown.trigger();
            assert_eq!(soon(line.next()).await, None);
        };
        // Without the task of its own, whose end always comes a moment later.
        let run = hub.run_and_stop(folder().to_path_buf(), run_id(), shutdown.clone());
        assert_eq!(tokio::join!(run, told), (Ok(()), ()));
        gone.try_recv().expect("it is gone when the run is over");
        let took = start.elapsed();
        assert!(took >= STOP_WITHIN && took < STOP_WITHIN + GONE_WITHIN, "{took:?}");
    });
    let said = [("servers", "error"), ("stuck", "aborted")];
    assert_eq!(log, said.map(|(name, outcome)| (name.to_owned(), outcome.to_owned())));
}

#[test]
fn a_run_that_is_dropped_ends_as_one_that_is_told_to() {
    let ((), log) = logged(async {
        let (stuck, gone) = stuck("stuck", HARNESS);
        let (tidied, tidy) = oneshot::channel();
        let servers = part("servers", SERVERS, |ctx| async move {
            ctx.shutdown.wait().await;
            sleep(STOP_WITHIN / 2).await;
            tidied.send(()).unwrap();
            Ok(())
        });
        let hub = Hub::new(vec![stuck, servers], None).unwrap();
        let mut line = soon(hub.lines().open(session(1), ctx(1))).await.unwrap();
        let shutdown = Shutdown::new();
        let run = hub.run(folder(), run_id(), shutdown.clone());
        assert!(timeout(Duration::from_secs(60), run).await.is_err(), "it ran until now");
        let dropped = Instant::now();
        assert!(shutdown.is_triggered(), "whoever made the hub hears of it");
        assert_eq!(soon(line.next()).await, None);
        let both = async { tokio::join!(tidy, gone) };
        let (tidy, gone) = timeout(Duration::from_secs(60), both).await.expect("nothing runs on");
        tidy.expect("a component has its time to end in order");
        gone.unwrap();
        let took = dropped.elapsed();
        assert!(took >= STOP_WITHIN && took < STOP_WITHIN + GONE_WITHIN, "{took:?}");
    });
    assert_eq!(log, [("stuck".to_owned(), "aborted".to_owned())]);
}

#[test]
fn every_effect_of_an_agent_has_one_component_that_takes_it() {
    let hub = |accepts: &[&'static [EffectFamily]]| {
        Hub::new(accepts.iter().map(|accepts| quiet("a", accepts)).collect(), None).map(drop)
    };
    let (worker, hook, reply) = (EffectFamily::Worker, EffectFamily::Hook, EffectFamily::ToolReply);
    assert_eq!(hub(&[HARNESS, SERVERS]), Ok(()));
    assert_eq!(hub(&[HARNESS, SERVERS, &[EffectFamily::Worker]]), Err(HubError::Twice(worker)));
    assert_eq!(hub(&[SERVERS]), Err(HubError::Unserved(worker)));
    assert_eq!(hub(&[HARNESS, &[EffectFamily::ToolReply]]), Err(HubError::Unserved(hook)));
    assert_eq!(hub(&[HARNESS, &[EffectFamily::Hook]]), Err(HubError::Unserved(reply)));
}
