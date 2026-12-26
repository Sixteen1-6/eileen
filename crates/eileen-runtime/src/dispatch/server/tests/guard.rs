//! The guard: what the hook of a Codex asks before each call, over the pipe, with the real door.
//! The test answers for the core, at the door and as `approve`.

use std::time::Duration;

use eileen_contracts::core_io::{Content, Input, ShimRole, ToolCallRequest};
use eileen_contracts::harness::{
    HookDecision, HookReply, HookRequest, MAX_HOOK_WORDS, SessionToken,
};
use eileen_contracts::ids::{CallId, ToolName, Untrusted};
use eileen_contracts::jobs::Toolset;
use eileen_contracts::tools::worker::{ApproveReply, PendingAsk};
use eileen_contracts::tools::{
    CallLine, CallMeta, GUARD, ResultBudget, ResultLine, ShimLine, ToolSpec,
};
use eileen_mcp::bridge;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, timeout};

use super::super::guard::UNREADABLE;
use super::super::{BUSY, IDLE, Limits, NOT_SERVED};
use super::{CATALOGUE, Options, PATIENCE, Rig, SETTLE, Shim, job, nz, refused, text, tool, ws};
use crate::dispatch::catalogue::{APPROVE_WITHIN, guard_tool};
use crate::loopback::hooks::pre_tool_use_reply;
use crate::paths::PathForm;
use crate::paths::place::Grounds;
use crate::sessions::{CALL_ID_BYTES, LET_THROUGH};

/// The folder that every session of these tests works in.
const FOLDER: &str = r"C:\job";

/// The catalogue of a run that starts Codex.
fn served() -> Vec<ToolSpec> {
    let approve = tool(("approve", Toolset::Worker));
    CATALOGUE.into_iter().map(tool).chain([approve]).chain(guard_tool().unwrap()).collect()
}

fn rig(options: Options) -> Rig {
    super::rig(Options { tools: served(), ..options })
}

/// What Codex's hook says of `command`, the model's call `call`, on a system with a POSIX shell.
fn command(call: &str, command: &str) -> Value {
    json!({
        "tool_name": "Bash",
        "tool_input": { "command": command },
        "tool_use_id": call,
        "cwd": FOLDER,
        "shell": "posix",
    })
}

/// `args` with `value` for its `field`.
fn with(mut args: Value, field: &str, value: impl Into<Value>) -> Value {
    args[field] = value.into();
    args
}

/// The hook's call `id` of `guard`.
fn asks(id: u64, args: Value) -> ShimLine {
    let tool = ToolName::new(GUARD).unwrap();
    ShimLine::Call(CallLine { id, tool, args: Untrusted::new(args), meta: CallMeta::default() })
}

/// The reply to call `id` that lets it run.
fn runs(id: u64) -> ResultLine {
    ResultLine { id, content: text("{}"), is_error: false }
}

/// The reply to call `id` that carries `decision`, in the shape Codex reads.
fn says(id: u64, decision: &HookDecision) -> ResultLine {
    let reply = String::from_utf8(pre_tool_use_reply(ws(1), decision)).unwrap();
    ResultLine { id, content: text(&reply), is_error: false }
}

/// The reply to call `id` that denies it with `reason`.
fn denied(id: u64, reason: &str) -> ResultLine {
    says(id, &HookDecision::Deny { reason: reason.to_owned() })
}

/// The reply to call `id` that lets it run and has `words` for the model.
fn runs_and_tells(id: u64, words: &str) -> ResultLine {
    says(id, &HookDecision::Tell { words: words.to_owned() })
}

