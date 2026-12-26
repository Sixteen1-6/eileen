# WP3: Claude harness and the brain

The living plan for work package 3 of [BUILD.md](../BUILD.md) section 6.5: the Claude harness,
the brain backend and the stub harness. The agent doing the work keeps it current.

## Goal

First, on the owner's PC, the approval contract test against the real CLI (section 2.5), the
`--restricted` test per session kind, and the containment measurements for decision D40's v0.2
sandbox (Windows Sandbox, AppContainer, a restricted token at low integrity). The first pass ran
on CLI 2.1.304 in `wp3/approval-spike` and settled the route: `--permission-prompt-tool
mcp__eileen__approve` under `--permission-mode dontAsk`
([2026-10-wp3-approval-contract.md](../research/2026-10-wp3-approval-contract.md)).

Then the typed stream-json parser, `ClaudeWorker` with `SessionSpec` and `JobBinding`, the warm
pool's session lifecycle, `BrainBackend` with its Primary, Spare and Fallback slots, the brain
benchmark, model aliases resolved per CLI version, worktrees and in-place snapshots,
`continue_session` jobs, `eileen claude` and `eileen doctor claude`, the other routes as types
that return `RouteUnavailable`, `eileen-stub-harness` with scripts recorded from real sessions,
and `cargo xtask contract-claude`.

`wp3/worker-brain`, one worker job and one brain turn end to end, is the pull request slice S1
waits for. The D77 memory work (the memory gate and its probes) follows it and never blocks the
slice.

## Branch, dependencies and files

- Branch: `wp3/<topic>`; the slice's pull request is `wp3/worker-brain`.
- Depends on: WP0 phase A. Wave: W1. Desktop: no.
- Owns: `crates/eileen-harness`, `crates/eileen-stub-harness`, `tests/harness-scripts/`,
  `scenarios/claude/`, the fuzz targets `stream_json_line`, `control_message` and
  `stub_script` with their corpora and regressions, and this file.
- WP3 implements `cli_locate` in the harness. An owner-reviewed amendment is still needed
  to list it in the fuzz table and WP3's files in BUILD.md sections 4.7 and 6.5.

## Done when

The acceptance list of BUILD.md section 6.5, items 1 to 8, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. The approval contract test passes on the owner's PC with the route recorded; the subagent case
   and the containment measurements are recorded.
2. Against `eileen-stub-harness` in CI: a pooled worker job completes, and narration, permission
   requests, `Skill` calls, crashes and cancel behave as specified.
3. On the owner's PC (`real_claude::`): brain and worker init, warm-turn and cold-start timings,
   pool fit, interrupt and learning-loop row 7; the admission record is a W2 item. The interrupt
   check also confirms which `system/init` capability gates the interrupt (Eileen assumes
   `interrupt_receipt_v1`) and that the CLI answers it with a `control_response`, before
   `wp3/worker-brain` relies on either.
4. The worker and brain environments follow their lists, no code opens the user's `.claude`
   folder, and real coding workers run `cargo test` and `npm test` green.
5. `eileen doctor claude` reports a signed-out CLI and suggests `claude auth login` without
   running it, naming the npm shim and the real executable behind it.
6. Model aliases resolve to full ids per CLI version, `eileen bench brain` gives the B10 numbers,
   and every other route returns `RouteUnavailable`.
7. The fuzz target `stream_json_line` runs clean for 10 minutes, and its corpus replays on Windows.
8. Notes (D77): every session spawns with vendor memory off until the gate passes, and the memory
   gate and its probes are recorded here.

Every pull request also meets the rules section 6.1 sets for every package.

## Progress

The approval contract test's first pass ran on the owner's PC on 2026-10-21 and settled the
permission route, which section 6.5's amendment of that date records (see Goal).

