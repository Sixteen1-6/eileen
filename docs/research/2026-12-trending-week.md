# GitHub trending, week of 2026-12-13: source study for Eileen

Research date 2026-12-13. Every repository below was shallow-cloned and read with grep/sed only; nothing was built, installed or run, and no OSINT or security tool was pointed at anything. Stars, licences and push dates come from the GitHub search API on the same day.

## How to read this

- **[primary]**: read in the repository source or on the project's or data owner's own page. **[secondary]**: a third party's account. **[inferred]**: my judgment.
- File paths are relative to each repository root at the commit cloned (dates in section 6).
- This report adds to reports A to E and does not repeat their recommendations.
- Verdict words: **adopt** (use as is), **adapt** (copy the pattern, write Eileen's own code), **connector** (optional, user-approved, separate process), **watch**, **skip**.

## 1. Verdict

1. **The most useful finding is a protocol, not a repository.** Orca and herdr both implement **OSC 7501, the "Program Status Protocol"**: the agent CLI writes its own state (idle, working, done, blocked, error; blocked kinds permission, question, auth) into the terminal stream. Orca records it as verified live in Claude Code 2.1.302 (support since 2.1.295), Grok 1.0.60, Codex 0.163.0, pi and Kimi Code [primary: `orca/src/main/agent-hooks/README.md`; `herdr/src/pane/osc.rs:540`]. It is the version-stable replacement for the screen patterns Mesh's imported daemon depends on (report C, section 1.4).
2. **Orca is the product closest to Mesh and far ahead on breadth.** It is an Electron application, not a component, and it reads the Claude credential from the macOS Keychain, calls Anthropic's OAuth usage endpoint and can rotate accounts [primary, section 2.1]. Copy its status and hook design; stay out of its account features.
3. **Hindsight is a good memory server and the wrong shape for D77.** Three of its ideas fit `eileen-learn` without the server.
4. **context-mode is source-available (Elastic License 2.0), not open source.** Eileen cannot bundle it; the design is worth copying for Eileen's own MCP tool results.
5. **worldmonitor is AGPL-3.0 with MIT client SDKs and a hosted MCP server that already has a spoken response mode.** Its free tier is five calls a day. ACLED changed its licence on 2026-11-01 to forbid using its data as "knowledge-base input for any model or system" without consent [primary]. A briefing is feasible on GDELT, UCDP, USGS, market and RSS sources.
6. **Username tools are healthy and more aggressive.** Maigret ships an LLM prompt that writes a named profile; user-scanner probes sign-up and reset endpoints with a browser TLS fingerprint. Neither feature fits Eileen even in self-audit mode. The safer self-audit starts from the user's own inbox.

## 2. Deep reads

### 2.1 Orca (`stablyai/orca`)

MIT, copyright Lovecast Inc.; 179,404 stars; created 2026-03-17; version 1.4.214; TypeScript [primary].

**Architecture** [primary]:
- Electron app (`src/main`, `src/renderer`) with a CLI (`src/cli`, binary `orca`), a daemon (`src/main/orcad`), a React Native phone app (`mobile/`) and a relay service (`cloud/`).
- Native Rust helpers: `native/orca-terminal-host` (a PTY host that owns PTY handles and nothing else; Unix socket with peer UID check or an owner-only named pipe, token from a 0600 file, live handover between daemon versions) and `native/orca-sidecar` (file watcher).
- Desktop control helpers per platform: Swift on macOS (`native/computer-use-macos`), PowerShell on Windows (`native/computer-use-windows/runtime.ps1`), Python on Linux (`native/computer-use-linux/runtime.py`).
- One folder per supported agent under `src/main/` (claude, codex, grok, antigravity, opencode, pi, kimi, deepseek, and about 30 more).

**How it knows what an agent is doing** [primary: `src/main/agent-hooks/README.md`]. Two channels write into one status store:
- *Managed integrations*: per-agent hooks, plugins or extensions that POST to a loopback hook server. They carry state, prompt, tool name and input, the reply, the provider session id, model and subagents.
- *OSC 7501*: read from PTY output; Orca answers the protocol's `?` probe.
- Precedence: hooks win; OSC 7501 fills in when hooks are off, not installed (a fresh SSH host, an agent started by hand) or silent for two minutes.
- Stated limit: OSC 7501 has no field for prompt, tool input, reply, model or session id, so hooks are still needed.
- Stated side effect: Claude Code stops putting its status glyph in the window title once the terminal answers the probe.

**Tool gating through hooks** [primary, same file]. Only Claude Code's POSIX hook script waits for a decision: it waits at most 8 seconds, Orca answers within 6, and a timeout, an error or Orca being down prints `{}` "so the call proceeds as if Orca were not there". The Windows `.cmd` variant does not block. Hooks from SSH and WSL agents go to a relay on the host that forwards status only.

**Sessions and orchestration** [primary]: an agent runs as the raw CLI in a PTY or as a structured chat over ACP (`src/main/acp`). Orchestration is a skill plus the CLI: `skills/orchestration/SKILL.md` is a stub that tells the agent to run `orca skills get orchestration`, which prints the guide matching the installed binary, so skill and binary cannot drift apart. Task graphs and dispatch live in `src/cli/orchestration`.

**Remote and phone** [primary]: desktops and phones each open an outbound WebSocket to a relay cell; frames are end-to-end encrypted with an X25519 keypair exchanged by QR code (`src/main/runtime/rpc/server/pairing/e2ee-keypair.ts`, tweetnacl box). The relay source is in `cloud/`; its deployment is in a private repository. Slack, Linear and GitHub events arrive through a **hosted connector service that Orca runs and that is not in the repository** (`cloud/README.md`).

**Accounts: the part Eileen must not copy** [primary]:
- `src/main/claude-accounts/runtime-auth/keychain.ts` reads the generic password `Claude Code-credentials` from the macOS Keychain with the `security` command.
- `src/main/rate-limits/providers/claude/claude-oauth-usage-request.ts` calls `https://api.anthropic.com/api/oauth/usage`; `claude-reset-grant-client.ts` calls an organisation `reset_rate_limits` endpoint.
- `src/main/claude-accounts/profiles/` keeps several Claude accounts by setting `CLAUDE_CONFIG_DIR` per profile, and `src/main/providers/accounts/automatic-account-switch.ts` moves work to another saved account when one is cut off (Claude, Codex, Antigravity). It is off unless the setting is `true` (`src/shared/settings/host-owned-settings.ts:50`).
- Report A quotes Anthropic's Usage Policy of 2026-12-08 and Antigravity's ban on extracting credentials or tokens. Whether Orca's behaviour breaches either is for the vendors to say [inferred]; it is plainly outside Eileen's rule of never reading vendor credential files.

**Telemetry** [primary: `src/main/telemetry/consent.ts`, `posthog-transport.ts`]: PostHog. Consent resolves to `pending_banner` until the user chooses, missing settings "fail closed", and `DO_NOT_TRACK`, `ORCA_TELEMETRY_DISABLED` and any CI variable disable sending.

#### Orca against Mesh/OpenHarness and herdr

| | Mesh (`mesh/` from OpenHarness + `eileen-mesh`) | herdr | Orca |
|---|---|---|---|
| Form | TypeScript daemon on Node 24, Eileen's Rust crate in front | one Rust binary, terminal UI, Apache-2.0 | Electron app + CLI + phone app, MIT |
| Agent state | hooks plus screen patterns pinned to CLI versions (report C) | screen patterns from per-agent TOML manifests that update from a catalog URL without a new binary (`src/detect/manifest_update.rs`), plus OSC 7501 | hooks first, OSC 7501 as fallback and as an extra facet |
| Structured sessions | none (TUI in a pane) | not checked | ACP chat beside the PTY |
| Other machines | own relay, pairing code + PAKE, X25519, ChaCha20-Poly1305 | SSH machines in one window | SSH, remote server, cloud VM per worktree, relay for phones |
| Agent-to-agent | off by decision (report C, R2) | CLI and socket API, `wait` until blocked | orchestration skill, task graphs |
| Vendor config written | hooks and allow rules (report C, R1) | yes, optional integrations (`src/integration/claude_settings.rs`, `config_edit.rs`) | hooks, plugins, extensions for about 30 agents |
| Vendor credentials | never | no credential access found in `src/` | read (Keychain, usage endpoint) |

[primary for each cell from the repositories; the Mesh column from the context file and report C.]

What this means for Mesh [inferred]:
- Mesh's remaining difference is the same one report A named: one voice layer routing across vendors under Eileen's permission tiers. Orca does not have Eileen's rule that consequential actions need the user's physical input.
- Orca's status table lists, per CLI and version, which states and blocked kinds are really sent: free test data for Mesh's engine canary (report C, R3).
- For users who already run Orca, Eileen can treat it as an app with its own route (`orca status --json`): a connector, not a dependency.

### 2.2 Hindsight (`hindsightai/hindsight`)

MIT, copyright Vectorize AI, Inc. (the company renamed itself Hindsight AI); 72,517 stars; Python [primary].

**Architecture** [primary]:
- A FastAPI server (`hindsight-api-slim/hindsight_api`) on PostgreSQL (embedded `pg0` for local use), with clients, a CLI and an MCP server (`mcp_tools.py`).
- **Retain** runs an LLM to extract facts, entities, relations and times (`engine/retain/fact_extraction.py`). **Recall** runs four retrievals in parallel (vector, BM25, graph links, time range) and merges them with reciprocal rank fusion and a cross-encoder (`engine/search/fusion.py`, `reranking.py`). **Reflect** is an agent loop over the bank (`engine/reflect/agent.py`).
- **Observations**: background consolidation merges facts into beliefs that carry a `proof_count`, the supporting source facts, and earlier states kept in brackets with a timestamp instead of being overwritten (`engine/consolidation/prompts.py`).
- **Mental models and pages**: a standing question whose answer is rewritten in the background; reading one is a database read with no model call.
- **Decision models**: a 0.8B model (`hs-decide-1-flash`, Apache-2.0) answers the small typed judgments, as in report A's item 13.

**Subscriptions** [primary: `engine/providers/claude_code_llm.py`]: a `claude-code` provider runs the model through the Claude Agent SDK on the host's `claude auth login`, pointed away from `~/.claude` so the user's hooks do not fire inside memory work. Background extraction can therefore spend the user's plan.

**Coding-agent plugin** [primary: `hindsight-integrations/coding-agents`]: three hooks (`SessionStart`, `UserPromptSubmit`, `Stop`, `hooks/hooks.json`), page tools for the agent, and **`autoUpdate` on by default**: once a day a session start checks npm and re-stages a newer runtime in the background. Its own benchmark claims no accuracy change on 61 tasks but fewer corrections per task (Claude Code 0.85 to 0.36) [the vendor's numbers].

**Telemetry**: operator-configured Prometheus and OpenTelemetry only; no product analytics found in the API package [primary for what was found].

#### Hindsight against D77 and claude-mem

| | D77 (Eileen) | Hindsight | claude-mem |
|---|---|---|---|
| Where the person lives | the vendor's native notes, written only by Eileen's writer; `learn.sqlite` is a derived index | Hindsight's own bank in Postgres | `~/.claude-mem` SQLite with FTS5, worker service |
| Write path | Eileen's writer, Keep/Drop by the user | LLM extraction on every retain, background consolidation | hooks capture and compress sessions |
| Model calls for memory | none beyond the brain | many (or a decision model) | yes |
| Runtime | none extra | Python server + Postgres | Bun worker + hooks |
| Telemetry | none | none found | anonymous analytics **on by default**, cloud sync opt-in [primary: README] |
| Licence | MIT | MIT | Apache-2.0 |

Reading [inferred]:
- Adopting either as Eileen's store would create the "parallel user model" D77 rejects, add a server, and spend plan quota on background extraction. **Skip as the store.**
- **Adapt three things** into `eileen-learn`: (a) every learned note carries its evidence (quote, job id) and a proof count, and a change keeps the earlier state instead of replacing it; this strengthens report C's R12 and R13; (b) "standing question, precomputed answer" as the form of the small always-loaded hub index, refreshed at slot recycle, so the brain boots with settled knowledge and no retrieval; (c) "corrections per task" as a learning-loop metric: count how often the user stops or corrects Eileen on a repeated task with and without the learned skill.
- If Eileen ever lists Hindsight's plugin as a connector, pin the version and turn `autoUpdate` off: a daily background runtime swap is a supply-chain path into every worker session.

### 2.3 worldmonitor (`koala73/worldmonitor`)

AGPL-3.0-only; 94,046 stars; created 2026-01-08; TypeScript; server card version 1.64.0 [primary].

**Architecture** [primary: `ARCHITECTURE.md`, repo layout]: a Vite web app, edge functions under `api/`, protobuf contracts under `proto/`, seeders that precompute read models into Redis, a relay for AIS and other streams, a Tauri 2 desktop app, a CLI and terminal dashboard (`cli/`), and SDKs (`sdk/python`, `go`, `ruby`, `rust`).

**Licence** [primary: `docs/license.mdx`, `TRADEMARK.md`, `sdk/rust/LICENSE`]:
- The platform is AGPL-3.0-only with an optional commercial licence. The name is a protected mark.
- The thin clients are MIT: the npm CLI and the Python, Ruby and Go SDKs are named in the licence page; the Rust SDK carries its own MIT `LICENSE` file.
- Outputs of the hosted service are governed by a separate EULA by plan. I did not read the EULA; check it before Eileen stores or re-serves hosted output.

**MCP server** [primary: `docs/mcp-overview.mdx`, `server.json`, `docs/mcp-tools/`]:
- Remote, streamable HTTP at `https://worldmonitor.app/mcp`, in the official registry as `app.worldmonitor/mcp`. OAuth 2.1 with PKCE, or an `X-WorldMonitor-Key` header.
- About 65 `get_*` tools across markets, energy, conflict, country risk, sanctions, cyber, chokepoints, trade, disasters and news.
- **Tiers**: anonymous callers get only `get_sources` (10 requests a minute per IP). A free account gets **5 calls per UTC day** on cache-read tools. Pro gets 50 units a day, Pro Business 250. Everything with server-side logic, including `get_world_brief`, is subscription-only.
- `get_world_brief` reads a precomputed, citation-checked snapshot with no model call at request time, returns per-story outlet counts and a provenance record per outlet (tier, state affiliation, known biases), and serves last-known-good content up to three hours old with a stale notice.
- **`response_mode: "spoken"`** exists for voice agents on seven tools: for the world brief it returns two or three sentences, the brief's age and the first three headlines (`docs/mcp-tools/discovery.mdx`).
- CI probes the production MCP surface every 15 minutes and calls every read-only tool four times a day (`ARCHITECTURE.md`).

**Data** [primary: `docs/data-sources.mdx`, `.env.example`]: GDELT, UCDP, USGS, NASA FIRMS, GDACS, IMF PortWatch, AISStream, OpenSky, Wingbits, adsb sources, Polymarket, FRED, EIA, Finnhub, World Bank, IMF, Cloudflare Radar and curated RSS. **The hosted site "holds no ACLED data: it has no ACLED credentials or licence"**; ACLED appears only when a self-hoster supplies their own login.

**Self-hosting** [primary: `SELF_HOSTING.md`]: Docker stack with Redis and the relay; keys are optional; a local OpenAI-compatible model can write summaries. The default build loads an Umami analytics script from the project's domain unless `VITE_ANALYTICS_ENABLED=false` is set at build time.

### 2.4 context-mode (`mksglu/context-mode`)

**Elastic License 2.0** (the API reports no SPDX licence); 38,833 stars; JavaScript [primary: `LICENSE`]. ELv2 lets anyone use, copy and modify the code but forbids offering it as a hosted service and removing licence-key functions. It is not an open-source licence and cannot be folded into MIT Eileen.

**How it works** [primary: README "How it works", which cites `src/core/policy/decide.ts`, `src/core/tools/execute.ts`, `src/core/store/fts.ts`, `src/core/hooks/dispatch.ts`]:
- A `PreToolUse` hook denies a full-file Read over 16,384 bytes, one-file shell dumps (`cat`, `tail`), WebFetch, curl and wget, and its reply names the exact replacement call.
- `ctx_execute` runs the agent's script and returns only what it prints (capped at 16,384 bytes). The README is honest that this is not a security boundary: the code "runs on your host as your user... Here 'sandbox' means the output stays in the sandbox and out of the context."
- Full output is chunked (4,096 bytes, heading-aware) into two SQLite FTS5 tables, one Porter-stemmed and one trigram; `ctx_search` ranks each with BM25 and joins them with reciprocal rank fusion (k = 60).
- A `PostToolUse` hook replaces results over 4,096 bytes with the best chunks plus a search hint.
- A journal of prompts, edits, commands and errors yields a state block of at most 2,048 bytes after compaction.
- A hook error always exits 0 with the host's allow reply.
- Zero telemetry, guarded by a test that scans the source for new network call sites (`tests/0008-enforcement.test.mjs`). A separate paid "Gateway" is a hosted proxy.

#### Against Claude Code's native handling

Report B records that Claude Code 2.1.346 spills only background MCP results over 50,000 characters to a file; report A that Code Mode is an experimental opt-in since 2.1.323. Natively, large foreground output enters the context, nothing indexes past output, and compaction is the recovery. context-mode adds prevention, an index and a small resumable state.

For Eileen [inferred]:
- Installed into worker sessions it would be a second gatekeeper in front of Eileen's own (`--permission-prompt-tool mcp__eileen__approve`), and `ctx_execute` is a command-execution surface arriving as an MCP tool, which the tier classifier would have to treat as shell. Do not install by default.
- The pattern fits **Eileen's own tools**, whose results are the large ones Eileen controls: accessibility trees, Mesh recaps, OSINT captures. It extends report B's B9 with an index and a search tool.

### 2.5 OpenCLI (`jackwener/OpenCLI`)

Apache-2.0; 33,304 stars; JavaScript/TypeScript [primary].

- **Shape**: a CLI, a local daemon on `localhost:19825`, and a Chrome extension with `debugger`, `tabs` and `cookies` permissions that drives isolated windows of the user's logged-in browser (`PRIVACY.md`, `src/daemon.ts`). 174 adapter folders under `clis/`.
- **Contract**: every command returns `{ "ok": true, "data": ... }` or `{ "ok": false, "error": { "code", "message", "hint" } }` on stdout. Skills cover adapter authoring and "autofix" (`skills/`).
- **Daemon access control** [primary: comments in `src/daemon.ts` near line 300]: requests with a web `Origin` are refused unless it starts with `chrome-extension://`; a request with no Origin (any local process) passes the origin check, with a custom header as the second guard. So any local program, and any other extension, is on the trusted side of a bridge into the user's logged-in sessions [inferred from that code].
- **Adapters that matter for Eileen's rules** [primary: `clis/`]: `claude`, `chatgpt`, `gemini`, `grok`, `deepseek` and `kimi` adapters drive the vendors' chat websites (`clis/claude/ask.js`, `send.js`); `linkedin` has `people-search` and `connect`. The first group is the "route through a consumer subscription" pattern Eileen's D4 rejects; the second touches the private-individual guardrail.
- The README's sponsor is a proxy seller. The extension policy states no telemetry.

Fit [inferred]: an adapter is a deterministic, testable route to a website, a rung on Eileen's "app's own route first" ladder. Offer OpenCLI only as an optional connector with an allowlist of public-data adapters (arxiv, hackernews, pubmed, wikipedia), never the vendor-chat or people adapters.

### 2.6 openworker (`andrewyng/openworker`)

MIT, copyright Andrew Ng; 23,450 stars; created 2026-07-20 [primary].

- **Two engines** [primary: README, `harness/README.md`]: the desktop app uses a Python engine (`coworker/`); a separate Rust engine (`harness/runtime`, `harness/guardrails`, `harness/git-broker`, `harness/observability`) backs a TypeScript and Rust SDK. Models are bring-your-own key or local; it does not drive vendor CLIs on a subscription.
- **Governance** [primary: `coworker/risk.py`, `coworker/permissions.py`, README]: tools carry a declared risk class: `read`, `egress`, `write_local`, `exec`, `external`. The comment in `risk.py` explains why `web_search` and `web_fetch` are **egress, not read**: the query or URL is model-chosen text and "can carry data off-machine". Contact-enrichment lookups (Apollo, Hunter) are egress too, because "the query IS someone's name and email, and the someone is a third party who never agreed to it". Hard floors are `human_only` and no mode lowers them; a reviewer model can pass routine actions in auto mode, and repeated denials trip a circuit breaker; unattended runs park their asks in an inbox.
- **Sandbox**: commands can run in NVIDIA OpenShell, one container per agent with a host allowlist; the agent loop and keys stay outside it.
- **Speech**: `stt/` is a small MIT Rust crate (`ocw-stt`: `cpal` + `whisper-rs`).

Fit [inferred]: the closest design to Eileen's permission tiers on the list. Adapt the egress class (Top actions, P1).

### 2.7 magnitude (`magnitudedev/magnitude`) and omlx (`jundot/omlx`)

- **magnitude**: Apache-2.0; 18,910 stars; Rust engine under `inference/` ("Inference V4" on a numerical compiler called Seismic, back ends CPU, Metal, CUDA, Vulkan; `inference/docs/overview.md`) with a TypeScript desktop app and CLI. It splits sparse mixture-of-experts models across VRAM, RAM and SSD, reads GGUF, serves an OpenAI-compatible API and writes its endpoint into Pi, OpenCode, Codex and Claude Code configs [primary; speed claims are the vendor's]. Telemetry not established.
- **omlx**: Apache-2.0; 25,646 stars; Python on MLX, Apple Silicon only; a menu-bar app and `omlx` CLI. Continuous batching; a KV cache with a hot memory tier and a cold SSD tier; **both OpenAI and Anthropic Messages APIs** (`POST /v1/messages`), embeddings, rerankers, vision, `POST /v1/audio/transcriptions` with speaker labels, and a "Claude Code optimization" that reports the model's real context window [primary: README, `omlx/api/`]. Keyless inference on a network bind is off by default.

Fit [inferred]: a local engine is a side route for Eileen, not the core. On the owner's M5 Max, omlx is the practical one: an Anthropic-compatible endpoint the unmodified `claude` CLI can use for the brain's Fallback slot when offline or out of quota, embeddings for the L2 matcher, and a speech-to-text engine behind D94's registry. magnitude is the candidate for Windows. Both are reached over HTTP; neither is linked in.

### 2.8 icm-architect and archify (agent skills)

- **icm-architect** (`RinDig/icm-architect`): MIT; one 13 KB `SKILL.md`, four reference files and four Python scripts (`index.py`, `links.py`, `quotes.py`, `viz.py`); last push 2026-10-24. The method ("Interpretable Context Methodology") makes folder structure the orchestration: numbered folders for order, a `CONTEXT.md` contract per working folder (inputs, process, outputs, check), a root `AGENTS.md` under about 60 lines that only routes, reference material kept apart from run output, every step ending at a check that writes `check.md` with `pass` or `fail: <why>`, and each step loading under about 8,000 tokens [primary: `SKILL.md`].
- **archify** (`tt-a1i/archify`): Apache-2.0 since a relicence (MIT up to commit `82c7e0f`, preserved in `LICENSE-MIT`; it descends from Cocoon-AI's diagram generator, `NOTICE`); 109,539 stars. A skill plus a Node CLI (`archify/bin/archify.mjs`) that turns a validated `candidate.json` into a standalone interactive HTML diagram, with schema checks, a browser visual check, SVG and video export, and an update notice [primary].

Fit [inferred]: icm maps onto multi-step learned skills with a check after every stage (report C's R16) and onto the OSINT case folder (scope, collect, preserve, verify, report as numbered stages). archify is a development convenience for a 40-crate workspace. Both are optional dev skills.

### 2.9 Decepticon (`BitterSecurity/Decepticon`): guardrails only

Apache-2.0; 11,616 stars; Python on LangGraph with LiteLLM, PostgreSQL, Neo4j and sandbox containers; starts Sliver C2, BloodHound and Ghidra on demand; a Rust port is announced [primary: README]. Eileen will not ship or register it (it offers `decepticon mcp serve`). What is worth knowing is how an offensive agent is fenced:

- **Scope is a file the agent cannot write.** An authorised operator provisions `plan/roe.json`; the planning agent may draft a candidate but "its filesystem tools cannot create or modify the operator-confirmed `plan/roe.json`"; import is an operator command "outside the agent tool surface" (`docs/roe-provisioning.md`).
- **Enforcement is middleware, not prompt**: `packages/decepticon/decepticon/middleware/roe.py`, `_roe_rules.py`, `_command_targets.py` (extracts targets from commands), `policy_compiler.py`, `prompt_injection_shield.py`, `untrusted_output.py`; tests such as `test_rejects_out_of_scope_host` (`docs/QUALITY_BAR.md`).
- **Every scope decision is logged in a hash chain**: each pass or refuse in `events.jsonl` carries `seq`, `hash`, `prev_hash`, `hmac` (`docs/agent-file-conventions.md`).
- **Sub-agents get a scoped task spec and no parent transcript.**
- Telemetry is opt-in, default no, with a preview command (`TELEMETRY.md`).

This independently confirms report E's G1, A4, G10 and P3 [inferred].

## 3. Username and person search (task B)

### 3.1 How the tools work

All three ask "does a profile page exist for this handle on site X" for many sites at once. They differ in where the site knowledge lives.

| | Sherlock | Maigret | user-scanner |
|---|---|---|---|
| Licence, stars | MIT, 122,746 | MIT, 41,928 | MIT, 6,029 |
| Site knowledge | one JSON manifest, `sherlock_project/resources/data.json`: **481 sites** | `maigret/resources/data.json`: **18,117 entries**, 13,134 of them through 36 shared "engines" (forum software such as XenForo); 1,015 disabled | **code, one Python module per site** (2,837 `.py` files) under `user_scan/` and `email_scan/` |
| Detection | `errorType`: HTTP status (327), text in the page (127), redirect URL (27); 95 sites have a username regex; 52 a separate probe URL | `checkType` status, message or redirect, with presence and absence strings and a claimed/unclaimed test pair per site | per-site request logic; for email, calls to sign-up, login or reset endpoints |
| Anti-bot | a list of WAF fingerprints marks a result as blocked instead of found (`sherlock.py` near line 389) | per-site `protection` tags (Cloudflare challenge 144, TLS fingerprint 97, IP reputation 73) | browser TLS impersonation (`impersonate="chrome"`, e.g. `email_scan/dev/atlassian.py`) |
| Upkeep | a daily workflow runs false-positive tests and publishes an exclusion list that the tool downloads at run time (`sites.py:15`, `.github/workflows/exclusions.yml`) | the database updates itself from a URL with a SHA-256 (`db_meta.json`, updated 2026-12-13); release 0.6.7 on 2026-11-21 | version 1.5.2.7, pushed 2026-12-11 |
| Beyond existence | none | extracts profile fields and linked accounts (`socid_extractor`), **recursive search** on what it finds, a confidence label, and **an LLM prompt that writes "Name, Location, Occupation, Interests"** for "the MAIN subject" (`maigret/resources/ai_prompt.txt`) | email registration checks across categories including dating and adult; "loud" modules that trigger a password-reset email to the address (guarded by a prompt, skipped when non-interactive); a Hudson Rock infostealer lookup; a native MCP server (`user_scanner/mcp/`) |
| Sponsors in README | none seen | a residential proxy seller | four proxy sellers and two identity-investigation services |

All [primary]; counts computed from the files.

Also in the category [primary, search API]: Blackbird (10,759 stars, no licence detected; depends on the archived WhatsMyName data per report E), gosearch (GPL-3.0, 3,936), UserFinder (GPL-3.0, 1,409), TheBigBrother (799, self-described "weaponized").

### 3.2 False positives

- **A handle is not a person.** Maigret's own prompt says "one username is often used by SEVERAL DIFFERENT real people" [primary]. A hit means "an account with this name exists", nothing more.
- **Soft 404s**: sites that return 200 for any path defeat status checks; hence text markers and Sherlock's daily false-positive job.
- **Bot walls**: a challenge page can look like either answer; report walled sites as unknown.
- **Rot**: Maigret carries 1,015 disabled entries; any manifest is partly stale [primary count; conclusion inferred].

### 3.3 Self-audit mode for Eileen (and nothing else)

Report E set the rule (T11 skip by default; G4 self-audit only on identifiers proven to be the user's; G2 private individuals blocked; G8 no bot-wall bypass). What this week's reading adds:

1. **Start from ground truth, not enumeration.** paperweight (`wslyvh/paperweight`, MIT, 566 stars, local-first) maps a person's accounts by scanning their own inbox for sign-up mail, adds breach alerts from Have I Been Pwned, and drafts GDPR deletion requests [primary: README]. It touches no third-party site and cannot be aimed at someone else, because it needs the mailbox. This is the first stage of `osint-self-audit`.
2. **Proof of ownership before any username check.** An email is the user's if it is a connected mailbox. A handle is the user's if it appears in mail from that service to that mailbox, or on the user's own logged-in profile page. Handles the user merely types are not accepted. The check sits in code beside the scope record (E's G1), subject type `self`.
3. **Use the manifests, not the extras.** Existence checks only, from Sherlock's or Maigret's manifest (both MIT), run as a separate process or read by Eileen's own fetcher with attribution. Disabled in code: Maigret's recursion, profile extraction and AI summary; user-scanner's email probes, TLS impersonation and loud modules. Bot-walled sites return "unknown". No proxies.
4. **Report honestly.** Each hit is "an account named X exists here; it may not be yours". Only hits the user confirms enter the removal list.
5. **Removal.** In California, the state's DROP service sends one request to every registered broker [secondary: `gary23w/f-ck_data_brokers` README pointing to privacy.ca.gov/drop]. Two open tools cover the rest:
   - `gary23w/f-ck_data_brokers` (MIT, 5,920 stars, one dependency-free Python file, also an MCP server): pulls the state broker registries, writes a deletion letter per broker, sends from the user's own mailbox and classifies replies [primary: README]. Sending is tier 2 in Eileen.
   - `stephenlthorn/auto-identity-remove` (MIT, 916 stars): Playwright form filling on 500+ people-search sites with **paid CAPTCHA solving** [primary: README]. The solver breaks E's G8; only its broker list and manual-CAPTCHA mode are usable.
6. **Retention**: the footprint list is the user's own sensitive data. It follows E's P6 (expires, "forget that audit" deletes it) and never becomes a skill input (P7).

## 4. An open view of the world (task C)

### 4.1 Sources, terms and reliability

| Source | Terms | Cadence and reliability |
|---|---|---|
| **GDELT** | "available for unlimited and unrestricted use" including commercial, with "a citation to the GDELT Project and a link" [primary: gdeltproject.org/about.html] | 15-minute batches; machine-coded, with duplicate and false-positive noise and automated tone that is not ground truth [secondary: worldmonitor blog, 2026-12-01]. Rate limits are not published; treat as best effort |
| **ACLED** | EULA effective **2026-11-01**: free licence is non-commercial; no republishing; data shown "through the Licensee's own dashboard" is not an allowed derivative; section 7.1 bars use as "training data, embeddings, or knowledge-base input for any model or system" without written consent; AI tools must attribute and prevent extraction [primary: acleddata.com/eula] | weekly for paid tiers; the free research tier's event-level data carries a 12-month delay [secondary: same blog] |
| **UCDP** | CC BY 4.0; a free API token is now required [secondary: same blog] | monthly candidate data, annual final; not live |
| **USGS, NASA FIRMS, GDACS, NASA EONET** | public feeds; FIRMS needs a free key [secondary] | minutes to hours; reliable |
| **IMF PortWatch, AISStream** | used by worldmonitor for chokepoints and vessels [primary: its Dockerfiles and `.env.example`]; AIS needs the user's key (report E, T7) | daily to live |
| **FRED, EIA, ECB, CoinGecko, Polymarket, Kalshi** | official APIs, mostly with a free key | reliable; prediction markets are prices, not forecasts |
| **Yahoo Finance** | no official API; widely scraped | fragile; do not make it the only market source |
| **RSS from news outlets** | headlines and links are fine to show; article text is the outlet's | reliable; worldmonitor keeps an allowlist of feed domains (`api/_rss-allowed-domains.js`) |

Comparable open projects [primary unless marked]:
- `marc-shade/world-intel-mcp`: MIT, 1,106 stars, Python, **160 MCP tools** over free APIs with an optional vector store; last push 2026-10-18, one maintainer. It includes ACLED tools, which now collide with ACLED's AI clause. 160 tool definitions is also a context cost; use an allowlist.
- `cyanheads/gdelt-mcp-server`: Apache-2.0, 11 tools (article search, sentence search for the last 72 hours, coverage timelines, tone, TV captions), careful about GDELT's quirks (`seendate` is when GDELT saw the article, not when it was published); active, but 11 stars, so review and pin.
- `simplifaisoul/osiris` (MIT, 12,323 stars) and `sansan0/TrendRadar` (GPL-3.0, 64,362): not read at source.

### 4.2 Design for Eileen

**Spoken and HUD briefing** [inferred]:
- A `briefing` routine, started by a fixed phrase at L1 ("what's going on in the world") or on a schedule. It performs no consequential action (report C, R17).
- One collector per domain (conflict and politics, markets, shipping and energy, disasters, technology), returning evidence records (report E, P1), never prose.
- The brain composes 60 to 90 seconds of speech: the age first ("as of 14:05 UTC"), three to five items, each resting on two or more independent outlets or said to be single-source. As worldmonitor does, read headlines from structured fields, never from generated prose, and say so when serving last-known-good data.
- The HUD card shows the same items with source chips, outlet counts and a "why do you say that?" link to the capture. The watch list (countries, tickers, chokepoints) is a routine setting, not person memory.
- Everything collected is tainted (E's P8).

**A `world` connector** (Eileen's own MCP tools, thin and structured, per report A item 12):
- `world_brief`, `world_events(region, kind, since)`, `world_markets(watchlist)`, `world_chokepoints`, `world_sources`.
- Every record carries `as_of`, source, URL, licence and the attribution string. GDELT and UCDP attribution is added by code, not left to the model.
- A connector manifest per source with rate limit, terms and key requirement (E's G8, G9). **ACLED is marked "user-licensed only, off by default", and never embedded or indexed.**
- Back ends, in order: (1) public sources through Eileen's own fetcher or a reviewed MCP server (GDELT, USGS, GDACS, FRED with the user's key, RSS); (2) worldmonitor's hosted MCP through registry discovery (#398) on the user's account, with `response_mode: "spoken"`; (3) a self-hosted worldmonitor the user runs, reached with the MIT Rust SDK. AGPL code stays in its own process.
- Cache snapshots for 15 minutes; show per-source health in the HUD the way worldmonitor's tracker does.

Limits to tell the user: free worldmonitor access excludes the brief; GDELT counts coverage, not events on the ground; nothing here replaces ACLED-grade conflict data.

## 5. Lighter reads

| Repo | Licence | What it is | Eileen |
|---|---|---|---|
| langbot-app/LangBot | Apache-2.0 | agents in chat apps, plugins, cloud tier | skip; report C's R19 stands |
| jesdga95/basalt | MIT | C++/CUDA engine for NVIDIA Blackwell only | skip unless a Blackwell card appears |
| thesysdev/openui | MIT | streaming language for model-generated UI; React, SwiftUI and other runtimes | watch for HUD rich answers |
| Niko1221/Strata | MIT | packaged quantised models that start on a 6 GiB card | watch |
| PurpleDoubleD/locally-uncensored | **AGPL-3.0** | Tauri local AI studio | skip |
| Infisical/infisical | MIT core, `ee/` separately licensed | secrets platform; "Agent Vault" proxy attaches the credential at the network boundary | adapt the idea for connector keys |
| unslothai/unsloth | Apache-2.0 core; **AGPL-3.0** `COPYING` for Studio | fine-tuning and a local UI | watch, for a small L2 or decision model |
| VoltAgent/awesome-design-md | MIT | DESIGN.md design-system files for agents | optional dev aid for `eileen-hud` |

All [primary] from README and licence files.

## 6. Verdict table (task D)

| Repo (commit date) | Licence vs MIT Eileen | Verdict | Lands in |
|---|---|---|---|
| stablyai/orca (12-13) | MIT, compatible | **adapt** patterns (OSC 7501, hook precedence, fail-open timeouts, version-matched skill stubs); optional **connector** via `orca` CLI; **skip** account features | WP12 Mesh, `eileen-mesh`, `eileen-harness`, `eileen-shim`, D4 |
| herdrdev/herdr (12-05) | Apache-2.0, compatible | **adapt** updatable detection manifests and `wait`-until-blocked | WP12 Mesh |
| hindsightai/hindsight (12-13) | MIT | **skip** as store; **adapt** evidence + proof count, standing-question pages, corrections-per-task metric | `eileen-learn`, D77 writer, evaluation framework (#169) |
| thedotmack/claude-mem (12-13) | Apache-2.0 | **skip**; analytics on by default | n/a |
| koala73/worldmonitor (12-13) | **AGPL-3.0** platform (do not vendor); MIT SDKs | **connector** (hosted MCP or self-hosted); **adapt** brief rules and spoken mode | connectors, routines, `eileen-hud`, `eileen-mcp` |
| mksglu/context-mode (12-13) | **ELv2, source-available: flag** | **adapt** the pattern clean-room; do not bundle or auto-install | `eileen-mcp`, `eileen-contracts` |
| jackwener/OpenCLI (12-14) | Apache-2.0 | **connector** with adapter allowlist; **skip** vendor-chat and people adapters | `eileen-apps` routes, #398 |
| andrewyng/openworker (12-13) | MIT | **adapt** egress risk class, reviewer circuit breaker, unattended inbox; **watch** `stt` crate | `eileen-core` tiers, `eileen-speech` |
| magnitudedev/magnitude (12-13) | Apache-2.0 | **watch**; optional local route on Windows | `eileen-harness` route table |
| jundot/omlx (12-13) | Apache-2.0 | **connector** on macOS: local fallback brain, embeddings, STT | `eileen-harness`, L2 matcher, D94 registry |
| RinDig/icm-architect (10-23) | MIT | **adapt** stage contracts and check files | `eileen-skills` lint, OSINT case store, dev workflow |
| tt-a1i/archify (12-12) | Apache-2.0 | optional dev skill; **watch** | dev workflow, docs |
| BitterSecurity/Decepticon (12-13) | Apache-2.0 | **skip** the tool; **adapt** scope-file, target extraction, chained log | OSINT guardrails (`eileen-core`), audit log |
| sherlock, maigret (12-02, 12-13) | MIT | manifests only, self-audit only | `osint-self-audit` skill |
| kaifcodec/user-scanner (12-11) | MIT | **skip** (email probes, TLS impersonation, loud modules) | n/a |
| gary23w/f-ck_data_brokers (12-13) | MIT | **connector** for removal letters | `osint-self-audit` |
| wslyvh/paperweight (12-02) | MIT | **adapt** inbox-first inventory | `osint-self-audit` |
| cyanheads/gdelt-mcp-server (12-10) | Apache-2.0 | **connector** after review, pinned | `world` connector |
| marc-shade/world-intel-mcp (10-18) | MIT | **watch**; allowlist if used; no ACLED tools | `world` connector |

## 7. Limits

- One commit each, nothing run; behaviour claims rest on source and documentation. Orca, worldmonitor and Hindsight are large and I read only the parts named.
- Telemetry absence (Hindsight API, OpenCLI, magnitude) means "not found".
- Not read: worldmonitor's EULA for hosted output, UCDP's and PortWatch's own terms, GDELT's rate limits.
- The OSC 7501 support table is Orca's own record, dated 2026-11-17; confirm it on the CLI versions Eileen pins.

## 8. Sources

Repositories: each `owner/name` in sections 2 to 6 is https://github.com/owner/name.

Pages: https://www.superlogical.com/rex/docs/build/program-status · https://acleddata.com/eula · https://acleddata.com/contentusage · https://www.gdeltproject.org/about.html · https://www.worldmonitor.app/blog/posts/free-geopolitical-data-apis-2026/ · https://worldmonitor.app/mcp (documented in the repository's `docs/mcp-overview.mdx`).

Local clones were shallow, taken on 2026-12-13, and are not kept in the repository.

## Top actions for Eileen

**P0**

1. **Add OSC 7501 to Mesh's state detection and write the decision.** Answer the `?` probe in the pane, parse reports, and prefer them over screen patterns where an engine sends them; keep hooks for prompt, tool input and session id. Test first what answering the probe changes in Claude Code's title output, since OpenHarness may read it. Use Orca's per-CLI table as the first version of the engine canary's expectations (report C, R3). Lands in WP12, `mesh/`, `eileen-mesh`. Spec: https://www.superlogical.com/rex/docs/build/program-status (revision 0.4, 2026-10-10; no licence stated on the page, so implement from the wire format and cite it).
2. **Record in D4 that Eileen will not do what Orca's account layer does**: no reading of `Claude Code-credentials` or any vendor token, no calls to vendor usage or rate-limit endpoints with it, no multi-account rotation. Usage comes only from what the CLI itself prints. Lands in `docs/DECISIONS.md`.
3. **Fix the self-audit design before any person tool is wrapped**: inbox-first inventory, ownership proof in code, existence checks only, recursion, profile summaries, email probes and CAPTCHA solvers disabled in code, removal letters as tier 2. Lands in E's `osint-self-audit` skill and the scope gate.
4. **Mark ACLED "user-licensed only, never indexed" in the connector manifest format**, and make licence and attribution required manifest fields for every world source. Lands in connectors, `eileen-contracts`.

**P1**

5. **Build the `world` connector and the `briefing` routine** on GDELT, USGS, GDACS, FRED and RSS, with worldmonitor's hosted MCP as an optional back end. Lands in connectors/routines, `eileen-mcp`, `eileen-hud`.
6. **Index what Eileen's own tools spill.** Extend report B's B9: large results go to a file and a local FTS5 index (stemmed plus trigram, rank fusion); the model gets the best chunks and a search tool. Write it from the published design, not from ELv2 code. Lands in `eileen-mcp`.
7. **Add an egress class to the permission tiers.** A tool whose arguments are model-chosen text sent off the machine (search queries, fetch URLs, enrichment lookups) is not a read. This is what makes E's G2 enforceable at the tool boundary. Lands in `eileen-core`, `eileen-contracts`.
8. **State the failure direction of every hook and test it.** Orca's and context-mode's hooks fail open by design. Eileen's observation hooks should too; its approval path must fail closed. Lands in `eileen-shim`, `eileen-harness`.
9. **Evidence and proof count on learned notes; "corrections per task" as a metric.** Lands in `eileen-learn`, evaluation amendment (#169).
10. **Scope as a file the worker cannot write, with a chained log of every pass and refuse**, for the `investigation` job kind. Lands in `eileen-core`, audit log.
11. **Offer omlx as the macOS local route** (Fallback brain slot, L2 embeddings, speech-to-text behind D94), after measuring on the M5 Max. Lands in `eileen-harness` route table, brain benchmark.

**P2**

12. Mesh's remaining screen patterns as versioned data files (herdr's manifests). WP12.
13. Version-matched skill stubs (Orca's `skills get`). `eileen-skills`, `eileen-mcp`.
14. ICM-style stage contracts and `check.md` for multi-step skills and the OSINT case folder. `eileen-skills` lint.
15. OpenCLI as an optional connector with a public-data adapter allowlist, after reviewing its daemon's local trust model; Orca as an app route through its CLI. `eileen-apps`.
16. Scout watch list: magnitude, Strata, openui, unsloth, world-intel-mcp, ACLED's terms, and Orca's `agent-hooks/README.md` table.
17. Connector keys added by a local proxy so no key enters a session (Infisical's Agent Vault idea). Connectors.
