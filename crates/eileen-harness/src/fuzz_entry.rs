//! The harness fuzz targets cover lines from `claude -p` (`stream_json_line` and
//! `control_message`), lines from `codex app-server` (`codex_line`), the inputs to CLI discovery
//! (`cli_locate`) and what git says of a repository (`git_answer`). The seed corpora under
//! `fuzz/corpus/<target>/` replay through these functions as ordinary tests
//! (`it::fuzz_corpus`). Each returns `Ok` for every input that keeps the invariants it guards and
//! `Err` naming the broken one; it never panics, because the harness runs in the core.

use std::borrow::Cow;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::harness::{BrainEvent, BrainSlot, FailedCall, ServiceProblem, WorkerEvent};
use eileen_contracts::ids::{TurnId, WallTime};
use eileen_trace::Redactor;
use serde_json::Value;

use crate::cli::doctor::MAX_STDOUT;
use crate::codex::wire::questions::{Decision, Question};
use crate::codex::wire::{self, Head, Id, events::Event, requests};
use crate::contract::{self, Shapes};
use crate::git;
use crate::locate::{self, ClaudeVersion, MAX_SMALL_FILE};
use crate::models;
use crate::stream::control::{self, INTERRUPT_CAPABILITY, MAX_REQUEST_ID_BYTES, Message, Requests};
use crate::stream::service::{News, Service};
use crate::stream::{
    self, ApiRetry, Block, BrainAt, CallFailed, Init, Line, MAX_KIND_BYTES, MAX_LINE_BYTES,
    MAX_LOAD_ERRORS, MAX_SKILL_NAME_BYTES, MAX_TOOL_INPUT_BYTES, NARRATION_PREFIX, PlanWindows,
    RetryCause,
};
use crate::worker::claude::{Status, eileen_status, reply_to};

/// The instance the brain mapping is given.
const INSTANCE: u32 = 7;
/// A literal registered with the redactor, as a session's hook token is: no tool input, skill
/// name, skill arguments, `can_use_tool` reason or `control_response` error may keep it. An input
/// is searched for it as JSON text, so it starts with a letter that no escape ends in: a form feed
/// is `\f` there, which with `uzz` after it reads like a secret that starts with `fuzz`.
const SECRET: &str = "hook-secret-7c1e";
/// The id of the readiness request whose replies the `control_message` entry reads, as the
/// worker driver numbers its first one.
const READY_ID: &str = "eileen_ready_1";
/// The marks of the token kinds a cut cannot make: a prefix and a run of token bytes, with no
/// rule on what ends it. A cut text that the redactor would mark again kept one of these.
const TOKEN_MARKS: [&str; 3] =
    ["[redacted:github_token]", "[redacted:api_key]", "[redacted:slack_token]"];

/// One line from `codex app-server`. It is an answer, an event, a question or malformed as the
/// names in it say, and a cut of it names the same or nothing. A refused request never has an
/// answer. The reply to a question goes to that question, answers only one that was read, and says
/// yes only to one that takes it.
pub fn codex_line(data: &[u8]) -> Result<(), &'static str> {
    let line = wire::parse(data);
    let line_len = u32::try_from(data.len()).unwrap_or(u32::MAX);
    if matches!(line, wire::Line::Malformed { line_len: len, .. } if len != line_len) {
        return Err("a malformed line names the wrong length");
    }
    if let Ok(value) = serde_json::from_slice::<Value>(data) {
        // Written again it has no name twice, which would make it malformed.
        let again = value.to_string();
        named_as(&value, &wire::parse(again.as_bytes()))?;
        if !matches!(line, wire::Line::Malformed { .. }) {
            named_as(&value, &line)?;
        }
        let result = value.get("result").is_some_and(|result| !result.is_null());
        let error = value.get("error").is_some_and(|error| !error.is_null());
        if codex_answers(again.as_bytes()).any(|answered| answered) && (error || !result) {
            return Err("a request took a refusal, or nothing, for its answer");
        }
        let (is_one_call, given) = (names_one_call(&value), codex_yes(&line)?);
        if given == Some(true) && !is_one_call {
            return Err("a yes to more than one call");
        }
        if codex_yes(&wire::parse(again.as_bytes()))?.is_some_and(|given| given != is_one_call) {
            return Err("a question about one call takes no yes, or another one does");
        }
    }
    let (whole, _) = Head::read(data);
    for cut in (0..9).map(|ninth| data.len() * ninth / 9).chain(data.len().checked_sub(1)) {
        let (head, _) = Head::read(data.get(..cut).unwrap_or_default());
        if (head.id.is_some() && head.id != whole.id)
            || (head.method.is_some() && head.method != whole.method)
            || (head.result && !whole.result)
            || (head.error && !whole.error)
        {
            return Err("a cut line names something else than the whole one");
        }
    }
    codex_yes(&line).map(|_| ())
}