/// The reason with which `line`, the reply to call `id`, denies it.
fn reason(id: u64, line: &ResultLine) -> String {
    let [Content::Text(text)] = &line.content[..] else { panic!("not one text: {line:?}") };
    let reply: Value = serde_json::from_str(text.get()).unwrap();
    let reason = reply["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap();
    assert_eq!(*line, denied(id, reason), "nothing else is said");
    reason.to_owned()
}

impl Rig {
    /// Session `n`, a worker in [`FOLDER`] with a job: the token of its shims.
    fn at_work(&self, n: u128) -> SessionToken {
        let (role, cwd) = (ShimRole::Worker(ws(n)), FOLDER.to_owned());
        let grounds = Grounds { form: PathForm::Windows, cwd, ..Grounds::default() };
        self.doing.set(ws(n), job(n));
        self.sessions.open(ws(n), role, grounds).unwrap().1.token
    }

    /// The same session's shim, admitted.
    async fn worker(&self, n: u128) -> Shim {
        self.shim(n, &self.at_work(n), ShimRole::Worker(ws(n))).await
    }

    /// The next call that the door asks the core about.
    async fn asked(&mut self) -> HookRequest {
        let input =
            timeout(PATIENCE, self.inputs.recv()).await.expect("nothing was asked").unwrap();
        let Input::Hook(session, request) = input.body else { panic!("{:?}", input.body) };
        assert_eq!(session, ws(1), "whose call it is");
        request
    }

    /// The core's `decision` on `asked`.
    fn decides(&self, asked: &HookRequest, decision: HookDecision) {
        let HookRequest::PreToolUse { request, .. } = asked else { panic!("{asked:?}") };
        self.door.answer(ws(1), HookReply::PreToolUse { request: *request, decision });
    }

    /// Has the core want a person's yes for the next call, and gives what it was asked about and
    /// the call of `approve` that follows.
    async fn wants_a_yes(&mut self) -> (HookRequest, CallId, ToolCallRequest) {
        self.wants_a_yes_with(None).await
    }

    /// The same, with words for the model.
    async fn wants_a_yes_with(
        &mut self,
        words: Option<&str>,
    ) -> (HookRequest, CallId, ToolCallRequest) {
        let asked = self.asked().await;
        let words = words.map(str::to_owned);
        self.decides(&asked, HookDecision::Ask { reason: "tier 2".to_owned(), words });
        let (call, request) = self.called().await;
        (asked, call, request)
    }

    /// Whether the harness may take `call` of session 1 as let through.
    fn let_through(&self, call: &str) -> bool {
        self.sessions.let_through(ws(1), call)
    }
}

/// The tool, the input and the id in which a call reached the core.
fn told(asked: &HookRequest) -> (&str, &Value, &str) {
    let HookRequest::PreToolUse { tool_name, tool_input, tool_use_id, .. } = asked else {
        panic!("{asked:?}")
    };
    (tool_name, tool_input.get(), tool_use_id)
}

#[tokio::test(start_paused = true)]
async fn a_call_that_the_core_lets_pass_runs_and_is_noted_once() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    shim.write(&asks(7, command("call_1", "ls"))).await;
    let asked = rig.asked().await;
    assert_eq!(told(&asked), ("Bash", &json!({ "command": "ls" }), "call_1"));
    assert!(!rig.let_through("call_1"), "nobody has decided yet");
    rig.decides(&asked, HookDecision::None);
    assert_eq!(shim.result().await, runs(7));
    assert!(rig.let_through("call_1"), "the harness hears that the guard was asked");
    assert!(!rig.let_through("call_1"), "an id counts for one call");
}

