//! The bridge played by hand: the test is both the claude CLI and the dispatcher, and moves the
//! time itself.

use std::num::NonZeroUsize;
use std::time::Duration;

use eileen_contracts::core_io::{Content, Rung};
use eileen_contracts::ids::{ConnectorId, MonoTime, ToolName, Untrusted};
use eileen_contracts::jobs::{Tier, Toolset};
use eileen_contracts::tools::{
    CallLine, ObservesRule, OpSpec, ResultBudget, ResultLine, ShimLine, TierRule, ToolSpec,
    Welcome, input_schemas, toolset_members,
};
use serde_json::{Value, json};

use super::{Bridge, LATE, LOST, Limits, NOT_MADE, NOT_RUNNING, Out};
use crate::handshake::USER_SESSION;

const LIMITS: Limits = Limits {
    list_within: Duration::from_secs(10),
    call_within: Duration::from_secs(5),
    grace: Duration::from_secs(20),
    sent: NonZeroUsize::new(2).unwrap(),
    held: 3,
};

const fn at(seconds: u64) -> MonoTime {
    MonoTime(seconds * 1_000_000_000)
}

fn tool(name: &str, read_only: bool) -> ToolSpec {
    ToolSpec {
        name: ToolName::new(name).unwrap(),
        connector: ConnectorId::new("eileen").unwrap(),
        toolset: Toolset::Brain,
        description: format!("{name}, for a test"),
        ops: vec![OpSpec {
            op: String::new(),
            tier: TierRule::Fixed(Tier::Observe),
            read_only,
            idempotent: false,
            artifact_only: false,
            needs_foreground: false,
            preview_before: false,
            inverse: None,
            output_schema: None,
            observes: ObservesRule::None,
        }],
        selector: None,
        timeout_ms: 1_000,
        budget: ResultBudget::MAX,
        input_schema: json!({"type": "object"}),
        schema_hash: String::new(),
        rung: Rung::AppApi,
    }
}

fn welcome(names: &[&str]) -> Welcome {
    Welcome { tools: names.iter().map(|name| tool(name, true)).collect() }
}

/// A bridge and everything it has written since the test last looked.
struct Rig {
    bridge: Bridge,
    out: Vec<Out>,
}

impl Rig {
    const fn new() -> Self {
        Self { bridge: Bridge::new(LIMITS), out: Vec::new() }
    }

    /// One whose pipe is up, with `names` as its tools.
    fn up(names: &[&str]) -> Self {
        let mut rig = Self::new();
        rig.bridge.welcomed(at(0), welcome(names), &mut rig.out);
        assert!(rig.out.is_empty(), "a welcome alone says nothing to the client");
        rig
    }

    fn client(&mut self, now: MonoTime, message: &Value) {
        self.bridge.client(now, &message.to_string(), &mut self.out);
    }

    fn list(&mut self, now: MonoTime, id: u64) {
        self.client(now, &json!({"jsonrpc": "2.0", "id": id, "method": "tools/list"}));
    }

    fn call(&mut self, now: MonoTime, id: &str, tool: &str) {
        self.client(
            now,
            &json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": tool, "arguments": {"of": id}}}),
        );
    }

    fn answer(&mut self, number: u64, text: &str) {
        let content = vec![Content::Text(Untrusted::new(text.to_owned()))];
        let result = ResultLine { id: number, content, is_error: false };
        self.bridge.answered(at(0), result, &mut self.out);
    }

    /// The lines for the client since the last look, when there are no others.
    fn client_got(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.out)
            .into_iter()
            .map(|out| match out {
                Out::Client(line) => {
                    assert!(!line.contains('\n'), "one line: {line}");
                    serde_json::from_str(&line).unwrap()
                }
                Out::Dispatcher(line) => panic!("not for the client: {line:?}"),
            })
            .collect()
    }

    /// The calls for the dispatcher since the last look, when there are no other lines.
    fn dispatcher_got(&mut self) -> Vec<CallLine> {
        std::mem::take(&mut self.out)
            .into_iter()
            .map(|out| match out {
                Out::Dispatcher(ShimLine::Call(call)) => call,
                other @ (Out::Client(_) | Out::Dispatcher(_)) => panic!("not a call: {other:?}"),
            })
            .collect()
    }
}