/// Whether a question that was read took a yes; nothing for any other line. Its reply goes to it
/// alone, and is an answer only when it was read.
fn codex_yes(line: &wire::Line) -> Result<Option<bool>, &'static str> {
    let wire::Line::Question(id, question) = line else { return Ok(None) };
    let read = matches!(
        question,
        Question::Command(Some(_)) | Question::Patch(Some(_)) | Question::Server(Some(_))
    );
    let reply = question.reply(id, Decision::Accept);
    let Some(reply) = reply.strip_suffix('\n').filter(|reply| !reply.contains('\n')) else {
        return Err("a reply is not one line");
    };
    if wire::parse(reply.as_bytes()) != wire::Line::Answer(id.clone()) {
        return Err("a reply does not go to its question");
    }
    if wire::answer::<requests::InterruptTurn>(reply.as_bytes()).is_ok() != read {
        return Err("a question that was not read got an answer, or one that was got none");
    }
    let reply: Value = serde_json::from_str(reply).unwrap_or_default();
    let result = reply.get("result").and_then(Value::as_object);
    let yes = result.is_some_and(|said| said.values().any(|word| word == "accept"));
    if yes != question.takes_a_yes() {
        return Err("a question does not take the yes that it says it takes");
    }
    Ok(read.then_some(yes))
}

/// Whether the question in `value`, which could be read, is about one call and nothing beside it.
fn names_one_call(value: &Value) -> bool {
    let (Some(method), Some(params)) = (value.get("method"), value.get("params")) else {
        return false;
    };
    let is_there = |name| params.get(name).is_some_and(|value| !value.is_null());
    match method.as_str() {
        Some("item/commandExecution/requestApproval") => {
            params.get("kind").is_none_or(|kind| kind == "command")
                && !is_there("networkApprovalContext")
                && !is_there("additionalPermissions")
        }
        Some("item/fileChange/requestApproval") => !is_there("grantRoot"),
        Some("mcpServer/elicitation/request") => {
            let about = params.get("_meta").and_then(Value::as_object);
            let is_call = about.is_some_and(|about| {
                about.get("codex_approval_kind").is_some_and(|kind| kind == "mcp_tool_call")
                    && about.get("tool_name").is_some_and(Value::is_string)
            });
            let fields = params.get("requestedSchema").and_then(|schema| schema.get("properties"));
            let is_empty =
                |fields: &Value| fields.as_object().is_some_and(serde_json::Map::is_empty);
            params.get("mode").is_some_and(|mode| mode == "form")
                && is_call
                && fields.is_none_or(is_empty)
        }
        _ => false,
    }
}

/// Whether each request of the driver's takes the line for its answer.
fn codex_answers(line: &[u8]) -> impl Iterator<Item = bool> {
    [
        wire::answer::<requests::Initialize>(line).is_ok(),
        wire::answer::<requests::ReadAccount>(line).is_ok(),
        wire::answer::<requests::ListHooks>(line).is_ok(),
        wire::answer::<requests::ReadConfig>(line).is_ok(),
        wire::answer::<requests::StartThread>(line).is_ok(),
        wire::answer::<requests::ListFeatures>(line).is_ok(),
        wire::answer::<requests::ListServers>(line).is_ok(),
        wire::answer::<requests::StartTurn>(line).is_ok(),
        wire::answer::<requests::InterruptTurn>(line).is_ok(),
    ]
    .into_iter()
}