#[tokio::test(start_paused = true)]
async fn a_denial_reaches_the_model_in_the_core_s_words_and_is_not_noted() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    shim.write(&asks(7, command("call_1", "rm -r ."))).await;
    let asked = rig.asked().await;
    rig.decides(&asked, HookDecision::Deny { reason: "Not here.".to_owned() });
    assert_eq!(shim.result().await, denied(7, "Not here."));
    // Codex passes on no denial without a reason.
    shim.write(&asks(9, command("call_3", "ls"))).await;
    let asked = rig.asked().await;
    rig.decides(&asked, HookDecision::Deny { reason: " ".to_owned() });
    let why = reason(9, &shim.result().await);
    assert!(why.contains("not allowed"), "{why}");
    // Nobody decides the next one.
    shim.write(&asks(8, command("call_2", "ls"))).await;
    let _asked = rig.asked().await;
    let why = reason(8, &shim.result().await);
    assert!(why.contains("no decision in time"), "{why}");
    for call in ["call_1", "call_2", "call_3"] {
        assert!(!rig.let_through(call), "{call}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_reason_reaches_the_model_whole_or_becomes_an_error() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    // Two characters count as a token, and the reply has a few besides its reason.
    let most = 2 * usize::from(ResultBudget::MAX.tokens());
    for (id, characters) in [(1, most - 200), (2, most)] {
        shim.write(&asks(id, command("call_1", "ls"))).await;
        let asked = rig.asked().await;
        let reason = "x".repeat(characters);
        rig.decides(&asked, HookDecision::Deny { reason: reason.clone() });
        let reply = shim.result().await;
        assert_eq!(reply == denied(id, &reason), id == 1, "{characters}");
        assert_eq!(reply.is_error, id == 2, "Codex runs nothing on an error either");
        assert!(ResultBudget::MAX.holds(&reply.content), "{characters}");
    }
}

#[test]
fn the_shim_waits_longer_than_the_guard_may_take() {
    let [spec] = &guard_tool().unwrap()[..] else { panic!("not one tool") };
    let Limits { decide_within, approve_within, .. } = Limits::default();
    let shim = Duration::from_millis(spec.timeout_ms.into()) + bridge::Limits::default().grace;
    assert!(decide_within + approve_within < shim);
}

#[test]
fn a_session_s_record_holds_twice_as_many_calls_as_can_wait_at_once() {
    let Limits { calls, per_session, .. } = Limits::default();
    assert!(LET_THROUGH >= 2 * calls.get() * per_session);
}

#[tokio::test(start_paused = true)]
async fn a_call_that_needs_a_yes_is_asked_about_as_the_claude_cli_asks() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    // A float that a text loses unless it is written and read exactly.
    let input = json!({ "command": "cargo test", "yield_time_ms": 0.1 + 0.2 });
    shim.write(&asks(7, with(command("call_1", ""), "tool_input", input.clone()))).await;
    let (asked, call, request) = rig.wants_a_yes().await;
    assert_eq!(request.tool.as_str(), "approve");
    let args = json!({ "tool_name": "Bash", "input": input, "tool_use_id": "call_1" });
    assert_eq!(request.args, Untrusted::new(args), "what the door asked about");
    assert_eq!(request.origin, job(1));
    assert_eq!(request.tool_use_id.as_deref(), Some("call_1"));
    assert!(shim.is_quiet().await && !rig.let_through("call_1"), "the call waits for the yes");
    let yes = ApproveReply::allow(PendingAsk::from_guard_ask(&asked).unwrap());
    rig.reply_with(request.caller, call, vec![yes.content()]).await;
    assert_eq!(shim.result().await, runs(7));
    assert!(rig.let_through("call_1"));
}

