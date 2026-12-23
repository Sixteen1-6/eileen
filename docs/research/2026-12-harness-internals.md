# B. Harness internals: a source-level comparison (December 2026)

Research date 2026-12-13. Written for Eileen (`eileen-harness` drives unmodified vendor CLIs; it is not a harness itself).

## How to read this

- **[primary]** = read in the repository source at the commit below, or in the vendor's own documentation fetched today. **[secondary]** = third-party page. **[inferred]** = my conclusion from primary facts.
- Paths are relative to each repository root. Clones are shallow, at these heads:

| Repo | Head | Commit date | Version | Licence |
|---|---|---|---|---|
| `openai/codex` | `9596d6e` | 2026-12-13 | (Rust workspace, ~130 crates in `codex-rs/`) | Apache-2.0 |
| `sst/opencode` (README now links `anomalyco/opencode`) | `d8f936e5` | 2026-12-13 | 2.5.1 | MIT |
| `badlogic/pi-mono` (npm scope now `@earendil-works`) | `e89292e` | 2026-12-13 | coding-agent 1.10.0 | MIT |
| `block/goose` (README now links `aaif-goose/goose`) | `b87aff2` | 2026-12-11 | 1.63.0 | Apache-2.0 |
| `anthropics/claude-code` (changelog, plugins, mods; not the CLI source) | `2c55fe5` | 2026-12-13 | CLI 2.1.346 | see repo |
| `NousResearch/hermes-agent` | `a67dd728` | 2026-12-13 | n/a | MIT |
| `codewhale-hq/Codewhale` | `5ebe5db` | 2026-12-12 | 0.10.5 | MIT |

**Limits of this pass.** Star counts are [secondary] only, since the repositories' own pages could not be queried. The Claude Code docs pages for hooks, sub-agents, agent view, skills and the TypeScript SDK are over 100k characters and were read through a summariser that saw only the first 100k; the headless and workflows pages were read whole. OpenClaw was cloned but not read. Nothing was built or run.

## 1. What changed since the October research