/// Whether `line` is what the names in `value` say, read a second way.
fn named_as(value: &Value, line: &wire::Line) -> Result<(), &'static str> {
    let has = |name| value.get(name).is_some();
    let (id, method) = (value.get("id"), value.get("method"));
    let same_id = |named: &Id| match named {
        Id::Number(number) => id.and_then(Value::as_i64) == Some(*number),
        Id::Text(text) => id.and_then(Value::as_str) == Some(text),
    };
    let holds = match line {
        wire::Line::Answer(named) => {
            same_id(named) && method.is_none() && has("result") != has("error")
        }
        wire::Line::Question(named, _) => {
            same_id(named) && has("method") && !has("result") && !has("error")
        }
        wire::Line::Event(_) => id.is_none() && has("method") && !has("result") && !has("error"),
        wire::Line::Malformed { .. } => {
            let is_id = |id: &Value| {
                id.is_i64() || id.as_str().is_some_and(|id| id.len() <= wire::MAX_ID_BYTES)
            };
            let no_id = id.is_some_and(|id| !is_id(id));
            let no_method = method.is_some_and(|method| !method.is_string());
            let outcomes = u8::from(has("result")) + u8::from(has("error"));
            let expected = u8::from(method.is_none());
            let name = method.and_then(Value::as_str).unwrap_or_default();
            let other_way = if id.is_some() { Event::knows(name) } else { Question::knows(name) };
            no_id
                || no_method
                || other_way
                || outcomes != expected
                || (method.is_none() && id.is_none())
        }
    };
    if !holds {
        return Err("a line is not what the names in it say");
    }
    let (wire::Line::Event(Event::Unknown(name))
    | wire::Line::Question(_, Question::Unknown(name))) = line
    else {
        return Ok(());
    };
    let method = method.and_then(Value::as_str).unwrap_or_default();
    let cut = name.len() <= MAX_KIND_BYTES && name.len() + 3 >= MAX_KIND_BYTES;
    if name == method || (cut && method.starts_with(name.as_str())) {
        Ok(())
    } else {
        Err("a message that is not known has another name, or too long a one")
    }
}

/// What git gives for the names in the settings of a repository and for the files in its index.
/// Nothing is lost and nothing is made up of either, whatever the names are.
pub fn git_answer(data: &[u8]) -> Result<(), &'static str> {
    git::fuzz::answer(data)
}

/// Try the same bytes as `--version` output, an npm shim and `package.json`. Use the
/// doctor's stdout limit and the locator's file reader without opening a path from the input.
pub fn cli_locate(data: &[u8]) -> Result<(), &'static str> {
    let output = String::from_utf8_lossy(data.get(..MAX_STDOUT).unwrap_or(data));
    version_holds(output.split_whitespace().next(), ClaudeVersion::parse_version_output(&output))?;

    let mut source = Cursor::new(data);
    let result = locate::read_small_bytes(&mut source);
    if source.position() > MAX_SMALL_FILE + 1 {
        return Err("the locator read more than one byte past the file limit");
    }
    if u64::try_from(data.len()).unwrap_or(u64::MAX) > MAX_SMALL_FILE {
        return if result.is_err() { Ok(()) } else { Err("an oversized file was accepted") };
    }
    let bytes = result.map_err(|_| "a file within the limit was refused")?;
    if bytes != data {
        return Err("the locator changed or dropped bytes within the file limit");
    }
    let shim = String::from_utf8_lossy(&bytes);
    shim_targets_hold(&shim, locate::shim_targets(&shim, Path::new("npm")))?;

    let package =
        str::from_utf8(&bytes).ok().and_then(|text| serde_json::from_str::<Value>(text).ok());
    let field = package.as_ref().and_then(|value| value.get("version")?.as_str());
    version_holds(field, locate::package_version(&bytes))
}

/// The version must come from the first word of stdout or the top-level JSON string alone.
/// Its printed form must give back the same three numbers.
fn version_holds(field: Option<&str>, version: Option<ClaudeVersion>) -> Result<(), &'static str> {
    // Check the numbers independently of ClaudeVersion::parse, which both readers use.
    let expected = field.and_then(|raw| {
        let (major, rest) = raw.trim().split_once('.')?;
        let (minor, patch) = rest.split_once('.')?;
        if raw.contains('+') {
            return None; // u32 accepts a leading plus, the CLI's digits do not.
        }
        Some(ClaudeVersion {
            major: major.parse().ok()?,
            minor: minor.parse().ok()?,
            patch: patch.parse().ok()?,
        })
    });
    if expected != version {
        return Err("the CLI version disagrees with its source field");
    }
    if let Some(version) = version
        && ClaudeVersion::parse(&version.to_string()) != Some(version)
    {
        return Err("a CLI version changed when printed and read back");
    }
    Ok(())
}