#[tokio::test(start_paused = true)]
async fn the_model_hears_the_core_s_words_whatever_becomes_of_the_call() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    let words = "Eileen: the bypass mode has ended.";
    shim.write(&asks(1, command("call_1", "ls"))).await;
    let asked = rig.asked().await;
    rig.decides(&asked, HookDecision::Tell { words: words.to_owned() });
    assert_eq!(shim.result().await, runs_and_tells(1, words));
    assert!(rig.let_through("call_1"));

    // Too many words are left out, as they are for Claude.
    let long = "x".repeat(MAX_HOOK_WORDS + 1);
    let (yes, no) = (true, false);
    for (id, answer, words, expected) in [
        (2, yes, words, runs_and_tells(2, words)),
        (3, no, words, denied(3, &format!("Not today. {words}"))),
        (4, yes, &long, runs(4)),
        (5, no, &long, denied(5, "Not today.")),
    ] {
        shim.write(&asks(id, command("call_2", "ls"))).await;
        let (asked, call, request) = rig.wants_a_yes_with(Some(words)).await;
        let reply = if answer {
            ApproveReply::allow(PendingAsk::from_guard_ask(&asked).unwrap())
        } else {
            ApproveReply::deny("Not today.")
        };
        rig.reply_with(request.caller, call, vec![reply.content()]).await;
        assert_eq!(shim.result().await, expected, "{id}");
        assert_eq!(rig.let_through("call_2"), answer, "{id}");
    }

    // Nor are they lost when it is the server that says no after all.
    let long = "c".repeat(CALL_ID_BYTES + 1);
    shim.write(&asks(6, command(&long, "ls"))).await;
    let asked = rig.asked().await;
    rig.decides(&asked, HookDecision::Tell { words: words.to_owned() });
    let said = reason(6, &shim.result().await);
    assert!(said.contains("too long to keep") && said.ends_with(&format!(" {words}")), "{said}");
}