/// The names `tools/list` answered request `id` with.
fn listed(replies: &[Value], id: u64) -> Vec<&str> {
    let [reply] = replies else { panic!("not one reply: {replies:?}") };
    assert_eq!(reply["id"], id);
    let tools = reply["result"]["tools"].as_array().unwrap();
    tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect()
}

/// The error result of call `id` that says `why`.
fn refused(id: &str, why: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id,
        "result": {"content": [{"type": "text", "text": why}], "isError": true}})
}

#[test]
fn the_handshake_needs_no_pipe() {
    let mut rig = Rig::new();
    rig.client(at(0), &json!({"jsonrpc": "2.0", "id": 0, "method": "server/discover"}));
    rig.client(at(0), &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"}));
    rig.client(at(0), &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    rig.client(at(0), &json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}));
    let replies = rig.client_got();
    assert_eq!(replies.len(), 3, "{replies:?}");
    assert_eq!(replies[0]["error"]["code"], -32_601);
    assert_eq!(replies[1]["result"]["capabilities"]["tools"]["listChanged"], true);
    assert_eq!(replies[2], json!({"jsonrpc": "2.0", "id": 2, "result": {}}));
    assert_eq!(rig.bridge.deadline(), None, "nothing is held");
}

#[test]
fn only_a_session_the_user_started_is_told_when_to_look_for_the_tools() {
    let start = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"});
    let mut rig = Rig::new();
    rig.client(at(0), &start);
    assert_eq!(rig.client_got()[0]["result"].get("instructions"), None, "Eileen's prompt does");

    rig.bridge = Bridge::new(LIMITS).instructed(USER_SESSION);
    rig.client(at(0), &start);
    assert_eq!(rig.client_got()[0]["result"]["instructions"], USER_SESSION);
    assert!(USER_SESSION.len() < 512, "short enough to be in every session");
    // All that Codex shows its model until it looks for the tools.
    let first = USER_SESSION.lines().next().unwrap();
    assert!(first.chars().count() <= 250 && first.contains("mesh_list"), "{first}");
    let second = USER_SESSION.lines().nth(1).unwrap();
    assert!(second.contains("eileen mesh serve"), "what to do when there are none: {second}");
}

#[test]
fn a_tool_is_shown_with_its_schema_and_whether_it_only_reads() {
    let mut rig = Rig::new();
    let tools = vec![tool("jobs_status", true), tool("jobs_dispatch", false)];
    rig.bridge.welcomed(at(0), Welcome { tools }, &mut rig.out);
    rig.list(at(0), 1);
    let shown = |name: &str, read_only: bool| {
        json!({"name": name, "description": format!("{name}, for a test"),
            "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": read_only}})
    };
    let tools = json!([shown("jobs_status", true), shown("jobs_dispatch", false)]);
    assert_eq!(rig.client_got(), [json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": tools}})]);
}

/// The entries a `tools/list` gives for `tools`, as the client reads them.
fn served(tools: Vec<ToolSpec>) -> Vec<Value> {
    let mut rig = Rig::new();
    rig.bridge.welcomed(at(0), Welcome { tools }, &mut rig.out);
    rig.list(at(0), 1);
    let [reply] = <[Value; 1]>::try_from(rig.client_got()).unwrap();
    reply["result"]["tools"].as_array().unwrap().clone()
}

#[test]
fn a_tool_is_served_without_what_only_eileen_reads() {
    let mut spec = tool("apps_open_path", false);
    spec.input_schema = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "AppsOpenPath",
        "description": "`apps_open_path`: what the contract's reader is told. Tier 1.",
        "type": "object",
        "properties": {
            "path": {"description": "The file.", "type": "string", "x-eileen-path": true},
            "title": {"$ref": "#/$defs/Words", "x-eileen-match": true},
        },
        "required": ["path"],
        "$defs": {
            "Words": {"description": "Some words.", "type": "string", "x-eileen-text": "personal",
                "default": {"x-eileen-kept": "a value, not a schema"}},
        },
    });
    let [entry] = <[Value; 1]>::try_from(served(vec![spec])).unwrap();
    assert_eq!(
        entry["inputSchema"],
        json!({
            "type": "object",
            "properties": {
                "path": {"description": "The file.", "type": "string"},
                "title": {"$ref": "#/$defs/Words"},
            },
            "required": ["path"],
            "$defs": {
                "Words": {"description": "Some words.", "type": "string",
                    "default": {"x-eileen-kept": "a value, not a schema"}},
            },
        }),
    );
    assert_eq!(entry["description"], "apps_open_path, for a test", "the tool's own words stay");
}