/// Pair quotes independently of the locator. An unfinished field ends at the line break.
fn quoted_fields(mut line: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let (_, rest) = line.split_once('"')?;
        let (field, after) = rest.split_once('"')?;
        line = after;
        Some(field)
    })
}

/// Each complete, relative executable field must produce exactly one target, in file order.
fn shim_targets_hold(
    text: &str,
    targets: impl IntoIterator<Item = PathBuf>,
) -> Result<(), &'static str> {
    let normalized = text.replace('\\', "/");
    let mut expected = normalized.split(['\r', '\n']).flat_map(quoted_fields).filter_map(|field| {
        let relative = ["%dp0%", "%~dp0", "$basedir/"]
            .into_iter()
            .find_map(|marker| field.strip_prefix(marker))?
            .trim_start_matches('/');
        if relative.contains([':', '\0']) {
            return None;
        }
        Path::new(relative).file_name()?.eq_ignore_ascii_case("claude.exe").then_some(relative)
    });
    for target in targets {
        let path = target.to_str().ok_or("a shim path lost its encoding")?.replace('\\', "/");
        let relative = path.strip_prefix("npm/").ok_or("a shim target replaced its directory")?;
        if expected.next() != Some(relative) {
            return Err("a shim target differs from the next quoted executable");
        }
    }
    if expected.next().is_some() {
        return Err("the shim reader dropped a quoted executable");
    }
    Ok(())
}

/// One stream-json line from `claude -p`: the parser's typed line, its denials and both
/// mappings must keep the line cap, the caps on tool inputs and skill calls, the redaction of a
/// registered secret and of every token the redactor finds, and the narration split; what a session
/// tells of its calls to the model must fit the line, and its event shapes must keep their caps.
pub fn stream_json_line(data: &[u8]) -> Result<(), &'static str> {
    let line_len = u32::try_from(data.len()).unwrap_or(u32::MAX);
    let redactor = Arc::new(Redactor::new());
    let _secret = redactor.add_literal(SECRET).map_err(|_| "the redactor refused the secret")?;
    let line = stream::parse(data, &redactor);
    let malformed = matches!(line, Line::Malformed { line_len: len, .. } if len == line_len);
    if !malformed && matches!(line, Line::Malformed { .. }) {
        return Err("a malformed line names the wrong length");
    }
    if !malformed && (data.len() > MAX_LINE_BYTES || serde_json::from_slice::<Value>(data).is_err())
    {
        return Err("a line over the cap, or one that is not JSON, was not malformed");
    }
    if let Line::Assistant(blocks) = &line {
        blocks.iter().try_for_each(|block| block_holds(block, &redactor))?;
    }
    if let Line::ToolResults(results) = &line
        && line.denials(|_| true).len() > results.iter().filter(|result| result.is_error).count()
    {
        return Err("a tool result that is not an error was read as a denial");
    }
    if let Line::ApiRetry(ApiRetry { cause, .. }) | Line::CallFailed(CallFailed { cause, .. }) =
        &line
        && let RetryCause::Other(cause) = cause
        && cause.len() > MAX_KIND_BYTES
    {
        return Err("the cause of a failed call longer than MAX_KIND_BYTES");
    }
    if matches!(line, Line::CallFailed(_)) && !only_text(data) {
        return Err("a message with more than text was read as the CLI's own words");
    }
    if let Line::Init(init) = &line
        && (init.load_errors.len() > 2 * MAX_LOAD_ERRORS
            || init.load_errors.iter().any(|error| {
                error.name.len().max(error.kind.len()) > MAX_KIND_BYTES
                    || error.name.contains(['/', '\\', ' '])
                    || error.kind.contains(['/', '\\', ' '])
            }))
    {
        return Err("a load error over its caps, or one that quotes a path");
    }
    if let Line::RateLimit(limit) = &line {
        let usage = PlanWindows::default().update(*limit, WallTime(0));
        let over = |pct: Option<u8>| pct.is_some_and(|pct| pct > 100);
        if over(usage.five_hour_pct) || over(usage.seven_day_pct) {
            return Err("plan usage is over 100 percent");
        }
    }
    service_holds(&line, &redactor)?;
    for event in stream::worker_events(line.clone()) {
        worker_event_holds(&event, malformed, line_len, &redactor)?;
    }
    let turn = TurnId::from_parts(1, 1);
    let at = BrainAt { which: BrainSlot::Primary, instance: INSTANCE, turn: Some(turn) };
    for event in stream::brain_events(line, at) {
        brain_event_holds(&event)?;
    }
    shapes_hold(data)
}