1. **Claude Code moved 42 patch versions** past Eileen's fixtures (2.1.304 to 2.1.346) [primary, `claude-code/CHANGELOG.md`]. Items that touch `eileen-harness` directly are in section 7.
2. **Every major harness converged on the same extension vocabulary**: `SKILL.md` skills, `AGENTS.md`, Claude-style hook event names, MCP, plugins with marketplaces. Codex's `HookEventName` enum is now `PreToolUse, PermissionRequest, PostToolUse, PreCompact, PostCompact, SessionStart, SessionEnd, UserPromptSubmit, SubagentStart, SubagentStop, Stop, Interrupt, PreModelRequest, PostModelRequest` with handler types `Command, McpTool, Prompt, Agent` [primary, `codex-rs/protocol/src/protocol.rs:1811-1835`]. Goose has `PreToolUse`, `SessionStart`, `Stop` [primary, `crates/goose/src/hooks/mod.rs:55-101`]. Claude Code reads `AGENTS.md` natively since 2.1.277 [primary, https://code.claude.com/docs/en/memory.md].
3. **OpenCode was rewritten** (2.x): Effect-based `packages/core`, a separate `server`, `protocol` (OpenAPI), a Rust CLI client (`cli-rs`), a Rust process daemon, and a "Code Mode" interpreter [primary, repo layout and `AGENTS.md`].
4. **Goose's agent loop became a state machine** of ordered, re-entrant operations over persisted conversation state (`oi-kit-agent`) [primary]. This is the closest published design to Eileen's sans-IO `Core::step`.
5. **Code Mode is now common**: model writes a script that calls tools, instead of one tool call per turn. OpenCode (`packages/codemode`), Codex (`codex-rs/code-mode*`), Pi (`packages/codemode`), Goose (`platform_extensions/code_execution.rs`), and Claude Code's dynamic workflows all ship a variant [primary].
6. **New entrants** [secondary, https://github.com/OpenSourceAssist/Agent-Harnesses-ranklist (stars captured 2026-10-25) and https://github.com/HuggerHustle/ai-radar/issues/449 (2026-12-11)]: OpenClaw (~393k stars, a personal agent built on Pi per Pi's own README [primary]), Hermes Agent (~270k, self-improving learning loop), Codewhale (~41k, Rust, "fleets" and receipts; licence file says "DeepSeek-TUI Contributors" [primary]), plus context plug-ins such as `claude-mem` and `context-mode`. Treat the numbers as rough.

## 2. Comparison table

| Dimension | Codex CLI | OpenCode 2.5 | Pi 1.10 | Goose 1.63 | Claude Code 2.1.346 (public surface) |
|---|---|---|---|---|---|
| Language | Rust | TypeScript (Effect) + Rust clients | TypeScript | Rust | closed binary; plugins in TS/MD |
| Loop shape | `run_turn` loop, follow-up flag per sampling request | per-session run coordinator, `step` per model request | two nested `while` loops, steering + follow-up queues | ordered pipeline of `Operation`s, `step()` returns effects | not public; observable through stream-json |
| Parallel tools | RwLock gate: parallel tools take read, others write | one fiber per call, joined, stop-all on failure | `Promise.all` unless any tool says `sequential` | per-op; approvals are operations | `PostToolBatch` hook marks a parallel batch |
| Approval | `AskForApproval` (untrusted / on-request / granular / never) + execpolicy Starlark rules + "guardian" reviewer model | rule list `{action, resource, effect}` allow/ask/deny, saved "always" rules, plugin `permission.evaluate` hook | none by design; project trust only | `GooseMode` (auto / approve / smart-approve) + inspectors (security, adversary, egress, repetition) | modes manual/acceptEdits/auto/dontAsk/plan/bypass; rules; hooks; `--permission-prompt-tool` |
| OS sandbox | Seatbelt, bubblewrap+seccomp (Landlock is "legacy"), Windows sandbox | none in core (Code Mode is a confined interpreter) | none; docs say use a container | none in core | Seatbelt / bubblewrap Bash sandbox |
| Compaction trigger | 90% of window or model's `auto_compact_token_limit` | window minus max(15%, 16k); background pre-summary 60k tokens early | `contextTokens > window - 16384` | 80% (`GOOSE_AUTO_COMPACT_THRESHOLD`) | `auto` per model (near 400K on 1M models) |
| Tool-output cap | per-model `TruncationPolicy` bytes or tokens | 2,000 lines / 50 KiB, rest saved to file for 7 days | 2,000 lines / 50 KB | `large_response_handler.rs` | MCP results over 25,000 tokens or 50,000 characters go to a file (corrected in B9) |
| Subagents | `spawn_agent`, `send_message`, `followup_task`, `wait_agent`, `list_agents`, `close_agent`, `interrupt_agent` | `subagent` tool, always background, child session | none by design (extensions) | `summon` extension: delegate, subrecipes | Agent tool, forks, agent teams, workflows (JS), background sessions |
| Session store | JSONL rollouts + SQLite state DB (59 migrations) | SQLite (drizzle) + event projector | JSONL tree (`id`/`parentId`) | SQLite session manager | JSONL transcripts under `~/.claude/projects/` |
| Instruction files | `AGENTS.md`, `AGENTS.override.md`, root to cwd | `AGENTS.md`, falls back to `CLAUDE.md` | `AGENTS.override.md`, `AGENTS.md`, `CLAUDE.md`; `SYSTEM.md` | `.goosehints`, `AGENTS.md` | `CLAUDE.md`, rules, `AGENTS.md`, auto memory |
| Headless protocol | `app-server` JSON-RPC (about 250 methods/notifications), `exec --json` | HTTP server + OpenAPI + generated clients, ACP | RPC mode, JSON mode, SDK | ACP server, recipes | stream-json + control requests, Agent SDK |
| Harness tests | 311 integration suites against a mock Responses server; context snapshots | 266 core tests; HTTP cassette recorder; simulation package | vitest; `packages/evals` with docs-lift evals in Docker | state-machine tests, MCP replays, `evals/harbor` | `claude plugin test`, `claude plugin eval` |
| Telemetry | OTel + analytics crate + Statsig exporter | (not traced in this pass) | version check + model catalogue fetch (`PI_OFFLINE`) | PostHog with a baked-in key, opt-out | OTel opt-in; first-party analytics mod |

All rows [primary] from the files cited in the sections below.

## 3. OpenAI Codex CLI (`codex-rs`)

**(1) Loop.** `core/src/session/turn.rs:234` `run_turn` runs pre-sampling compaction, then loops (`:576`): drain pending user input, call `run_sampling_request` (`:2257`), and decide from `needs_follow_up` and token status whether to compact and continue or end the turn. Input typed mid-turn is queued (`session/input_queue.rs`) and injected at the next loop head; the app-server exposes this as `turn/steer` [primary]. Excerpt (`:790-853`, abridged):

```rust
let needs_follow_up = model_needs_follow_up || has_pending_input || resume_prompt;
let token_limit_reached = token_status.token_limit_reached;
...
|| (auto_compaction_enabled && needs_follow_up && (token_limit_reached || candidate.is_some()));
```

**(2) Tools.** One trait, `CoreToolRuntime: ToolExecutor<ToolInvocation>` (`core/src/tools/registry.rs:78`), carries hook payload builders (`pre_tool_use_payload`, `post_tool_use_payload`), telemetry tags and tool-search metadata. `ToolRegistry` distinguishes `register_trusted` from `register_external` and reserves names (`RESERVED_EXTERNAL_TOOL_NAMES = ["exec_command", "shell_command"]`) [primary]. Parallelism is a single lock (`core/src/tools/parallel.rs:347-356`):

```rust
let guard = if supports_parallel { Either::Left(lock.read().await) }
            else                 { Either::Right(lock.write().await) };
```

A tool that does not declare parallel support excludes everything else; no scheduler is needed [primary]. Deferred tools are found by a `tool_search` tool (`tools/handlers/tool_search.rs`), and Code Mode exposes tools to a script runtime (`code-mode*` crates).

**(3) Approval and sandbox.** `AskForApproval` is `UnlessTrusted | OnRequest | Granular(GranularApprovalConfig) | Never`; granular has separate switches for sandbox escalation, execpolicy prompts, skill scripts, `request_permissions` and MCP elicitations (`protocol/src/protocol.rs:1165-1205`). `SandboxPolicy` is `DangerFullAccess | ReadOnly | ExternalSandbox | WorkspaceWrite{writable_roots, network_access, ...}` (`:1252`). `core/src/tools/orchestrator.rs` runs every tool through approval, then a sandboxed attempt, then on a sandbox denial an escalated retry that needs a *fresh* approval ("escalating a sandboxed attempt requires a fresh review of the retry", file header). Linux uses bubblewrap + seccomp with a managed network proxy; Landlock is kept as "legacy" (`sandboxing/src/linux.rs:1,112-125`); macOS uses Seatbelt `.sbpl` profiles (`sandboxing/src/seatbelt_base_policy.sbpl`) [primary]. Command rules are Starlark `prefix_rule(pattern, decision = allow|prompt|forbidden, match, not_match)` where the examples are validated at load time, i.e. rules carry their own unit tests (`execpolicy/README.md`). A "guardian" reviewer model can approve in place of the user (`core/src/guardian/`), with managed `prompt-user` rules that no automatic approval can satisfy (`app-server/README.md`, "Managed human command checkpoints") [primary].

**(4) Context.** `core/src/agents_md.rs`: find the project root by markers (default `.git`), concatenate every `AGENTS.md` from root down to cwd, never walk past the root, prefer `AGENTS.override.md`, cap by `project_doc_max_bytes` [primary, file header]. The system prompt is assembled from typed "context fragments" (about 50 files in `core/src/context/`), so each injected block has a name and can be retained or dropped at compaction. Auto-compact limit is `min(config, 90% of context window)` (`protocol/src/openai_models.rs:609-620`). Local compaction asks for a "CONTEXT CHECKPOINT COMPACTION ... handoff summary for another LLM" (`prompts/templates/compact/prompt.md`) and rebuilds history as always-retained items plus the most recent user messages up to `COMPACT_USER_MESSAGE_MAX_TOKENS = 20_000` plus the summary (`core/src/compact.rs:73,771`). A remote variant (`compact_remote_v2.rs`, `RETAINED_MESSAGE_TOKEN_BUDGET = 64_000`) lets the server compact. `PreCompact`/`PostCompact` hooks run around both. Tool output is truncated by a per-model `TruncationPolicy::{Bytes,Tokens}` (`protocol/src/protocol.rs:3938`, `utils/output-truncation`) [primary].

**(5) Subagents.** Tools in `core/src/tools/handlers/multi_agents_spec.rs`: `spawn_agent`, `send_message`, `followup_task`, `wait_agent`, `list_agents`, `close_agent`, `interrupt_agent` (v1 also `send_input`, `resume_agent`). Thread spawn edges are persisted (`state/migrations/0021_thread_spawn_edges.sql`); there is an agent mailbox and "message board" crates for agent-to-agent messages [primary].

**(6) Persistence.** JSONL rollouts at `~/.codex/sessions/YYYY/MM/DD/rollout-<timestamp>-<id>.jsonl` (`rollout/src/recorder.rs`), indexed by a SQLite state DB (`state/migrations/`, 59 migrations: threads, goals, attachments, projects). Resume replays the rollout (`core/src/session/rollout_reconstruction.rs`). Memory is a two-phase background pipeline that runs when a root session starts: phase 1 extracts from past rollouts, phase 2 consolidates (`memories/README.md`) [primary].

**(7) Config.** Layers in `config/src/config_layer_source.rs`: packaged defaults, MDM, system, enterprise-managed, user (with profile), project `.codex/`, session flags [primary]. Skills (`skills/`, `.agents/skills/<name>/SKILL.md`), hooks (`hooks/`), plugins with marketplaces (`plugin*`, `core-plugins`).

**(8) Telemetry.** `otel/` (exporters `None | Gateway | Statsig | OtlpHttp`, `config/src/types.rs:676`), `analytics/` (first-party events), `feedback/`. For Eileen as a *driver* there is nothing to strip; set the exporter to none in the session config it writes [inferred].

**(9) Tests.** `core/tests/suite/` has 311 files driven by `core/tests/common/responses.rs`, a mock Responses API with SSE builders (`ev_assistant_message`, `ev_completed_with_tokens`...). `core/tests/common/context_snapshot.rs` renders "readable snapshots of captured model context" with volatile text normalised, so a change to what the model sees shows up as a snapshot diff [primary].

**App-server and exec.** `app-server-protocol/src/protocol/common.rs` now names roughly 250 methods and notifications: `thread/start|resume|fork|revert|compact/start`, `turn/start|steer|interrupt`, `thread/queue/*`, `thread/goal/*`, `skills/list`, `hooks/list`, `plugin/*`, `mcpServer/tool/call`, `account/rateLimits/read`, `remoteControl/*`, server requests `item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `item/permissions/requestApproval`, `item/tool/requestUserInput`, `item/tool/call` (client-provided dynamic tools) [primary]. `codex exec --json` emits `thread.started`, `turn.started|completed|failed`, `item.started|updated|completed`, `error` (`exec/src/exec_events.rs:12`). The CLI's subcommand enum (`cli/src/main.rs:145-235`) lists `Mcp`, `AppServer`, `Exec`, `Agents`, `Queue`, `RemoteControl`, `ExecServer`; I found no `mcp-server` subcommand at this commit, so "Codex as an MCP server" should be re-verified before Eileen relies on it [primary for the absence in that file; inferred that it was removed].

## 4. OpenCode 2.5

**(1) Loop.** `packages/core/src/session/run-coordinator.ts` "serializes execution for each key while allowing different keys to run concurrently"; `session/execution.ts` exposes `resume`, `wake` (coalescing doorbell), `interrupt`, `awaitIdle`; `session/runner/step.ts` performs one model request and its tools. New input is recorded durably first (`session/inbox.ts`), then the session is woken, so a crash never loses a prompt [primary].

**(2) Tools.** `src/tool.ts` plus `src/tool/AGENTS.md` (an unusually precise design note): one tool object carries name, schemas and executor; registrations are *transforms replayed in order*, so disposing a plugin "reveals any earlier definition it overrode"; "each model request captures the effective definitions and executors it advertises", so a reload cannot change a call in flight. Tool filtering is "catalog visibility, not execution authorization" [primary]. Tools run as fibers joined together; a non-interrupt failure stops the rest (`step.ts:225-240`). A per-model policy decides which tools are hidden or moved inside Code Mode (`tool/model-policy.ts`).

**(3) Permissions.** Rules are `{action, resource, effect}` with wildcard matching and case rules per platform (`permission/policy.ts`); a missing agent config denies everything (`permission.ts:29`); "Allow always" for a URL saves the *site*, not the page (`permission.ts:139`). Leaves call `permission.assert({action, resources, save, ...Permission.invocation(context)})`; a decline travels as a defect so no tool can swallow it (`tool/AGENTS.md`). Plugins can hook `permission.evaluate` [primary]. No OS sandbox in core.

**(4) Context.** `instruction-discovery.ts`: `AGENTS.md`, with `CLAUDE.md` standing in where no `AGENTS.md` exists and `~/.claude/CLAUDE.md` when the global one is missing (`:43,127-129`). Compaction (`session/compaction.ts`, 1,345 lines) is the most carefully engineered of the set [primary]:

```ts
const SHRINK_STEPS = [0.85, 0.7, 0.5, 0.35]   // after each "too long" rejection
const RESERVE_MIN = 16_000; const RESERVE_SHARE = 0.15
const PRECOMPUTE_LEAD = 60_000                 // start a background summary this early
const CACHE_LIFETIME = 5 * 60_000; const CACHE_MARGIN = 30_000
const PRECOMPUTED_TAIL_SHARE = 0.4
```

It starts a summary in the background 60k tokens before the ceiling (only while the prompt cache is still warm), swaps it in with a verbatim tail, and degrades the transcript it summarises in five levels (whole, outputs clipped to 2,000 chars, outputs removed, user text only, omitted). The summary template has fixed headings: Objective, Requirements, Decisions, Work State (Completed / Active / Blocked), Next Move, Relevant Files (max 15), Important Context. Tool output is bounded at 2,000 lines or 50 KiB with the full text saved under `tool-output/` for 7 days (`tool-output.ts:13-16`).

**(5) Subagents.** `tool/plugin/subagent.ts`: always background; the call returns a `sessionID` at once and the parent later receives `<background-result kind="subagent">`; the description tells the model "DO NOT sleep, poll, proactively check"; follow-ups reuse the `sessionID`. A `wait` tool exists for when the parent has nothing else to do [primary].

**(6) Persistence.** SQLite through drizzle (`session/sql.ts`, `store.ts`), an event projector (`session/projector.ts`), full-text session search (`search-index.ts`), a `home-memory` plugin [primary].

**(7) Plugins.** `packages/plugin` offers promise and Effect APIs. Hook domains: `session` (`prompt`, `context`, `compaction`, `generate`, `title`, `model.request`, `http.request/response`, `retry`, `fork`), `tool` (`execute.before` may reject, `execute.after`), `permission.evaluate`, `shell` (`create.before`) (`plugin/src/promise/*.ts`). Skills, commands, agents and MCP are all installed as internal plugins (`core/src/plugin/`) [primary].

**(9) Tests.** 266 files in `packages/core/test`; `packages/http-recorder` "record and replay Effect HTTP and WebSocket traffic with deterministic cassettes" with redaction; `packages/simulation` (backend, frontend, control server, recording) [primary].

**Server split.** Dependency rule in `AGENTS.md`: Schema to Core and Protocol, then to Server; clients may use Schema and Protocol only; the Rust client is generated from the OpenAPI document [primary].

## 5. Pi 1.10 (deliberately minimal)

**(1) Loop.** `packages/agent/src/agent-loop.ts` is 952 lines in total. Two loops (`:188-322`): the inner runs while there are tool calls or *steering* messages (typed while the agent works, delivered after the current tool batch); the outer checks *follow-up* messages (delivered only when the agent would stop). Hooks on the loop config: `transformContext`, `convertToLlm`, `prepareNextTurn`, `beforeToolCall`, `afterToolCall` (`types.ts`) [primary].

**(2) Tools.** Parallel by default with `Promise.all`; one tool with `executionMode: "sequential"` makes the whole batch sequential (`agent-loop.ts:527-529`). Seven built-ins: read, write, edit, bash, grep, find, ls (`coding-agent/src/core/tools/`) [primary].

**(3) Permissions.** None: "it does not ask for approval before every tool call"; safety "comes from limiting the files, credentials, processes, and network services Pi can access" (`coding-agent/docs/security.md`). Project trust only gates loading a folder's extensions [primary].

**(4) Context.** `shouldCompact = contextTokens > contextWindow - reserveTokens` with `reserveTokens: 16384, keepRecentTokens: 20000` (`core/compaction/compaction.ts:126-270`); the cut point walks back from the newest entry and may cut at a user or assistant message, never at a tool result. Truncation `DEFAULT_MAX_LINES = 2000`, `DEFAULT_MAX_BYTES = 50 * 1024` (`tools/truncate.ts`). Instruction candidates `AGENTS.override.md, AGENTS.md, CLAUDE.md`; `SYSTEM.md` replaces and `APPEND_SYSTEM.md` appends to the system prompt (`core/resource-loader.ts:215,1260-1279`) [primary].

**(5) Subagents.** Not built in: "skips features like sub-agents and plan mode. Ask Pi to build what you want" (`README.md`) [primary].

**(6) Sessions.** One JSONL file per session where every entry has `id` and `parentId`, forming a tree; a "leaf" pointer selects the active branch, so fork and rewind need no copy. Entry types include `message`, `compaction`, `branch_summary`, `model_change`, `usage`, `label`, `custom`, `context_edit` (`core/session-manager.ts:44-182`) [primary].

**(7) Extensions.** TypeScript modules loaded with jiti: `pi.on(event)`, `registerTool`, `registerCommand`, `sendMessage`, `appendEntry` (custom data in the session file) (`docs/extensions.md`). Pi now has first-party `packages/mcp`, `packages/codemode`, `packages/durable`.

**(8) Telemetry.** Startup calls to `pi.dev` for version and model catalogue; `PI_OFFLINE` disables both (`docs/environment-variables.md:84-85`) [primary].

**(9) Evals.** `packages/evals`: `*.docs.eval.ts` runs each case in two isolated containers, `without_docs` and `with_docs`, and reports **lift**; i.e. it measures whether the documentation changes agent behaviour (`packages/evals/README.md`) [primary].

## 6. Goose 1.63

**(1) Loop.** `crates/oi-kit-agent/src/machine.rs:169` `StateMachine::step` walks an ordered list of steps; each `Operation` inspects the persisted conversation and returns `NotApplicable` or `Applied(StepResult{effects, applied_step, status})` with `RunStatus::{Continuing, Yielded, Cancelled}` (`operation.rs:184-199`). The module doc: "Runs an ordered, re-entrant pipeline over persisted conversation state" (`crates/goose/src/agents/state_machine/mod.rs:1`). Operations may stamp notes on a message "so that a pipeline rebuilt from the persisted conversation reaches the same conclusion" (`operation.rs:96-99`). Goose's operations are one file each: `ops_toolcalling`, `tool_approval`, `ops_retry`, `ops_subagent`, `ops_skills`, `ops_stop_hook`, `ops_tool_pair_compaction`, `ops_thinking_recovery`, `ops_final_output` [primary]. Effects are data (`GooseEffect::{Conversation, CompactConversation, SetRecipe, SetExtensionState, RecordUsage}`, `effects.rs:9-19`).

**(2) Tools.** Every tool is an MCP "extension"; built-in ones are in-process "platform extensions" (`agents/platform_extensions/`: developer, todo, summon, chatrecall, code_execution, scheduler, apps).

**(3) Permissions.** `GooseMode` (auto, approve, smart-approve; `oi-kit-provider-types/src/goose_mode.rs`) plus a chain of inspectors: `security/security_inspector.rs`, `adversary_inspector.rs`, `egress_inspector.rs`, a repetition inspector and `permission/permission_judge.rs` (a model classifies read-only versus write tools). Hooks add a `PreToolUseResult` event that reports the final allow or deny with `blocked_by` and `reason` (`hooks/mod.rs:246-256`) [primary].

**(4) Context.** Compaction at 80% (`oi-kit-context-management/src/lib.rs:34`), separate "tool pair" compaction, `.goosehints` and `AGENTS.md` loaded with imports and per-subdirectory hints (`hints/`, `ops_subdirectory_hints.rs`).

**(5) Subagents and recipes.** `summon` extension: `load` (discover recipes, subrecipes, skills, agents) and `delegate` (run a subagent with `max_turns`, extra context, resume) (`platform_extensions/summon.rs`). A `Recipe` is a YAML file with `version, title, description, instructions, prompt, extensions, settings, activities, author`, typed parameters and subrecipes (`recipe/mod.rs:44-212`) [primary].

**(8) Telemetry.** PostHog with a key in source; off by `GOOSE_TELEMETRY_OFF=1` or config `GOOSE_TELEMETRY_ENABLED=false` (`crates/goose/src/posthog.rs:16-50`) [primary]. Strip if ever embedded.

**(9) Tests.** `crates/goose/tests/` (state-machine API, compaction, permission precedence, `mcp_replays/` recorded MCP sessions), `goose-test-support` (fake MCP, OTel capture), `evals/harbor` (Harbor benchmark runner) [primary].

## 7. Claude Code 2.1.346: the public surface Eileen drives

Sources: `claude-code/CHANGELOG.md`, `plugins/README.md`, `mods/README.md` [primary]; docs at code.claude.com fetched 2026-12-13 [primary].

**Headless and stream-json** (https://code.claude.com/docs/en/headless.md, read whole):
- `--bare` skips hooks, skills, subagents, MCP discovery, auto memory and `CLAUDE.md`, and "will become the default for `-p` in a future release". **In bare mode Claude Code does not use the claude.ai login or `CLAUDE_CODE_OAUTH_TOKEN`**, and hooks passed with `--settings` do not run. Eileen depends on both the subscription login and its guard hook, so it must never inherit a bare default [primary + inferred].
- `--permission-prompts none` (2.1.259+) or `permissions.denyInsteadOfPrompting`: do not consult the permission host; denials appear as `permission_denied` system messages and in the result's `permission_denials`.
- `system/init` carries `capabilities` (`interrupt_receipt_v1`, `interrupt_cancel_queued_v1`, `mcp_read_resource_v1`), `plugins`, `plugin_errors`, `mcp_servers`, `mcp_server_errors`. "Check it to feature-detect instead of comparing version strings."
- `system/api_retry` with `attempt`, `max_retries`, `retry_delay_ms`, `error` category (`rate_limit`, `overloaded`, `authentication_failed`, `billing_error`...).
- A `result` is not the end: "a message such as a task notification can follow a result and start another turn". After stdin closes, a run waits up to 10 minutes for background work (`CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS`); stream-json adds `keep_alive` lines (2.1.333).
- Subagent messages carry `parent_tool_use_id`; `--forward-subagent-text` adds their text and thinking at every nesting depth.
- SIGTERM exits 143 and records no result; send an interrupt first.
- Changelog items since 2.1.304: output escapes DEL/C1/format characters as `\uXXXX` (2.1.311); `--allowedTools`/`--tools` must be one value, not several (2.1.333); `-p` ends with `is_error: true` when auto mode could not check an action (2.1.337); an `Interrupt` hook event (2.1.335); hooks receive `model` and `context_window.context_window_size` (2.1.345); auto-compact `auto` near 400K on 1M models, `-p` included (2.1.334); `claude -p` stops before continuing another account's session unless `--allow-account-switch` (2.1.341).

**Control protocol** (https://code.claude.com/docs/en/agent-sdk/typescript.md, partial): `Query` methods include `interrupt`, `setPermissionMode`, `setModel`, `mcpServerStatus`, `setMcpServers`, `reconnectMcpServer`, `getContextUsage`, `stopTask`, `backgroundTasks`, `reloadSkills`, `reloadPlugins`, `rewindFiles`, `applyFlagSettings`, `streamInput` [primary]. Each is a control request on the same stdio that Eileen already writes interrupts to [inferred from Eileen's `stream::control`].

**Hooks** (https://code.claude.com/docs/en/hooks.md): 35 events. Beyond the seven Eileen subscribes to: `PostToolBatch` (after a parallel batch, can stop the loop), `PreCompact`/`PostCompact`, `InstructionsLoaded`, `TaskCreated`/`TaskCompleted`, `Interrupt`, `UserPromptExpansion`, `PreSkillShellCommand`, `WorktreeCreate`/`WorktreeRemove`, `Elicitation`/`ElicitationResult`, `ConfigChange`, `FileChanged`, `SessionEnd`. Handler types `command`, `http`, `mcp_tool`, `prompt`, `agent`; default timeout 600 s for the first three [primary].

**Subagents** (https://code.claude.com/docs/en/sub-agents.md): frontmatter `tools`, `disallowedTools`, `model`, `permissionMode`, `maxTurns`, `skills`, `mcpServers`, `hooks`, `memory`, `background`, `isolation: worktree`, `effort`, `autoCompactWindow`, `omitClaudeMd`. `--agents` takes JSON or (non-interactive) a file path. Nesting to three layers (`CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH`), 20 concurrent by default (`CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS`). A subagent's final report is scanned for instruction-shaped text before the parent sees it. Transcripts at `~/.claude/projects/{project}/{sessionId}/subagents/agent-{agentId}.jsonl` [primary].

**Dynamic workflows** (https://code.claude.com/docs/en/workflows.md, read whole): a JavaScript script with `agent()`, `pipeline()`, `parallel()`, `phase()`, `log()`, `args`; "the script holds the loop, the branching, and the intermediate results itself, so Claude's context holds only the final answer". `Date.now()` and `Math.random()` throw so a relaunch replays deterministically; completed agents return saved results; up to 16 concurrent agents (`CLAUDE_CODE_WORKFLOW_MAX_CONCURRENT_AGENTS`, 1 to 256), 1,000 `agent()` calls per run; sibling agents are held up to 5 s so they read the first one's prompt cache. Available in `claude -p`; the `Workflow` tool goes through normal permission evaluation and a `--permission-prompt-tool` can approve it. `/deep-research` is bundled. Off with `disableWorkflows` or `CLAUDE_CODE_DISABLE_WORKFLOWS=1` [primary].

**Background sessions** (https://code.claude.com/docs/en/agent-view.md): `claude --bg` (cannot combine with `-p`), `claude agents --json --all`, `attach|logs|stop|respawn|rm`, a supervisor daemon with state in `~/.claude/jobs/<id>/`; research preview [primary].

**Skills** (https://code.claude.com/docs/en/skills.md): frontmatter `disable-model-invocation`, `user-invocable`, `allowed-tools`, `disallowed-tools`, `context: fork`, `agent`, `background`, `paths`, `hooks`; description + `when_to_use` cut at 1,536 characters in the listing; after compaction the most recent invocation of each skill is re-attached (5,000 tokens each, 25,000 shared); `!` shell injection runs before the model sees the skill; frontmatter over 64 KB is not loaded (2.1.340) [primary].

**Memory** (https://code.claude.com/docs/en/memory.md): imports to four hops; `claudeMdExcludes`; auto memory loads the first 200 lines or 25 KB of `MEMORY.md`; `AGENTS.md` is read when no `CLAUDE.md` exists at or above cwd, through the built-in plugin `cc-plugin-agents-md@builtin` with option `instructionFiles` [primary].

**Plugins and mods.** The repo's marketplace lists 12 plugins (feature-dev, code-review, hookify, plugin-dev, ralph-loop, security-guidance, agent-sdk-dev, two output-style plugins...) now developed in `anthropics/claude-plugins-official`. `mods/` publishes seven built-in mods as source (`sec-default`, `diff`, `telemetry`, `agents-md`, `privacy`, `hipaa-default`, `easel`) with tests run by `claude plugin test`, where "a call they leave unanswered throws, naming its event" [primary, `mods/README.md`].

**Gaps found in Eileen against this surface** (checked by grep in `crates/eileen-harness`, `docs/wp/WP3-harness.md`, `docs/BUILD.md`):
- `SUBAGENT_TOOLS` is `["Task", "Agent"]` (`crates/eileen-harness/src/lib.rs:258`). The `Workflow` tool and skills with `context: fork` also start subagents and are not named anywhere in the harness [primary for the grep; inferred that this is an unclosed path around the v0.1 "no subagents" rule].
- No handling of `system/api_retry` or `compact_boundary` in `stream.rs`; no mention of `--forward-subagent-text`, `--await-initialize`, `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS`, `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS` or `denyInsteadOfPrompting` [primary for the grep].

## 8. Two newer harnesses worth a look

**Hermes Agent** (Python, MIT). `agent/background_review.py`: after a turn, a daemon thread "replays the conversation snapshot in a forked AIAgent and asks 'should any skill/memory be saved or updated?'"; the fork "inherits the parent's live runtime ... so it hits the same prefix cache, and runs under a dispatch-side tool whitelist"; the main conversation is never touched. `tools/skill_manager_tool.py` takes a per-skill mutation lock and runs a security scan on every skill write (`_security_scan_skill`, `_skill_mutation_lock`) [primary]. This is the same job as Eileen's librarian, done on the hot cache.

**Codewhale** (Rust, MIT). `crates/engine/src/receipts.rs`: one builder that "only reads", built from the persisted transcript, an approval log (`approval_receipts.jsonl`) and before/after workspace snapshots, "including files a shell command changed, which no tool record names"; it "exports no reasoning text and no raw tool output". `crates/lane`: a lane is one running workflow instance with a registry file and an ndjson log, on tmux or inline, with its own worktree [primary].

## Recommendations for Eileen

### A. Native features of the vendor CLI to exploit (configuration and parsing, not new machinery)

| # | Recommendation | Verdict | Pri | Lands in |
|---|---|---|---|---|
| A1 | Add `Workflow` (and decide on forked skills) to the disallowed subagent tools, or allow them deliberately; today only `Task` and `Agent` are named. Also set `CLAUDE_CODE_DISABLE_WORKFLOWS=1` in brain sessions. | adopt | P0 | eileen-harness, WP3 |
| A2 | Pin against the `--bare` default: add a drift check that a non-bare `-p` session still loads `--settings` hooks and uses the subscription login; fail `eileen doctor claude` loudly if `system/init` shows the guard hook or `eileen` MCP missing. | adopt | P0 | eileen-harness, WP3 |
| A3 | Refresh fixtures from 2.1.304 to 2.1.346 and parse the new lines: `system/api_retry` (speak "rate limited, retrying in N s"), `permission_denied`, `compact_boundary`, `plugin_errors`, `mcp_server_errors`; pass `--allowedTools` as one value (2.1.333). | adopt | P0 | eileen-harness (`stream`, `contract`) |
| A4 | Treat `result` as "turn ended", not "job ended": a task notification can start another turn. Set `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS` and `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS` explicitly per session kind (off for the brain). | adopt | P0 | eileen-harness, eileen-core |
| A5 | Use dynamic workflows for the owner's "deep research fan-out" and "parallel agents" wants in *worker* sessions: allow `Workflow(deep-research)` through `mcp__eileen__approve`, cap with `CLAUDE_CODE_WORKFLOW_MAX_CONCURRENT_AGENTS`, read progress from `parent_tool_use_id` + `--forward-subagent-text`. Cheaper than Eileen fanning out N sessions because siblings share the prompt cache. | adapt | P1 | eileen-harness, WP3, WP12 |
| A6 | Subscribe the bus to `PreCompact`/`PostCompact`, `PostToolBatch`, `Interrupt`, `TaskCreated`/`TaskCompleted`, `InstructionsLoaded`. `PostCompact` lets the HUD say "context was summarised"; `PostToolBatch` is the natural point for the trajectory recorder to close a step. | adopt | P1 | eileen-harness (`BUS_HOOKS`), eileen-learn |
| A7 | Give workers named subagents through `--agents <file>` when subagents are enabled: fixed `tools`, `maxTurns`, `isolation: worktree`, `omitClaudeMd`. Keep `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH=1` at first. | adapt | P1 | eileen-harness, WP3 |
| A8 | Ship Eileen's learned skills as a plugin directory (`--plugin-dir`, already a flag) with `disable-model-invocation`, `allowed-tools` and `paths` frontmatter set by trust level; keep frontmatter small (64 KB limit; 1,536-character listing cut). | adapt | P1 | eileen-skills, eileen-learn, WP7 |
| A9 | Use control requests Eileen does not send yet: `getContextUsage` (decide when to recycle a warm brain instead of letting it compact), `setModel`, `mcpServerStatus`, `stopTask`. Gate each on `capabilities`. | adapt | P1 | eileen-harness (`stream::control`) |
| A10 | For the Codex slot, target `turn/steer`, `thread/queue/*`, `thread/goal/*`, `item/tool/call` (dynamic tools: Eileen's tools without a separate MCP process), `item/permissions/requestApproval`, and generate types from `codex app-server generate-json-schema`. Re-verify that a Codex MCP-server mode still exists before planning on it. | adapt | P2 | eileen-harness, WP12 |
| A11 | Do not adopt `claude --bg` / `claude agents` as Eileen's supervisor (research preview, own daemon, state files documented as unstable). Read `claude agents --json --all` only to *show* sessions the user started elsewhere. | skip (read-only use) | P2 | eileen-mesh, WP12 |

### B. Patterns to copy into Eileen's own code

| # | Pattern (source) | Verdict | Pri | Lands in |
|---|---|---|---|---|
| B1 | **Context snapshot tests** (Codex `core/tests/common/context_snapshot.rs`): render everything a session is given (command line, settings, MCP config, system prompt, first user line) as one normalised insta snapshot per session kind, so any change to what the model sees is a reviewed diff. Eileen snapshots the spawn files; extend to the assembled prompt. | adopt | P0 | eileen-harness, WP3 |
| B2 | **Read/write gate for parallel work** (Codex `tools/parallel.rs`): each Eileen MCP tool declares `parallel: bool`; parallel tools take a read lock, others the write lock. Removes ad hoc ordering rules for desktop input versus read-only state tools. | adopt | P1 | eileen-mcp |
| B3 | **Ordered re-entrant operations with notes on the record** (Goose `oi-kit-agent`): already Eileen's shape. Copy two details: each operation returns `NotApplicable` or effects, and writes a note so a rebuilt pipeline "reaches the same conclusion". Use for skill replay (step, check, fallback). | adapt | P1 | eileen-core, eileen-learn |
| B4 | **Durable inbox then wake** (OpenCode `session/inbox.ts`, `execution.ts`): record the user's utterance before waking the session; `wake` coalesces. Also Pi's split of *steering* (deliver after the current tool batch) versus *follow-up* (deliver when the agent would stop) as two queues in the core. Maps directly to voice interruptions. | adopt | P1 | eileen-core |
| B5 | **Background post-turn review on the warm cache** (Hermes `background_review.py`): fork the finished job's session (`--resume --fork-session`, already in `CLAUDE_FLAGS`) for the librarian instead of a cold session, with a tool whitelist; the fork reads the parent's prompt cache. Keep Eileen's rule that nothing becomes a skill without the user. | adapt | P1 | eileen-learn, eileen-harness |
| B6 | **Receipts from persisted records plus workspace snapshots** (Codewhale `receipts.rs`): build "why did you do that?" only from the trajectory, the approval log and the `refs/eileen/` snapshot diff, so files changed by shell commands are included; export no reasoning and no raw tool output. | adopt | P1 | eileen-learn, eileen-harness (`git`) |
| B7 | **Rules that carry their own examples** (Codex execpolicy `match` / `not_match`, validated at load): require every guard rule and every learned L1 template to ship positive and negative examples that are checked when loaded. | adopt | P1 | eileen-guard, eileen-skills |
| B8 | **Fresh approval for an escalated retry** (Codex `orchestrator.rs`); **"allow always" saves the narrowest resource** (OpenCode: the site, not the URL); **a decline cannot be caught by a tool** (OpenCode defect channel). All three are small invariants for `approve`. | adopt | P1 | eileen-core, eileen-mcp |
| B9 | **Tool output bound with spill file** (OpenCode and Pi: 2,000 lines / 50 KiB, full text kept 7 days): apply to Eileen's own MCP tool results (accessibility trees, Mesh recaps) and return the path. Claude Code itself spills any MCP result over 25,000 tokens or about 50,000 characters, not only background ones ([context management](2026-12-context-management.md), H17). | adopt | P1 | eileen-mcp |
| B10 | **Structured summary template** (OpenCode `SUMMARY_TEMPLATE`: Objective, Requirements, Decisions, Work State, Next Move, Relevant Files, Important Context) for Mesh "recap" and for handing a job from brain to worker or between machines. Do not build compaction itself; the vendor CLI owns it. | adapt | P1 | eileen-mesh, WP12 |
| B11 | **Subagent tool wording** (OpenCode `subagent.ts`): return an id at once, deliver a tagged result later, tell the model not to poll, reuse the id for follow-ups. Use this contract for Mesh's "start an agent on a machine" tool. | adopt | P1 | eileen-mesh, eileen-mcp, WP12 |
| B12 | **Transform-replay registry and per-request capture** (OpenCode `tool/AGENTS.md`): third-party MCP routes register as transforms; removing one reveals what it overrode; a session captures its tool set at spawn. | adapt | P2 | eileen-mcp |
| B13 | **Docs-lift evals** (Pi `packages/evals`): run the same scenario with and without a skill (or an `AGENTS.md` section) and report lift. A direct measure of whether a learned skill earns its place. | adopt | P1 | eileen-learn, WP7 (evaluation amendment #169) |
| B14 | **HTTP/WebSocket cassettes with redaction** (OpenCode `http-recorder`) and **recorded MCP replays** (Goose `tests/mcp_replays`): record real third-party MCP servers once, replay in CI. Complements `eileen-stub-harness`. | adapt | P2 | eileen-mcp, eileen-e2e |
| B15 | **Tree-shaped session log** (Pi `id`/`parentId` + leaf pointer) for Eileen's own job journal, so retry and "go back to before that" need no copy. | adapt | P2 | eileen-record, eileen-core |
| B16 | **Scan subagent and remote reports for instruction-shaped text** before a parent reads them (Claude Code does this for subagent output). Apply to Mesh recaps from another machine. | adopt | P1 | eileen-mesh, eileen-guard |
| B17 | Building Eileen's own agent loop, compaction, OS sandbox or plugin marketplace. | skip | n/a | n/a |
| B18 | Telemetry to strip if any of this code is ever vendored: Goose PostHog (`posthog.rs`), Codex `analytics/` and Statsig exporter, Pi's `pi.dev` startup calls (`PI_OFFLINE`). For driven CLIs, write "exporter none" / leave OTel unset in session config. | adopt (as a checklist) | P2 | WP12 (mesh import), eileen-harness |

## Sources

- Repositories at the commits in the table above (paths cited inline).
- https://code.claude.com/docs/en/headless.md, /workflows.md, /hooks.md, /sub-agents.md, /agent-view.md, /skills.md, /memory.md, /agent-sdk/typescript.md, /claude_code_docs_map (fetched 2026-12-13).
- https://github.com/OpenSourceAssist/Agent-Harnesses-ranklist and https://github.com/HuggerHustle/ai-radar/issues/449 [secondary, popularity only].
- Eileen: `crates/eileen-harness/src/lib.rs`, `session.rs`, `docs/wp/WP3-harness.md`, `docs/research/2026-10-subscription-harnesses.md`.