/// The most bytes of compact JSON a toolset's `tools/list` entries may take (section 2.6), set a
/// little above what they take now so that growth is a decision. The connectors write the tools'
/// descriptions, up to 600 characters each, in crates this one cannot depend on, so the entries
/// here have none and a served list is that much longer.
const SERVED_CEILINGS: [(Toolset, usize); 9] = [
    // FIXME(#257): the target is about 15 KB; its desktop descriptions are shortened once WP5's
    // tool-specs work lands.
    (Toolset::Brain, 17_400),
    // FIXME(#257): the target is about 15 KB; its desktop descriptions are shortened once WP5's
    // tool-specs work lands.
    (Toolset::Act, 20_000),
    (Toolset::Worker, 4_300),
    // FIXME(#257): the target is about 15 KB; the desktop descriptions are shortened once WP5's
    // tool-specs work lands.
    (Toolset::Desktop, 26_200),
    // FIXME(#257): the target is about 15 KB; the apps descriptions are shortened with the
    // desktop ones, once WP5's tool-specs work lands.
    (Toolset::Apps, 21_100),
    (Toolset::Learn, 11_700),
    (Toolset::Session, 1_600),
    (Toolset::Mesh, 5_400),
    (Toolset::Dev, 2_600),
];

#[test]
fn each_toolset_is_served_within_its_ceiling() {
    let inputs = input_schemas();
    let mut over = Vec::new();
    for (toolset, ceiling) in SERVED_CEILINGS {
        let specs = toolset_members(toolset).iter().map(|name| {
            let mut spec = tool(name, false);
            spec.description = String::new();
            spec.input_schema = inputs[name].schema.clone();
            spec
        });
        let bytes = serde_json::to_string(&served(specs.collect())).unwrap().len();
        if bytes > ceiling {
            over.push(format!("{toolset:?}: {bytes} bytes, ceiling {ceiling}"));
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}

#[test]
fn a_list_waits_for_the_welcome() {
    let mut rig = Rig::new();
    rig.list(at(1), 1);
    assert!(rig.out.is_empty(), "held");
    assert_eq!(rig.bridge.deadline(), Some(at(11)));
    rig.bridge.expire(at(10), &mut rig.out);
    assert!(rig.out.is_empty(), "still held");
    rig.bridge.welcomed(at(10), welcome(&["jobs_status"]), &mut rig.out);
    assert_eq!(listed(&rig.client_got(), 1), ["jobs_status"]);
    assert_eq!(rig.bridge.deadline(), None);
}

#[test]
fn a_list_given_up_on_is_empty_and_put_right_by_the_welcome() {
    let mut rig = Rig::new();
    rig.list(at(0), 1);
    rig.bridge.expire(at(10), &mut rig.out);
    assert_eq!(listed(&rig.client_got(), 1), Vec::<&str>::new());
    rig.bridge.welcomed(at(10), welcome(&["jobs_status"]), &mut rig.out);
    let changed = json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"});
    assert_eq!(rig.client_got(), [changed]);
    rig.list(at(11), 2);
    assert_eq!(listed(&rig.client_got(), 2), ["jobs_status"]);
}

#[test]
fn a_new_pipe_says_the_list_changed_only_when_it_did() {
    let mut rig = Rig::up(&["jobs_status"]);
    rig.list(at(0), 1);
    let _given = rig.client_got();
    for (names, told) in
        [(&["jobs_status"][..], false), (&["jobs_status", "hud_show"], true), (&[], true)]
    {
        rig.bridge.lost(&mut rig.out);
        rig.list(at(1), 2);
        assert_eq!(rig.client_got().len(), 1, "the list known is given while the pipe is down");
        rig.bridge.welcomed(at(1), welcome(names), &mut rig.out);
        assert_eq!(!rig.client_got().is_empty(), told, "{names:?}");
        rig.list(at(2), 3);
        assert_eq!(listed(&rig.client_got(), 3), names);
    }
}

/// A session the user starts while Eileen is off is not held up, and is told in plain words.
#[test]
fn with_no_eileen_running_a_list_waits_for_nothing_and_a_call_is_told_so() {
    let mut rig = Rig::new();
    rig.list(at(0), 1);
    rig.call(at(0), "a", "jobs_status");
    assert!(rig.out.is_empty(), "held until the shim knows");
    rig.bridge.absent(at(1), &mut rig.out);
    assert_eq!(listed(&rig.client_got(), 1), Vec::<&str>::new(), "the list that waited");
    rig.list(at(1), 2);
    assert_eq!(listed(&rig.client_got(), 2), Vec::<&str>::new(), "and the next one");
    assert_eq!(rig.bridge.deadline(), Some(at(5)), "the call waits: Eileen may be starting");
    rig.bridge.expire(at(5), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("a", NOT_RUNNING)]);

    rig.bridge.welcomed(at(6), welcome(&["jobs_status"]), &mut rig.out);
    let changed = json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"});
    assert_eq!(rig.client_got(), [changed], "and the tools come once Eileen does");
}

#[test]
fn a_later_word_on_the_pipe_takes_back_that_no_eileen_is_running() {
    let mut rig = Rig::new();
    rig.bridge.absent(at(0), &mut rig.out);
    rig.bridge.lost(&mut rig.out);
    rig.list(at(0), 1);
    rig.call(at(0), "a", "jobs_status");
    assert!(rig.out.is_empty(), "something is there, so both wait again");
    rig.bridge.expire(at(5), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("a", NOT_MADE)]);

    let mut rig = Rig::new();
    rig.bridge.absent(at(0), &mut rig.out);
    rig.bridge.welcomed(at(0), welcome(&["jobs_status"]), &mut rig.out);
    for id in ["a", "b", "c"] {
        rig.call(at(0), id, "jobs_status");
    }
    assert_eq!(rig.dispatcher_got().len(), 2, "sent, as on any pipe");
    rig.bridge.expire(at(5), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("c", NOT_MADE)], "Eileen is running, and busy");
}