/// Whether an `assistant` line holds text and nothing else. What a model did must never pass for
/// the CLI's own words, which may come before a turn's init was checked.
fn only_text(data: &[u8]) -> bool {
    let line: Value = serde_json::from_slice(data).unwrap_or_default();
    let blocks = line.pointer("/message/content").and_then(Value::as_array);
    let is_text = |block: &Value| block.get("type").and_then(Value::as_str) == Some("text");
    blocks.is_some_and(|blocks| !blocks.is_empty() && blocks.iter().all(is_text))
}

/// What a session tells of its calls to the model when it reads `line` first, again after a call
/// that the vendor refused, and then the end of its turn: only a retry line gives a call that is
/// tried again, only a failed turn one that was given up, a call that gets through is told once and
/// after one that failed, and a limit never with a reset that is past.
fn service_holds(line: &Line, redactor: &Redactor) -> Result<(), &'static str> {
    const NOW: WallTime = WallTime(1);
    let refused = br#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":1,"error":"rate_limit"}"#;
    let refused = stream::parse(refused, redactor);
    let ends = stream::parse(br#"{"type":"result","is_error":true}"#, redactor);
    let mut service = Service::default();
    let first = service.on_line(line, NOW);
    let is_retry = matches!(line, Line::ApiRetry(_));
    let waits = |news| matches!(news, News(Some(FailedCall { retry_in_ms: Some(_), .. })));
    if first.is_some_and(|news| !is_retry || !waits(news)) {
        return Err("a line that is no retry told of a call, or a retry gave no wait");
    }
    let Some(News(Some(FailedCall { problem, .. }))) = service.on_line(&refused, NOW) else {
        return Err("a call that the vendor refused was not told");
    };
    if matches!(problem, ServiceProblem::LimitReached { resets_at: Some(at), .. } if at <= NOW) {
        return Err("a limit was told with a reset that is past");
    }
    if service.on_line(line, NOW) == Some(News(None)) && service.on_line(line, NOW).is_some() {
        return Err("a call that got through was told twice");
    }
    let ((Line::Result(result), _) | (_, Line::Result(result))) = (line, &ends) else {
        return Err("a failed result was not read");
    };
    match service.ends(&mut result.clone(), NOW) {
        Ok(Some(News(Some(FailedCall { retry_in_ms: None, .. })))) if result.is_error => Ok(()),
        Ok(Some(_)) => Err("a turn's end told of more than the call that failed it"),
        Ok(None) | Err(_) => Ok(()),
    }
}

/// The same line as a live run's line for `cargo xtask contract-claude`: its shapes stay within
/// their caps, a line over the length cap is not read, and a line that is not a JSON object with
/// a string `type` is counted, not shaped.
fn shapes_hold(data: &[u8]) -> Result<(), &'static str> {
    let mut live = Shapes::new();
    live.add_line(data);
    live.bounds_hold()?;
    let event = (data.len() <= MAX_LINE_BYTES)
        .then(|| serde_json::from_slice::<Value>(data).ok())
        .flatten()
        .is_some_and(|value| value.get("type").is_some_and(Value::is_string));
    let counted = (live.kinds().count(), live.not_events());
    let expected = match (event, data.len() > MAX_LINE_BYTES) {
        (true, _) => (1, 0),
        (false, true) => (0, 0),
        (false, false) => (0, 1),
    };
    if counted != expected {
        return Err("a line was shaped, counted or dropped against its kind");
    }
    if data.len() > MAX_LINE_BYTES && !live.capped() {
        return Err("a line over the length cap did not mark its side");
    }
    let mut twice = live.clone();
    twice.merge(&live);
    twice.bounds_hold()?;
    let field_drift = |drift: &contract::Drift| {
        matches!(
            drift,
            contract::Drift::Gone { .. }
                | contract::Drift::Retyped { .. }
                | contract::Drift::Unseen { .. }
                | contract::Drift::Added { .. }
        )
    };
    if contract::compare(&live, &twice).iter().any(field_drift) {
        return Err("the same line seen twice drifted from itself");
    }
    Ok(())
}