- `wp3/worker-tools` (#126, merged as d2e1281): pins the provisional `tools/worker` module of
  `eileen-contracts` (section 3.3, `modules.toml`), the worker toolset row of section 3.3.9.
  `Approve` now documents route 2 of section 2.5 and gains `matches_ask` (the same tool, the
  same `tool_use_id` and an equal input as the pending ask). `PendingAsk`, built only from the
  guard's `PreToolUse` request, holds the ask until the user decides, and `ApproveReply::allow`
  consumes it, so an allow carries the guard's stored input and never the call's.
  `ApproveReply` holds the two shapes the CLI accepted,
  `{"behavior":"allow","updatedInput":<input>}` and `{"behavior":"deny","message":...}`, with
  `text()` and `content()` for the one text block. The same pull request makes
  `HookRequest::PermissionRequest.tool_use_id` optional, as section 6.5 directs, because the
  CLI's `PermissionRequest` body carries none. Tests in `eileen-contracts::it::wire` check the
  call and both replies against copies of `mcp-approve.json` and `hooks.json` from
  `docs/research/fixtures/wp3-approval/` (under `tests/it/fixtures/wp3-approval/`, so a change
  to them runs the Rust lanes), a property test shows `allow` carries any stored value
  unchanged, and compile-fail doc tests show the call's input cannot become an allow. None of
  the acceptance items above closes with it; it is the contract the dispatcher (WP2) and
  `wp3/worker-brain` build on.
- For WP2's dispatcher: hold each ask as the `PendingAsk` the guard's request made, keyed by
  session and `tool_use_id`, and test an `approve` call whose input differs from the stored one
  (refused and logged as a security event, never answered `allow`). The weekly contract test's
  case of an `updatedInput` that differs from the stored input (section 2.5) is the CLI's side
  of the same rule.
- `wp3/approval-amendment` (#131, draft, `type: amendment`, for the owner's review): brings
  BUILD.md in line with #126 and the contract report. Section 3.3.3 writes
  `HookRequest::PermissionRequest.tool_use_id` as `Option<String>`, as the crate already has
  it, and section 6.5's "when WP3 next changes the contracts" clause is marked done. Section
  3.3.16's `StubScriptLine::PermissionRequest`, and its doc comment in `record.rs`, say the stub
  plays it the way the CLI behaves under `dontAsk`: a tool use posted to the `PreToolUse` guard,
  with an `ask` routed to the permission-prompt tool, never the `PermissionRequest` hook.
  Section 4.7 says how the stub reaches both: the guard over loopback HTTP, and `approve` by
  spawning the shim from the MCP config and writing the JSON-RPC itself, without rmcp. A
  `PermissionRequest` with no id is keyed in scenario replay by its ordinal among the job's
  permission requests. Tests in `eileen-contracts::it::wire` check that the recorded
  `PermissionRequest` body has no `tool_use_id` and that the core's request built from it,
  written without the field, parses as `None` and writes back as null, and they round-trip one
  with an id. No crate produces `HookRequest` yet, so it never blocks slice S1.
- For `eileen-stub-harness`: a `PermissionRequest` script line carries a tool and its input and
  no id, so the stub mints the `tool_use_id` and posts the `PreToolUse` body to the guard's URL
  from the session's settings file, with the bearer and session headers the settings file
  fills in from the environment through `allowedEnvVars`. On no decision it plays the tool use
  as allowed, and on `deny` it plays a refusal. On `ask` it calls `approve` through the
  session's MCP config with the same id and input. It plays the tool use as allowed on `allow`,
  a refusal listed in `permission_denials` on `deny` or a reply in neither shape, and a tool
  error left out of `permission_denials` on a call that errors, outlives `MCP_TOOL_TIMEOUT` or
  loses its server, as the CLI did in section 2.2 of the contract report (the harness counts
  that tool error as a denial itself). With no approve server in the MCP config it ends the
  session with exit code 1 at the first ask, as the CLI did. Like the CLI under
  `onFailure: "block"`, it treats a dead endpoint, a timeout, an HTTP error, a body that is not
  JSON or an invalid decision from the guard as a block. A tool use played as allowed is the
  script's next lines, which hold the recorded result: the stub never executes a script's
  input, and it never posts to the `PermissionRequest` hook, which the CLI never calls on the
  approval route.

- `wp3/stream-json` (#135, merged): the typed stream-json parser of section 6.5, in a new
  `eileen_harness::stream` module. `parse` caps the line before parsing (`MAX_LINE_BYTES`,
  16 MB, since a tool result can carry a screenshot), gives `Unknown` for an unknown `type` or
  `system` subtype, keeps what `system/init` reports for feature detection (session id, model,
  tools, MCP servers with status, plugins, capabilities, `permissionMode`, `memory_paths.auto`
  as `Personal`, the CLI version), splits assistant text into text and `> ` narration, redacts a
  tool input with the `Redactor` and caps it at 2 KB as JSON text (a cut input is a JSON string
  whose quotes and escapes count), turns a `Skill` call into `SkillInvoked` with its name
  redacted and capped at 256 bytes,
  and types tool results, partial text deltas, rate-limit events, hook events,
  `system/permission_denied` and `result` (cost, context tokens, `permission_denials`, a failed
  sign-in). `Line::denials` reads the three denial sources of section 2.5 and counts a failed
  `approve` call as a denial. `worker_events` and `brain_events` map a line into the contracts'
  events. `SUBAGENT_TOOLS` names `Task` and `Agent`. Unit tests in `stream::tests` run against
  copies of the contract test's runs (`crates/eileen-harness/tests/fixtures/wp3-approval/`);
  `fuzz_entry::stream_json_line` checks the caps, the narration split and that a literal
  registered with the `Redactor` never survives in a tool input or skill call, and its 51 seeds
  (from those runs, plus hand-written lines for the shapes they leave out) replay in
  `eileen-harness::it::fuzz_corpus` on Windows and Linux, which is acceptance 7's Windows
  replay. Its 10-minute `long.yml` run waits for WP0 phase B's `long.yml`.
- `wp3/control-message`: the stdio control half of stream-json, in `stream::control`. The
  stream parser gives `Line::Control` for `control_request`, `control_response` and
  `control_cancel_request`, so the stdio run's `can_use_tool` line is typed (tool, input
  redacted and capped as a tool input is, `tool_use_id`, the guard's reason) and no longer
  `Unknown`; it is parsed, not answered, since that route is the recorded fallback (section 2.5
  item 10 of the contract report). `control::Requests` writes the interrupt as
  `eileen_<n>`, only when `system/init` lists `interrupt_receipt_v1`, keeps at most four open,
  and matches a `control_response` (`success` or `error`) to an open request by `request_id`;
  a response with no id or an id over 128 bytes is malformed, one to an id that is not open
  settles nothing (`SettleError::NotOpen`), and `abandon` closes a request at the driver's
  deadline. Only `Requests` writes an interrupt; the line builder is private to the crate. The
  `control_message` fuzz entry checks the id cap, the tool input invariants, that a registered
  secret never survives in a reason or an error, that the stream parser agrees, that an
  interrupt round-trips with the same id and that, with `eileen_1` open, only a response to
  `eileen_1` settles it; its 14 seeds (the stdio run's requests and replies from
  `stdio-control.json`, plus hand-written lines, among them a reason and an error holding the
  registered secret and a reply to `eileen_1`) replay in `eileen-harness::it::fuzz_corpus`. The interrupt against the
  real CLI mid-turn is acceptance 3's owner-run check, still open; whether the CLI answers
  every interrupt with a `control_response` is part of it.
- `wp3/stream-fixes`: review fixes to the parser. A tool input and a `Skill` call's object
  arguments are redacted string by string, keys and numbers included, before they are
  serialized and cut (`stream::tests::a_token_at_the_start_of_a_line_in_an_input_is_redacted`),
  each until the redactor finds nothing more in it
  (`stream::tests::a_token_right_after_another_match_is_redacted`).
  A rate-limit line is a `RateLimit` for the `five_hour` or the `seven_day` window, any other
  window is `Unknown`, and `stream::PlanWindows` merges them into the contract's `PlanUsage`.
  `Line::denials` takes which calls the guard asked about and counts `ApproveFailed` only for
  those. The fuzz entry now also fails when a tool input that kept its shape holds anything the
  redactor would still replace, or a cut input or skill call holds a GitHub, API or Slack token.

- `wp3/session-files`: what each Claude session spawns with, in a new `eileen_harness::session`
  module. `session_files` turns a `SessionSpec` and the `HarnessConfig` (which gains
  `data_dir`, `hook_hold_s`, `shim_exe` and `mcp`) into the command line of section 2.5, the
  settings file and the MCP config under `<data_dir>/run/<session>/`, and the environment of
  section 2.12. The settings file holds `disableSkillShellExecution: true`,
  `fileCheckpointingEnabled: false`, the `PreToolUse` guard with `onFailure: "block"` and a
  10 s timeout, the `PermissionRequest` tripwire, and the seven bus hooks at 5 s each, every
  one sending `Bearer $EILEEN_HOOK_TOKEN` and `$EILEEN_SESSION_ID` through `allowedEnvVars`.
  The MCP config starts `eileen-shim` with the session's pipe and role and names its token as
  `${EILEEN_SHIM_TOKEN}` and, since `wp3/core-pid`, the core's process id as
  `${EILEEN_CORE_PID}`, which the shim checks the pipe's server against; approved third-party
  servers follow with Eileen's tokens blanked, and each one's rung comes back beside the files
  from `mcp.servers.<app>.rung`. A server whose app has no entry there, or whose entry does not
  list the session's job kind, is refused, and so is any third-party server on the brain. Every
  session gets `ENABLE_CLAUDEAI_MCP_SERVERS=false`,
  `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, `CLAUDE_CODE_DISABLE_FILE_CHECKPOINTING=1`, its id,
  both tokens, `TRACEPARENT`, `MCP_TOOL_TIMEOUT=(hook_hold_s + 30) * 1000` and
  `CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT=0`.
  `CLAUDE_FLAGS` and `CLAUDE_UNLISTED_FLAGS` are the constants the nightly drift job reads.
  Insta snapshots in `session::tests` hold the three files for a coding worker, a
  computer-use worker and the brain, and the other tests check the denylist and the
  pass-through list, the brain's allowlist, the timeout, that no token reaches a file or the
  command line, memory and checkpointing off everywhere, `Task,Agent` in `--disallowedTools`,
  and that no path lies under a `.claude` folder. This is the environment half of acceptance 4
  and the CI half of acceptance 8 ("every session spawns with vendor memory off").

- `wp3/claude-locate`: the CLI's location and `eileen doctor claude`. `eileen_harness::locate`
  walks the worker's `PATH` in order, then npm's folder under `%APPDATA%` and the native
  installer's `~/.local/bin`. It accepts only the two layouts section 2.5 names: npm's package
  binary, reached through a shim (`claude.cmd`, `claude.ps1`, or npm's link on Unix) read for
  the package's `bin\claude.exe`, and the native installer's `~/.local/bin` executable or one
  of its releases. The locator skips a package with only a Node script and no binary,
  the Claude desktop app's bundled copy (its `Claude-Data`, `AnthropicClaude` and MSIX
  folders, or any `claude-code\<version>` folder), a folder under `.claude`, and any other
  `claude` on `PATH` ("not an npm or native-installer copy"). Links and junctions are followed
  by reading each one, with every target refused by name (desktop app, `.claude`) before
  anything there is looked at. The version comes from the layout where it is exact: the
  package's `package.json`, or the release a Unix link leads to. The native installer's
  `claude.exe` on Windows is a copy of some release, not always the newest in its versions
  folder, so its version comes from `claude --version`.
  `cli::doctor_claude` builds a coding worker's environment with the same code a worker's
  session uses (`session::worker_env`) and looks for the CLI and the toolchains on its `PATH`.
  Until WP2's runtime reads the registry's `PATH` and the toolchain folders, that `PATH` is the
  shell's, and the report says so. Every probe is a short tool run through `eileen_supervisor`
  with a deadline. `claude auth status` (20 s) is read by its exit code only: 0 is signed in,
  and any other code is signed out, because only 0 is recorded (D4, the subscription harness
  report); the report names the code. Signed out, it prints the `claude auth login` suggestion
  and starts nothing else; signed in, it asks `claude --version` when the layout gave no
  version and looks for `cargo` and `node` on the worker's `PATH` and the MSVC tools through
  vswhere. It reports the version against the floor (`MIN_CLI`, 2.1.295) and the tested
  release (`TESTED_CLI`, 2.1.304), names the npm shim or the native installer and the
  executable, and compares the running sessions' versions with the installed one once WP2's
  status endpoint can report them (until then it says it did not check). The tests run against
  fake npm and native layouts in a temporary folder, a scripted probe runner, and the real
  supervised runner against this test binary run again as a chatty child. This is acceptance 5
  and the doctor half of the CLI floor. The owner's PC has the native installer (2.1.316 when
  this was written), so its run should report the native installer, the `.localin`
  executable, a version newer than the tested one, and signed in. Still to do there: that run,
  and recording here the exit code `claude auth status` gives when signed out.

- `wp3/stub-play`: `eileen-stub-harness` plays `StubScriptLine` scripts (section 6.5's item
  for it). The script is named by `--stub-script <path>` or, when no argument names one, by
  `EILEEN_STUB_SCRIPT`; every other argument is ignored, so `ClaudeWorker` can start the stub
  with the claude CLI's own argv. The whole script loads before anything plays, and a line
  that does not parse, a `crash` code outside 0 to 255, or a line that would write a line
  break inside its one stdout line, is a typed error naming the line. `event` lines are
  written as the script's own `json` text, byte for byte, found by a small scan of the line
  (a re-serialised value would sort its keys, and serde_json's `raw_value` feature would
  change how every crate built beside the stub parses an object holding its private marker
  key), `malformed` bytes as one line, a `narration` as an
  assistant text message whose lines start with `> `, `delay` waits, `crash` exits with its
  code, and `await_user` holds until the next stream-json user line; after the last line the
  stub waits for stdin to close, and a user line then (a turn the script lacks) is an error.
  A named thread reads stdin into a bounded queue, lines capped at 16 MB as the harness caps
  the CLI's, and a stdin line that is not the protocol ends the run with a typed
  `InputError`. An interrupt `control_request` gets a success `control_response` with its id
  whenever it arrives, during a delay included, in a shape `Requests::settle` accepts; any
  other request gets an error reply. That reply copies the `control_response` envelope Eileen
  sends the CLI (`stdio-control.json`, `sent_to_cli`) without its inner `response` object: no
  reply the CLI wrote to an interrupt is recorded yet, and acceptance 3's owner-run check
  records one to replace it. The stub answers and plays on: what the real CLI
  does to the turn after an interrupt is acceptance 3's owner-run check, and a script can
  then carry it. Since `wp3/question-while-starting` an interrupt after a turn's init also ends
  that turn's delays. A `permission_request` line ends the run with `RunError::NotPlayed` and
  plays nothing after it, never a silent allow, until `wp3/approval-contract` plays the
  guard and `approve` (above); since `amend/hook-words` the guard is asked, and the run ends only
  when it decides something or gives no answer. The first five scripts in `tests/harness-scripts/` (a worker
  job that writes `hello.txt` and narrates, a `Skill` call, a crash mid-turn, a malformed line
  and a two-turn brain conversation with text deltas) are derived from the approval contract
  test's recorded runs, and the folder's README names each one's source. Their `system/init`
  lines drop the fixtures' `$omitted` annotation and put back `cwd`, `slash_commands`,
  `skills`, `plugins` and `output_style` with placeholder values; the README lists the fields
  still left out. The brain script's
  `stream_event` lines are not recorded, since those runs did not ask for partial messages;
  the owner-run recordings replace them. Integration tests start the binary through
  `eileen_supervisor` and read its stdout back through `eileen_harness::stream`: each script's
  worker or brain events, the crash's exit code, the hold at `await_user` with interrupts
  answered before and between turns and during a ten-minute delay, the script from the
  environment under claude's argv, the typed errors, and a crash and a `permission_request`
  that stop the stub while its stdin is still open and still exit with their codes; a corpus
  test checks every script loads, passes the `Redactor` unchanged, holds no `$` annotation key
  and is named in the README. The `stub_script` fuzz target (section 3.3.16 asks one of every
  parser of its formats) runs scripts and stdin lines through `load` and the stdin reader;
  its seeds are the harness scripts cut to 4 KB and hand-written lines, replayed by
  `it::fuzz_corpus`. Part of acceptance 2; the pooled job and cancel come
  with `ClaudeWorker` running against the stub.
- `wp3/claude-worker` (#159, merged): `ClaudeWorker` as a `WorkerDriver` without the pool
  (sections 3.3.8 and 6.5, as #161 and #172 amend them). `start` refuses a spec that asks for
  a plugin snapshot check, a snapshot restore, a worktree, a build slot or a job memory limit,
  which come later, rather than starting without them; registers the session's hook and shim
  tokens with the process's `Redactor` (`worker_for` takes it) until the session's exit is
  seen; writes the run folder (`run/<session>/cwd`, the settings file and `mcp.json` from
  `wp3/session-files`); spawns `HarnessConfig::claude_exe` through `eileen_supervisor` in the
  Claude class (Job Object, below-normal priority) with exactly the session's environment;
  and, within `HarnessConfig::init_deadline` (120 s by default), asks `initialize`, then
  `mcp_status` until `eileen` is connected. The `initialize` reply carries the signed-in
  account, so only its success is checked and it is dropped unread. A `failed` server refuses
  the session, which is never bound, with a `worker.refused` log; a server still `pending` at
  the deadline, an exit before readiness or an error reply ends the start with a
  `worker.fault` log. `bind` writes the first user line (the task, `Follow skill
  eileen-learned:<id>` with any inline skill text, and the facts block) in the shape the
  contract test wrote; `send` writes later turns, the interrupt through
  `stream::control::Requests` once the first turn's init offers it, and cancels by killing
  the Job Object and waiting for the job to empty. A write that fails or passes its deadline
  ends the session, since part of a line may have reached the CLI. `next_event` gives the
  first turn's `Init`, each line's worker events, settles control replies, and ends with
  `Exited` and the exit code, so a crash before `TurnDone` fails the job in the core. Every
  init is checked: one without `eileen` connected or with an auto-memory folder kills the
  session at that line, before the model's first message, with no `Init` and no other event
  from that turn, and logs `worker.refused` with the reason alone (no text the CLI wrote, no
  path). Control requests still open when the next turn's init arrives are abandoned, so a
  dropped reply never fills the four the session may hold, while a reply written after its
  turn's `result` still settles. `next_event` is cancel-safe: a partly read line stays
  buffered, and a session being ended stays in the driver until its exit is seen. Its stdout
  read has no deadline once the job has begun (`wp3/worker-deadline` gave it one until then),
  since a tool call can run for minutes in silence; the core's cancel ends a stalled session.
  `worker.fault` also logs failed writes, unmatched or failed control
  replies, abandoned requests and a kill whose exit was not seen. `worker_for(Route::CLAUDE)`
  returns it; other routes stay `RouteUnavailable`; `languages()` is `Any`. The stub answers
  `initialize` (with an empty response) and `mcp_status` (with its script's first init's
  servers). Its runs against the stub are in `eileen-stub-harness::it::worker`, because Cargo
  names the stub's binary only to its own package's tests: a job to completion with its events
  in order, narration, a `Skill` call, a crash's exit code, cancel with the stub held at
  `await_user` (the exit code is the kill's; on Linux the process is gone from `/proc`), a new
  session after a cancel that gives none of the old one's events, a later turn with its second
  init and an interrupt, `eileen` failed at `mcp_status`, `eileen` pending past a 1 s init
  deadline, a memory folder in the first turn's init and in a later turn's init, a tool input
  quoting the session's hook and shim tokens, and the environment the stub records
  (`EILEEN_STUB_ENV_FILE`):
  no denylisted variable, the pass-through list, the user's `PATH`, and
  `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` though the user's own environment set it to 0. Each
  test's folder is removed when it ends. A unit test runs the readiness exchange over an
  in-memory pipe with tracing captured: an `initialize` reply, and an error reply, holding an
  email-shaped string leave nothing in the logs. The `control_message` fuzz entry checks the
  readiness reader against the control parser on every line, and four `hand-ready-` seeds
  reach it. `eileen-harness::it::real_claude` runs
  `start` against the signed-in CLI on the owner's PC, with the default config's fast model,
  and expects `mcp_status` to report the missing shim before any user line; the owner-run
  pull request runs it. Acceptance 2 except the pooled bind and the approval path;
  acceptance 4's denylist and pass-through part (the `cargo --version` run in a coding
  worker's shell and the file-access check for `.claude` paths are left); acceptance 8's init
  checks. Left for later:
  `wp3/worker-ready`, the contract pull request of section 6.5 (`WorkerEvent::Ready`,
  `WorkerEvent::Refused` and `WorkerRefusal`, `pid` out of `Init`, the core's bind on `Ready`
  and its `PreToolUse` hold; until it merges a live job does not bind, and `FIXME(#5)` marks
  both places in `worker` and `worker::claude`); the pool, recycle, worktrees, the snapshot check and
  restore, build slots, `JOB_OBJECT_LIMIT_JOB_MEMORY`, rate-limit events, a stub grandchild
  to show the kill takes the whole Job Object, and `session_files` reading the host from
  `HarnessConfig::host` instead of a third argument.
- `wp3/claude-worker-review`: fixes from a review of #159. `bind` carries the text of a skill
  the session's snapshot lacks instead of `Follow skill eileen-learned:<id>`, under a heading
  that names the skill only to say where the steps came from, so the model is not sent to call
  a skill outside the manifest (section 2.10, which marks such a call `snapshot_tampered`); a
  skill's text without its skill is refused (`DriverError::UnnamedInlineSkill`). `start`
  creates the working folder only when it is the session's scratch folder under its run folder
  (a `..` disqualifies it), and refuses any other that is not an existing folder before writing
  anything, so a mistyped repository is never made empty in the user's tree. A session being
  ended keeps the deadline of the wait it is in, so a `next_event` dropped again and again
  still kills it at its deadline, and a cancel kills a session that a dropped call left waiting
  for its own exit. Its tokens stay registered until its stderr forwarding has ended, within
  the same deadline, since the log sinks redact a line when it is logged. The stdout reader
  gives a line cut at the cap as it was kept, one byte past the cap, so a line whose byte past
  the cap is `\r` is no longer taken for one at the cap; it keeps a line of exactly the cap
  ending in `\r\n` whole, and gives its buffer back to 64 KiB after each line. `driver-job`, `driver-skill` and `driver-crash`
  were copies of the `worker-` scripts, which the tests now play. Unit tests cover the
  readiness poll from not listed through pending to connected on a paused clock, the CLI's
  error-reply shape in the privacy check, the line cap, the working folder, and the three
  ending cases against a real quiet process (the stub cannot close its stdout and live on,
  since it forbids unsafe code and on Windows a child would inherit its stdout). The
  `real_claude` probe keeps the default init deadline. Left for later, before
  `wp3/worker-brain` wires workers: `eileen_harness::component` is built from
  `&HarnessConfig` alone (section 3.3.15), `ComponentCtx` carries no redactor and
  `HarnessConfig` derives `Eq`, so it cannot reach the process's `Redactor` that
  `TraceGuard::redactor()` hands the log sinks. Workers built there would register session
  tokens with a private redactor, and the tokens would reach the log files unredacted. It needs
  an amendment to section 3.3.15 (`component(cfg, redactor: Arc<Redactor>)`) agreed with WP2,
  whose `eileen-cli` wiring passes the guard's redactor. `amend/harness-component-redactor`
  (`type: amendment`) makes it: the constructor takes the core's `Jobs`, the
  `SessionEndpoints` and the process's `Arc<Redactor>`, and `wp2/s1-live` passes the one
  `TraceGuard::redactor()` returns.
- `amend/stub-script-fuzz` (#156, `type: amendment`): puts the `stub_script` fuzz target that
  `wp3/stub-play` (#154) built into the plan. Section 3.3.16 asks a fuzz target of each parser
  of its shared formats, `StubScriptLine` among them, but section 4.7's table had no row for
  the stub harness. The table now has `stub_script` (stub harness scripts and the stdin lines a
  driver writes to the stub, WP3), and section 6.5's Owns list, like the list above, names it.
  The comment at the top of `fuzz/Cargo.toml`, WP0's file, no longer says the table lacks the
  target; only that comment changes. No new tests: `it::fuzz_corpus` already replays the seeds.
- `amend/serde-json-float-roundtrip` (#194, `type: amendment`): closes WP1's issue #185 from
  this lane. `crates/eileen-record/Cargo.toml`, WP1's file, takes `serde_json` from the
  workspace entry, which carries `float_roundtrip` since #157, and its comment promising the
  change goes; WP1's and WP0's files record it, and `Cargo.lock` is unchanged. No new tests:
  `eileen-record::it::round_trip::stubs_resolve_to_exactly_the_value_written_through_the_disk_store`
  and `eileen-contracts::it::wire::a_written_float_reads_back_exactly` pass in CI with the
  feature reaching every crate through the root entry alone.
- `wp3/stub-roundtrip-exact` (#186) makes the `stub_script` fuzz target compare each line's
  JSON value exactly after printing and parsing it. Since #157, the workspace enables
  `float_roundtrip` in every build. Unit tests in `eileen-stub-harness::fuzz_entry::tests`
  cover the float that exposed the rounding error in #157 and reject a change in an event's
  cost from `0.30000000000000004` to `0.3`, which the old tolerance accepted.
- `wp3/session-endpoints`: `SessionEndpoints` and `EndpointError` in `eileen-harness`, as
  section 3.3.8 proposes them, re-exported at the crate root for `eileen-cli`, and the lifecycle
  the harness component drives each Claude session through: `session::endpoints::run_worker`
  for a worker or the librarian, `session::endpoints::run_brain` for a brain instance. Each
  checks that the spec is for that kind of process, opens the session's endpoints with the role
  `shim_role` gives, fills them into a copy of the spec made for that one spawn, so the
  borrowed core spec keeps none, and closes them after every end of a process whose `open`
  succeeded (a failed start or readiness check, an exit, a recycle, the future dropped by a
  kill), with the driver or the brain's process dropped first. A refused `open` spawns nothing
  and closes nothing, since the `ws_` id may be a live session's; a worker's recycle cancels
  the old process and closes its endpoints before it opens fresh ones under the same `ws_` id.
  Both give the last exit code or a `StartError`: the spec's kind, the refused `open`, or the
  driver's own start error, kept whole so the component can give `Refused` for
  `EileenNotConnected` (`StartError::events`, since `wp3/worker-ready`), and
  `StartError::exit_code` gives the code an exit before readiness carries (a brain's also comes
  with its reason, `BrainEnd`, since `wp3/brain-exit-reasons`). A start that ends
  before any spawn logs
  `worker.fault` under the session's `ws_` id, a brain instance's included, since
  `eileen-trace` declares no brain event. Unit tests in `session::endpoints::tests` run both
  against a fake `SessionEndpoints`; the run through the component against the stub that
  acceptance item 2 asks for comes with `wp3/worker-brain`, which also builds the component
  with the trait and the core's `Jobs` (section 3.3.15, a change to `eileen-cli`'s wiring) and
  each brain instance's spec with a `ws_` id of its own.
- `wp3/brain-ready` covers the brain readiness part of acceptance 2 (section 3.3.8).
  `ClaudeBrain` shares the worker's supervised session and control exchange. It gives one
  `Ready` with the slot, instance and model passed to `--model` after `initialize` succeeds
  and `mcp_status` reports `eileen` connected. Every brain turn needs its own init listing
  only `eileen` connected and no memory path. It supplies interrupt capabilities and gives
  no event. Since `wp3/question-while-starting` an interrupted turn runs until its own result,
  and only then does the next prompt go out, which needs a fresh init (one could go out behind
  the interrupt before).
  `eileen-stub-harness::it::brain` runs `brain-two-turns.ndjson` from the session's scratch
  folder so the brain keeps its environment allowlist. The script waits for a user line
  while the test waits for `Ready`. Both answers then stream on the same instance with
  their own turn ids. A failed start, a missing init, an extra server, a reported memory
  path and a lost connection each give `Exited` before any text from the affected turn.
  Paused-time tests cover the 30 s of silence that end a turn's process, even across dropped
  reads. The driver tracks calls to Eileen's brain and act tools from `tool_use` to a matching
  result or denial. Each call pauses the timer for at most `MCP_TOOL_TIMEOUT`. A worker
  restart clears unread blocks and the old exit together even if the new spec is refused.
  The caller still supplies the session spec and endpoints. The worker's bind on `Ready`, the pool,
  approval routing and the component's `SessionEndpoints` lifecycle remain open for item 2.
- `wp3/fuzz-cli-locate` adds `cli_locate` for the version output, npm shims and `package.json`
  that identify the installed CLI. `eileen-harness::it::fuzz_corpus` replays the seeds and
  regressions and exercises the 64 KiB file limit in memory. The fuzz check compares every
  quoted executable in file order, including PowerShell's `$basedir` paths. Only a legacy
  shim naming the package's `cli.js` can fall back to `bin\claude.exe`. With that binary
  present, the doctor still makes no probe for the truncated shim. Invalid UTF-8 in
  `package.json` leaves the version unknown, so the doctor asks the CLI. As in #109 and
  #154, WP0's `fuzz/Cargo.toml` registers the binary alongside its target. The plan
  amendment follows the example of #156 for `stub_script`.
- `wp3/model-aliases` covers the alias half of acceptance 6 (section 2.3, D53), on the contract type
  `ResolvedModels` that #286 added. `eileen_harness::models` keeps, per claude CLI version, the full
  id each alias in `routing.models` names, in `run/models.json`: `resolve` reads the file for the
  installed version, probes only the aliases it lacks, one at a time, drops those the config no
  longer names and writes it back through a file renamed over it. It gives every alias it resolved
  together with the first failed probe or the failed write, so a sharing violation on the file or
  one bad alias does not cost the others at that start. A file that is missing, over 64 KiB,
  malformed or from another version counts as no cache, so a new CLI probes every alias again. A
  full id starts with `claude-`, so a config value that starts with it is passed as written and
  never probed; an alias or id with any character outside ASCII letters, digits, `-`, `.`, `_` and
  brackets, or a leading `-` (which the CLI would read as a flag), is refused. `full_id` gives a
  session's model as a full id from a full id or a `routing.models` name, and `session_files` now
  refuses a spec whose model is anything else (`SessionError::ModelNotResolved`), so every command
  line carries a full id. `probe` starts the CLI through the supervisor in the Claude class with
  `--tools ""`, `--strict-mcp-config` and no config, `--setting-sources ""`, no settings file,
  `--no-session-persistence`, the subagent tools disallowed, the brain's environment allowlist and
  vendor memory, checkpointing and connectors off; it writes one user line, reads stdout to that
  turn's `system/init` within the init deadline, kills the process there with its stdin still open
  and waits up to 10 s for it to go. Tests: `models::tests` (the id rules, the lookup, which aliases
  are probed, the file per version and its caps, the refused data folders, a failed write that keeps
  the resolved aliases, the probe's command line and environment, the session refusal) and
  `eileen-stub-harness::it::models` (the first of two inits taken and a stub that would wait ten
  minutes killed within 5 s, one probe per version with the answer kept, and an init without a full
  id, a crash before the init and a silent stub each failing). `it::real_claude` now resolves the
  fast alias with the probe before its worker starts. Left for acceptance 6: the harness component
  calling `resolve` at start and `full_id` for each spec, the resolved id beside every recorded
  timing, `eileen bench brain`, and the job memory limit.
- `wp3/contract-shapes`: the comparison half of `cargo xtask contract-claude`.
  `eileen_harness::contract` gathers the shapes of stream-json lines, from a harness script's
  `event` lines or from a live run's stdout: each kind of line (its `type` with its subtype, a
  `stream_event`'s `event.type` or a control line's subtype), and every field's path with the JSON
  types it was seen with (integers, negative integers and floats apart), how many values it held and
  how many were objects. An object with a string `type` puts its other fields under that variant
  (`message<message>.content[]<tool_use>.id`), so a text answer and a tool call do not mix, and its
  `type` stays at its own path, so a union whose `type` is dropped, renamed or retyped drifts there.
  `compare` lists the drift between a script and its replay. Breaking, to check against `stream`: a
  field every recorded object that could hold it had and the replay left out, a field sent with a
  type the recordings never had, a recorded kind the replay never sent, a line that is not an event,
  and a cap. For review: a field recorded only as `null` that now has a value, new fields, variants
  and kinds. Presence is counted per object, so the `is_error` of one tool result among several is
  optional; a whole number in a float field is not drift; tool inputs and `tool_use_result` are
  recorded by type only, and `wire_tool_inputs` and `modelUsage` are keyed by data. Nothing is
  reported under an empty array, a variant one side never sent, a retyped value or an object that
  gained a `type`. A live run's output is untrusted: lines over `stream::MAX_LINE_BYTES` are not
  read, keys and variants are cut at 64 bytes, nesting at 16 levels, and a side keeps 256 kinds,
  1024 paths per kind and 8192 in all; a line, name or value that met a cap or had to change marks
  its side, which the comparison reports. The `stream_json_line` fuzz entry checks those bounds and
  that a side merged with itself shows no field drift. `contract::tests`: every script reads and the
  scripts agree on each shared field's type; they hold ten kinds of line, so `rate_limit_event`, the
  control lines, the hook and denial `system` lines and error results are not yet recorded; each
  kind of drift, unions, optional fields, merging, the opaque and data-keyed values, the caps and
  each drift's one-line text. Left: the runner that replays the scripts' prompts through the real
  CLI on the owner's PC, re-runs the approval cases and the skill-listing probe, and the harness
  binary that WP0's `contract-claude` dispatcher will call.
- `amend/worker-readiness-contracts` (`type: amendment`): the contracts half of section 6.5's
  worker readiness change, in a pull request of its own so the pinned `harness` module changes in
  its own reviewed diff, as #281 and #286 did. `WorkerEvent` gains `Ready { pid }` and
  `Refused { reason }`; `WorkerRefusal` names the two policy refusals, `EileenNotConnected` and
  `MemoryPathReported`, and carries no vendor text or path; `Init` loses `pid`, as section 3.3.3
  has said since #172. The other crates change only to compile: `stream::worker_events` takes no
  pid, the shared driver's `Output::Line` carries only the line, the simulator's and the tests'
  inits drop it, and the stub worker test takes the process id from `start`. No driver sends
  `Ready` or `Refused` yet, and the core still binds on `Init` and ignores both (`FIXME(#5)`):
  `wp3/worker-ready` moves the bind, answers refusals and holds hooks until `Init`. Tests:
  `eileen-contracts::it::wire` (both new variants and the init without a pid, on the wire) and the
  regenerated `contracts-harness` snapshot.
- `wp3/worker-ready` covers the worker readiness and refusal parts of acceptance 2 and the
  guard hold and memory-off cases of acceptance 8 (sections 3.3.3 and 3.3.8). The worker
  command `Start` gives one `Ready { pid }` before the first user line. A failed connection
  gives `Refused { reason: EileenNotConnected }` then `Exited`. A deadline gave only `Exited`
  until `wp3/worker-deadline`. `StartError::events` maps a failed start for both that command and
  `session::endpoints::run_worker`, so the two give the same inputs. The direct `start` call
  still returns its result without queuing a second copy.
  Only the first checked init reaches the core. A failed init on any turn gives the
  refusal and exit alone, even if the caller drops a read while the process is ending; a
  brain's failed check still gives only its exit. The types came first, in
  `amend/worker-readiness-contracts`. `eileen-stub-harness::it::worker`
  binds a session marked for the computer-use pool on readiness and runs the recorded
  skill call to completion. It also checks both startup failures, a lost connection on
  the second turn and a reported notes folder on either turn.
  The core binds once on `Ready` and gives a refused job its reason once, ignoring the
  exit that follows. Up to 64 `PreToolUse` requests across workers can wait for their
  own session's first init. The core keeps only the request and job and session ids, the
  file check's result and the deadline. It denies a call on overflow, after 10 s or when
  the session ends. `eileen-core::tests::jobs` checks these cases with a manual clock. A
  steer told after the bind but before that init sends its words alone and interrupts at the
  init, since the driver offers interrupts only from then on (`tests::steering` and the
  reference job model).
  `eileen-sim::it::world` checks the bind before init and the refusal before a bind. The
  core's other tests and its reference job model now bind on `Ready` too.
  The warm pool's lifecycle and backoff, approval routing and the harness component's
  endpoint wiring remain open. Every session still has memory off. The one retry with
  writes off for a native session and the notes version on `Ready` need WP7's amendment
  for `SessionSpec.memory`, `NoteWrites` and `NotesVersion` (section 3.3.13, D77).
- `wp3/git-snapshots`: section 6.5's git worktrees through the supervisor and in-place snapshot
  refs with restore, in `eileen_harness::git`. `Git` runs the user's `git` through
  `eileen_supervisor` with a deadline (30 s, or 300 s for a call over the whole index or
  working tree), from the environment the caller gives less its `GIT_` variables, with hooks
  pointed at an empty folder under the data directory, the file system monitor and submodule
  recursion off, and Eileen's name on its commits (`amend/git-quiet` below turned off the rest
  that a repository's settings can start). A snapshot is the one ref the core names
  (`refs/eileen/<job>`), created once: a
  commit whose first parent is `HEAD`, whose second, when there were uncommitted changes, is
  `git stash create`'s commit, and whose tree holds a manifest of the branch and the untracked
  files' names; the ref is written last, so it is whole or absent, and its parents keep both
  commits. Both calls refuse what `git stash create` would not record or a restore could not
  put back: a folder below the top of its working tree, a merge, rebase, cherry-pick or revert
  under way, a file marked assume-unchanged or a present one marked skip-worktree, and a
  folder or untracked file where the index tracks a file; `snapshot` also refuses a file
  staged for deletion but kept. `restore` refuses on another branch or when a file whose
  content no commit holds sits where it would write one (a staged new file the job left
  untracked, or an untracked change where `HEAD` has a file), keeps what it replaces as
  `<name>-replaced-<n>`, takes out of the index the files only the job's commits and index
  track so the reset deletes none of them, resets and applies the stash with its index, and
  names the untracked files that appeared since. `add_worktree` adds `WorktreeSpec`'s branch
  from its base; `remove_worktree` refuses a worktree with changes or untracked files and
  deletes its ignored files. Refs, branches and bases are checked before they reach a command
  line, paths must be absolute, standard output is capped at 4 MiB and standard error dropped.
  `git::tests` run the real `git` in temporary repositories: a clean snapshot and a second one
  of the same name, a restore of files, index and commit with the undo of that undo and a
  second restore, a moved branch, a detached checkout, a linked worktree, the refused
  subfolder, assume-unchanged and skip-worktree files, merge, file and folder swaps and kept
  staged deletion, a committed ignored file that stays, a staged new file, a deleted file,
  work inside a submodule with `submodule.recurse` set, `GIT_DIR` in the caller's environment,
  the refused names and paths, a worktree whose `post-checkout` hook does not run (and does for
  the user's own git), the hooks folder check and a `git` that never answers. Left: the
  harness component running these for a worker's `SessionSpec.worktree` and `snapshot_ref` and
  for `RemoveWorktree` and `RestoreSnapshot` (the shared driver still refuses a spec with
  either), the environment it gives `git`, and an absolute worktree path from the core, which
  builds a relative one today. A restore that fails between taking files out of the index and
  the reset (a lock held by another git, say) leaves the checkout half done, with
  `<name>-replaced-<n>` holding what was there.
- `wp3/component-workers`: the worker half of `wp3/worker-brain`. `eileen_harness::component`
  now runs the worker sessions the core starts (section 3.3.15's constructor, with the session
  registry and the process's `Redactor`; the core's `Jobs` joins it with
  `wp2/supervisor-callers`, which adds the registry). Each `WorkerCmd::Start` runs on a task of
  its own through `session::endpoints::run_worker`, so the endpoints open before every spawn and
  close after every end, and the core gets `Ready` with the new process's id, then the driver's
  events, with the trace context of the effect that started the session; a start with no process
  to drive gives `StartError::events`. `Cancel` sets the session's flag rather than queueing: a
  ready process is cancelled through its driver, and a session still starting (a cold start can
  take 30 to 111 s, and a recycle's restart counts) is dropped at once, which kills its process
  and closes its endpoints before `Exited` is sent; a ready process ignores the commands queued
  behind its cancel, so a recycle sent with it starts nothing. A cancel for a session that
  already ended is the core's clean-up after an exit and logs nothing. Other commands go through
  a channel of 16 that the component never waits on: a command that finds it full cancels the
  session, so the core sees an exit instead of a lost command, and a `Bind` the driver refuses
  cancels it too. At most 64 sessions run; a refusal's `Exited` is sent from a task of its own;
  a duplicate start or a command for no session is logged as `worker.fault`. Inputs the core's
  queue refuses are offered again every 20 ms until taken, never dropped, which the component's
  loop can afford because it never waits itself. At shutdown every task is aborted first, then
  all are awaited for up to 5 s in all. Brain effects are dropped until the brain half.
  `eileen-cli` wires `eileen_harness::unwired()`, the idle stand-in, until `wp2/s1-live` has the
  registry to give `component`. `eileen-stub-harness::it::component` runs it against the stub: a
  job from `Start` through `Bind` to its turn's end and a cancel, a refused `open` and another
  route, a failed connection followed by the core's cancel, a refused bind, a cancel during a
  start, a command past a full queue, a recycle followed by a shutdown, a cancel sent with a
  recycle, and a cancel during a recycle's restart, each with the fake registry's `open` and
  `close` calls checked in order, `close` checked as soon as the process has ended, and no input
  after the last one expected, so no session gives a second `Exited`. Brain effects are logged
  as unserved once, as the runtime does.
- `wp3/block-workflow-tool`: Claude Code 2.1.346 has a `Workflow` tool whose script starts
  subagents of its own, which v0.1 gives no session. `SUBAGENT_TOOLS` now names `Workflow` beside
  `Task` and `Agent`, so `--disallowedTools` denies it (the CLI's deny rules apply to a workflow
  call, per its workflows page, read 2026-12-13), `--tools` and `--allowedTools` never list it,
  and every session and the model probe set `CLAUDE_CODE_DISABLE_WORKFLOWS=1`, which the CLI
  reads at start. `session::tests::off_switches::no_session_gets_a_subagent_tool_or_a_workflow`
  checks all three for every session kind, and the stub's real spawn checks that a user's own `0`, in any
  spelling, is replaced.
- `wp3/cli-2-1-346-session-env`: the session settings of BUILD.md section 3.3.8, "Claude CLI
  2.1.346". Every session and the model probe set `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1`, so
  a `result` stays the end of the work the core counts it as, and `MAX_MCP_OUTPUT_TOKENS=25000`,
  so a user's lower value cannot push the CLI's spill line under the result budgets. The brain
  alone sets `DISABLE_AUTO_COMPACT=1`, leaving the core's recycle as the only thing that
  shortens its context, and its `eileen` server entry carries `"alwaysLoad": true`. The tests
  moved with the workflow test into `session::tests::off_switches`, which also checks that the
  librarian gets none of the brain's settings; a user's own copy of each variable, in another
  letter case, is replaced, and the stub's real spawn checks a user's `MAX_MCP_OUTPUT_TOKENS=5000`. The spawn test through
  `get_context_usage` waits for a recorded run against the real CLI.
- `wp3/parse-api-retry`: `system/api_retry` is now `Line::ApiRetry` (`stream::retry`), with the
  attempt, the retry limit, the delay, the HTTP status and the documented category, any other
  category kept and cut to `MAX_KIND_BYTES`; a line without its counts is malformed. The shape
  is the headless documentation's until a recorded run confirms it. It gives no worker or brain
  event yet, since BUILD.md section 3.3.8 leaves that event for WP3 to propose with a recorded
  line, but the brain counts it as the CLI being at work: a retry whose attempt rises within the
  CLI's own limit restarts the turn's 30-second silence interval, so the CLI's retry limit, not
  a repeated or replayed line, bounds how long retries keep a turn alive. The interval restarts
  when the line arrives, before the CLI waits `retry_delay_ms`, so a delay over about 25 seconds
  lets the stall fire before the next attempt, which is the fallback the plan wants for a slow
  brain. The other half of that rule, falling back to `routing.fallback_brain` rather than a
  spare on the same account after a `rate_limit` or `overloaded` retry, waits for the event or
  a stall reason that carries the cause to the core. Two seeds join the `stream_json_line`
  corpus, and the fuzz entry checks that a new cause is cut.
- `wp3/component-brain`: the brain half of `wp3/worker-brain`. With `HarnessConfig.brain` set
  (`BrainSetup`: the primary's route and full model id, and the fallback's when
  `routing.fallback_brain` differs), the component keeps the brain's `Primary`, `Spare` and
  `Fallback` slots (`component::brains`): the primary starts with the component, so it is warm
  by the first turn, and every other start, stop, recycle and promotion is the core's command.
  Each process gets the next instance number, from 1 and never reused, and a `ws_` id derived
  from the runtime's session id and the instance, with no clock or randomness, under which
  `run_brain` opens its endpoints; its spec is section 2.3's (the `brain` and `act` toolsets,
  the constructed allowlist, low effort) with the brain's prompt (`component/brain-prompt.txt`,
  under 1,500 tokens) and, after a recycle, the core's summary as a `[summary]` block after the
  CLI's dynamic boundary, so the fixed part stays cached and the summary reads as data. One
  task drives one process, with a channel of its own, which holds only the newest question (since
  `wp3/question-while-starting`; it queued every command before), and its `Exited` goes only after
  its endpoints and its channel are closed, so a question the core sends once it has the `Exited`
  finds the slot empty and is never lost; the `Exited` ends the one still waiting in it too (since
  `wp3/brain-exit-reasons`; an error `TurnDone` did before). A turn no process can take ends at
  once with an error `TurnDone` (instance 0 for an empty slot), and a stop while starting drops
  the start.
  A recycle stops the old process and starts the fresh one at once, so a turn sent after it
  waits for the fresh process. `Promote` hands the primary's place to the named process, which
  keeps its instance and sends a fresh `Ready` as the `Primary`; a promoted spare is replaced.
  Events reach the core under the trace context of the turn they answer, offered again every
  20 ms while its queue is full. Prior art read: LiveKit Agents' `llm/fallback_adapter.py`
  (commit 35ad2fe, Apache-2.0), which retries each request on the next model in a list, marks a
  failed one unavailable and checks it again in a background task. Nothing was copied. Eileen's
  split is different on purpose: the core, which sees the user and the clock, decides when to
  restart, promote or fall back (section 2.3's crash recycle, the rate-limit fallback), and the
  harness only carries it out, with an instance number on every event so a late answer from a
  process the core moved away from is dropped rather than spoken. Keeping warm processes in
  named slots, rather than retrying per request, is what lets a promotion answer the next turn
  with no cold start. `eileen-stub-harness::it::component_brain` runs it against the stub: the
  primary's two turns in their trace contexts, a turn for an empty slot and an unset fallback, a
  recycle, a stop and a recycle of the empty slot, a turn sent right behind a recycle, a promoted
  spare answering as the primary with a new spare and a fallback started, a stop while the brain
  starts (`driver-pending.ndjson`) and a brain that dies mid-answer (`brain-crash.ndjson`, new),
  the last two on worker threads as the runtime runs, each with the registry's `open` and
  `close` calls checked. Left for later: the core's own use of these commands (it sends `Turn`
  and `Interrupt` to the primary, and `Start` after a crash once `wp1/brain-recovery` merges);
  a core recycle must stop stamping turns with the instance it recycles (the core shows the part of
  a reply after `---hud---` since `wp1/hud-part`, and writes the `[addressee: unsure]` the prompt
  names since `wp1/brain-ignore`); and `eileen-cli` building `BrainSetup` from `routing` with
  `wp2/s1-live`.
- `wp3/session-grounds` (after the amendment `amend/session-grounds`): `SessionEndpoints::open`
  takes the session's `SessionGrounds`, which `session::session_grounds` builds from the same
  rules as its files: the working folder they start the process in, the environment the process
  gets without its two tokens (the registry keeps those), the job's folders (the working folder
  and a worktree's folder, once) and the learned-skill snapshot, the first plugin folder when
  the spec carries its manifest. The component builds them for each worker session and each
  brain instance; `run_worker` and `run_brain` pass them to every `open`, a recycled process's
  too. Built before `open`, they cannot fail: a working folder that is not UTF-8 is kept
  lossily, which `session_files` refuses before any spawn, and a worktree path as written,
  which the driver refuses today; the classifier reads a path that is not a full one as
  `Unknown`.
  Prior art read: OpenAI Codex's permission profiles (`codex-rs/protocol/src/permissions.rs`,
  commit b758c4ec54, Apache-2.0), whose sandbox keeps the writable roots symbolic and resolves
  them against the turn's working folder at each check. Nothing was copied. Eileen hands the
  concrete folders over once, from the code that builds the process, so the classifier stays
  pure and no second copy of the folder and environment rules can drift. Tests:
  `session::tests::grounds::the_grounds_hold_the_folders_and_environment_the_files_start_with_and_no_token`,
  `session::tests::grounds::the_grounds_of_a_relative_folder_lie_under_the_data_folder_with_the_snapshot_named`,
  `session::endpoints::tests::recycle_closes_before_reopening_the_same_worker_with_fresh_tokens`
  (both processes open with the same grounds) and
  `eileen-stub-harness::it::component::a_worker_opens_with_the_folder_and_environment_its_process_starts_with`,
  `it::component_brain::a_brain_opens_with_its_own_folder_and_the_brain_environment_without_tokens`
  and `session::tests::grounds::the_grounds_debug_shows_counts_and_no_folder_or_value`.
  Not here: a temporary folder of the session's own (a worker gets the user's `TEMP`, so a path
  there is `Elsewhere` and asked), and git and common directories, which section 2.12 finds by
  reading a `.git` file and `commondir` when the job starts: for a worktree Eileen makes, once
  the driver makes them (it refuses a worktree spec today), and for a user's checkout that is
  itself a linked worktree or a submodule, once a job's folder can be a repository (#5).
- `wp3/model-list`: the component resolves the model a session names (a name from
  `routing.models`, through its alias, or a full id) in that session's own task before its
  spawn, so Eileen's start never waits on the CLI and a stop or cancel still ends the wait.
  `HarnessConfig` gains `models` (`routing.models`, the default config's by default) and
  `claude_version`; `BrainSetup` now carries names. `component::model_ids` keeps what the run
  resolved behind a short lock of its own, so a name already resolved never waits, and runs
  one resolution at a time behind another, so sessions starting together ask the CLI once; a
  session asks only for its own alias, so one that fails never blocks another, and what a
  resolution finds is added to what the run knows. `models::resolve` asks the CLI for its own
  model list first (`probe_list`: one `initialize` control request, whose reply lists each
  alias with its `resolvedModel`, so no turn runs and no model is called), then falls back to
  the one-turn probe for the alias the list does not resolve (a CLI from before
  `resolvedModel`, or the stub). The probe is skipped when the list failed the way it would
  (no executable, the data folder, the start, the deadline). Only the alias and full id of
  each row are read; the account the same reply names is parsed with the rest into a value
  dropped once the rows are read, never kept, logged or traced. With no CLI version known,
  nothing is read from or written to `run/models.json`. A brain checks its route before it
  resolves. Prior art read: Zed's Claude Code adapter (`zed-industries/claude-code-acp`,
  `src/known-models.ts`, commit 37be4f3713), which reads the same rows through the Agent SDK's
  `initializationResult()`, and Codex's models manager (`openai/codex`,
  `codex-rs/models-manager/src/manager.rs`), which initializes its catalog when a session
  needs it, behind one refresh lock. Eileen keeps its per-version cache and full-id checks,
  resolves per alias rather than the whole catalog, and keeps the one-turn probe as the
  fallback. Tests: `models::tests::*` (the list's rows, the reply read alone, the list's
  command line, no version, what the run knows and the alias asked for),
  `component::model_ids::tests::*`, in `eileen-stub-harness`:
  `it::component::a_model_no_name_or_alias_resolves_gives_only_an_exit_and_opens_nothing`,
  `it::component::a_cancel_while_the_model_resolves_ends_the_session_with_no_endpoints` and
  `it::component_brain::a_stop_while_the_brains_model_resolves_ends_it_with_no_endpoints`,
  and the `hand-ready-models` seed of the `control_message` fuzz target, whose entry checks that every pair kept is one row's. Not
  here: the stub answering `initialize` with a model list (its script format is a contract
  type), a trace event for a list that failed when the probe then succeeded, fuzzing
  `read_list` itself, and a pause before asking the CLI again after a failed resolution.
- `wp3/session-jobs`: `HarnessConfig` gains `jobs`, the run's registry of jobs, which
  `session_files` puts in `SessionFiles::job` with the session's key (`JobKey::Session`), and the
  Claude driver starts each session's process with it,
  so the run's hook server and dispatcher, which check a caller against the registry, take the
  session's calls and its shim's as the session's own; the entry goes when the process does.
  `None` (the default) enters nothing, as for the stub drivers; the model probes, which serve no
  session, enter with no key. The runtime passes the run's registry in `wp2/run-brain`. Test:
  `eileen-stub-harness::it::worker::a_sessions_process_is_in_the_runs_jobs_under_its_key_while_it_lives`.
- `wp3/session-doing` (feature, a part of W1 order item 13): the harness records what each
  session is doing, so the dispatcher can give each tool call its origin. `HarnessConfig` gains
  `doing`, a `Doing`, whose clones are one record and whose `origin(session)` answers with the
  brain's turn and its authority or the worker's job. `BrainCmd::Turn`'s authority, which the
  component dropped, now reaches the brain's task. The record changes just before each line is
  written (a turn, a bind), when the core replaces a turn or takes it back, and on the `TurnDone`
  the task reads, a cancel, a stop and the task's end. From an interrupt on a brain has no origin
  until every turn sent before it has ended, so a call left from an interrupted ambient turn is
  refused, not taken for the addressed turn sent after it. A worker keeps its job through an
  interrupt.
  Prior art read: OpenAI Codex (`openai/codex` at `f3db1713`): `codex-rs/core/src/mcp_tool_call.rs`
  (`build_mcp_tool_call_request_meta`) puts the call's id and the turn's own metadata
  (`turn_metadata.rs`) in each MCP request's `_meta`, which it can because its loop makes the
  call. Taken: the turn is fixed by whoever ran it, never asked of the server's side. Better
  here: the Claude CLI makes Eileen's calls and says nothing of the turn, so the harness, which
  wrote the turn, keeps the record in Eileen's own process, and nothing on the pipe can claim a
  turn. Known limit: a call an interrupted turn sent just before its `result` can still be read
  from the pipe after that `result`, and is then taken for the next turn's. The CLI closes that
  gap itself: its `tools/call` carries `_meta["claudecode/toolUseId"]` (recorded in
  `docs/research/fixtures/wp3-approval/mcp-approve.json`), the id of the `tool_use` block the
  harness read in one turn. `wp3/late-calls` checks it. Tests: `doing::tests`,
  `component::brains::tests::a_question_not_wanted_any_more_has_no_calls_and_one_taken_back_is_never_due`,
  `eileen-stub-harness::it::component_brain::a_brains_calls_are_its_turns_and_nobodys_from_an_interrupt_until_that_turn_ends`
  and `it::component::a_job_runs_through_the_component_with_endpoints_open_only_while_its_process_lives`.
- `wp3/brain-shutdown-exit` (fix): a brain's task that the shutdown catches in the middle of a
  poll sees its commands close, stops its process and used to report an `Exited`, which the core
  would read as a crash. Now it tells the core nothing once its slot has gone with no stop
  ordered. CI's `windows-test` found it on #674, as an input after the last one read in
  `it::component_brain::a_brain_that_dies_mid_answer_exits_once_and_waits_for_the_core_to_restart_it`.
  Test: `component::brains::tests::a_process_that_ends_as_the_component_stops_tells_the_core_nothing`.
- `wp3/late-calls` (feature, a part of W1 order item 13, after `amend/call-tool-use-id`): closes
  the gap `wp3/session-doing` left. The brain's driver gives `Doing` the id of each `tool_use`
  block as it reads it, with the turn it is reading; the shim's bridge passes on the id the CLI
  put on the `tools/call` (`CallMeta::tool_use_id`), and `Origins::origin` takes it. A call
  whose id belongs to an ended turn has no origin, so "no, leave it" said over
  `jobs_control cancel` no longer cancels the job in the new turn's name, as far as the two
  assumptions below hold. The CLI writes a
  call's block before its turn's `result`, so an ended turn's ids are known by the time the next
  turn has an origin; an id not read yet is the current turn's, and nothing waits. The newest
  256 ids are kept for each brain. **Not recorded yet**, for the owner-run check of acceptance 3:
  that the CLI puts the id on every call (the one recorded is the `approve` call's, CLI
  2.1.304), and that an interrupted turn keeps that order. With no id, a late call
  counts as the current turn's, as before. A block that comes after its turn's `result` is still
  known as no later turn's when it is read between turns; once the next turn was sent, it ends the
  brain, which the core starts again. Better than waiting for the block, which would delay
  every call that overtakes it, and than Codex's stamped turn id, which needs the loop that makes
  the call to be one's own. A call with no id is still taken for the current turn's: refusing it
  would stop every tool if a CLI version dropped the id. Tests: `doing::tests`,
  `brain::tests::a_call_read_between_turns_is_not_the_next_ones`,
  `component::brains::tests::a_question_not_wanted_any_more_has_no_calls_and_one_taken_back_is_never_due`,
  `eileen-stub-harness::it::component_brain::a_brains_calls_are_its_turns_and_nobodys_from_an_interrupt_until_that_turn_ends`,
  `eileen-runtime::dispatch::server::tests::calls::a_call_it_does_not_serve_never_reaches_the_core`
  and `eileen-mcp::bridge::tests::a_call_passes_on_its_traceparent_its_id_and_empty_arguments`.
- A session on a CLI that may let a tool call past a failed guard is refused
  (`wp3/guard-floor`, with `amend/guard-cli-floor`). The guard blocks when Eileen does not answer
  only through `onFailure: "block"`, which the CLI reads from 2.1.295 on (its hooks page and its
  changelog), while the floor was 2.1.284 and only `eileen doctor` compared it. `MIN_CLI` is now
  2.1.295, and `check_init` compares `claude_code_version` first at every init of every worker and
  brain, before the model's first message. A version it cannot read is refused too, since nothing
  then shows that the guard blocks; every recorded init gives one. The version comes from the init
  and not from the located install, because the native installer's layout does not always give one
  and the CLI may update itself between the two. A worker whose first turn gives output before an
  init that can be read is ended too (`needs_init`), as a brain already was, so a line Eileen
  cannot parse does not skip the check; a failed `result` still passes, because it ends the job
  and can say that the sign-in is missing. A worker gives `Refused { reason: CliTooOld }`,
  which the core says as a sentence; a brain gives its exit, whose reason says so too since
  `wp3/brain-exit-reasons`, and the log has it. Not reproduced on a CLI between the two versions. Tests:
  `worker::claude::tests::a_cli_whose_guard_may_fail_open_is_never_bound`,
  `eileen-stub-harness::it::worker::a_session_on_a_cli_whose_guard_may_fail_open_is_killed_at_its_first_init`,
  `eileen-stub-harness::it::worker::a_first_turn_without_an_init_that_can_be_checked_ends_the_session`
  and `eileen-stub-harness::it::brain::a_cli_whose_guard_may_fail_open_stops_the_brain_before_its_text`.
- What the CLI says it did to its own session is logged (`wp3/stream-signals`). A worker's context
  can be compacted, and a plugin with the job's skills can fail to load, and until now both passed
  unseen: `system/compact_boundary` was an unknown line and `plugin_errors` and
  `mcp_server_errors` in the init were not read. The `stream::notices` module reads them, and the
  driver logs `worker.compacted` and `worker.load_failed`, for a worker and a brain. **Read**, on
  2026-12-23: the Agent SDK's message types, for the fields; claude-agent-acp
  (agentclientprotocol, `src/context-compaction.ts` at ddd49f4f), which shows a compaction as an
  update with an id and strips the CLI's framing from the summary; and ff-factory
  (`server/sessions.ts`), which reports the size before and after. **Taken**: the sizes and the
  trigger. **Better than**: showing or keeping the summary, which is the conversation itself; the
  log keeps numbers and plain identifiers, never the CLI's message, which can quote a path. An
  error the last init had is not logged again, since the CLI repeats its init every turn. Neither
  gives a contract event yet. **Not recorded yet**: both shapes are the documentation's. An
  `eileen` entry the CLI skips never reaches an init, because the readiness check ends that
  session first, so its reason is still not known. Tests: `stream::notices::tests`,
  `eileen-stub-harness::it::worker::what_the_cli_did_not_load_is_logged_once_and_each_compaction_when_it_happens`,
  `eileen-stub-harness::it::brain::a_brains_compaction_is_logged_and_a_refused_init_still_says_what_did_not_load`
  and two seeds of the `stream_json_line` corpus.
- `wp3/brain-exit-reasons` (feature, the code behind `amend/console`): Eileen says why she cannot
  answer, where she said "Sorry, I could not get an answer to that" to every cause. A brain's
  `Exited` carries a `BrainExit`, the core makes it a sentence and a fix (WP1-core.md), and the
  console prints both.
  - **How.** `DriverError::brain_exit` and `ModelError::brain_exit` list every error, so a new one
    has to choose its reason. The shared session keeps the error it is ended for until its exit,
    and `AnyBrain::stop` marks the exit as ordered before the kill. A turn's `result` that reports
    a sign-in failure ends the brain, with an init before it or none, since the CLI can stay up
    after one. It says so in a message first, which `wp3/worker-signed-out` tells from the model's.
  - **Put right on the way.** A start that failed before its process existed (no CLI, a refused
    spec) left no line in the log, for a worker either; now each one is logged once. And a turn
    still queued when its process ended, or sent to one already ending, got an error `TurnDone`
    just before the `Exited`, so a question asked while the brain could not start was closed before
    the reason came. A write that failed was logged twice.
  - **Read**, on 2026-12-24. For the causes: Zed's `LoadError`, with the title and the button it
    gives each (`zed-industries/zed` at 51241d45, `crates/acp_thread/src/acp_thread.rs` and
    `crates/agent_ui/src/conversation_view.rs`), Vibe Kanban's `ExecutorError`
    (`BloopAI/vibe-kanban` at 09576b3e, `crates/executors/src/executors/mod.rs`), Codex's
    `CodexErrorInfo` (`openai/codex` at 1c48bf80,
    `codex-rs/app-server-protocol/src/protocol/v2/shared.rs`), systemd's `ServiceResult`
    (`systemd/systemd` at e909a001, `src/core/service.h`) and the Claude Agent SDK's errors
    (`anthropics/claude-agent-sdk-python` at 6194733e, `src/claude_agent_sdk/_errors.py`). For a
    voice assistant on the same CLI: the one that `ethanplusai` publishes on GitHub (commit
    16e37bd8: `brain.py`, `server.py` and `preflight.py`). For what a signed-out CLI writes:
    claude-code-chat (`andrepimenta/claude-code-chat` at 24aae52b, `src/auth-detect.ts`) and
    openbot's test (`openbot-hub/openbot` at c771020e, `scripts/claude-ended-sign-in-e2e.ts`): both
    have a message of its own before the failed `result`, which is all that lesson 2 of
    `docs/research/2026-10-subscription-harnesses.md` records.
  - **Taken.** One closed list of causes beside the exit code, an ordered stop kept apart from the
    failures (systemd), and its own words and way out for each cause (Zed).
  - **Better than.** That voice assistant names an expired sign-in only, says of anything else that
    its language systems are down and to check the server's log, and gives up after the first of
    those or after three restarts in five minutes, until it is started again. Eileen names each
    cause and keeps trying with a backoff, so a new sign-in needs no restart of hers. Zed waits for
    a click on Retry, while someone who asked aloud may be at no screen.
  - **`eileen doctor claude`**, the fix of nearly every reason, reads `claude auth status` by its
    exit code, which that assistant saw pass for a sign-in that had expired. So its "yes" now says
    that, and what to run when Eileen says that nobody is signed in. The assistant reads the expiry
    in the stored credential instead, which Eileen never opens.
  - **Not recorded yet**: a signed-out CLI in Eileen's own session. The turn is played in the shape
    recorded elsewhere. Whether that CLI gets ready and stays up, and whether a process that was up
    before a new sign-in finds it, is not known; at worst one more question fails, and the process
    started after it finds the sign-in.
  - **Left.** The mark on that turn's message, and a worker with no sign-in, are
    `wp3/worker-signed-out`'s. A question that the user goes on with before the process's first init
    was still apologised for, until `wp3/question-while-starting`. That a question sent to the brain
    ends, whatever ends its process, is the simulator's invariant 19 since `wp1/question-ends`.
  - Tests: `eileen-stub-harness::it::brain::a_signed_out_cli_ends_the_brain_with_that_reason`,
    `it::brain::a_cli_that_is_not_there_is_the_reason_and_is_logged_once`,
    `it::brain::a_brain_not_ready_by_its_deadline_took_too_long`,
    `it::component_brain::a_turn_waiting_for_a_brain_that_never_gets_ready_ends_with_the_exit_that_says_why`,
    `it::component_brain::a_brain_that_cannot_start_says_why_and_logs_it_once`,
    `component::brains::tests::a_question_that_finds_the_process_ending_is_left_to_the_exit_that_says_why`,
    `component::brains::tests::a_process_that_ends_as_the_component_stops_tells_the_core_nothing`,
    `brain::tests::before_its_init_a_turn_takes_nothing_of_the_models`,
    `brain::tests::a_stop_while_it_is_being_killed_for_a_fault_makes_the_exit_an_ordered_one` and
    `cli::doctor::tests::a_signed_in_report_says_what_to_do_when_eileen_finds_no_sign_in`.
- `wp3/question-while-starting` (fix): a question that someone goes on with while the brain is
  starting is answered. She said "Sorry, I could not get an answer to that" to it.
  - **What was wrong.** When someone adds to a question, the core interrupts the one it sent and
    sends all of it as a new one. The component queued both for the process. But the CLI offers an
    interrupt only in a turn's `system/init`, so the first question was written, its interrupt was
    refused, and the whole question was refused as well, because the first was still being
    answered (`TurnInProgress`). Eight such additions in one start also filled the queue of 16,
    which ended the process.
  - **Now.** A slot holds the one question the core wants answered, not a queue of commands. A new
    question takes the place of the one before, and an interrupt leaves none, so while a process
    starts only the newest is kept and only that one is asked. The process's task then keeps the
    process in line with it, one turn at a time. A question that is replaced while it is being
    answered is interrupted once the CLI has begun it, which its driver now says
    (`brain::Heard::Begun`, at the turn's own init), and the next is asked after the `result` of
    the one before. On a CLI that offers no interrupt, the question waits for the answer before it;
    it was refused before. The slot holds a question until the next one comes, but not its words,
    which go as it is asked or with its process: they may come from a call, and of those nothing is
    kept (section 2.12).
  - **Read**, on 2026-12-24. For what the CLI does: claude-agent-acp
    (`agentclientprotocol/claude-agent-acp` at 05afa93d). Its
    `src/tests/interrupt-queued-prompt-integration.test.ts`, run against the real CLI with a
    scripted model, has an interrupted turn end with a `result` of its own
    (`error_during_execution`, `terminal_reason: "aborted_streaming"`), and the prompt queued behind
    it run next. Its changelog (#1618) and `src/steering-priority.ts` show that a prompt sent during
    a turn can be folded into that turn. For what waits at an interruption: Pipecat
    (`pipecat-ai/pipecat` at 7d96b511, `frame_processor.py`, `_start_interruption`), LiveKit Agents
    (`livekit/agents` at a1e3c415, `agent_activity.py`, `interrupt`) and Codex (`openai/codex` at
    1c48bf80, `codex-rs/tui/src/chatwidget/input_submission.rs` and `input_flow.rs`).
  - **Taken.** An interruption drops what waits, unless it is marked to be kept (Pipecat, LiveKit).
    Nothing is sent before the session is ready, and one turn is sent at a time (Codex).
  - **Better than.** claude-agent-acp writes each prompt at once, so for one it cancels it has to
    work out later whether an answer still comes (`pendingOrphanResults` and `orphanCommands` in
    `src/v1/acp-agent.ts`). Here a question that is replaced before it was asked never reaches the
    CLI, so it costs nothing and needs no bookkeeping. And an interrupt goes only to a turn the CLI
    has begun, so none is lost.
  - **Not recorded yet**, for the owner-run check of acceptance 3: the `result` of an interrupted
    turn in Eileen's own session, and what an interrupt does before the turn's init. The stub plays
    the worst case for the second, in which it does nothing. For the first, CLI 2.1.358 against a
    model played by a script on the same computer ended an interrupted turn with a `result` whose
    `is_error` is true, both while it wrote and during a tool call (2026-12-26). The core takes a job's
    turn that ended so for one that was stopped, and one without an error for one that was done.
  - **Left.** claude-agent-acp also has interrupted turns that end with no `result` at all, and
    others whose `result` comes late because the interrupt crossed the turn's start, which is when
    many of Eileen's now go out. Such a turn ends the brain after its 30 s of silence, as it did
    before. So this is the first thing for that owner-run check to look at: if the CLI does it to
    Eileen, an interrupted turn needs a shorter limit of its own. A worker takes no interrupt before
    its first init either.
  - Tests:
    `eileen-stub-harness::it::component_brain::of_the_questions_asked_while_the_brain_starts_only_the_newest_reaches_it`,
    `it::component_brain::a_question_taken_back_while_the_brain_starts_is_never_asked`,
    `it::component_brain::a_question_replaced_before_its_turn_begins_is_interrupted_once_it_has`,
    `it::component_brain::a_question_waits_for_the_one_before_it_when_the_cli_takes_no_interrupt`,
    `it::brain::an_interrupted_turn_runs_until_its_own_result`,
    `it::brain::a_turn_takes_no_interrupt_before_its_own_init`,
    `it::play::an_interrupt_during_a_delay_is_answered_at_once_and_ends_it`,
    `eileen-stub-harness::tests::an_interrupt_before_the_turns_init_ends_none_of_its_delays`,
    `eileen-harness::brain::tests::a_turn_begins_once_at_its_own_init`,
    `eileen-harness::component::brains::tests::a_question_not_wanted_any_more_has_no_calls_and_one_taken_back_is_never_due` and
    `component::brains::tests::a_question_that_finds_the_process_ending_is_left_to_the_exit_that_says_why`.
- `wp3/worker-signed-out` (fix): when nobody is signed in to the CLI, a job says so, and neither it
  nor the brain depends on the words the CLI has for it.
  - **What was wrong.** Before its first init, a worker was ended at the first thing the CLI wrote.
    A CLI with no sign-in may write a message and a failed `result` there, and no init. So the
    `result` was not read, and Eileen said that "the worker stopped before it finished". Where the
    `result` was read, for the brain too, only its words and a status of 401 told a missing sign-in,
    and those words have changed with the CLI's version before.
  - **Now.** The CLI marks the message it writes when a call to the model fails with the cause
    (`error` on the `assistant` line). The parser gives such a message as `Line::CallFailed`, with
    the cause and its words, so it is no narration, and it ends no session before the init. The
    shared session logs the cause and keeps both until the turn's `result`, or until the turn goes
    on, and `stream::sign_in` judges that `result` by the cause, the HTTP status and the words, in
    one place for the brain and workers.
  - **What must not pass for it.** A mark alone does not make a message the CLI's own: it has to be
    text and nothing else, under `<synthetic>` where a model's name stands. Anything else is the
    model's, and ends a session that gave no init, as does a message that the CLI did not mark,
    which the brain let through before. And only the CLI's own words tell a missing sign-in: the
    `errors` that a `result` can list instead quote other programs, and `gh` says "not logged in"
    too. Before its init, any failed `result` ends a worker's job. It ends a brain's process too,
    but only one for a missing sign-in is told as the reason.
  - **Read**, on 2026-12-24: claude-agent-acp (`agentclientprotocol/claude-agent-acp` at 05afa93d:
    `src/result-end.ts`, `src/message-filters.ts` and `src/session-failure-extension.ts`) and the
    vendor's Agent SDK, which names the mark (`AssistantMessageError` in
    `src/claude_agent_sdk/types.py`, `anthropics/claude-agent-sdk-python` at 6194733e, with six
    values; the TypeScript SDK's reference lists more, `oauth_org_not_allowed` among them).
  - **Taken**, from claude-agent-acp, how a message of the CLI's own is told, and the cases in which
    the mark alone is wrong. A 403 is marked as a missing sign-in, but a firewall or an access rule
    gives one too, and a new sign-in helps only with a revoked one, which the words name. An expired
    sign-in can be marked `invalid_request`, and then "run /login" tells it. And the words of a
    usage limit can name `/login` as well, which their opening ("You've hit your") tells.
  - **Better than.** There the words, the mark and the status are read in three files, each for a
    purpose of its own, and one of them goes by the words alone. Here one function gives one answer,
    and its table of cases is its test.
  - **Not recorded yet**: a signed-out CLI in Eileen's own session, as for the brain.
  - **Left.** The causes that are about the account, and not about a sign-in, are
    `wp3/account-reasons`'. A worker whose CLI writes nothing for its first prompt, or no `result`
    after such a message, had no deadline, as the brain has one: that is `wp3/worker-deadline`'s.
    And a marked message of a helper agent would count as the session's own: no
    session has helper agents in v0.1, and whoever gives it some has to tell their messages apart
    anyway.
  - Tests: `eileen-stub-harness::it::signed_out::a_signed_out_cli_fails_the_job_with_that_reason`,
    `it::brain::a_signed_out_cli_ends_the_brain_with_that_reason`,
    `it::brain::a_failed_call_that_is_no_missing_sign_in_is_not_told_as_one`,
    `eileen-core::tests::jobs::a_signed_out_worker_fails_its_job_once_and_eileen_says_so`,
    `eileen-harness::stream::sign_in::tests::only_a_missing_sign_in_is_one`,
    `stream::retry::tests::a_message_marked_with_a_failed_call_is_the_clis_own`,
    `stream::tests::an_auth_failure_in_the_result_becomes_auth_failed`,
    `worker::claude::tests::failed_turn::a_failed_turn_is_judged_by_the_cause_of_the_message_before_its_result`,
    `brain::tests::before_its_init_a_turn_takes_nothing_of_the_models` and five seeds of the
    `stream_json_line` corpus.

- `wp3/account-reasons` (feature, the code behind `amend/account-reasons`): when Claude does not
  serve the account that is signed in, a question and a job both say which of four reasons it is.
  - **What was wrong.** With an unpaid bill, an account on hold or one that has to be verified, a
    question got "Sorry, I could not get an answer to that" and a job "the worker reported an
    error". An organization that takes no subscription sign-in was told as nobody being signed in,
    and the check offered for that then found that somebody is.
  - **Now.** `stream::sign_in` tells from the CLI's mark alone which causes are the account's:
    `billing_error`, `account_on_hold`, `verification_required` and `oauth_org_not_allowed`. The
    shared session is killed at the failed `result` that follows such a message, as it is for an
    init that fails a check. A worker gives `Refused` with the problem in place of its `TurnDone`,
    and a brain's `Exited` has it. The CLI can stay up after such a turn, and nothing else would
    end the brain and say why.
  - **Read**, on 2026-12-24. The vendor's list of errors (code.claude.com/docs/en/errors) and its
    Agent SDK's types (0.3.358, `SDKAssistantMessageError`), which have `verification_required`
    where the documentation does not. claude-agent-acp (`agentclientprotocol/claude-agent-acp` at
    05afa93d, `src/session-failure-extension.ts`), Archon (`coleam00/Archon` at 4b8f3497,
    `packages/providers/src/claude/failure.ts`) and teamclaude (`KarpelesLab/teamclaude` at
    644ab8d4, `src/account-refusal.js`). And two under copyleft licences, which nothing is copied
    from: agent-console (`cyl-castillo/agent-console` at 736c9edb, `src/lib/turnFailure.ts`) and
    InvenTree-Importer (`MitchReyno/InvenTree-Importer` at ed40c65d,
    `contracts/src/session-failure-text.ts`).
  - **Taken.** Only the mark decides, so a new wording changes nothing (Archon). The account is
    refused and not the request, so nothing is tried again on it (teamclaude). Nobody is told to
    sign in to the same account again over a bill or a hold (agent-console).
  - **Better than.** claude-agent-acp and Archon count the four as a limit, a sign-in or an access
    that is missing, and advice that goes by that is wrong: Archon's is to sign in again, or to
    wait. The last two name the causes (agent-console all but an account to verify), but not what to
    do about a bill or a hold. Eileen answers a question with both, aloud, and fails a job with the
    cause in plain words.
  - **Not recorded yet**: none of the four in Eileen's own session. The stand-in plays them in the
    shape of a missing sign-in, with the words that the vendor's list has. It has none for an
    account to verify, so those are made up.
  - **Left.** A used-up plan (`rate_limit`) still has no words of its own, for a question or a job.
    A CLI that refuses to start can say why in a `result` of its own (`startup_failure_reason` in
    the SDK's types), which Eileen does not read, so such a start is told without its reason. One
    that marks its message and then exits with no `result` is told as a CLI that stopped: the log
    alone has the cause. And BUILD.md also ends a job at its last `api_retry`, which nothing here
    does: that line announces one more try, which may go well, and a failed `result` follows if not.
  - Tests:
    `eileen-stub-harness::it::signed_out::an_account_the_vendor_does_not_serve_ends_the_session_with_that_reason`,
    `it::component::a_job_whose_account_is_not_served_is_refused_then_exits`,
    `it::brain::an_account_the_vendor_does_not_serve_ends_the_brain_with_that_reason`,
    `it::brain::a_failed_call_that_is_no_missing_sign_in_is_not_told_as_one`,
    `eileen-harness::stream::sign_in::tests::four_causes_are_a_problem_of_the_account`,
    `stream::sign_in::tests::only_a_missing_sign_in_is_one`,
    `stream::tests::every_documented_retry_cause_is_named_and_others_are_kept_short`,
    `worker::claude::tests::failed_turn::a_failed_turn_is_judged_by_the_cause_of_the_message_before_its_result`
    and `worker::claude::tests::a_refusal_survives_a_dropped_wait_for_the_process_to_end`.

- `wp3/worker-deadline` (feature, the code behind `amend/account-reasons`): a job that Claude never
  begins is ended, and the user hears that the worker took too long to start.
  - **What was wrong.** A worker had a deadline until it was ready and none after it. When its CLI
    took the job and wrote nothing, the job ran until the user cancelled it. A worker that was not
    ready in time failed its job with "the worker stopped before it finished". And jobs that start
    together take turns at the lookup of their model, so with a CLI that hangs each was told only
    after the one before it.
  - **Now.** A job has the init deadline (120 s) from its line to its first init, which the CLI
    writes before it calls the model. Past it the session is killed and gives `Refused` with
    `TimedOut`, then `Exited`. So does a start that is not ready in time, and one whose model was
    not looked up in time, with no more than the deadline spent on waiting for its turn. Once a job
    has begun it may be silent while its tools work, and a session may wait for its job for as long
    as it is kept. A failed `result` with no init does not end the wait: the core still waits for a
    turn that the user added, and ends the session if there is none.
  - **Read**, on 2026-12-24: OpenClaw (`openclaw/openclaw` at 6fbc7b6a:
    `src/agents/cli-watchdog-defaults.ts`, and `execute-plugin-watchdog.ts` and `reliability.ts` in
    `src/agents/cli-runner`), Archon (`coleam00/Archon` at a578c9e7,
    `packages/providers/src/claude/provider.ts`), OpenResearch (`alphaXiv/OpenResearch` at d2979371,
    `crates/agents-claude/src/driver.rs`), rabbithole (`shlokkhemani/rabbithole` at 5633597a,
    `src/node/bridge/agents/claude.js`) and cli-agent-mcp (`shiharuharu/cli-agent-mcp` at b988ccbb,
    `src/cli_agent_mcp/shared/invokers/base.py`). goose (`block/goose` at 250d77de,
    `crates/goose/src/providers/claude_code.rs`) has no deadline there, and the vendor's own Python
    SDK (`anthropics/claude-agent-sdk-python` at 6194733e, `_internal/query.py`) has some for its
    control requests, `initialize` among them, and none for a turn.
  - **Taken**: a deadline of its own for the first sign of a turn, apart from any limit on silence
    later, as in Archon (60 s) and OpenResearch (120 s).
  - **Better than.** In all of them a hook's line or a notice ends that wait, and in cli-agent-mcp
    the init does not. Here only the init does, which says that this session took the job, with the
    tools and the servers that it should have. OpenClaw's one limit runs through a whole job, so it
    has to know of every tool and background task to tell work from silence.
  - **Not recorded yet**: a real CLI that hangs there. The stand-in plays one.
  - **Left.** A job that never began has changed nothing, so a fresh session could try it before it
    fails, as cli-agent-mcp and OpenClaw do. And on Windows the clock runs on while the computer
    sleeps, so a long sleep right after a job was given ends that job with this reason, as it does
    a question to the brain, also when the CLI wrote its init before and nobody read it. OpenClaw
    gives that time back.
  - Tests:
    `eileen-stub-harness::it::first_turn::a_worker_that_takes_its_job_and_writes_nothing_took_too_long_to_start`,
    `it::first_turn::only_a_job_that_has_not_begun_has_a_deadline`,
    `it::first_turn::a_first_turn_that_failed_with_no_init_leaves_the_next_its_deadline`,
    `it::first_turn::a_deadline_that_one_session_missed_is_not_the_next_ones`,
    `it::worker::a_failed_connection_or_a_missed_deadline_is_told_before_the_exit`,
    `it::component::a_start_that_fails_with_a_reason_is_refused_then_exits_and_its_endpoints_close`,
    `it::component::a_model_lookup_that_never_ends_took_too_long_to_start`,
    `eileen-harness::component::model_ids::tests::a_name_waits_no_longer_for_other_resolutions_than_for_one_of_its_own`
    and
    `eileen-harness::session::endpoints::tests::a_start_error_the_user_can_be_told_is_refused_before_its_exit_and_others_only_exit`.

- `wp3/service-events` (feature, the code behind #1410): a session says when a call
  to the model gets no answer, and why, so that the core can tell the user.
  - **What was wrong.** The CLI's retry lines gave no event, and a turn that failed came to the core
    without a reason. A plan whose limit is used up, a computer that is offline and a vendor that is
    overloaded were all the same to it.
  - **Now.** `stream::service` judges the lines of each session, for the brain and for a worker, and
    the driver gives a `Service` just before the line that says it: for each call that is tried
    again, with the CLI's wait before that; once, when one gets through, which can be long before
    the first word of the answer; and at the end of a turn whose call the CLI gave up. The core does
    nothing with it yet. Only the CLI's marks, its HTTP status and its own words count, never the
    model's.
  - A refused call (`rate_limit`, or status 429) is the plan's limit while a window that the
    session's `rate_limit_event`s reported as `rejected` has yet to reset, or when the CLI's words
    name a limit. Any other is a burst of calls that the vendor turns away for a moment, and
    `Busy`, as are 408 and 409, which the vendor's own libraries try again. A window that usage
    credits pay for refuses nothing, and none does once a call got through: a session can go on with
    another model than the one whose limit is used up, and no event says so. The windows of one
    model family are kept too (`PlanWindow::OneModel`); they were `Unknown` before.
  - A call that never reached the vendor is marked `unknown` on its retry line, with no HTTP status,
    and one that was sent and got no response in time has `no_response` there. When the CLI gives
    such a call up, its message can have any mark, so without a status of its own it failed for what
    the tries before it did. A certificate that is not trusted is not tried again, and there only
    the words say it.
  - A network that swallows calls without a word gave no retry line for about three minutes, the
    CLI's own wait for the first byte, so the brain's 30 seconds of silence ended the question with
    the wrong reason. A brain now sets that wait to ten seconds
    (`CLAUDE_STREAM_FIRST_BYTE_TIMEOUT_MS`), the least the CLI takes, which it lengthens by one for
    each 32 KB it sends. It holds for a call's first try only: the CLI gives the next one ten
    minutes, which the core will not wait for, and until it knows better the silence still ends that
    question. A job keeps the CLI's own.
  - The CLI ends a message that was cut off as it ends any other, with a `message_stop` "before the
    turn ends", so one can come after the retry line or after the CLI's last word on the call. The
    three lines that end a block or a message are `Line::PartialEnd` and say nothing of a call. When
    the last try had begun to answer and then broke off, only the CLI's words say that the
    connection was lost, stalled, or slept with the computer.
  - A call can fail in the middle of its answer. Until a block of the message was complete, a thought
    included, the CLI asks for all of it again, and the words that came would be told twice. The
    failed call says so (`starts_over`), and the end that `stream::streamed` puts after a text is
    left out there. After a complete block the model goes on from what it has. What came between two
    tries is counted from the last one, so only a try that gave words says it.
  - A retry starts the brain's 30 seconds of silence again when the core was told of its cause, but
    not in a turn that was interrupted. The next question waits for that turn's end, and a CLI that
    goes on with its tries in spite of the interrupt held it for up to three minutes. For a cause
    that the core is not told of, nothing else would end the question before the CLI gives up. The
    attempts of each call of a turn count from one: those of a later call counted as repeated lines
    before, and could end a brain at work.
  - **Read**, on 2026-12-25. The vendor's pages on
    [errors](https://code.claude.com/docs/en/errors) and
    [retries](https://code.claude.com/docs/en/headless#handle-api-retries), and its Agent SDK's
    types (0.3.358: `SDKRateLimitInfo`, `USAGE_LIMIT_ERROR_PREFIXES`). claude-agent-acp
    (`agentclientprotocol/claude-agent-acp` at 05afa93d, `src/quota-status.ts` and
    `src/session-failure-extension.ts`), takt (`nrslib/takt` at 111e0282,
    `src/infra/claude/executor.ts`), hello-halo (`openkursar/hello-halo` at 7214f228,
    `api-retry.ts` and `stream-processor.ts` in `src/main/services/agent`), Cherry Studio
    (`CherryHQ/cherry-studio` at e509dd3f,
    `src/main/ai/agentSession/AgentSessionRuntimeService.ts`) and Orca (`stablyai/orca` at 6a13c380,
    `src/main/claude/structured/journal/claude-usage-limits.ts`).
  - **Taken.** The mark alone does not tell a used-up plan from a burst, the event does, and the time
    that counts is the last reset of the windows that are used up (claude-agent-acp). A rejected
    window that credits pay for is no refusal (takt). A failed call is a state, which ends with the
    first line of an answer, before any of its text (hello-halo; Cherry Studio waits for a part of
    the answer).
  - **Better than.** claude-agent-acp and Orca need the event for the turn that failed, and the CLI
    sends one only when something about the window changed. Here a window that refused calls refuses
    them until its reset. And the CLI can write its message with no event at all, so its words are
    read too, but not their time: they give an hour in the computer's own zone and no day.
  - **Not recorded yet**: none of these lines in Eileen's own session. The stand-in plays them in the
    shapes of those pages.
  - **Left.** The plan's usage does not reach the core yet (`wp3/plan-usage` does that). What becomes
    of the words before a `starts_over` is the core's to say. hello-halo takes them back at the retry line, which words that were spoken do
    not allow.
  - Tests: `eileen-harness::stream::service::tests::*`, `stream::plan::tests::*`,
    `worker::claude::tests::failed_turn::why_a_call_failed_comes_just_before_the_line_that_says_it`,
    `brain::turn::tests::a_retry_line_restarts_the_silence_interval`,
    `brain::tests::a_retry_line_of_an_interrupted_turn_is_no_progress`,
    `brain::turn::tests::a_retry_line_the_core_was_not_told_of_is_no_progress`,
    `session::tests::off_switches::only_the_brain_gives_up_soon_on_a_call_that_gets_no_answer_at_all`,
    `eileen-stub-harness::it::service::*`,
    `it::component_brain::a_call_that_got_no_answer_is_told_in_its_turns_context` and
    `it::brain::a_failed_call_that_is_no_missing_sign_in_is_not_told_as_one`. The `stream_json_line`
    target reads each line as a session does, before and after a call that was refused, with three
    new seeds.
- `wp3/missing-cli` (feature, the code behind #1410): a job whose CLI is not there says so. A brain
  that finds none says "I can't find a Claude Code that I know how to start" and offers
  `eileen doctor claude`. A worker gave only `Exited`, and its job failed with "the worker stopped before it
  finished". Now `refused_start` judges a start that failed as `StartError::brain_end` does for a
  brain, and a failed lookup of the model's name, which comes before the session and uses the same
  CLI, goes through it too. Both give `Refused { reason: CliNotFound }`, then `Exited`.
  Tests: `eileen-stub-harness::it::component::a_cli_that_is_not_there_is_refused_then_exits`,
  `eileen-harness::worker::claude::tests::a_worker_without_a_located_cli_refuses_to_start` and
  `eileen-harness::session::endpoints::tests::a_start_error_the_user_can_be_told_is_refused_before_its_exit_and_others_only_exit`.
- `wp3/plan-usage` (feature, BUILD.md section 2.3, "Plan usage" and "When answers begin to cost
  extra"): the core hears how much of the plan is used, and that credits pay for an answer.
  - **What was wrong.** The driver read each `rate_limit_event` and gave the core nothing. So the core
    could not know that a limit was used up before a call was refused, nor that the vendor went on
    and billed for it, and `anticipation` never had the percentage that it asks for.
  - **Now.** The driver gives a `RateLimit` for each event, as it comes, so before the end of the
    answer that credits paid for. `stream::Plan` has the account's windows for all sessions, since
    each hears of one window at a time and only when something about it is new to that session. The
    window that counts one model alone stays with the session: another one can have another model.
    An event without a percentage leaves the one that was known until the reset. One that is about
    the credits and no window of the plan (`overage`), or about a window that the driver doesn't
    know, says that they pay too, with no time, since only the limit's own reset would be one.
    `PaidCredits` has room for one limit. So an event about the window of one model tells of that one
    when credits pay for it, and any other event of the plan's own first: each has its own reset.
  - Such an event is no sign of life: it does not restart the brain's 30 seconds of silence.
  - Read first: claude-agent-acp (agentclientprotocol/claude-agent-acp at 05afa93d,
    `quota-status.ts`) keeps the windows for each session, so a new one knows nothing of a limit that
    the others ran into. Better here: one record for the account.
  - **Left.** The plan's two windows are told as one limit, until the later reset. A restart begins
    with an empty record until the next event. A limit that ends before its reset, as when the user
    moves to a bigger plan, counts as paid for until an event about the same window comes (BUILD.md
    section 3.3.8).
  - Tests: `eileen-harness::stream::plan::tests::sessions_share_the_plans_windows_and_not_the_one_of_their_model`,
    `eileen-stub-harness::it::service::a_brain_tells_of_paid_credits_before_the_end_of_the_answer_they_paid_for`
    and `it::service::two_workers_share_what_they_hear_of_the_plan`.

- `amend/session-input` (`type: amendment`): two ways into a session that went past Eileen, found
  while an agent on a Mesh node was reviewed.
  - The CLI gives a session under `dontAsk` what the user's other Claude sessions send it, as a turn
    of its own. Every session's settings refuse that (`crossSessionInbound`).
  - The CLI reads `@path` and a leading `/` in a user line. Every line says `client_composed` now, so
    a text that holds one is only text. The path guard would not have seen the read.
  - Not tried against the real CLI. Its documentation gives both, for versions older than the oldest
    one that Eileen accepts.
  - Tests: `session::tests::no_session_takes_messages_from_the_users_other_sessions`,
    `worker::claude::tests::a_user_line_has_the_shape_the_contract_test_wrote` and the three
    snapshots of the settings.

- `amend/gone-flag` (`type: amendment`): a session could outlive the component that started it.
  Found while a Mesh node, which can drop its component, was reviewed.
  - **What was wrong.** Every session runs on a task of its own, and tokio lets the task of a
    dropped handle run on. A component that is told to end aborts them all first. One whose own task
    was aborted or panicked left them running. The CLI of a session that was still starting then ran
    until the start's own deadline. A ready one ended by itself, but not while it had an event for
    the core's queue and the queue took none, and that wait has no deadline.
  - **Now** the component holds each task in an `AbortOnDropHandle`, whose drop aborts it, so its
    sessions end with it however it goes. A shutdown still aborts them all and then waits for them.
    It goes through one list for both, and the channels to the sessions stay open until they have
    ended. The brain's slots go as soon as their tasks are aborted, as before, so that a process
    which ends by itself in that moment still tells the core nothing.
  - **Read**, on 2026-12-24: tokio-util's type of that name (`tokio-rs/tokio` at 1aa0232a:
    `tokio-util/src/task/abort_on_drop.rs`), Codex, which holds the task of a turn in it
    (`openai/codex` at e5704dc1: `codex-rs/core/src/state/active_turn.rs`), and Zed, where a tokio
    task ends with the task that waits for it (`zed-industries/zed` at 51241d45:
    `crates/gpui_tokio/src/gpui_tokio.rs`).
  - **Taken**: the type and its name. It is five lines here, because no crate uses `tokio-util` yet.
    tokio's own `JoinSet` would end its tasks too, but it starts them itself, so `clippy.toml` bans
    it.
  - Tests, each with the component's own task aborted:
    `eileen-stub-harness::it::component::a_component_whose_task_is_aborted_leaves_no_session_that_is_still_starting`,
    `it::component::a_component_whose_task_is_aborted_leaves_nothing_that_waits_for_the_cores_queue`,
    `it::component_brain::a_component_whose_task_is_aborted_leaves_no_brain_that_is_still_starting` and
    `it::component_brain::a_component_whose_task_is_aborted_leaves_no_brain_that_waits_for_the_cores_queue`.
    For the slots at a shutdown, `eileen-harness`'s
    `component::brains::tests::as_the_component_stops_the_slots_go_and_their_tasks_are_still_waited_for`.

- `amend/worker-shell-env` (`type: amendment`): a worker's command runs in the folder it was judged
  in. Found while the shell commands of agents on another computer were built.
  - **What was wrong.** The runtime looks every path of a call up from the session's own folder. The
    CLI lets a `cd` carry over: a foreground `Bash` command that ends well inside the working
    folders leaves its folder to the commands after it
    ([its tools reference](https://code.claude.com/docs/en/tools-reference), read on 2026-12-24).
    No worker has a shell yet. With one, a `cat x` after `cd sub` would open `sub/x` while `x` was
    judged. Following the folder would not be enough, since two calls can be judged at once before
    either has run.
  - **Now** every worker gets `CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR=1`, the CLI's own switch for
    going back after each command. `cd sub && cat x` in one call works as before.
  - `git status` and `git diff` are to run without asking. Both write the repository's index as
    they end, and git then runs its `post-index-change` hook. `GIT_OPTIONAL_LOCKS=0` stops the
    first. The second asks for its lock without looking at that (git v2.51.0, `builtin/diff.c`,
    `refresh_index_quietly`), and `diff.autoRefreshIndex=false` stops it. Tried with git 2.54 in a
    repository with such a hook: each ran it once before, and neither does now.
  - The price of the last one, tried there too: a file that was written again with the same contents
    is listed by `git diff --name-only`, `--name-status` and `--raw`, and `git diff --quiet
    --no-ext-diff` ends with 1, until the next `git add` or commit. Before git 2.46 `--quiet` and
    `--exit-code` do so by themselves (read in v2.43.0, `diff.c`). `git status` and the text of
    `git diff` stay right.
  - Test: `session::env::tests::a_worker_s_command_runs_where_it_was_judged_and_git_writes_nothing_beside_it`.
    Not tried with the real CLI.
- `amend/hook-words` (`type: amendment`): the guard's answer to `PreToolUse` can bring words for the
  model (sections 2.5, 2.20 and 3.3.3, decision D109). Nothing says any yet: the Mesh node does so
  in a pull request of its own.
  - **What was missing.** An agent in the middle of a task could not hear that the user's bypass
    mode began or ended. The CLI would read a user line in the turn that is under way, with one
    result for both ([Agent SDK](https://code.claude.com/docs/en/agent-sdk/typescript#sdkusermessage),
    `priority`), so Eileen holds one back until that turn is over. And a decision's reason reaches
    the model only when the call is refused.
  - **Now** `HookDecision::Tell { words }` decides nothing and says something, and `Ask` has `words`
    of its own. A `deny` needs none, since the model reads its reason. `loopback/hooks.rs` writes
    the words as the CLI's `additionalContext`, whole or, when there are none or more than 1,000
    characters, not at all: a part of them could say something else. The log then says for which
    session. They stand inside the decision, so whatever hands a decision on hands them on too.
  - **A known limit: words can be lost.** The endpoint gives a call its own `deny` when no decision
    came in time. One that comes later is dropped with its words, and nobody is told. So words count
    as said only when the result of their call has come and is not that `deny`. Until then whoever
    has them says them again with the next call.
  - **Which CLI.** The field works for `PreToolUse` since 2.1.9, and since 2.1.110 also when the
    call fails ([changelog](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md)). The
    oldest CLI that Eileen takes is 2.1.295.
  - **Read**, on 2026-12-25, how others tell a model that what it may do has changed. Codex
    ([`permissions_instructions.rs`](https://github.com/openai/codex/blob/f8cc658d46/codex-rs/prompts/src/permissions_instructions.rs),
    [its tests](https://github.com/openai/codex/blob/f8cc658d46/codex-rs/core/tests/suite/permissions_messages.rs))
    adds a message of its own to the next turn, and none when nothing changed. Gemini CLI
    ([`setApprovalMode`](https://github.com/google-gemini/gemini-cli/blob/65067659da/packages/core/src/config/config.ts#L2837))
    writes its system prompt anew. opencode
    ([`instruction-state.ts`](https://github.com/sst/opencode/blob/16cf4bee32b7d609fbd7e6116464d10e2fff60dc/packages/core/src/session/instruction-state.ts))
    keeps what the model was last told, compares before every request, and says only what differs, so
    its model hears it in the middle of a turn.
  - **Taken**: opencode's rule that a change is said once, by whoever knows what was said last, and
    in a turn that is under way. **Better than** a message for the next turn: the first call after a
    change brings the words, so the agent hears of it when it matters, and no turn begins for it.
  - **The stub** asks the guard about a `permission_request` line, by the session's own settings
    file and environment, and writes the CLI's `hook_started` and `hook_response`, which hold the
    answer as it came. `it::guard` reads the words there. About an answer it is as strict as the
    CLI, by [its page](https://code.claude.com/docs/en/hooks#http-response-handling) and the recorded runs:
    the hook must be registered as `session.rs` does, its timeout is for the whole exchange, an
    answer with nothing in it decides nothing, and one that is not the output of such a hook stops
    the call. With no decision only a tool that `--allowedTools` lists runs, as in
    `pr-unlisted-dontAsk`, and in the CLI's bypass each that `--disallowedTools` does not name.
    What the CLI keeps back by itself, as a write to `.git` or an `rm` of a home folder, the stub
    lets run. That and what else differs stands in `guard.rs`.
  - **Not seen yet**: what a real CLI does with the field beside an `ask` that `approve` then
    answers. Its page gives the field for every decision. The owner-run contract test
    (`wp3/approval-contract`) should look.

- `amend/bypass-session` (`type: amendment`): a worker's session goes into the CLI's own bypass
  while the user's bypass mode covers it, and back (sections 2.5, 2.20 and 3.3.8, decision D109).
  Nothing starts such a session yet: the Mesh node does so in a pull request of its own.
  - **What was missing.** Eileen pins `dontAsk`, in which the CLI denies by itself what no yes of
    Eileen's reaches: writes to paths it protects and the deletions it holds critical ([permission
    modes](https://code.claude.com/docs/en/permission-modes)).
  - **Now** `SessionSpec.bypass` says that a session starts under the mode. Every spec made today
    says no, and snapshots of the arguments, the settings, the MCP config and the environment show
    that such a session starts with what it did before, but for the one variable that every session
    gets now (mods, below). One that says yes gets every built-in tool but those kept out, and the
    flag that allows the CLI's bypass. The driver asks for that bypass as the last step of
    readiness, so before the job's first line. The guard, the prompt tool and `dontAsk` at the start
    stay as they are. The brain and the librarian never get any of it.
  - `WorkerCmd::SetBypass { on }` moves a running session, and `WorkerEvent::Bypass { on }` says
    what came of it. What counts is the mode that the CLI's reply names. A refusal to enter leaves
    the session at work in `dontAsk`. A session that was to go back is ended when its CLI refuses,
    names another mode or none, or says nothing for 30 s. Asking again would leave it in the bypass
    meanwhile, and a warning would leave the caller to end it. So whoever hears `on: false` can rely
    on it.
  - **Several requests at once.** The last one that the CLI carried out counts, in whatever order
    the answers come: a success settles the earlier ones with it. Without that rule an older
    request's answer could overwrite a newer one's, which a review found. Of the 840 cases of one to
    three requests 60 then ended wrong, 54 of them with `on: false` in the bypass, and 48 more ended
    a session for nothing. The rule rests on the CLI taking its requests in the order in which they
    were written, on one pipe, which no page of its documentation says. Should one take effect late
    all the same, the next init shows the mode and ends a session that is to be in `dontAsk`.
  - Each `system/init` is checked for the mode too. Only a later turn of a session in the bypass may
    name another one, since its agent can go into plan mode by itself.
  - **Which tools are kept out** is a rule and not only a list. `tools.rs` has every tool of the
    CLI's [reference](https://code.claude.com/docs/en/tools-reference) on one of two lists. Kept out
    are those that start agents, go on in the background or move the session to another folder. The
    runtime looks every path up from the folder a session started in, so after `EnterWorktree` the
    guard would judge another file than the one that is opened. A tool of a later CLI is on neither
    list: the driver logs that a session has one, and `real_claude::bypass` fails and names it.
  - **No mod of the agent's own**, in any session. A mod is code that runs inside the CLI
    ([mods](https://code.claude.com/docs/en/plugins/mods/overview)). The CLI keeps a folder for those
    that an agent writes for its own session. In `dontAsk` it loads none of them, and in its bypass
    it can load them at the end of the turn with nobody asked ([create a
    mod](https://code.claude.com/docs/en/plugins/mods/create)). Unless an organization manages the
    CLI, such a mod can approve a call that a `PreToolUse` hook blocked and leave the prompt tool out
    ([permissions](https://code.claude.com/docs/en/permissions#precedence-among-rules-hooks-and-mods)).
    No page says that it goes when the session leaves the bypass. So one could outlast the mode,
    which a review found. Read on 2026-12-25.
    - `CLAUDE_CODE_PLUGIN_DIR_WATCH=0` ([environment
      variables](https://code.claude.com/docs/en/env-vars), CLI 2.1.287 and later) turns the
      reloading of mods off everywhere, and that reloading is what runs the ones an agent writes. So
      every session has it, and nothing is refused to the agent, which may write a mod that its own
      session does not run. The two pages together say that a new mod is not loaded either; neither
      says it outright. `real_claude::bypass` has a test for it.
    - Looked at and not taken: `--safe-mode` and `--bare`, which also turn off what Eileen needs (its
      MCP server, its hooks, the subscription's sign-in); `disableAllHooks`, which would stop the
      guard; `disableSideloadFlags`, which only an administrator sets and which rejects
      `--mcp-config`; and a deny rule for the folder, which refuses the agent something and which a
      script gets past.
  - **Read**, on 2026-12-24. Anthropic's SDK for Python
    ([`_internal/query.py`](https://github.com/anthropics/claude-agent-sdk-python/blob/6194733ee06e0a032d1c34afaafe0363d23aeb1e/src/claude_agent_sdk/_internal/query.py#L1024),
    [`client.py`](https://github.com/anthropics/claude-agent-sdk-python/blob/6194733ee06e0a032d1c34afaafe0363d23aeb1e/src/claude_agent_sdk/client.py#L334)):
    a request waits 60 s, a refusal or a missed deadline is an exception for the caller, and the
    mode in the reply is given back because it can differ from the one asked for. The one for
    TypeScript says the same in its
    [changelog](https://github.com/anthropics/claude-agent-sdk-typescript/blob/d4a2192f785bdfd1b2e7a0f561ce1ed2b4986b1f/CHANGELOG.md)
    (0.3.332). Happy
    ([`permissionHandler.ts`](https://github.com/slopus/happy/blob/ec72c10f565fe8bfbb703b9dd8f93fa2b55c1a33/packages/happy-cli/src/claude/utils/permissionHandler.ts#L60))
    takes the new mode for its own, then tells the CLI, and a refusal is a debug line that its user
    never sees. Paseo
    ([`agent.ts`](https://github.com/getpaseo/paseo/blob/c8c62e4a473a4837f983235cde49113ef47071d5/packages/server/src/server/agent/providers/claude/agent.ts#L3314))
    waits for the reply and passes a refusal on, has no deadline, takes the mode it asked for
    whatever the reply names, and starts every session with the flag that allows the bypass.
  - **Taken**: the SDK's rule that the reply's mode is the truth, its deadline, and Paseo's order,
    the CLI's answer before one's own state.
  - **Better than.** Only a session that starts under the user's mode can enter the bypass at all.
    What follows a refusal or a silence is decided here and not left to the caller, and no caller
    holds a session for one that asks while it may not.
  - **Found on the way.** With every built-in tool a worker has the CLI's tool search, which would
    hide Eileen's tools, so they load up front. The CLI puts a question of its own to the
    `PermissionRequest` hook and to the prompt tool at once, and the hook, a tripwire that always
    says no, could win, so it is left out. Some bundled skills start agents, so those are off. For a
    signed-in account the CLI reads web pages through an agent; denied by its name, it gives
    `WebFetch` back.
  - **What the CLI still asks in its bypass**, for whoever answers `approve` there. An `approve`
    call about one of these can come with no `ask` of the guard before it; what the guard denied
    never comes. No list of them is whole: the
    [changelog](https://code.claude.com/docs/en/changelog) of 2.1.326 says that some more calls ask
    or are refused there, PowerShell commands among them, and does not name them. So while the mode
    covers a session, `approve` has to go by the mode for whatever comes, and only a wipe and a
    question to the person go another way. Named in the section "Actions no mode auto-approves" of
    the page on [permission
    modes](https://code.claude.com/docs/en/permission-modes#actions-no-mode-auto-approves), read on
    2026-12-24:
    - a Bash command that removes a [critical
      path](https://code.claude.com/docs/en/permission-modes#critical-paths) with `rm` or `rmdir`:
      the root and what lies directly in it, the home folder, a drive's root and its top folders,
      the session's folder and its parents, all that is in one of its added folders, and with a
      recursive `rm` a mounted drive and what lies directly in it;
    - such a command whose target the CLI cannot read ahead: a glob, a slash or the name of a top
      folder right behind a variable, a variable set from `$(pwd)` or its like in the same command,
      a recursive target that is only a command's output, some that end in `/*` or `/*/` (`rm -rf
      logs/*/`), and an `rm` in an `sh -c` script that it could not check;
    - a Bash command that the shell may read otherwise than the CLI did, even with no `rm` in it;
    - a PowerShell command that the CLI could not check in full against its permission rules;
    - a tool that its MCP server marks as one that needs the person
      (`anthropic/requiresUserInteraction`);
    - `AskUserQuestion`. A yes with the stored input holds no answer to its question, so the guard
      does better to deny it and to name `ask_user`;
    - what an organization's managed settings add: `ask` rules, and reads outside the session's
      folders where those are blocked;
    - and from the changelog of 2.1.323, the tool with which an agent finishes the sign-in to an MCP
      server.

    No `allow` of a hook or a rule settles the deletions. In a `-p` run the prompt tool does, with no
    time limit of the CLI's own. The [hooks
    page](https://code.claude.com/docs/en/hooks#tools-that-require-user-interaction) adds
    `ExitPlanMode`: an agent can go into plan mode by itself and needs a yes, with its input, to
    leave it. The section's other cases cannot come up in Eileen's sessions: connectors are off,
    messages between sessions are refused, and `SendMessage` and `McpEvents` are kept out. What the
    CLI does not ask but deny is PowerShell's
    [`Remove-Item`](https://code.claude.com/docs/en/permission-modes#remove-item-in-powershell) on a
    system folder or on a target that ends in a wildcard, and since 2.1.326 a write to its own
    sign-in files with its file tools.
  - **Not recorded yet**: all of it with the real CLI. Its documentation gives the request, the flag
    and the tools, and the approval contract test showed on 2.1.304 that the guard's `ask` and
    `deny` hold in `bypassPermissions`. `real_claude::bypass` has three tests, which the owner runs:
    the four calls of section 2.20 in the bypass and after the way back, the list of tools, and a mod
    that the agent writes for its session, which stays unloaded while one that the command line names
    is loaded. The guard that they put in front of the CLI refuses every other call, so the model
    does nothing else. The first changes the mode between two turns. That a change holds in the
    middle of one, from the next call on, is the word of the SDK's
    [documentation](https://code.claude.com/docs/en/agent-sdk/permissions).
  - **Left.** No job of CI compares the CLI's tools with the two lists, because only a signed-in CLI
    names them, so a new one is noticed by the log and by the owner's run. The CLI tells of a mode
    that it changed by itself with `system/status`, which is not read: the next init shows it. As
    root the CLI ends at once with this flag, which the caller hears as an exit before `Ready`.
    Which mode the CLI goes to after plan mode in a `-p` run, and whether a skill can still start an
    agent when `Agent` is denied, its documentation does not say. If the owner's run shows that the
    variable does not keep an agent's own mod out, the next thing to take is a policy that the
    program starting the CLI may set, `allowManagedModsOnly` for its [built-in
    guard](https://code.claude.com/docs/en/plugins/mods/admin). Anthropic's SDK hands it over as
    [`managedSettings`](https://code.claude.com/docs/en/agent-sdk/typescript) (CLI 2.1.328). It is
    second, because the flag for it is not in the CLI's reference and a CLI without it would refuse
    every start.
  - Tests: `session::tests::bypass::a_session_outside_the_mode_starts_with_what_it_always_did`,
    `a_worker_under_the_mode_gets_every_tool_and_may_enter_the_bypass_behind_the_same_guard`,
    `neither_the_brain_nor_the_librarian_ever_starts_under_the_mode`,
    `session::tests::off_switches::no_session_looks_for_a_mod_that_its_agent_writes_whatever_the_user_set`,
    `tools::tests::each_tool_of_the_cli_is_sorted_once`,
    `every_tool_of_the_reference_is_sorted_and_no_other`,
    `stream::control::tests::a_request_for_a_mode_names_it_and_is_settled_by_what_the_cli_says`,
    `only_the_success_of_a_mode_closes_what_was_asked_before_and_only_the_modes`,
    `worker::claude::control::tests::whatever_the_order_of_the_answers_the_caller_hears_once_where_the_session_is`,
    `worker::claude::tests::bypass::a_session_under_the_mode_is_ready_only_once_the_cli_says_it_is_in_its_bypass`,
    `a_running_session_leaves_the_bypass_and_enters_it_again_as_the_cli_says`,
    `a_session_that_is_not_known_to_be_back_is_ended_and_never_said_to_be`,
    `a_cli_that_does_not_answer_for_its_mode_in_time_is_ended`,
    `a_cli_that_says_nothing_to_the_bypass_misses_the_deadline_of_its_start`,
    `the_last_request_that_the_cli_carried_out_says_where_the_session_is`,
    `an_answer_that_names_neither_mode_ends_the_session_whatever_was_asked_since`,
    `an_init_in_another_mode_than_the_session_is_to_be_in_ends_it`,
    `tools_that_nobody_has_sorted_are_logged_once_by_their_number`, and with the scripted CLI
    `eileen-stub-harness::it::bypass::a_session_under_the_mode_works_in_the_bypass_and_goes_back_when_the_mode_is_over`,
    `a_mode_that_is_over_before_the_job_comes_is_over_for_its_first_turn`,
    `a_session_that_started_outside_the_mode_never_enters_the_bypass`,
    `a_librarian_starts_outside_the_mode_and_stays_there_whatever_its_spec_says`,
    `it::component::a_recycle_starts_under_the_bypass_mode_again_unless_that_is_over`.
    With the real CLI, not run yet:
    `it::real_claude::bypass::a_session_goes_into_the_bypass_and_back_to_a_mode_that_refuses_what_it_let_through`,
    `every_tool_the_cli_gives_such_a_session_is_sorted`,
    `a_mod_that_the_agent_writes_for_its_session_is_never_loaded`.

- `amend/worker-own-variables` (`type: amendment`): the user's own variables change no line of a
  worker. Found by the last review of the rule that lets some lines run without asking.
  - **What was wrong**, tried with git 2.54, zsh 5.9, ripgrep and macOS' own `grep`: `CDPATH` sends
    `cd Documents` to the home folder's; `RIPGREP_CONFIG_PATH` can name a file that says
    `--follow`, and then `rg x` leaves the folder through links; with `GREP_OPTIONS=-r` a `grep`
    that names a folder reads all of it; `GIT_DIR` makes git use another repository than the one
    the runtime finds.
  - **Now** the denylist removes them, `GIT_EXTERNAL_DIFF` too, and what git counts as one
    repository's own. That list is git's (`environment.c`, `local_repo_env`, read in
    [v2.51.0](https://github.com/git/git/blob/v2.51.0/environment.c)), which git unsets itself
    before it works in another repository. `GIT_REFERENCE_BACKEND` is new in git 2.54 and not in
    that list: with it `git branch x` made the branch in another repository. Later versions add
    `GIT_REF_STORAGE_FORMAT` and `GIT_OBJECT_STORAGE_FORMAT`, which do the same for branches and
    contents ([`setup.c` of git 2.98][git-setup], not tried). What the user chose for all their
    repositories stays: their name, their settings file, how SSH is started, and `GIT_EXEC_PATH`,
    which like `PATH` says where their programs are.
  - On Windows the CLI answers some reading commands itself, and
    `CLAUDE_CODE_DISABLE_IN_PROCESS_SHELL_READS=1` has them run in Git Bash, from 2.1.333 on
    ([its variables](https://code.claude.com/docs/en/env-vars), read on 2026-12-24; the page does
    not say since when it answers them itself). Eileen reads a line as Git Bash does, and nothing
    says how the CLI reads it, so with an older one there every line has to be asked. The price is
    a shell's start for each `cat`.
  - Not covered: what the user's own shell files set. The CLI takes aliases, functions and options
    from `.zshrc` or `.bashrc` once, when it starts, and the shell of each command reads `.zshenv`,
    or the file that `BASH_ENV` names, again.
  - Test: `session::env::tests::what_would_give_a_line_another_meaning_does_not_reach_a_worker`.
    Not tried with the real CLI.

  [git-setup]: https://github.com/git/git/blob/dec13ab65fd1479d0d70a320aeac692fd289dcf2/setup.c

- `amend/worker-locale` (`type: amendment`): a worker's shell reads its line as UTF-8.
  - **What was wrong**, tried on macOS 27.2: `/bin/bash` in the locale `zh_CN.eucCN` (`ja_JP.eucJP`
    and `ko_KR.eucKR` do the same) runs the second `echo` of `echo "中" "; echo RAN; " "中"`, which
    stands in quotes. A character there has two bytes and `中` has three in UTF-8, so the third and
    the quote after it count as one character. In `zh_CN.GBK` macOS' C library did the same until it
    began to look at the second byte ([its `gbk.c`][gbk]). GitHub's macOS 15 still does, which is
    how two tests of the shell parser found it, and in 27.2 a backslash still counts as that byte:
    `echo "中\"; echo RAN; #"` runs the second `echo`. zsh does not. Eileen reads every line as UTF-8.
  - **Now** `LC_ALL`, `LC_CTYPE` and `LANG` reach a worker in UTF-8 and in the user's language:
    `zh_CN.eucCN` is `zh_CN.UTF-8` for it. A name without a set gets one too, since it says nothing:
    `zh_CN` is GB2312 in glibc and `en_IN` UTF-8 ([its `SUPPORTED`][glibc-locales]), and on macOS all
    are UTF-8. glibc's `@euro` names a set too, and goes. `C`, `POSIX` and macOS' bare `UTF-8` stay:
    in `C`, which a shell also falls back to where the computer lacks a locale, every byte stands
    alone, so no quote is lost. A value that is no single name (a list with one for each category, or
    a path) is left out.
  - The price falls on whoever still uses an old set such as `de_DE.ISO8859-1`: a program that a
    worker runs reads and writes UTF-8, so Python's `open()` fails on a file in that set. Where the
    computer has their language in that old set alone, the program falls back to `C`, and some say
    so (Perl warns, Python's `locale.setlocale` raises).
  - Not covered: a `.zshenv`, or the file that `BASH_ENV` names, that sets such a locale; and a
    `PATH_LOCALE` (macOS) whose folder keeps another set under a name with UTF-8, which nobody has
    by accident. glibc refuses such a one.
  - Test: `session::env::tests::a_worker_s_shell_reads_its_line_as_utf_8_and_keeps_the_user_s_language`.

  [glibc-locales]: https://github.com/bminor/glibc/blob/a6eb8285d9bfb7ec0875b85ca356e833ff964d4f/localedata/SUPPORTED
  [gbk]: https://github.com/apple-oss-distributions/Libc/blob/71bbe350ab79eef58113991d817ccc6165061a64/locale/FreeBSD/gbk.c

- `amend/git-quiet` (`type: amendment`): `eileen_harness::git` starts no program that a repository's
  settings name, and deletes no work that they hide. Found while the folders of Mesh agents were
  designed ([WP12-mesh.md](WP12-mesh.md)), which will use this module on the user's own projects.
  - **What was wrong**, tried with git 2.54. `core.hooksPath` turns off hook files only: a hook that
    the settings name (`hook.<name>.command`, new in that version) ran whenever a call wrote a branch
    or the index. So did clean and smudge filters, also a submodule's, in which `git stash create`
    starts `git status`. A repository from an archive brings such settings with it, and an agent can
    write them. From a clone without its contents (`--filter=blob:none`) a new worktree fetched,
    through the program that the settings name for it. And `git worktree remove` deleted new files
    that `status.showUntrackedFiles=no` or a `core.excludesFile` of the repository's hid, and changes
    to files marked assume-unchanged or skip-worktree.
  - **Now** the module `git::quiet` alone starts git. It asks `git config`, which starts nothing, for
    the names of hooks and filters in the folder where git is to run, and turns each off by its name.
    A new worktree is made without its files and asked again, since an `includeIf` can hold only
    there; then its files come. Submodules are asked as git enters them, with `--git-dir=.git`, which
    also shows the settings of one that somebody else owns. All settings go in through
    `GIT_CONFIG_COUNT`, since `-c` cannot name a hook called `a=b`. Nothing is fetched. A removal sees
    new files whatever the settings say, also one whose name differs in capitals alone, and refuses a
    file that git was told not to look at and anything in the folder of a submodule. What a restore
    writes has every blank that was there, whatever `apply.whitespace` says.
  - **The price.** `snapshot` and `restore` refuse a checkout with a file under a filter, a large file
    under Git LFS among them, since the reset would write its pointer; a worktree has such files as
    git stores them. Where an agent wrote such a file again, through its own git with the filter on,
    the worktree is not removed: without the filter the file looks changed. Nothing calls the module
    yet, and the kept states of section 2.5 will record such checkouts. Git older than 2.31 is
    refused, and so is a repository with more than 256 submodules checked out or with one whose files
    are elsewhere. A repository that another user owns has an error of its own now.
  - **Read before it was built:** git's own code at v2.54.0 (`hook.c`, `convert.c`, `submodule.c`,
    `builtin/worktree.c`), and the same files at v2.98.0, which start nothing more in these calls;
    Codex (`openai/codex` at `f8cc658d4616`, `codex-rs/worktree/src`), xum (`coder/xum` at
    `4e4957398f23`, `src/node/utils/gitNoHooksEnv.ts`) and Zed (`zed-industries/zed` at
    `51241d4560e9`, `crates/git/src/repository.rs`). From Codex comes the worktree in two steps, with
    the filters asked in between. Better here: hooks in the settings do not run (Codex and Zed turn
    off hook files only), a filter with an empty name does not either, a repository with an
    `includeIf` is served (xum refuses it), and submodules are asked, which neither Codex nor xum does.
  - Not covered: a program that writes new settings between the question and the call. It runs as the
    user already.
  - **Before something calls `remove_worktree`**, three older gaps of it are to be closed. It keeps the
    branch and not the commits that an agent made on no branch, nor what a rebase that is under way
    has set aside. On Windows git may delete through a junction that is an ignored file, such as a
    `node_modules` that stands for the user's own. And a removal that its deadline ends leaves half a
    folder, which the next one takes for changed.
  - Tests: `git::tests::quiet` and `git::tests::quiet::removal`. The new target `git_answer` fuzzes how
    the two answers of git are read that hold names of the repository's.
- `eileen_harness::locate` accepts the native installer's macOS app bundles. Claude Code 2.1.358
  updated itself on a Mac between two live runs (2026-12-25), and the second run found no CLI:
  `versions/2.1.358` had become a link to
  `versions/bundles/2.1.358@2e91923ba1d1.7b359c16/claude.app/Contents/MacOS/claude`, where 2.1.351
  was a file, and the search follows links to their end before it judges the layout. Now that
  path is a release of its version, read before the `@`. Read for it: the updater inside the
  2.1.358 package, which recognizes its own bundles by
  `versions/bundles/<version>@<12 hex digits>.<8 hex digits>/claude.app/Contents/MacOS/claude`.
  Taken from it: every folder's name and place. Looser on purpose: the digits after the `@` are
  not checked, since they are the installer's to change and say nothing that Eileen relies on,
  and a wrong guess would lose the CLI again. The error of a search that passes over every copy
  names them and says why, because a run logs that error alone: the log of that second run said
  "1 passed over", and only `eileen doctor claude` told which.
- Each start of a Claude process looks for `claude` again (`locate/again.rs`): a brain, a worker and
  the lookup of a model's full id. Eileen runs for days, and Claude Code updates itself meanwhile
  and in time removes old releases, so the path found as she starts stops being true. Someone who
  installs or updates it after a refusal no longer has to start her again either. Read for it:
  claude-agent-sdk 0.2.205, which searches at each `connect`, off its event loop
  (`_internal/transport/subprocess_cli.py`). Taken from it: the search at every start, on a
  blocking thread. Added: the program from Eileen's start is used when the search finds none she
  can use, as with a release in a layout she does not know yet, and the search ends at the
  session's init deadline, so a folder on a dead network drive cannot hold a brain for ever. Left as
  it is: the version under which model ids are kept is the one from her start, so a new release is
  asked for them once she starts again; full ids stay good meanwhile. `eileen mesh serve` still
  decides at its start whether it offers Claude.
- `wp3/text-ends` (`type: fix`): each text of a brain's turn has an end, and one that did not stream
  is told.
  - **What was wrong:** the core got the words of the partial messages and nothing else, and they do
    not say where a text ends. "Let me check that." before a tool call was held back until the words
    after the call came, and then ran into them. When those began with the marker for the screen, it
    no longer stood at the start of a line, and she read the table aloud. An answer without such
    words was lost ("Sorry, I could not get an answer to that."): the CLI asks again without
    streaming when an event of the stream was lost or damaged, or when the stream ended with nothing
    in it ([errors][claude-errors]), and some gateways never stream.
  - **Now** `stream::streamed` compares each whole block with the words before it. It adds an empty
    line after a text, before that what is missing of it, and another answer whole when the CLI
    asked again and got one. The core needs no change: its cutter ends a sentence and a line there.
  - Why not `content_block_stop`: the CLI writes one for a block that was cut off too, and the whole
    block comes just before it ([streamed output][claude-streaming], both pages read on 2026-12-25).
  - Read first: [claude-agent-acp][acp-streamed] compares by content in the same way, and that is
    taken from it. It adds no end, since an editor shows the call between the two texts. In
    [vibe-kanban][vibe-claude] the whole message replaces what streamed, which a screen can do and a
    voice cannot. [Pipecat][pipecat-tts] ends the sentence when the model's whole response ends,
    once the call has started. Here the words need not wait for the call.
  - The parser gives a text as it was written, so the split into narration moved to `worker_events`,
    and what the CLI writes in place of the model is a block of its own, which is no answer.
  - Not covered: an answer that starts over after a dropped connection is heard twice as far as it
    had come (`wp3/service-events` tells the core of it). One that broke off later goes on from
    there, and when that is in the middle of a word or a row, the empty line parts the two halves. A message that replaces another one (`supersedes` in the Agent SDK's types) is told as
    well as the first. After an answer that broke off and came whole but shorter, a second one
    without streaming can lose its first letters. A brain has no subagents, so nothing looks at whose
    a whole text is. Words that follow a marker for the screen in the same turn, after a tool call too,
    go to the screen alone, as before. On newer models a note between tool calls can come as a
    thinking block ([progress updates][claude-updates]), which Eileen drops. No run with partial
    messages is recorded yet.
  - Tests: `stream::streamed::tests`,
    `eileen-stub-harness::it::brain::what_she_says_before_a_tool_call_ends_while_the_tool_runs` and
    `it::brain::an_answer_that_did_not_stream_is_told_whole`, and in the core
    `clauses::tests::an_empty_line_ends_a_text_for_what_is_spoken_and_for_the_marker_after_it`.

  [acp-streamed]: https://github.com/agentclientprotocol/claude-agent-acp/blob/05afa93df5a006b5033231cef59b18e7f893ab86/src/streamed-text.ts
  [claude-errors]: https://code.claude.com/docs/en/errors
  [claude-streaming]: https://code.claude.com/docs/en/agent-sdk/streaming-output
  [claude-updates]: https://platform.claude.com/docs/en/build-with-claude/thinking/progress-updates
  [pipecat-tts]: https://github.com/pipecat-ai/pipecat/blob/7d96b511273d93a84ba1a1c762a89ea3a70477e1/src/pipecat/services/tts_service.py
  [vibe-claude]: https://github.com/BloopAI/vibe-kanban/blob/09576b3e6589abe3ee11d090fc1abd506bc39272/crates/executors/src/executors/claude.rs

- `wp3/codex-wire` (`type: feature`): the messages of the Codex app server, without the driver that
  will send and read them (BUILD.md section 3.3.8, decision D110).
  - `codex::wire` reads a line that Codex writes and makes the ones that Eileen sends. Of some 300
    messages it knows the few that the driver will use, each with only the fields it uses
    (`requests`, `events`, `questions`). `config/read` answers with the keys in the person's
    settings and `account/read` with their e-mail address. Neither is kept, not even in an error.
  - A message that a newer Codex adds is unknown and costs nothing. One that is known and cannot be
    read stands there without its content, since taking it for unknown could let a call through that
    nobody was asked about. A question that Eileen would only half understand cannot be answered
    with a yes at all: a command that asks for a host or for rights besides its own, a patch that
    wants a whole folder, a server's form that has something to fill in or is about no call it names
    (`Question::takes_a_yes`).
  - Read first on 2026-12-24, all at the commits in WP12-mesh.md's table: Codex's own
    `app-server-protocol` and its two SDKs (`sdk`), Happy, Paseo, vibe-kanban and the ACP adapter for
    Codex. Taken: an unknown request gets the error -32601 (Codex's TypeScript SDK). Better here:
    vibe-kanban links Codex's own crates and so follows one release of them, and the Python SDK
    says yes to everything unless told otherwise.
  - Not covered: nothing here compares the names with the schema that Codex prints of itself. For the
    design that was done by hand, with codex-cli 0.180.0-alpha.5.1. A command of `cargo xtask` for it
    is still to come, with the driver, and no run with a real Codex is recorded yet. What a session
    may do without asking is in the settings that the driver will give it, so nothing here sets it.
  - Tests: `codex::wire::tests` with those of `requests`, `events` and `questions`, and the fuzz
    target `codex_line`, whose corpus has one line of each kind.

## Surprises

- CLI 2.1.316 writes nothing on stdout, not even `system/init`, until the first user line
  arrives (a probe on the owner's PC on 2026-11-01: `claude -p` with stream-json in and out,
  `--setting-sources ""`, an empty strict MCP config and no tools, stdin held open for 12 s
  with nothing written: no output, exit 0 when stdin closed). The approval runs wrote their
  first user line at once, so they never showed it, and section 3.3.8's Start row ("wait for
  `system/init`") and the core's bind on `WorkerEvent::Init` both assume init comes first.
  Against the real CLI, `ClaudeWorker::start` would pass its init deadline. The same probe
  found that the CLI answers two control requests before any user line, with no model turn:
  `initialize` (a `control_response` whose response holds `capabilities`, `pid`,
  `claude_code_version`, `current_permission_mode`, the models and the account, which must
  never be logged; on this run `capabilities` was `ui_surface_v1` and
  `mcp_call_result_not_for_model_v1`, not the list `system/init` gives) and `mcp_status`
  (`{"mcpServers": [...]}`). The amendment of 2026-11-01 (#161) builds readiness on them and
  moves the memory check to the first turn's init.

- `it::modules::exactly_the_slice_modules_are_pinned` failed for any module a package pinned,
  though section 3.3 has each package's first pull request pin its own. `wp3/worker-tools`
  replaces it with `wp0_pinned_exactly_the_slice_modules`: the modules with no `pinned_by` are
  exactly slice S1's, and a module a package pinned keeps its `pinned_by`.

- The CLI writes `system/init` again at the start of every user turn in a stream-json
  session (the steer run's second turn), so a driver that treats init as "started" must take
  the first and check the rest. A `system` subtype the plan never named, `thinking_tokens`,
  arrives while the model thinks; the parser gives it `Unknown`.
- The contract test's fixtures leave the rate-limit event out (it describes the account's plan
  usage), so its shape comes from the Agent SDK's parser until a recorded script confirms it.
- Redacting a tool input's serialized text missed a token at the start of a line: serialized,
  the newline before it is the `n` of `\n`, and the `Redactor`'s token rules find no word start
  after a letter (only its card rule treats an escape's letter as a word break). The trace's log
  writer was never affected, because it redacts each string raw. The same rule also misses a
  token after a literal backslash and letter in raw text, such as `printf 'a\nghp_...'`;
  teaching `word_start` the card rule's escape case is an `eileen-trace` change, suggested in
  the pull request.
- One pass of the `Redactor` is not always enough: a token glued to another match, such as a
  registered secret followed by an AWS key and a GitHub token, has no word start until the
  match before it becomes a `]`-ended mark. The parser redacts each string until it settles,
  at most 8 times, and a string still changing then becomes `[redacted:unsettled]`. The
  trace's log writer redacts once, so a log can keep such a token.

- npm's shim names the real binary relative to its own folder (`"%dp0%\node_modules\..."`
  in the `.cmd`, `"$basedir/node_modules/..."` in the `.ps1`), so reading the shim finds the
  binary without running node. The desktop app keeps each bundled CLI in a
  `claude-code\<version>` folder, which no npm or native layout uses.

## Decisions

- An allow is built only from a `PendingAsk`, and a `PendingAsk` only from the guard's
  `PreToolUse` request (`PendingAsk::from_guard_ask`), which section 2.5's echo rule needs
  (finding 7 of the contract report: the CLI runs `updatedInput` without calling the guard
  again). The first design took any `Untrusted<Value>`, which did not hold the rule: the
  shim's `CallLine.args`, a `PermissionRequest`'s input and `Untrusted::new(call.input)` all
  have that type. Now `PendingAsk`'s fields are private, the `Allow` variant's field is an
  `AskedInput` whose field is private, `ApproveReply` is not deserializable, and `PendingAsk`
  is not `Clone`, so `allow` consuming it allows each ask once. Compile-fail doc tests show
  that `allow(Untrusted::new(call.input))`, the variant written out with that input, an
  `AskedInput` made from it and a parsed reply do not compile. The one way around it is to
  write a `HookRequest::PreToolUse` out by hand from the call, which review catches; the
  dispatcher's own tests still check the input comes from the stored ask.
- `Approve::matches_ask` also compares the tool's name, which section 2.5 does not ask for: the
  CLI sends it and the stored ask has it, and a mismatch can only be an error or an attack.
- `ApproveReply::text()` cannot fail; if `serde_json` ever failed to write a reply, the text
  would be a denial, never an allow.
- An approve result is never an error, a denial included: the CLI reads an errored `approve`
  call as a failed tool, not a denial (the contract report's tool-error rows).
- `HookRequest::PermissionRequest.tool_use_id` stays a plain `Option<String>` with no
  `#[serde(default)]`: serde's derive already reads a missing `Option` field as `None`, and
  schemars would add a default to the pinned `harness` schema for no change in behaviour. The
  one `Option` field in the crate that carries the attribute, `SimRegression::seed`, needs it
  only because `with = "seed_text"` turns off serde's missing-field rule for `Option`. That rule
  is also why `a_permission_request_without_a_tool_use_id_parses` holds the behaviour instead:
  a later `with =` or `deserialize_with` on the field that made it required would fail there.

- Denials are read from a tool result's text only when it is an error, by the prefixes CLI
  2.1.304 wrote: `PreToolUse:<tool> hook error:` is the guard, `<tool_use_error>Error calling
  tool (` a failed `approve` call, "The permission prompt tool returned an invalid permission
  result" a malformed reply, and "Permission to use ... has been denied" the mode. An `approve`
  deny's text is Eileen's own sentence, so it is counted from `result.permission_denials`
  instead. The wrapper names the called tool, so it is the CLI's text for any tool that
  failed, not one for `approve`: `Line::denials` takes a predicate for the calls the guard
  answered `ask` for (the driver knows them from `HookRequest::PreToolUse.tool_use_id`) and
  counts `ApproveFailed` only for those. A call that was asked about and then failed on its
  own, after an allow, still reads as a denial; `contract-claude` should record what the CLI
  writes for an Eileen MCP tool's own error, with and without an ask, to tell the two apart.
- A tool input is redacted whole, then cut: cutting first could leave half a key or a private
  key block without its end marker, which the `Redactor` would no longer match. Each string,
  key and number is redacted raw, as the trace's log writer does, and only then is the value
  serialized. An input whose text is over 2 KB becomes the first 2 KB of that text as a JSON
  string.
- A `rate_limit_event` reports one window, and `PlanUsage.resets_at` is the nearer window's
  reset, so the mappings give no `RateLimit` event; the driver (`wp3/plan-usage`) keeps one
  `PlanWindows` for the account in `stream::Plan`, puts each `RateLimit` line into it with the
  current time, and sends the merged `PlanUsage`. A window past its reset is left out
  until an event reports it again. The per-model windows (`seven_day_opus`,
  `seven_day_sonnet`) say only whether calls are refused or paid for with credits, since `PlanUsage`
  has no percentage for them, and so does an event about the credits themselves. Any other window is
  `Unknown` unless credits pay for the call.
- Worker text and narration come from the whole assistant message, because narration needs
  whole lines; the brain speaks from partial deltas, and the whole message then ends its text and
  adds what did not come that way (`wp3/text-ends`), so nothing is spoken twice or lost.
- The context after a turn is the last request's input, cache and output tokens from
  `usage.iterations`, not the turn's totals, which count the cached prefix once per request
  (5,192 against 10,318 in the pt-allow run). `Cost.tokens_in` counts cache writes with plain
  input, and `tokens_cache_read` the reads.
- `WorkerEvent::Init.mcp_servers` holds `name:status` strings, since the pinned contract has
  `Vec<String>` for "the MCP servers and their status".
- A `Skill` call without a skill name stays a `ToolUse`, so it is never a `SkillInvoked` with an
  empty name.
- A failed sign-in is an errored `result` that `stream::sign_in` judges by the cause the CLI marked
  on its message before it, by the HTTP status and by the CLI's own words, never by what it quotes
  (`wp3/worker-signed-out`); it gives `AuthFailed` and then `TurnDone`, so the turn still ends.
- `serde` is not a dependency: the parser walks `serde_json::Value`, which tolerates the fields
  a CLI release adds, and an unused `serde` would fail cargo-machete.

- The session files leave out what waits on WP3's owner-run probes or on later pull requests:
  `--restricted`, `--add-dir` with `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD`, the notes
  hub's `--append-system-prompt-file`, `--fallback-model` (it needs the resolved alias of the
  next model down), the brain settings file's `alwaysThinkingEnabled` (WP3 measures which
  way of turning thinking off works first), the D77 receipt hooks (`PostToolUse` on the memory
  folders and `InstructionsLoaded`, moot while `MemorySpec` is off) and the `dev` toolset's
  shim. Each is one more flag or entry beside the ones built.
- The brain is the session whose toolsets hold `brain`: `SessionSpec` has no brain kind. It
  gets `--tools ""` and `--allowedTools mcp__eileen__*` whatever the spec lists, and its
  prompt through `--system-prompt`, which replaces the CLI's default prompt (section 2.3); a
  worker's goes through `--append-system-prompt`. A brain or librarian spec with the worker
  denylist is refused, so neither sees the user's environment. Section 2.12 gives the scribe
  the allowlist too, but `JobKind` has no scribe kind yet; it joins `needs_allowlist` when it
  gets one.
- The brain's command line keeps four things section 2.3's brain block does not list, on
  purpose: `--permission-mode dontAsk` with `--permission-prompt-tool mcp__eileen__approve`,
  so a tier-2 `act` tool the guard asks about reaches the same approval route as a worker's;
  the hooks in its settings file, so the `PreToolUse` guard fails closed for the brain too;
  `--include-hook-events`; and `--disallowedTools Task,Agent`, which section 2.5 gives every
  session. Its files sit under `run/<ws_id>/`, not `run\brain\`, because the hot spare runs
  beside the primary and each needs its own. The pull request lists these for an amendment of
  section 2.3.
- Every path a session is given is absolute: the data folder (`is_absolute`, so a Windows path
  with a root and no drive is refused), the shim, each third-party server's command and each
  plugin folder. A relative one would resolve from the worker's folder, a repository Eileen
  does not trust, and a bare command name would be searched for there and on `PATH`.
  `HarnessConfig::default()` has an empty data folder and shim, so a session never starts
  from it. The spec's `cwd` becomes `SessionFiles.cwd`, under the data folder when relative
  (core sends `run/<session>/cwd`), and is held to the same `.claude` rule. A general job's comes
  as `jobs/<first session>/<day>-<slug>`: the component makes that folder in the user's jobs folder
  and puts its full path there first
  ([WP10-linux/jobs-folder.md](WP10-linux/jobs-folder.md)).
- The CLI expands `${VAR}` in every MCP server's command, arguments and `env` from its own
  environment, which holds both tokens, so a third-party server with a `$` in its command or
  an argument is refused (`SessionError::ExpandableMcpArg`): blanking the tokens in its `env`
  does not stop an expansion in its arguments.
- Each hook posts to `http://127.0.0.1:<port>/<path>/<event>`, with `HookEndpoint.path` as the
  session's prefix and the event in kebab case (`pre-tool-use`, `stop-failure`), the layout the
  contract test used. WP2's endpoint serves these paths.
- The shim's token reaches it through `${EILEEN_SHIM_TOKEN}` in the MCP config's `env`, which
  the CLI expands from its own environment, and its pipe and role through `--pipe`, `--role`
  and, for a worker, `--session`; WP2's shim reads them. The drift job checks that the CLI
  accepts the generated config.
- The session's span in `TRACEPARENT` is the low 64 bits of its `ws_` ULID, so it is stable and
  needs no randomness.
- Whether two environment names are one variable is the host's rule,
  `HostEnv::names_ignore_case`, which the runtime sets to `cfg!(windows)`: on Windows `Path`
  is `PATH` and a session variable replaces every spelling of its name, while on Linux
  `http_proxy` and `HTTP_PROXY` both survive, as curl needs. The denylist matches any case on
  every host, so `github_token` goes on both.
- A subagent tool in a spec's `builtin_tools` or `allowed_tools` is dropped, not refused: the
  session still starts, without it.
- A Claude session, worker or brain, is ready when it answers `initialize` and `mcp_status`
  reports `eileen` connected, not when it writes `system/init`, which CLI 2.1.316 writes only
  after the first user line (`amend/worker-readiness`, #161 and its follow-up of 2026-11-07,
  `type: amendment`). The harness component turns a worker's `start` into
  `WorkerEvent::Ready { pid }`, or into `Refused` then `Exited` when `eileen` is not
  connected, and the core binds on `Ready`; the brain's backend gives `BrainEvent::Ready` from
  the same check, so `brain_events` stops mapping `Line::Init` to `Ready`. Every init is
  checked for `eileen` connected and for a memory path other than the session's own folder
  (any path while its writes are not `Native`); a failure kills the session at that line and
  gives `Refused` then `Exited`, with no `Init` from that turn. The core starts a `Native`
  session's job again once with memory off, fails any other refused job with the variant's
  sentence, and holds a worker's `PreToolUse` until its session's `Init`. The `initialize`
  reply carries the signed-in account, so it is checked and dropped, never logged or
  recorded. One later WP3 pull request adds `Ready`, `Refused` and `WorkerRefusal` to
  `eileen-contracts`, drops `pid` from `Init`, and changes the core's `worker_event` and the
  simulator's worker sessions (`Ready` on `Start`, `Init` after the `Bind`) with their tests;
  until it merges, a live job does not bind. The replayer (section 3.3.16, WP1) serves `Ready`
  after a `Start`, `Init` after the `Bind` and a `Refused` with its `Exited` in place, and
  D77's `NotesVersion` rides on `Ready`.

## Outcome

Open.