#[test]
fn an_eileen_that_ends_answers_its_calls_and_the_next_one_gets_those_held() {
    let mut rig = Rig::up(&["jobs_status"]);
    rig.call(at(0), "a", "jobs_status");
    let _sent = rig.dispatcher_got();
    rig.bridge.absent(at(0), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("a", LOST)], "it may have run");
    rig.call(at(1), "b", "jobs_status");
    rig.bridge.absent(at(2), &mut rig.out);
    assert!(rig.out.is_empty(), "held through the tries that find nobody");
    rig.bridge.welcomed(at(3), welcome(&["jobs_status"]), &mut rig.out);
    let calls = rig.dispatcher_got();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].args, Untrusted::new(json!({"of": "b"})));
}

#[test]
fn a_call_goes_out_under_a_number_and_comes_back_under_its_id() {
    let mut rig = Rig::up(&["jobs_status"]);
    rig.call(at(0), "a", "jobs_status");
    rig.call(at(0), "b", "jobs_status");
    let calls = rig.dispatcher_got();
    assert_eq!(calls.iter().map(|call| call.id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(calls[0].args, Untrusted::new(json!({"of": "a"})));
    rig.answer(2, "two");
    rig.answer(1, "one");
    rig.answer(1, "again");
    let reply = |id: &str, text: &str| {
        json!({"jsonrpc": "2.0", "id": id,
            "result": {"content": [{"type": "text", "text": text}], "isError": false}})
    };
    assert_eq!(rig.client_got(), [reply("b", "two"), reply("a", "one")], "each once");
}

#[test]
fn an_image_and_a_failure_reach_the_client_as_mcp_has_them() {
    let mut rig = Rig::up(&["desktop_look"]);
    rig.call(at(0), "a", "desktop_look");
    let _call = rig.dispatcher_got();
    let image = Content::Image { mime: "image/jpeg".to_owned(), base64: "AAAA".to_owned() };
    let result = ResultLine { id: 1, content: vec![image], is_error: true };
    rig.bridge.answered(at(0), result, &mut rig.out);
    let image = json!({"type": "image", "data": "AAAA", "mimeType": "image/jpeg"});
    assert_eq!(rig.client_got()[0]["result"], json!({"content": [image], "isError": true}));
}

#[test]
fn a_call_passes_on_its_traceparent_its_id_and_empty_arguments() {
    let mut rig = Rig::up(&["jobs_status"]);
    rig.client(
        at(0),
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "jobs_status", "_meta": {"traceparent": "00-a-b-01", "progressToken": 3,
                "claudecode/toolUseId": "toolu_01A"}}}),
    );
    let [call] = &rig.dispatcher_got()[..] else { panic!("not one call") };
    assert_eq!(call.meta.traceparent.as_deref(), Some("00-a-b-01"));
    assert_eq!(call.meta.tool_use_id.as_deref(), Some("toolu_01A"), "the CLI's own id for it");
    assert_eq!(call.args, Untrusted::new(json!({})));
}