/// One control message from `claude -p`: a parsed request or response has its id within the
/// cap, a `can_use_tool` input keeps the tool input invariants, the error text and the reason
/// keep no registered secret, the stream parser reads the line the same, an interrupt with the
/// same id parses back as that interrupt, and with one interrupt open (`eileen_1`) only a response
/// to `eileen_1` settles it, which closes it, and anything else leaves it open. The seed
/// `hand-response-eileen-1` takes the settling branch. The worker driver's readiness reader
/// agrees with the parser on every line (`readiness_agrees`); the `hand-ready-` seeds reach it.
pub fn control_message(data: &[u8]) -> Result<(), &'static str> {
    let redactor = Arc::new(Redactor::new());
    let _secret = redactor.add_literal(SECRET).map_err(|_| "the redactor refused the secret")?;
    let parsed = control::parse(data, &redactor);
    readiness_agrees(data, parsed.as_ref().ok())?;
    let Ok(message) = parsed else {
        if matches!(stream::parse(data, &redactor), Line::Control(_)) {
            return Err("the stream parser read a line the control parser refused");
        }
        return Ok(());
    };
    let request_id = match &message {
        Message::CanUseTool(ask) => {
            input_holds(ask.input.get(), &redactor)?;
            if ask.reason.as_ref().is_some_and(|reason| reason.get().contains(SECRET)) {
                return Err("a can_use_tool reason keeps a registered secret");
            }
            &ask.request_id
        }
        Message::Response { error: Some(error), .. } if error.get().contains(SECRET) => {
            return Err("a control_response error keeps a registered secret");
        }
        Message::Response { mode: Some(_), error: Some(_), .. } => {
            return Err("a request that was refused names a permission mode");
        }
        Message::Interrupt { request_id }
        | Message::Request { request_id, .. }
        | Message::Response { request_id, .. }
        | Message::Cancel { request_id } => request_id,
    };
    if request_id.is_empty() || request_id.len() > MAX_REQUEST_ID_BYTES {
        return Err("a control message parsed with no request_id, or one over the cap");
    }
    let written = control::interrupt(request_id);
    let read_back = control::parse(written.as_bytes(), &redactor);
    if !matches!(&read_back, Ok(Message::Interrupt { request_id: back }) if back == request_id) {
        return Err("the interrupt line did not parse back as the same interrupt");
    }
    if !matches!(stream::parse(data, &redactor), Line::Control(same) if same == message) {
        return Err("the stream parser read the control line differently");
    }
    settles_only_its_request(message)
}

/// The worker driver's readiness reader (`worker::claude`) agrees with the control parser: a
/// line is a reply to the request asked exactly when the parser reads a response to its id, and
/// a success exactly when the parser finds no error, except for a subtype the parser refuses,
/// which the driver takes as an error, and a line over the cap, which the driver never reads
/// whole. Both read the same permission mode from a success. Eileen's status is read from any
/// success's response, and the model list from the
/// same keeps only pairs one row names, whose alias and full id pass their checks
/// (`models::listed`).
fn readiness_agrees(data: &[u8], parsed: Option<&Message>) -> Result<(), &'static str> {
    let reply = reply_to(data, READY_ID);
    if let Some(Ok(response)) = &reply
        && eileen_status(response) == Status::Connected
        && !response.to_string().contains("\"connected\"")
    {
        return Err("eileen read as connected from a response naming no connected server");
    }
    if let Some(Ok(response)) = &reply
        && !models::listed(response).iter().all(|(alias, id)| listed_as(response, alias, id))
    {
        return Err("the model list kept a pair no row names, or one that fails its checks");
    }
    if let (Some(Ok(response)), Some(Message::Response { mode, .. })) = (&reply, parsed)
        && control::mode_in(response) != *mode
    {
        return Err("the readiness reader and the control parser disagree on a permission mode");
    }
    let success = match parsed {
        Some(Message::Response { request_id, error, .. }) if request_id == READY_ID => {
            Some(error.is_none())
        }
        _ => None,
    };
    match (reply, success) {
        (None | Some(Err(())), None) => Ok(()),
        (Some(reply), Some(success)) if reply.is_ok() == success => Ok(()),
        (Some(Ok(_)), None) if data.len() > MAX_LINE_BYTES => Ok(()),
        _ => Err("the readiness reader and the control parser disagree on a reply"),
    }
}