#[tokio::test(start_paused = true)]
async fn whatever_is_no_yes_to_that_very_input_is_a_no() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    let allow = |input: Value| json!({ "behavior": "allow", "updatedInput": input }).to_string();
    let yes = allow(json!({ "command": "ls" }));
    let ask = json!({ "behavior": "ask", "updatedInput": { "command": "ls" } }).to_string();
    let deny = ApproveReply::deny("The person said no: use the other branch.").text();
    let table = [
        ("a no", text(&deny), "The person said no: use the other branch."),
        ("a no without words", text(&ApproveReply::deny(" ").text()), "nobody said yes"),
        ("a yes to another command", text(&allow(json!({ "command": "ls -a" }))), "nobody said"),
        ("a yes to nothing", text(r#"{"behavior":"allow"}"#), "nobody said yes"),
        ("another word for that input", text(&ask), "nobody said yes"),
        ("text", text("yes"), "nobody said yes"),
        ("no text", text(""), "nobody said yes"),
        ("nothing", Vec::new(), "nobody said yes"),
        ("a yes and more", [text(&yes), text("")].concat(), "nobody said yes"),
    ];
    for (id, (what, content, why)) in (1..).zip(table) {
        shim.write(&asks(id, command("call_1", "ls"))).await;
        let (_asked, call, request) = rig.wants_a_yes().await;
        rig.reply_with(request.caller, call, content).await;
        let said = reason(id, &shim.result().await);
        assert!(said.contains(why), "{what}: {said}");
        assert!(!rig.let_through("call_1"), "{what}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_that_comes_too_late_or_as_an_error_lets_nothing_run() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    shim.write(&asks(1, command("call_1", "ls"))).await;
    let (asked, call, request) = rig.wants_a_yes().await;
    let yes = ApproveReply::allow(PendingAsk::from_guard_ask(&asked).unwrap()).content();
    rig.reply_as(request.caller, call, vec![yes.clone()], true).await;
    let why = reason(1, &shim.result().await);
    assert!(why.contains("nobody said yes"), "a tool that failed said nothing: {why}");

    shim.write(&asks(2, command("call_1", "ls"))).await;
    let (_asked, call, request) = rig.wants_a_yes().await;
    sleep(APPROVE_WITHIN.saturating_sub(2 * SETTLE)).await;
    assert!(shim.is_quiet().await, "it waits as long as a person may take");
    let why = reason(2, &shim.result().await);
    assert!(why.contains("nobody answered in time"), "{why}");
    rig.reply_with(request.caller, call, vec![yes]).await;
    assert!(shim.is_quiet().await && !rig.let_through("call_1"), "it has had its answer");
}

#[tokio::test(start_paused = true)]
async fn a_folder_that_is_not_the_session_s_own_is_judged_with_the_call() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    let elsewhere = r"C:\job\sub";
    let there = with(command("call_1", "ls"), "cwd", elsewhere);
    let patch = with(there.clone(), "tool_name", "apply_patch");
    // It says another folder itself, which is not where the call runs.
    let lies = with(there.clone(), "tool_input", json!({ "command": "ls", "workdir": FOLDER }));
    let server = with(there.clone(), "tool_name", "mcp__files__list");
    let judged = json!({ "command": "ls", "workdir": elsewhere });
    let table = [
        ("a command", there, "Bash", &judged),
        ("a patch", patch, "apply_patch", &judged),
        ("one that names a folder", lies, "Bash", &judged),
        ("a server's tool", server, "mcp__files__list", &json!({ "command": "ls" })),
    ];
    for (id, (what, args, tool, input)) in (1..).zip(table) {
        shim.write(&asks(id, args)).await;
        let (asked, call, request) = rig.wants_a_yes().await;
        assert_eq!(told(&asked), (tool, input, "call_1"), "{what}");
        assert_eq!(request.args.get()["input"], *input, "{what}: the person sees the same");
        // A yes for the command alone, as it would be in the session's own folder.
        let yes = json!({ "behavior": "allow", "updatedInput": { "command": "ls" } }).to_string();
        rig.reply(request.caller, call, &yes).await;
        let runs_here = shim.result().await == runs(id);
        assert_eq!(runs_here, *input == json!({ "command": "ls" }), "{what}");
    }
    let nowhere = with(with(command("call_1", ""), "tool_input", "ls"), "cwd", elsewhere);
    shim.write(&asks(9, nowhere)).await;
    let why = reason(9, &shim.result().await);
    assert!(why.contains("no place to say so"), "{why}");
}

#[tokio::test(start_paused = true)]
async fn a_command_s_paths_are_looked_up_in_the_session_s_own_folder_only() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    // Of a line in any other folder the door says nothing, and so the core asks.
    let table = [(FOLDER, vec![FOLDER, r"C:\job\a.txt"]), (r"C:\job\sub", Vec::new())];
    for (id, (folder, expected)) in (1..).zip(table) {
        shim.write(&asks(id, with(command("call_1", "cat a.txt"), "cwd", folder))).await;
        let HookRequest::PreToolUse { paths, .. } = rig.asked().await else { panic!() };
        let names: Vec<&str> = paths.iter().map(|fact| fact.canonical.get().as_str()).collect();
        assert_eq!(names, expected, "{folder}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_command_goes_by_the_shell_that_reads_it() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    let table =
        [("powershell", "Bash", "PowerShell"), ("powershell", "apply_patch", "apply_patch")];
    for (id, (shell, tool, judged)) in (1..).zip(table) {
        let args = with(with(command("call_1", "dir"), "shell", shell), "tool_name", tool);
        shim.write(&asks(id, args)).await;
        let (asked, _call, request) = rig.wants_a_yes().await;
        assert_eq!(told(&asked).0, judged);
        assert_eq!(request.args.get()["tool_name"], judged, "in the question too");
    }
    shim.write(&asks(9, with(command("call_1", "dir"), "shell", "nushell"))).await;
    let why = reason(9, &shim.result().await);
    assert!(why.contains("a shell that Eileen cannot read"), "{why}");
    assert!(rig.core_is_idle().await, "nobody was asked");
}

#[tokio::test(start_paused = true)]
async fn only_a_worker_s_hook_is_served_it() {
    let mut rig = rig(Options::default());
    let mut worker = rig.worker(1).await;
    let ShimLine::Call(mut by_model) = asks(1, command("call_1", "ls")) else { panic!() };
    by_model.meta.tool_use_id = Some("call_9".to_owned());
    worker.write(&ShimLine::Call(by_model)).await;
    assert_eq!(worker.result().await, refused(1, NOT_SERVED), "a model's own call");

    let mut brain = rig.brain(2).await;
    let token = rig.open(3, ShimRole::Librarian);
    rig.doing.set(ws(3), job(3));
    let mut librarian = rig.shim(3, &token, ShimRole::Librarian).await;
    let mut owner = rig.owner().await;
    for shim in [&mut brain, &mut librarian, &mut owner] {
        shim.write(&asks(1, command("call_1", "ls"))).await;
        assert_eq!(shim.result().await, refused(1, NOT_SERVED));
    }
    assert!(rig.core_is_idle().await, "none reached the door");
}

#[tokio::test(start_paused = true)]
async fn what_tells_too_little_of_a_call_is_an_error() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    let mut table = vec![json!(null), json!("ls"), with(command("call_1", "ls"), "cwd", 3)];
    for field in ["tool_name", "tool_input", "tool_use_id", "cwd", "shell"] {
        let mut args = command("call_1", "ls");
        args.as_object_mut().unwrap().remove(field);
        table.push(args);
    }
    table.extend(["tool_name", "tool_use_id"].map(|it| with(command("call_1", "ls"), it, "")));
    for (id, args) in (1..).zip(table) {
        let shown = args.to_string();
        shim.write(&asks(id, args)).await;
        assert_eq!(shim.result().await, refused(id, UNREADABLE), "{shown}");
    }
    assert!(rig.core_is_idle().await, "none reached the door");
}

#[tokio::test(start_paused = true)]
async fn a_call_whose_id_is_too_long_to_note_does_not_run() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    for (id, bytes) in [(1, CALL_ID_BYTES), (2, CALL_ID_BYTES + 1)] {
        let call = "c".repeat(bytes);
        shim.write(&asks(id, command(&call, "ls"))).await;
        let asked = rig.asked().await;
        rig.decides(&asked, HookDecision::None);
        let ran = shim.result().await == runs(id);
        assert_eq!((ran, rig.let_through(&call)), (id == 1, id == 1), "{bytes} bytes");
    }
}

#[tokio::test(start_paused = true)]
async fn calls_wait_side_by_side_and_hold_up_no_other_tool() {
    let mut rig =
        rig(Options { limits: Limits { calls: nz(3), ..Limits::default() }, ..Options::default() });
    let mut shim = rig.worker(1).await;
    shim.write(&asks(1, command("call_1", "cargo test"))).await;
    let (first, first_call, request) = rig.wants_a_yes().await;
    shim.write(&asks(2, command("call_2", "ls"))).await;
    let second = rig.asked().await;
    shim.call(3, "report").await;
    let (report, to) = rig.called().await;
    shim.write(&asks(4, command("call_4", "ls"))).await;
    assert_eq!(shim.result().await, refused(4, BUSY), "each of the three holds a place");
    rig.reply(to.caller, report, "taken").await;
    let taken = ResultLine { id: 3, content: text("taken"), is_error: false };
    assert_eq!(shim.result().await, taken, "another tool's call");
    rig.decides(&second, HookDecision::None);
    assert_eq!(shim.result().await, runs(2), "the second, while the first still waits");
    let yes = ApproveReply::allow(PendingAsk::from_guard_ask(&first).unwrap());
    rig.reply_with(request.caller, first_call, vec![yes.content()]).await;
    assert_eq!(shim.result().await, runs(1));
    // Each gave its place back.
    for id in 5..8 {
        shim.write(&asks(id, command(&id.to_string(), "ls"))).await;
    }
    for _ in 5..8 {
        // Their paths are looked up side by side too, so they come in any order.
        let asked = rig.asked().await;
        rig.decides(&asked, HookDecision::None);
        assert_eq!(shim.result().await, runs(told(&asked).2.parse().unwrap()));
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_that_cannot_be_asked_for_is_a_no() {
    let mut tools = served();
    tools.retain(|tool| tool.name.as_str() != "approve");
    let mut nobody = super::rig(Options { tools, ..Options::default() });
    let mut shim = nobody.worker(1).await;
    shim.write(&asks(1, command("call_1", "ls"))).await;
    let asked = nobody.asked().await;
    nobody.decides(&asked, HookDecision::Ask { reason: "tier 2".to_owned(), words: None });
    let why = reason(1, &shim.result().await);
    assert!(why.contains("there is nobody to ask here"), "{why}");

    let mut rig = rig(Options { inputs: 1, ..Options::default() });
    let mut shim = rig.worker(1).await;
    shim.write(&asks(1, command("call_1", "ls"))).await;
    let asked = rig.asked().await;
    shim.write(&asks(2, command("call_2", "ls"))).await;
    sleep(SETTLE).await;
    // The core's queue is full with the second call.
    rig.decides(&asked, HookDecision::Ask { reason: "tier 2".to_owned(), words: None });
    assert_eq!(shim.result().await, denied(1, BUSY));
    let asked = rig.asked().await;
    rig.doing.idle(ws(1));
    rig.decides(&asked, HookDecision::Ask { reason: "tier 2".to_owned(), words: None });
    assert_eq!(shim.result().await, denied(2, IDLE), "a session without a job");
    assert!(!rig.let_through("call_1") && !rig.let_through("call_2"));
}

#[tokio::test(start_paused = true)]
async fn a_session_that_closes_takes_its_waiting_calls_along() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    shim.write(&asks(1, command("call_1", "ls"))).await;
    let (asked, call, request) = rig.wants_a_yes().await;
    shim.write(&asks(2, command("call_2", "ls"))).await;
    let at_the_door = rig.asked().await;
    rig.sessions.close(ws(1));
    assert_eq!(shim.next().await, None, "its connection ends unanswered");
    let mut again = rig.worker(1).await;
    let yes = ApproveReply::allow(PendingAsk::from_guard_ask(&asked).unwrap());
    rig.reply_with(request.caller, call, vec![yes.content()]).await;
    rig.decides(&at_the_door, HookDecision::None);
    assert!(again.is_quiet().await, "the session that has its id now was not answered");
    assert!(!rig.let_through("call_1") && !rig.let_through("call_2"), "nor is it noted there");
}

/// A session's shim may start again while the dispatcher still holds the last one's connection.
#[tokio::test(start_paused = true)]
async fn each_connection_of_a_session_is_answered_and_its_record_is_one() {
    let mut rig = rig(Options::default());
    let (token, role) = (rig.at_work(1), ShimRole::Worker(ws(1)));
    let mut first = rig.shim(1, &token, role).await;
    first.write(&asks(1, command("call_1", "ls"))).await;
    let asked = rig.asked().await;
    rig.decides(&asked, HookDecision::None);
    assert_eq!(first.result().await, runs(1));
    first.write(&asks(2, command("call_2", "ls"))).await;
    let left_behind = rig.asked().await;

    let mut second = rig.shim(1, &token, role).await;
    second.write(&asks(1, command("call_3", "ls"))).await;
    let asked = rig.asked().await;
    rig.decides(&asked, HookDecision::None);
    assert_eq!(second.result().await, runs(1));
    drop(first);
    sleep(SETTLE).await;
    rig.decides(&left_behind, HookDecision::None);
    assert!(second.is_quiet().await, "what the first one asked ended with it");
    assert!(rig.let_through("call_1") && rig.let_through("call_3"), "one record for both");
    assert!(!rig.let_through("call_2"), "nobody heard that it may run");
}

#[tokio::test(start_paused = true)]
async fn a_door_that_closes_denies_who_waits_at_it() {
    let mut rig = rig(Options::default());
    let mut shim = rig.worker(1).await;
    shim.write(&asks(1, command("call_1", "ls"))).await;
    let _asked = rig.asked().await;
    let closed_at = Instant::now();
    rig.door.close();
    let why = reason(1, &shim.result().await);
    assert!(why.contains("Do not retry it"), "{why}");
    assert_eq!(Instant::now(), closed_at, "it does not wait for the door's deadline first");
    assert!(!rig.let_through("call_1"));
}