/// The id that goes along with a call whose request has `meta`.
fn passed_on(meta: &Value) -> Option<String> {
    let mut rig = Rig::up(&["jobs_status"]);
    rig.client(
        at(0),
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "jobs_status", "_meta": meta}}),
    );
    let [call] = &rig.dispatcher_got()[..] else { panic!("not one call") };
    call.meta.tool_use_id.clone()
}

#[test]
fn a_call_that_a_codex_s_model_makes_passes_on_its_id_and_its_hook_s_has_none() {
    let model = json!({"callId": "call_1", "threadId": "t", "progressToken": 3});
    assert_eq!(passed_on(&model).as_deref(), Some("call_1"));
    assert_eq!(passed_on(&json!({"threadId": "t", "progressToken": 3})), None);
}

#[test]
fn an_overlong_tool_use_id_is_cut_and_never_dropped() {
    let long = |name: &str, bytes: usize| passed_on(&json!({name: "t".repeat(bytes)}));
    for name in ["claudecode/toolUseId", "callId"] {
        assert_eq!(long(name, 128), Some("t".repeat(128)), "{name}");
        assert_eq!(long(name, 129), Some("t".repeat(128)), "{name}");
    }
    let split = passed_on(&json!({"callId": format!("{}\u{e9}", "t".repeat(127))}));
    assert_eq!(split, Some("t".repeat(127)), "between two characters");
}

#[test]
fn the_guard_is_in_no_list_and_a_call_of_it_passes() {
    let mut rig = Rig::up(&["report", "guard"]);
    rig.list(at(0), 1);
    assert_eq!(listed(&rig.client_got(), 1), ["report"]);
    rig.call(at(0), "hook", "guard");
    let [call] = &rig.dispatcher_got()[..] else { panic!("not one call") };
    assert_eq!(call.tool.as_str(), "guard");
}

#[test]
fn a_call_that_names_no_possible_tool_is_an_error() {
    let mut rig = Rig::up(&["jobs_status"]);
    for params in [json!(null), json!({}), json!({"name": 3}), json!({"name": "No Such Tool"})] {
        rig.client(
            at(0),
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params}),
        );
        assert_eq!(rig.client_got()[0]["error"]["code"], -32_602, "{params}");
    }
}

#[test]
fn calls_wait_for_the_pipe_in_order_then_give_up() {
    let mut rig = Rig::new();
    rig.call(at(0), "a", "jobs_status");
    rig.call(at(1), "b", "jobs_status");
    rig.list(at(1), 3);
    assert!(rig.out.is_empty(), "held");
    rig.call(at(2), "d", "jobs_status");
    assert_eq!(rig.client_got(), [refused("d", NOT_MADE)], "no room for a fourth");
    assert_eq!(rig.bridge.deadline(), Some(at(5)));
    rig.bridge.expire(at(5), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("a", NOT_MADE)], "only the first has waited enough");

    rig.bridge.welcomed(at(5), welcome(&["jobs_status"]), &mut rig.out);
    let Out::Dispatcher(ShimLine::Call(call)) = rig.out.remove(0) else { panic!("not b's call") };
    assert_eq!(call.args, Untrusted::new(json!({"of": "b"})));
    assert_eq!(listed(&rig.client_got(), 3), ["jobs_status"]);
}