/// Whether `alias` and `id` pass their checks and one row of the reply's `models` names them
/// as its `value` and `resolvedModel`.
fn listed_as(response: &Value, alias: &str, id: &str) -> bool {
    let row = |row: &Value| {
        row.get("value") == Some(&Value::from(alias))
            && row.get("resolvedModel") == Some(&Value::from(id))
    };
    models::is_alias(alias)
        && models::is_full_id(id)
        && response.get("models").and_then(Value::as_array).is_some_and(|rows| rows.iter().any(row))
}

/// With one interrupt open, `message` settles it exactly when it is a response to its id.
fn settles_only_its_request(message: Message) -> Result<(), &'static str> {
    let mut requests = Requests::default();
    let offered = Init {
        session_id: String::new(),
        model: String::new(),
        tools: Vec::new(),
        mcp_servers: Vec::new(),
        plugins: Vec::new(),
        capabilities: vec![INTERRUPT_CAPABILITY.to_owned()],
        permission_mode: None,
        memory_path: None,
        cli_version: None,
        load_errors: Vec::new(),
    };
    requests.interrupt(&offered).map_err(|_| "an interrupt was refused on an offering session")?;
    let Message::Response { request_id, mode, error } = message else {
        return Ok(());
    };
    let answers_it = request_id == "eileen_1";
    match requests.settle(&request_id, mode, error) {
        Ok(reply) if !answers_it || reply.request_id != request_id => {
            Err("a response settled a request Eileen did not send")
        }
        Ok(_) if requests.open() != 0 => Err("a settled request stayed open"),
        Err(_) if answers_it => Err("the response to the open request did not settle it"),
        Err(_) if requests.open() != 1 => Err("a response that settled nothing closed a request"),
        Ok(_) | Err(_) => Ok(()),
    }
}

/// The invariants of one assistant block. A text has none: it is as the model or the CLI wrote it.
fn block_holds(block: &Block, redactor: &Redactor) -> Result<(), &'static str> {
    match block {
        Block::Text(_) | Block::Own(_) => Ok(()),
        Block::ToolUse(call) => input_holds(call.input.get(), redactor),
        Block::SkillInvoked { name, args } => skill_holds(name, args.get(), redactor),
    }
}

/// The invariants of one worker event.
fn worker_event_holds(
    event: &WorkerEvent,
    malformed: bool,
    line_len: u32,
    redactor: &Redactor,
) -> Result<(), &'static str> {
    if let WorkerEvent::Malformed { line_len: len } = event
        && (!malformed || *len != line_len)
    {
        return Err(
            "a worker event says malformed for a line that parsed, or names another length",
        );
    }
    if let WorkerEvent::ToolUse { input, .. } = event {
        input_holds(input.get(), redactor)?;
    }
    if let WorkerEvent::SkillInvoked { name, args } = event {
        skill_holds(name, args.get(), redactor)?;
    }
    if let WorkerEvent::Text { delta } = event {
        let text = delta.get();
        if text.trim().is_empty() {
            return Err("a worker's text holds only white space");
        }
        let narration = |line: &str| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            line.strip_prefix(NARRATION_PREFIX).is_some_and(|said| !said.trim().is_empty())
        };
        if text.split('\n').any(narration) {
            return Err("a worker's text holds a narration line");
        }
    }
    if let WorkerEvent::Narration { line } = event {
        let line = line.get();
        if line.is_empty() || line.contains('\n') || line.trim() != line {
            return Err("a narration line is empty, spans lines or is not trimmed");
        }
    }
    Ok(())
}

/// The invariants of one brain event.
fn brain_event_holds(event: &BrainEvent) -> Result<(), &'static str> {
    let instance = match event {
        BrainEvent::Ready { instance, .. }
        | BrainEvent::TextDelta { instance, .. }
        | BrainEvent::TurnDone { instance, .. }
        | BrainEvent::Service { instance, .. }
        | BrainEvent::Exited { instance, .. } => Some(*instance),
        BrainEvent::RateLimit(usage) => {
            let over = |pct: Option<u8>| pct.is_some_and(|pct| pct > 100);
            if over(usage.five_hour_pct) || over(usage.seven_day_pct) {
                return Err("plan usage is over 100 percent");
            }
            None
        }
    };
    if instance.is_some_and(|instance| instance != INSTANCE) {
        return Err("a brain event names another instance");
    }
    Ok(())
}