#[test]
fn a_lost_pipe_answers_what_was_sent_and_never_sends_it_again() {
    let mut rig = Rig::up(&["jobs_dispatch"]);
    rig.call(at(0), "a", "jobs_dispatch");
    rig.call(at(0), "b", "jobs_dispatch");
    let _calls = rig.dispatcher_got();
    rig.answer(1, "done");
    let _answer = rig.client_got();
    rig.bridge.lost(&mut rig.out);
    assert_eq!(rig.client_got(), [refused("b", LOST)]);
    rig.bridge.lost(&mut rig.out);
    assert!(rig.out.is_empty(), "said once");

    rig.call(at(1), "c", "jobs_dispatch");
    rig.bridge.welcomed(at(1), welcome(&["jobs_dispatch"]), &mut rig.out);
    let calls = rig.dispatcher_got();
    assert_eq!(calls.len(), 1, "only the call made since");
    assert_eq!(calls[0].id, 3, "under a number no earlier pipe had");
    rig.answer(2, "late");
    assert!(rig.out.is_empty(), "an earlier pipe's answer is nobody's");
}

#[test]
fn a_call_held_past_its_time_is_not_sent_by_a_late_welcome() {
    let mut rig = Rig::new();
    rig.call(at(0), "a", "jobs_dispatch");
    rig.bridge.welcomed(at(5), welcome(&["jobs_dispatch"]), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("a", NOT_MADE)]);
}

#[test]
fn a_lost_pipe_takes_back_the_lines_not_yet_written() {
    let mut rig = Rig::up(&["jobs_dispatch"]);
    rig.call(at(0), "a", "jobs_dispatch");
    rig.bridge.lost(&mut rig.out);
    assert_eq!(rig.client_got(), [refused("a", LOST)], "and no line for the next pipe");
}

#[test]
fn calls_past_the_dispatcher_s_room_wait_for_an_answer() {
    let mut rig = Rig::up(&["jobs_status"]);
    let ids = |calls: &[CallLine]| calls.iter().map(|call| call.id).collect::<Vec<_>>();
    for id in ["a", "b", "c", "d"] {
        rig.call(at(0), id, "jobs_status");
    }
    assert_eq!(ids(&rig.dispatcher_got()), [1, 2], "two at once");
    rig.client(
        at(0),
        &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": "b"}}),
    );
    assert!(rig.out.is_empty(), "a cancelled call keeps its place, since it still runs");
    rig.answer(2, "done");
    let calls = rig.dispatcher_got();
    assert_eq!(calls[0].args, Untrusted::new(json!({"of": "c"})), "the first that waited");
    assert_eq!(ids(&calls), [3]);
    rig.bridge.expire(at(5), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("d", NOT_MADE)], "with a pipe too, not for ever");
}

#[test]
fn a_sent_call_has_its_tool_s_time_and_the_grace_then_is_given_up() {
    let mut rig = Rig::up(&["jobs_dispatch"]);
    rig.call(at(1), "a", "jobs_dispatch");
    rig.call(at(1), "b", "no_such_tool");
    let _calls = rig.dispatcher_got();
    assert_eq!(rig.bridge.deadline(), Some(at(21)), "a tool with no time of its own");
    rig.bridge.expire(at(21), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("b", LATE)]);
    assert_eq!(rig.bridge.deadline(), Some(at(22)), "the second the tool declares");
    rig.bridge.expire(at(22), &mut rig.out);
    assert_eq!(rig.client_got(), [refused("a", LATE)]);
    rig.answer(1, "done");
    assert!(rig.out.is_empty(), "said once");
    assert_eq!(rig.bridge.deadline(), None);
}

#[test]
fn a_cancelled_call_gets_no_answer() {
    let mut rig = Rig::up(&["jobs_status"]);
    let cancel = |id: &str| {
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": id, "reason": "the user stopped it"}})
    };
    rig.call(at(0), "a", "jobs_status");
    let _call = rig.dispatcher_got();
    rig.client(at(0), &cancel("a"));
    rig.answer(1, "done");
    assert!(rig.out.is_empty(), "already sent");

    rig.bridge.lost(&mut rig.out);
    rig.call(at(1), "b", "jobs_status");
    rig.client(at(1), &cancel("b"));
    assert_eq!(rig.bridge.deadline(), None);
    rig.bridge.welcomed(at(1), welcome(&["jobs_status"]), &mut rig.out);
    assert!(rig.out.is_empty(), "and never sent");
}

#[test]
fn the_debug_form_shows_no_arguments() {
    let mut rig = Rig::new();
    rig.call(at(0), "a-secret", "jobs_status");
    let shown = format!("{:?}", rig.bridge);
    assert!(!shown.contains("a-secret") && shown.contains("held: 1"), "{shown}");
}