/// A tool input's compact JSON text, a cut input's quotes and escapes included, is at most
/// [`MAX_TOOL_INPUT_BYTES`] and does not hold the registered secret. Each string, key and number
/// of an input that kept its shape comes back unchanged from the redactor, so the parser left no
/// match in it; a string, which a cut input is, keeps no token a cut cannot make.
fn input_holds(input: &Value, redactor: &Redactor) -> Result<(), &'static str> {
    let text = input.to_string();
    if text.len() > MAX_TOOL_INPUT_BYTES {
        return Err("a tool input is over the cap");
    }
    if text.contains(SECRET) {
        return Err("a tool input keeps a registered secret");
    }
    match input {
        Value::String(text) => keeps_no_token(text, redactor),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => {
            if redacted_already(input, redactor) {
                Ok(())
            } else {
                Err("a tool input keeps a match the redactor finds")
            }
        }
    }
}

/// True when every string, object key and number in `value` comes back unchanged from the
/// redactor.
fn redacted_already(value: &Value, redactor: &Redactor) -> bool {
    let unchanged = |text: &str| matches!(redactor.redact(text), Cow::Borrowed(_));
    match value {
        Value::String(text) => unchanged(text),
        Value::Number(number) => unchanged(&number.to_string()),
        Value::Array(items) => items.iter().all(|item| redacted_already(item, redactor)),
        Value::Object(map) => {
            map.iter().all(|(key, item)| unchanged(key) && redacted_already(item, redactor))
        }
        Value::Null | Value::Bool(_) => true,
    }
}

/// `text` holds no token of the [`TOKEN_MARKS`] kinds that the redactor would still mark. The
/// kinds whose rule looks past the token's end (an AWS key's exact length, a card number's
/// digits) are left out, because a cut can make one of those from text that held none.
fn keeps_no_token(text: &str, redactor: &Redactor) -> Result<(), &'static str> {
    let again = redactor.redact(text);
    if TOKEN_MARKS.iter().any(|mark| again.matches(mark).count() > text.matches(mark).count()) {
        return Err("a cut tool input or a skill call keeps a token");
    }
    Ok(())
}

/// A skill call's name and arguments keep their caps, do not hold the registered secret and
/// keep no token.
fn skill_holds(name: &str, args: &str, redactor: &Redactor) -> Result<(), &'static str> {
    if name.len() > MAX_SKILL_NAME_BYTES {
        return Err("a skill's name is over the cap");
    }
    if args.len() > MAX_TOOL_INPUT_BYTES {
        return Err("a skill's arguments are over the cap");
    }
    if name.contains(SECRET) || args.contains(SECRET) {
        return Err("a skill call keeps a registered secret");
    }
    keeps_no_token(name, redactor)?;
    keeps_no_token(args, redactor)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::Value;

    use super::{SECRET, shim_targets_hold};

    #[test]
    fn no_escape_reads_like_the_start_of_the_secret() {
        let rest = SECRET.get(1..).unwrap();
        for first in (0..128).map(char::from).filter(|first| !SECRET.starts_with(*first)) {
            let text = Value::String(format!("{first}{rest}")).to_string();
            assert!(!text.contains(SECRET), "{text}");
        }
    }

    /// A seed that holds another literal replays clean whatever the redactor does.
    #[test]
    fn the_seeds_that_look_for_a_kept_secret_hold_it() {
        let seeds = [
            include_str!("../../../fuzz/corpus/control_message/hand-error-secret"),
            include_str!("../../../fuzz/corpus/control_message/hand-reason-secret"),
            include_str!("../../../fuzz/corpus/stream_json_line/hand-assistant-secret"),
            include_str!("../../../fuzz/corpus/stream_json_line/hand-assistant-secret-chained"),
        ];
        for seed in seeds {
            assert!(seed.contains(SECRET), "{seed}");
        }
    }

    #[test]
    fn the_shim_check_rejects_missing_targets() {
        let powershell = include_str!("../../../fuzz/corpus/cli_locate/shim-powershell");
        assert!(shim_targets_hold(powershell, []).is_err());

        let pair = include_str!("../../../fuzz/regressions/cli_locate/shim-order");
        let second = Path::new("npm").join("claude.exe");
        assert!(shim_targets_hold(pair, [second]).is_err());
    }
}
