# Decisions

Architecture decision log for Eileen. One entry per decision, in the order they were made. Every entry points to the part of [RESEARCH.md](RESEARCH.md) that supports it. To change a decision, add a new entry that supersedes the old one; do not edit history.

## D1. Compose, do not fork

- Date: 2026-09-19
- Status: accepted
- Decision: Eileen is a small new core that integrates existing projects over MCP and ACP, not a fork of OpenClaw or Hermes.
- Why: OpenClaw is a 400k-line monorepo with a one-click RCE (CVE-2026-25253, 40k exposed instances) and nine CVEs in four days in March 2026. Hermes had a spring 2026 CVE cluster and two database-corruption hotfixes this month. A fork inherits that reputation and a moving target. Every layer we need exists as a separately licensed component.
- Consequences:
  - We write integration code, not another agent framework.
  - Designs are borrowed without the code: Hermes voice pipeline, Agent Zero containment, IronClaw credential boundary.
  - OpenClaw stays available as an optional gateway (see D12).
- Source: [section 1](RESEARCH.md#1-the-short-version), [section 2.1](RESEARCH.md#21-closest-projects), [section 7](RESEARCH.md#7-what-to-avoid-or-watch)

## D2. The voice loop lives outside every agent

- Date: 2026-09-19
- Status: accepted
- Decision: The voice loop runs in its own process, owns the microphone, and treats each agent session as an async job.
- Why: An MCP voice tool inside an agent cannot listen while a tool call runs. The one shipped example of the target UX, GPT-Live with Codex, keeps the two apart. claude-call and backtalk show the same shape at toy scale. So there are two loops: a fast conversational loop that never blocks, and agent loops dispatched as jobs.
- Consequences:
  - The job registry and event bus are prerequisites for every harness adapter.
  - The conversational model sees a recency-ordered jobs block, so "how's that simulation doing?" resolves to a job.
  - Announcements follow the policy: approval or blocked interrupts, completed waits for idle, progress stays silent unless asked.
- Source: [section 4](RESEARCH.md#4-voice)

## D3. Agent Client Protocol is the harness contract

- Date: 2026-09-19
- Status: superseded by D19
- Decision: Eileen is an Agent Client Protocol client, and every coding harness is reached through its ACP adapter.
- Why: Adapters exist for Claude Code (claude-agent-acp), Codex (codex-acp), Gemini CLI, OpenCode, Cursor and Droid. Goose, OpenClaw and OpenHands already consume them. One protocol gives one job model and one event mapping for every harness.
- Consequences:
  - v0.1 ships claude-agent-acp and codex-acp; Gemini CLI and OpenCode follow.
  - Harness hooks publish TaskStarted, Progressed, Blocked, ApprovalRequested and Completed to the event bus.
  - Parallelism comes from many sessions or cloud tasks, since Claude Code agent teams do not spawn in headless mode.
- Source: [section 6](RESEARCH.md#6-orchestration-and-routing)

## D4. Never handle vendor credentials

- Date: 2026-09-19
- Status: accepted; amended by D18 (API keys), D19 (worker names) and D77 (proposed, pending the owner: narrowing the "no reading `~/.claude`" consequence to the user's own Markdown notes and instruction files after a yes)
- Decision: Eileen spawns the unmodified official harness binaries in the user's own environment, never touches vendor credentials, and treats API keys as first-class.
- Why: Anthropic prohibits raw OAuth token use by third-party wrappers and enforced that three times in 2026. Driving the unmodified `claude` binary through the Agent SDK or `claude -p` is permitted today. The stance changed five times this year, so users need a switch that disables subscription-backed workers. OpenAI has no written rule, which is permission by silence, not by grant.
- Consequences:
  - No OAuth flows, no reading `~/.claude` or `~/.codex/auth.json`, no token proxying or pooling.
  - API keys, Bedrock, Vertex, Foundry and `CODEX_API_KEY` work from day one.
  - Workers are called "Claude Agent" or "Codex", never "Claude Code <anything>".
- Source: [section 3](RESEARCH.md#3-licensing-and-subscriptions-settled)

## D5. Cua Driver is the Windows action layer

- Date: 2026-09-19
- Status: superseded by D21
- Decision: Cua Driver (trycua/cua) is the Windows action layer.
- Why: It is MIT, a Rust host daemon with Python and TypeScript SDKs and an MCP server with 57 tools. It runs UI Automation first with pixel fallback, and its synthetic cursor leaves the user's pointer alone. Commits land daily, and OpenClaw and Hermes both build their computer use on it.
- Consequences:
  - We do not write our own input injection or UIA action layer.
  - Chromium and Electron targets need foreground delivery, so the escalation ladder must handle that case.
  - Recording and replay come with the driver.
- Source: [section 1](RESEARCH.md#1-the-short-version), [section 2.2](RESEARCH.md#22-windows-action-and-grounding-components)

## D6. Our own DesktopState grounding service

- Date: 2026-09-19
- Status: accepted; amended by D21
- Decision: We write DesktopState, a small Windows service on Win32, DWM and UI Automation events, exposed over MCP.
- Why: Nothing exposes focused element, current selection, monitor model and focus history as one state object. Settings' "Identify" monitor numbers are not available from any public API, so we need our own ordinals. Everything required is public, stable Win32. Reference code: terminator, Windows-MCP, mcp-windows and UFO, all MIT.
- Consequences:
  - It is build item 1 of v0.1: `desktop.state`, the `window.*` verbs and a focus event stream.
  - Per-monitor-V2 DPI aware, every rect in physical pixels, UIA calls wrapped in timeouts.
  - Selection comes from TextPattern with a clipboard-sequence-number fallback.
- Source: [section 2.2](RESEARCH.md#22-windows-action-and-grounding-components), [section 9](RESEARCH.md#9-build-order-for-v01)

## D7. Playwright MCP with the browser extension

- Date: 2026-09-19
- Status: accepted; amended by D22
- Decision: Playwright MCP with the Playwright browser extension is the browser layer; Chrome DevTools MCP is the Chrome-only alternative.
- Why: It is the sanctioned way to drive real logged-in Chrome and Edge tabs, and it is Apache-2.0. Since Chrome 136, raw CDP against the default profile is refused unless the user opts in. Chrome DevTools MCP needs Chrome 144+ and does not support Edge.
- Consequences:
  - DOM-level grounding comes from the extension path; UI Automation is reserved for browser chrome.
  - Selection is a small JS snippet plus Ctrl+C, since no tool exposes it as a field.
  - Node 24 is a runtime dependency.
- Source: [section 2.3](RESEARCH.md#23-browser)

## D8. Deterministic first, vision last

- Date: 2026-09-19
- Status: accepted; amended by D23
- Decision: Actions climb a fixed ladder: App Actions, COM and app scripting, UI Automation, browser DOM, MCP servers, and only then screenshots and mouse.
- Why: Deterministic hooks are fast, testable and usually reversible. Multi-step vision runs take tens of minutes and the best open Windows result is 56.6 percent. Vision stays as the last rung, through Anthropic's computer toolset, for cases where no interface exists.
- Consequences:
  - Office COM, Explorer Shell, SMTC, Resolve and Vegas adapters are first-class modules under `apps/`.
  - The vision loop is Cua Driver's screenshot-plus-input path, not our own.
  - Later: register with the Windows On-Device Registry and prefer App Actions when an app publishes them.
- Source: [section 2.4](RESEARCH.md#24-app-hooks-that-beat-clicking), [section 2.5](RESEARCH.md#25-vision-fallback)

## D9. Python core, native sidecar, MCP between processes

- Date: 2026-09-19
- Status: superseded by D17 and D38
- Decision: The core is Python 3.12+ (package `eileen`, src layout, pydantic, pytest, ruff); the DesktopState sidecar is Rust or C#; processes talk over MCP.
- Why: Python matches the voice stack, LiteLLM and the Agent SDK. UIA events need an MTA thread and a native library. uiautomation-rs and FlaUI.UIA3 expose events; the Python uiautomation library does not, and pywinauto has had one release in six years. MCP is already the interface of Cua Driver, Playwright MCP and the On-Device Registry.
- Consequences:
  - The sidecar language is chosen by its first implementer; the Rust toolchain is not installed on the owner's machine today.
  - Every cross-process boundary is MCP, so any component can be swapped.
  - Node 24 stays for Playwright MCP.
- Source: [section 2.2](RESEARCH.md#22-windows-action-and-grounding-components), [section 9](RESEARCH.md#9-build-order-for-v01)

## D10. MIT license

- Date: 2026-09-19
- Status: accepted
- Decision: Eileen is released under the MIT license.
- Why: Every component we build on is MIT, Apache-2.0 or BSD-2, and MIT stays compatible with all of them. Anyone can run, modify and redistribute it. Copyleft and source-available tools (komorebi, GlazeWM, screenpipe, obs-websocket, AutoHotkey) are never bundled; they are spawned or reached over IPC.
- Consequences:
  - `LICENSE` at the repo root is MIT.
  - No GPL, AGPL or source-available code in the tree; optional user-installed backends only.
  - OmniParser, if ever used, takes the MIT YOLOv9-E weights, not the AGPL YOLOv8 ones.
- Source: [section 1](RESEARCH.md#1-the-short-version), [section 2.2](RESEARCH.md#22-windows-action-and-grounding-components), [section 7](RESEARCH.md#7-what-to-avoid-or-watch)

## D11. Phone reach and off-PC work

- Date: 2026-09-19
- Status: accepted; amended by D37 (phone channels move to v0.2)
- Decision: Phone reach is a Telegram bot, ntfy push and Tailscale; off-PC work uses Claude Code cloud sessions and Codex cloud before any self-hosted infrastructure.
- Why: Telegram is free, long polling works behind home NAT, and voice notes go both ways. ntfy is Apache-2.0 and self-hostable with action buttons; Tailscale Personal is free. Claude Code cloud sessions come with Pro and Max at no compute charge, and Codex cloud tasks are included in plans, so jobs survive the PC being off. WhatsApp needs a public webhook and a business portfolio, and iMessage has nothing programmable on Windows.
- Consequences:
  - Presence detection routes announcements to the phone when the user is away.
  - A Discord bot covers live two-way voice when wanted.
  - A VPS or OpenClaw cloud workers are later options, not day one.
- Source: [section 5](RESEARCH.md#5-phone-and-off-pc-execution)

## D12. OpenClaw only as an optional gateway, later

- Date: 2026-09-19
- Status: accepted
- Decision: OpenClaw Gateway is an optional later integration with Eileen as a node; it is never the core.
- Why: OpenClaw has 20+ channels, mobile apps, cron, sub-agents and cloud workers. But voice wake and talk mode are documented for macOS, iOS and Android only, the gateway is recommended on WSL2, Windows computer use is experimental, and the secret store is not encrypted at rest. A node integration gets the commodity layer without the monorepo.
- Consequences:
  - Build order item 6, after Telegram and ntfy already work.
  - Nothing in `core/` may depend on OpenClaw.
- Source: [section 1](RESEARCH.md#1-the-short-version), [section 2.1](RESEARCH.md#21-closest-projects)

## D13. The user is the supreme router

- Date: 2026-09-19
- Status: accepted; amended by D20 (no LiteLLM) and D29 (TOML, not YAML)
- Decision: A YAML policy maps task kind to harness and model; a spoken override wins over it immediately.
- Why: Policies are defaults, not prisons. LiteLLM (MIT) supports per-request overrides for direct model calls. The conversational model parses "send this straight to Claude", "keep this local" or "have all three debate it" into a one-off override.
- Consequences:
  - The router in `core/` applies policy, then override, and records which one decided.
  - "Debate" fans one task out to several harnesses and collects the results.
- Source: [section 6](RESEARCH.md#6-orchestration-and-routing)

## D14. Permission tiers

- Date: 2026-09-19
- Status: accepted; amended by D40, D43 and D109
- Decision: Reversible actions execute immediately; consequential actions confirm first.
- Why: Moving a window, opening a site, running tests or drafting an email can be undone, so they need no prompt. Sending, deleting and spending money cannot, so they wait for a yes. OpenClaw's approval gates, Hermes's hard-blocked key combos and Cua Driver's foreground escalation ladder show the idea in production.
- Consequences:
  - Every tool declares its tier; an undeclared tool is treated as consequential.
  - ApprovalRequested is a first-class bus event that interrupts the voice loop, or goes to the phone when the user is away.
  - Sandbox by default, secrets never enter model-visible text, encrypt at rest.
- Source: [section 4](RESEARCH.md#4-voice), [section 6](RESEARCH.md#6-orchestration-and-routing)

## D15. An earlier working name

- Date: 2026-09-19
- Status: superseded by D16 (scrubbed of the earlier name by owner answer 15 of 2026-10-20)
- Decision: The product used an earlier working name; the shipping name was to be picked later from the shortlist in [NAMING.md](NAMING.md).
- Why: The earlier name collided with a live, funded startup in the same category, belonged to a commercial book and film franchise, and sounded like a place name when spoken after "hey". GitHub renames repositories with redirects, so the choice did not block work.
- Consequences:
  - The working name was used in code and docs until D16; the README pointed newcomers to NAMING.md.
  - An organisation handle with a suffix was expected, since every candidate handle was already taken.
  - Friends were to weigh in through a GitHub discussion or the naming issue.
- Source: [section 8](RESEARCH.md#8-name)

## D16. The product is named Eileen

- Date: 2026-10-11
- Status: accepted
- Supersedes: D15
- Decision: The product is named Eileen. The owner chose the name on 2026-10-11, and the choice is final.
- Why: D15 kept an earlier working name only as a placeholder, because it collided with a funded startup in the same category and belongs to a commercial franchise. The owner has now picked the shipping name. Renaming before the first commit and before the repo goes public costs nothing.
- Consequences:
  - The Python package, the console script and the `python -m` entry point are all `eileen`.
  - Environment variables use the `EILEEN_` prefix, and the data directory is `%LOCALAPPDATA%\eileen`.
  - MCP server names and notification namespaces use `eileen`, for example `eileen-desktop` and `notifications/eileen/desktop_event`.
  - The repository is `github.com/Sixteen1-6/eileen`.
  - Earlier entries in this log now say Eileen where they named the product. D15 was later scrubbed of the earlier name as well (owner answer 15 of 2026-10-20).
  - The shortlist in RESEARCH.md section 8 is closed; Eileen was not on it. That section stays as the record of why the earlier name was dropped, without naming it.
- Source: owner decision, 2026-10-11; [section 8](RESEARCH.md#8-name) for the collisions of the earlier name.

## D17. Rust core with supervised sidecars

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D55
- Supersedes: D9
- Decision: The always-on core is one Rust process (`eileen.exe`) that owns the microphone, mute, the event bus, the job registry, permissions, learning and a supervisor, and links nothing that can hang. Speech models, UI Automation, app COM, the HUD and every Claude session run in child processes started in kill-on-close Job Objects, with a deadline on every call and a heartbeat on every sidecar.
- Why: The owner asked for a fast Rust core. One UI Automation call on the owner's PC blocked for 38.7 minutes, past UIA's own 20 s timeout, and a blocked COM call cannot be cancelled in-process; only a process boundary and a kill recover. Rust's measured wins are start-up, idle footprint (the skeleton idled at 26.6 MB), hook and UIA latency and single binaries, not model latency.
- Consequences:
  - One Cargo workspace (resolver 3, Rust 1.99.0, edition 2024), crates and owners as in BUILD.md section 3.1.
  - `eileen_supervisor` is the only place a child process starts; clippy bans `Command::new` elsewhere.
  - The core's logic is a sans-IO state machine (D31).
- Source: [2026-10-rust-architecture.md](research/2026-10-rust-architecture.md) sections 1, 3 and 5; BUILD.md section 2.1.

## D18. Subscriptions only; Claude is the v0.1 route

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20)
- Amends: D4 (its credential rule stands; its API-key and naming consequences are replaced)
- Decision: Models run through each vendor's own signed-in CLI on the owner's plans. Claude, through the installed `claude` CLI, is the brain and every worker in v0.1. Codex is added when the owner installs it; Grok and DeepSeek later. A DeepSeek API key is the only API key Eileen may ever store. There is no Gemini route.
- Why: Owner direction of 2026-10-11 and 2026-10-20. Anthropic permits an end user to sign in to the unmodified binary when another product runs it, and counts that usage against the plan. Google's consumer terms exclude third-party agents, and the owner allows no Gemini key.
- Consequences:
  - Eileen never runs a login flow and never reads, copies or refreshes vendor credential files; `eileen doctor` checks `claude auth status` by exit code only.
  - Workers get a constructed environment with the parent's `CLAUDE*`, `ANTHROPIC*` and `MCP_*` variables removed.
  - A kill switch for subscription-backed workers stays in the config, because vendor policy has changed often.
- Source: [2026-10-subscription-harnesses.md](research/2026-10-subscription-harnesses.md) sections 3 and 8; [OWNER-DIRECTION.md](OWNER-DIRECTION.md).

## D19. Workers are named by route; native Claude driver; ACP as a slot

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D41
- Supersedes: D3, and D4's worker-naming consequence
- Decision: Every worker route implements one `WorkerDriver` trait. v0.1 builds the native Claude driver over `claude -p` stream-json. The Codex app-server driver and a generic ACP driver (for Grok and others) are designed slots behind the same trait, not built in v0.1. Workers are named by route only (Claude, Codex, Grok, DeepSeek) in every UI string, log line and document.
- Why: The Claude and Codex ACP adapters are Node wrappers around the same native protocols, add about 99 MB and a second per session, and hide features Eileen needs (the permission-prompt tool, partial messages, interrupts, rate limits). Anthropic's branding rules forbid using its product name as part of another product's or feature's name.
- Consequences:
  - The ACP crate's `process` feature is never used (it does not job-wrap on Windows); every vendor process is spawned by the supervisor.
  - `Route::display_name` is the only place a worker's user-facing name is defined; a tidy check enforces the naming rule.
- Source: [2026-10-subscription-harnesses.md](research/2026-10-subscription-harnesses.md) sections 1, 5 and 7; [2026-10-claude-mods.md](research/2026-10-claude-mods.md) section 5.

## D20. The brain is a warm Claude session with a hot spare, behind a deterministic fast path

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D41 and D53
- Supersedes: D13's use of LiteLLM and the YAML policy file; ARCHITECTURE.md's 2026-09 conversational model
- Decision: The conversational brain is a warm `claude -p` stream-json process on the owner's plan, started at boot with connectors and user MCP servers off, thinking off, a short system prompt and only Eileen's MCP tools, plus a hot spare. Common commands bypass it through the deterministic fast path of the intent resolver (D28). Depth tiers (instant, quick, considered, deep) run in two speeds: the brain answers at once and a deep worker runs in parallel.
- Why: Cold start measured 39 to 48 s on the loaded PC; a warm turn reached first text in 1.0 to 1.5 s with connectors off and two to four times slower with them on. A per-utterance spawn would ruin the feel.
- Consequences:
  - Model ids are full ids read once from `system/init`, never aliases.
  - The brain never drives the mouse; computer use is always a worker job.
  - Spoken overrides still beat policy (D13's principle stands), recorded on the job with the words that caused them.
- Source: [2026-10-brain-latency.md](research/2026-10-brain-latency.md); BUILD.md sections 2.3 and 2.4.

## D21. Eileen's own Rust desktop server is the Windows action layer

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D59 and D112
- Supersedes: D5
- Amends: D6 (DesktopState lives in this server; tool names are snake_case)
- Decision: The Windows action layer is Eileen's own Rust MCP server (`eileen-desktop`, rmcp plus the `windows` crate), ported from the research proof. Cua Driver stays an MIT reference for MSAA fallback, PostMessage delivery and Electron drags, not a dependency.
- Why: The proof covered grounding, UIA actions, capture, input and app launch with 12 tools in an 8.8 KB tool list and grounded faster than Cua Driver 0.37.0 (63 tools, a 216 KB list, about 95 MB of binaries, telemetry on by default, and no password-field or blocked-combo refusals). Owning the layer puts the safety rules, one input lock across parallel workers and step-level recording for learning in one place.
- Consequences:
  - Action order: UIA pattern, then value or clipboard for text, then `SendInput` with honest foreground escalation, then vision with marks.
  - Safety rules live in the server, so they apply to every worker, skill and connector.
  - Any third-party component Eileen runs has its telemetry off.
- Source: [2026-10-computer-use.md](research/2026-10-computer-use.md) sections 1, 2, 4, 7 and 9.

## D22. Browser and media: URL launch and SMTC first

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D59
- Amends: D7
- Decision: Known videos and pages open with `ShellExecuteW` in the user's own browser, and playback is controlled through Windows' system media controls from Rust. Page content goes through screenshots and foreground input in v0.1, or through the Playwright MCP extension when the user installs it. Claude in Chrome is used only inside a Claude worker, by user opt-in. YouTube is never searched headlessly.
- Why: Measured on the owner's PC: a `&t=930s` URL landed at 15:30 and SMTC pause and seek from Rust took effect, with no extension. YouTube's robots.txt disallows headless search, and yt-dlp took seconds idle and minutes under load.
- Consequences: Eileen never relaunches the user's browser profile with a debug port; after a load or seek it waits for the media session to return with the expected title (ads).
- Source: [2026-10-app-hooks.md](research/2026-10-app-hooks.md) sections 0 and 5.

## D23. App hooks are resident Rust; Resolve through a Lua bridge

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D48
- Amends: D8 (its ladder stands; its list of adapters changes)
- Decision: One resident Rust process, `eileen-apps`, holds every app adapter: SMTC with one long-lived manager, Office and Explorer over late-bound COM on per-target STA threads, the recent-work index, and DaVinci Resolve through a small Lua bridge run by Resolve's own `fuscript.exe`, supervised and gated on Resolve running. Absolute timecodes are computed in Rust. Adobe apps get Eileen-owned UXP plugins in v0.2. On Resolve 21.1 or later, Resolve's own MCP server is offered to workers and measured against the bridge.
- Why: Warm state beats fast calls: under load, spawns and fresh system-object requests degraded by orders of magnitude while resident handles stayed at about a microsecond. Resolve needs no Python of Eileen's own.
- Consequences: Python is not in the v0.1 build (D38).
- Source: [2026-10-app-hooks.md](research/2026-10-app-hooks.md) sections 1, 2, 6 and 8.

## D24. A local voice pipeline in Rust, CPU only

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D42, D53, D58, D94, D98 and D101
- Decision: cpal on WASAPI with sonora echo cancellation and a mute that stops capture, in the core; Silero VAD v6.2, Nemotron streaming 0.6B (int8, 560 ms), Smart Turn v3.2 fused with transcript cues and a silence cap, and Kokoro v1.0 fp32 with clause chunking and a phrase cache, in `eileen-speech` through sherpa-onnx 1.13.8 (shared) and `ort` 2.0.0-rc.13 on one shipped `onnxruntime.dll`. Barge-in ducks at the first VAD window and stops by the third. Every Eileen process opts out of EcoQoS at start.
- Why: Measured on the owner's PC: idle listening 5.8 percent of one core, Nemotron WER 2.35 percent with the final 0.4 s after speech, barge-in about 70 to 110 ms from measured parts, and a 10-fold slowdown without the EcoQoS opt-out. The iGPU, NPU and DirectML gave no usable path for Kokoro.
- Consequences: Static sherpa-onnx is not used (it fails to link on MSVC 14.42); the native DLLs ship beside the binaries, never from `PATH`.
- Source: [2026-10-voice-stack.md](research/2026-10-voice-stack.md) sections 1, 3 to 9.

## D25. Voices: Kokoro default, Pocket TTS for cloning, no watermark by default

- Date: 2026-10-20
- Status: accepted (owner decision of 2026-10-20); amended by D39, D98 (its Chatterbox consequence predates the owner's later entry; Pocket TTS no longer runs through sherpa-onnx) and D101 (Phonon is the default voice)
- Decision: Kokoro is the default voice. Kyutai Pocket TTS, through sherpa-onnx, is the cloning engine. Chatterbox is an optional pre-render extra (v0.2). No watermark is applied by default on any engine, Chatterbox's Perth included; watermarking saved or exported audio is an opt-in setting. Cloning requires a live consent enrollment by the voice's owner, checked by a speaker-embedding comparison and stored with the profile on the PC only.
- Why: Owner decision recorded in OWNER-DIRECTION.md, which overrides the dictation-and-voices report where they differ. Pocket TTS is permissively licensed, streams and already runs through Eileen's speech runtime; Chatterbox measured far heavier on CPU.
- Consequences: When cloning is too slow for live conversation, Eileen says so and uses the cloned voice where latency matters less; a watchdog falls back to Kokoro for the next reply.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); [2026-10-dictation-and-voices.md](research/2026-10-dictation-and-voices.md) sections 10 and 11.

## D26. Dictation is built into Eileen

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D42
- Decision: Dictation uses the already-loaded streaming recognizer, Rust cleanup rules (with SpeakoFlow's conformance cases), an optional Claude scribe for polish, and an insertion ladder in the desktop server (`EM_REPLACESEL`, then a port of Handy's clipboard transaction, then paced keys), behind the same input lock as computer use, with vocabulary learned from corrections.
- Why: Owner direction for dictation better than the paid tools; Eileen already knows the focused field, its app and what is on screen, which the open-source leaders do not.
- Consequences: Handy's and SpeakoFlow's code is ported with attribution in NOTICE; GPL and AGPL dictation projects are design references only.
- Source: [2026-10-dictation-and-voices.md](research/2026-10-dictation-and-voices.md) sections 1, 5 to 9.

## D27. The learning loop

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D44 and D77
- Decision: Record a redacted trajectory for every job at the dispatcher and from the worker stream; a low-priority Claude librarian distills successful jobs into native `SKILL.md` skills with optional recipes of Eileen tool calls with checks, writing only through a validating tool; workers load them with `--plugin-dir`; skills climb a promotion ladder on evidence (draft, trusted, compiled recipe with one user approval, spoken fast path) and fall on failure; replay runs through the same dispatcher and permission gate as a worker and hands off on the first failed check. Version history lives in `learn.sqlite`, not in a git repository per skill. The crate is `eileen-learn`; the matcher lives in `eileen-intent`.
- Why: Owner direction: this is the main point of the product. The native route was verified on the owner's PC. SQLite history avoids `gix`'s compile cost on this PC and any dependency on a git CLI, and makes "forget" one transaction.
- Consequences: A learned skill never raises a tier or skips a confirmation; screen text enters a skill only with the user's approval; auto memory and session persistence are off in every session Eileen starts.
- Source: [2026-10-learning-loop.md](research/2026-10-learning-loop.md) sections 1, 3 and 6; BUILD.md section 2.10.

## D28. A layered intent resolver

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D44 and D52
- Decision: Intent resolution is its own crate, `eileen-intent`, with four layers: a deterministic grammar plus learned templates (L1, under 1 ms), a local semantic matcher with a small on-device embedding model run in the speech process (L2, hints and confirmed paraphrases only), the brain with live context (L3), and a worker that figures out new capabilities which the learning loop turns into skills (L4). Unclear requests get one clarifying question, never an error. "What can you do here?" is answered by introspection of tools, app capabilities and skills.
- Why: Owner direction "intent, not commands"; the measured matcher is microseconds per utterance; lexical hints alone matched the wrong verb, so nothing below L3 acts on an unconfirmed similarity.
- Consequences: The embedding model is adopted only if it meets its latency budget on the owner's PC; otherwise L2 runs lexical only and says so.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); [2026-10-learning-loop.md](research/2026-10-learning-loop.md) section 3.4; BUILD.md sections 2.2 and 3.3.10.

## D29. Settings by voice, in versioned TOML

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D109
- Supersedes: D13's YAML policy file and ARCHITECTURE.md's YAML files
- Decision: Configuration is TOML with comments in `%LOCALAPPDATA%\eileen\config`, generated from documented types. Every setting is reachable by voice and on the HUD through one flow (propose, check when a choice could misfire, confirm in one sentence, apply, version), with "undo that", profiles and hand edits picked up by a watcher. Safety bounds: tier 3 can never be relaxed; skipping a tier-2 confirmation needs an explicit, logged decision and never covers credentials, payments, messages sent as the user or deletes outside a repository.
- Why: Owner direction "customise anything by just saying it". The Rust YAML options are deprecated or unsound; TOML parsed in 0.4 to 5.1 ms here.
- Consequences: Renaming the assistant updates the addressee gate, the recognizer hints and the brain's self-reference; the product and repository stay Eileen.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); [2026-10-rust-architecture.md](research/2026-10-rust-architecture.md) section 8; BUILD.md section 2.11.

## D30. Claude integration only through official extension points

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D43
- Decision: Workers get per-job `--settings` files whose HTTP hooks send `PreToolUse` to Eileen's tier guard (fail closed, never answering allow) and report notifications, failures and stops to the loopback bus. The owner may install one opt-in plugin named `eileen` (a handoff skill, Eileen's session tools, a display-only mod) through Claude's own plugin flow. Mods are never in Eileen's critical path. Nothing patches, wraps or replaces the Claude app or turns off its updater.
- Why: Owner direction to use Claude's official mods, plugins, skills and hooks while keeping updates. Hooks are documented and were verified to fire and to block on the owner's PC; the mod API is early access and changes between releases.
- Consequences: CI validates the plugin and fails if it gains a gating hook; learned skills are not loaded into the owner's own sessions in v0.1.
- Source: [2026-10-claude-mods.md](research/2026-10-claude-mods.md) sections 1 to 6.

## D31. A sans-IO core tested by deterministic simulation

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D45
- Decision: `eileen-core` is a state machine with one entry point, `Core::step(now, rng, input, effects)`, over closed `Input` and `Effect` enums, with time, randomness and IDs injected and every queue bounded. `eileen-sim` drives it on one thread with simulated speech, playback, brain, workers and sidecars, injects faults at `buggify!` points, checks named invariants after every step and replays any failure from a seed or a decoded input script. Pull requests run a fixed seed set; `main` and nightly run fresh seeds. End-to-end tests inject recorded or synthesized audio at the audio boundary and use a stub harness; the owner's PC is never a self-hosted runner for this public repository.
- Why: The best-tested systems (TigerBeetle, FoundationDB, Turso) make concurrency bugs reproducible this way; the owner asked for simulation of jobs, bus, scheduling and barge-in from a seed.
- Consequences: Core logic never reads the clock or OS randomness (clippy bans them); the event log format is shared by the flight recorder, the simulator, the end-to-end harness and the learning record.
- Source: [2026-10-engineering-practice.md](research/2026-10-engineering-practice.md) sections 1 to 3.

## D32. Conventions are enforced by CI with one local command

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D46
- Decision: Every way of working adopted from the exemplar repositories has an automated check in `cargo xtask lint-repo` (crate guidance, the code map matching the crates, Markdown lint, links, spelling, house style and naming, commit and pull request format, generated files current, unsafe only in `ffi` modules with safety comments, documented public items, decision record format, dependency policy, the credential boundary, the platform boundary, scenario privacy). `cargo xtask ci` runs locally exactly what the pull request lane runs. One aggregate check, `all-green`, gates merges.
- Why: Owner direction: conventions enforced by CI, not just written down. Guidance files rot; the checks are the guardrail.
- Consequences: The list of checks lives in BUILD.md section 4b.3, CONTRIBUTING.md and the root AGENTS.md; each check has a test that fails on a seeded violation.
- Source: [2026-10-engineering-practice.md](research/2026-10-engineering-practice.md) sections 4.9 and 6; BUILD.md section 4b.

## D33. Guidance form: one AGENTS.md, crate docs in the code, nested files only where rules differ

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D46
- Decision: The root `AGENTS.md` is the canonical guide for people and every coding tool; the root `CLAUDE.md` imports it with `@AGENTS.md` and adds a short Claude-only section. Each crate's guidance (what it owns and does not own, invariants, boundaries, how to test, traps, logs) is its crate doc at the top of `src/lib.rs` or `src/main.rs`, with required headings checked by CI. A nested `AGENTS.md` (paired with a one-line importing `CLAUDE.md`) exists only where a folder's rules genuinely differ. A short root `ARCHITECTURE.md` is the code map.
- Why: The engineering-practice survey found that no best-run repository keeps a guidance file in every crate; per-directory files appear only where a subsystem has its own contract; Codex reads only `AGENTS.md` and has no import syntax; symlinks break on Windows checkouts. The owner asked not to assume a CLAUDE.md in every folder.
- Consequences: The nested files at the start are listed in BUILD.md section 4b.4; adding one needs a stated reason. `docs/ARCHITECTURE.md` moves to the repository root in WP0.
- Source: [2026-10-engineering-practice.md](research/2026-10-engineering-practice.md) sections 2.3, 4 and 5.

## D34. Observability: request IDs, a flight recorder and replay

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20)
- Decision: Typed, prefixed ULIDs (`turn_` is the request ID) and a `TraceCtx` carried on every bus envelope, frame, tool call and worker environment; span names as constants with a checked parent table; user content only in `pii.` fields; JSON log files, an in-memory flight recorder with a replayable input lane, incidents on panics, crashes, watchdog trips and spoken reports; a guard process outside the Job Object that writes minidumps of crashed or hung processes; L1 replay of recordings in the simulator; a generated code map with an event map; a read-only `dev` toolset for Eileen's own coding workers.
- Why: Owner direction: one request ID traced end to end, a flight recorder, session replay and a code map, so a bug goes from symptom to code quickly for people and agents.
- Consequences: Bare `tokio::spawn` is banned in favour of a wrapper that keeps spans; the audio callback never calls `tracing`; a redaction canary test covers every sink.
- Source: [2026-10-observability.md](research/2026-10-observability.md) sections 1 to 8.

## D35. Real use becomes tests: the community scenario corpus and the test fleet

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D45 and D58
- Decision: Scenarios are data in a versioned schema (`scenarios/<area>/<id>/scenario.toml`). "Save that as a test" turns a real request, success or failure, into a scenario from the flight recorder; sharing generalises and redacts it with a preview the contributor approves, then submits it from the contributor's own GitHub account. CI validates every scenario and replays it in simulation on every pull request. Contributors may opt in to `eileen test --fleet`, which runs real-desktop scenarios on their PCs and uploads anonymised results; failures are clustered, flakes tracked, and a readable catalogue with a coverage view is generated.
- Why: Owner direction: the owner's friends test on their own PCs, and everything they try should feed the test suite so it grows from real use.
- Consequences: The schema, its checks and the catalogue generator land in WP0; the replay runner in WP1; capture in WP2; sharing and the fleet in WP9. Every package ships scenarios. The owner's voice and screen never enter the public repository.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); BUILD.md section 4.8.

## D36. The HUD is part of v0.1

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D47
- Decision: A raw Win32 overlay (layered, click-through, topmost, never activated, excluded from screen capture) plus a small clickable strip, in its own process, fed with full `HudState` snapshots at most ten times a second. It shows the mic state, what is heard, what Eileen says, jobs, approvals, the input lock, the target of the next click, suggestions and indicators.
- Why: The owner asked for mute one click away and a visual layer as part of the feel; a status surface is table stakes. The raw Win32 option adds no dependencies; the egui and WebView2 alternatives stay unmeasured in the lab.
- Consequences: The HUD's layout is platform-neutral and snapshot-tested; only the renderer is Windows code.
- Source: [2026-10-rust-architecture.md](research/2026-10-rust-architecture.md) section 8; BUILD.md section 2.9.

## D37. The PC first, then outward through connectors

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20)
- Amends: D11 (the phone channels move from v0.1 to v0.2)
- Decision: v0.1 connects fully to the PC. Everything outside it (the phone, Home Assistant and Matter, other devices on the user's network, earbuds as microphones) is a connector with a manifest of tools, tiers and events, sharing the permission tiers, job model and learning loop. Room-sensing connectors are opt-in per device and processed locally. Telegram and ntfy become the first outward connector in v0.2.
- Why: Owner direction of 2026-10-20.
- Consequences: The connector manifest is a contract from the first commit; D12 (OpenClaw only as an optional gateway) is unchanged.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); BUILD.md section 2.14.

## D38. Windows first, not Windows only; the Python scaffold is retired

- Date: 2026-10-20
- Status: accepted (owner answer 1 of 2026-10-20); amended by D55 and D90
- Supersedes: ROADMAP.md's 2026-09 non-goal "macOS and Linux", and the remaining Python consequences of D9
- Decision: Every OS-touching piece sits behind traits in `eileen-platform` and is implemented in a per-area Windows crate (`eileen-audio-win`, `eileen-desktop-win`, `eileen-apps-win`, `eileen-shell-win`); a Linux port adds `-linux` crates. Platform-neutral crates build and pass their tests on `ubuntu-latest` in CI from the first commit. The Python scaffold under `src/eileen` is retired; nothing in the v0.1 build is Python, and any later Python adapter is a stdlib-only JSON-RPC shim.
- Why: Owner direction of 2026-10-20. The Python MCP SDK's import alone took 35 to 42 s on the loaded PC, against 1.7 to 2.9 s for a stdlib-only shim.
- Consequences: The last commit with the scaffold is tagged `python-scaffold-final` before WP0 deletes it.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); [2026-10-rust-architecture.md](research/2026-10-rust-architecture.md) section 7; BUILD.md sections 2.14 and 3.2.

## D39. Voices: the engine is chosen per voice, and Chatterbox is in v0.1

- Date: 2026-10-20
- Status: accepted (owner direction of 2026-10-20); amended by D58, D94 and D101
- Amends: D25 (its consequence that Chatterbox waits for v0.2)
- Decision: Kokoro stays the default voice and Kyutai Pocket TTS the default cloner. Chatterbox (Turbo from Resemble's official ONNX graphs, Nano from a community ONNX export once its license checks out) sits behind the same `Synth` trait in v0.1, run through `ort` with no PyTorch and no Python. Each voice profile stores its engine. A head-to-head on the owner's PC (Pocket TTS against Chatterbox-Nano and Chatterbox-Turbo, cloning his own voice: time to first audio, real-time factor, memory, a listening test) is part of WP4's acceptance. An engine speaks live when its measured real-time factor allows it; otherwise it keeps announcements, summaries and read-alouds, rendering a whole line before playing it when it is slower than real time. No watermark by default on any engine; Perth stays off.
- Why: The owner's entry of 2026-10-20 makes Chatterbox selectable per voice and live when fast enough, and asks for the head-to-head; D25 was written from the earlier entry.
- Consequences: The first run's surprise path (D49) uses whichever cloner measured fast enough; `voice.toml` carries the engine and the consent record.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); [2026-10-dictation-and-voices.md](research/2026-10-dictation-and-voices.md) section 10; BUILD.md section 2.8.

## D40. What contains a worker in v0.1, and what waits for v0.2

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D62, D71 and D77 (the `Notes` class; and, proposed, pending the owner: whether a session kind may drop the `--restricted` fence to keep native notes)
- Amends: D14 (its "sandbox by default" and "encrypt at rest" consequences)
- Decision: In v0.1 a Claude worker is contained by: its own repository or worktree; a path guard that tiers every read and write by canonicalised path (Eileen's data folder, credential stores and browser profiles are tier 3; anything outside the job's folder and toolchains is tier 2); a shell policy that parses commands and allows only a list of build, test and local git commands without asking; per-job taint that makes network egress tier 2 once a job has both seen untrusted content and read private data; the `PreToolUse` guard failing closed; per-app consent for desktop input; and its Job Object. The CLI's own `--restricted` mode (on 2.1.304 it drops code-running tools and WebFetch unless named, confines file tools to the working folders and ignores user and project settings) becomes a second fence for every session if WP3's test shows workers still work under it; other sandbox and Windows container options are measured in WP3 and recorded. A real sandbox and encryption at rest (a DPAPI-wrapped key with an AEAD cipher) are v0.2; v0.1 gives the learning folder a user-only ACL and keeps it out of Windows Search.
- Why: The safety review showed a worker with web tools and file reads could exfiltrate private data with nothing in the way. Encryption at rest adds a crypto dependency and key handling for little gain over the profile's own permissions on a single-user PC.
- Consequences: A simulator invariant checks the taint rule. The privacy note says plainly what is and is not encrypted.
- Source: BUILD.md sections 2.10 and 2.12; [2026-10-observability.md](research/2026-10-observability.md) section 5.5.

## D41. The brain may act through deterministic tools; workers bind to warm sessions

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D52, D54 and D65
- Amends: D19 (the driver starts sessions, and jobs are bound to them) and D20 (the brain is no longer limited to answering and dispatching)
- Decision: The brain gets an `act` toolset of tier-0 and tier-1 tools that never move the mouse or type (launch an app, move or snap a window, volume, open a URL, URI or file, media control, recent work, Resolve navigation), only in turns that began with the user's own addressed input. Clicks, typing, drags and every edit stay with workers. A worker driver starts a session first and binds a job to it later; one computer-use session and one deep session are kept warm when memory allows, and a memory admission rule in the core decides what may start. Personality travels in each turn, so renames and style changes need no restart, and the brain is recycled only on context size, a skill change or a crash.
- Why: Anything outside the exact grammar otherwise waited for a cold worker (34.5 s to a usable session measured under load, 39 to 48 s for a cold brain), which broke "intent, not commands".
- Consequences: The contracts carry `SessionSpec` and `JobBinding`; hooks and the shim identify a session, not a job; a brain-chosen action that the user does not undo becomes a phrasing candidate for the learning loop.
- Source: BUILD.md sections 2.3 and 2.5; [2026-10-learning-loop.md](research/2026-10-learning-loop.md) section 4; [2026-10-brain-latency.md](research/2026-10-brain-latency.md).

## D42. Hearing: the system mix as the echo reference, a conversation window, Raw Input

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D51 and D113
- Amends: D24 (the echo reference and the barge-in rule) and D26 (how the dictation key is read)
- Decision: Echo cancellation uses the WASAPI loopback capture of the default render endpoint as its far-end reference, so video and music the PC plays are cancelled as well as Eileen's own voice; it is bypassed when nothing plays. The addressee gate adds a conversation window that stays open while the user is engaged and is suspended while other audio plays or another app uses the microphone, plus a local score for unnamed requests about the screen when the user is alone, with the brain able to answer that an utterance was not for it. Barge-in pauses first and resumes after a backchannel. The dictation key and physical input are read through Raw Input, never a low-level keyboard hook in the core.
- Why: Without a system reference, a video playing beside Eileen triggered barge-in, opened the follow-up window and could even approve; without a conversation window, "no wake word" still needed the name in almost every sentence; a slow low-level hook is silently removed by Windows and makes every keystroke wait on Eileen.
- Consequences: The addressee acceptance has two numbers: room talk ignored at least 9 of 10 times, and unnamed requests in a conversation acted on at least 8 of 10 times with at most 1 false action in 10.
- Source: BUILD.md sections 2.2 and 2.8; [2026-10-voice-stack.md](research/2026-10-voice-stack.md) sections 3 and 12.

## D43. Approvals come only from the user, and the worker route is proven against the real CLI

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D51, D108 and D109
- Amends: D14 (approval sources) and D30 (how a worker's tier-2 call reaches the user)
- Decision: An approval is built only from the user's own input: a physical click on the HUD (synthetic input is ignored), the tray, the approval hotkey, or speech inside the voice window. For tier 2 by voice the user says the action word ("yes, push") or the assistant's name; voice approval is off while other audio plays, while another app uses the microphone, and during fleet and nightly runs. Other media pause while the question is open. An unanswered request waits on the HUD until the job's deadline. Grants cover the exact call that was shown, and an approval is bound to its target. The summary is built by Eileen's code, never by a worker. How a worker's tier-2 call reaches Eileen (the `PermissionRequest` hook held open, `--permission-prompt-tool`, or deny then steer) is decided by WP3's contract test against the real CLI before the harness merges, and re-checked by the weekly and nightly contract tests.
- Why: The `ask` path through the permission-prompt tool was never tested and the flag no longer appears in `claude --help` on 2.1.304; the earlier rule let any "yes" the microphone heard approve, including a video Eileen had opened itself.
- Consequences: The dispatcher accepts an `approve` call only for a pending ask it issued; tools a worker could use to slip past the guard (subagents) stay off until the contract test covers them.
- Source: BUILD.md section 2.5; [2026-10-claude-mods.md](research/2026-10-claude-mods.md) sections 1.2 and 4.

## D44. The learning loop, revised

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D52 and D77
- Amends: D27 and D28
- Decision: The loop's decisions (the ladder, the linter, computed provenance, shadow agreement, the replay state machine) live in a pure crate, `eileen-skills`, that the core calls through a `SkillEngine` port, so learning runs in the simulator; the IO lives in `eileen-learn`. Each worker session gets its own learned-skill snapshot written from `learn.sqlite` with a manifest, and every use of a skill is attributed. Recipes may refer to earlier steps' outputs, have call, delegate and confirm steps, check only read-only ops, and retry only idempotent ones. The ladder is risk-weighted (light skills reach model-free replay after three clean replays, standard ones after ten), and success needs an objective check or praise. Provenance is computed, never taken from the librarian; tainted steps and steps that needed approval never become recipe steps. The librarian is capped by share of the plan, sees only jobs that already ran on Claude, and can be run on demand. Confirmed phrasings run directly only when their target has no slots.
- Why: The review found that the recipe format could not express the worked examples, skill use was never attributed, the ladder's numbers contradicted the demos, and the safety rules had no mechanism that could be computed.
- Consequences: BUILD.md section 2.10 has a table of what each benchmark should look like run by run, and B8 measures it as an A/B.
- Source: BUILD.md section 2.10; [2026-10-learning-loop.md](research/2026-10-learning-loop.md) sections 3 and 6.

## D45. Replay and scenarios: two modes, formats as contracts, shipped crates

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D57
- Amends: D31 and D35
- Decision: The recording, checkpoint, stub-script, regression, expected-trace and fleet formats are contracts. Strict replay (for incidents) compares every event on the commit that recorded it; scenario replay (for the community corpus) starts a fresh core and serves model and tool responses reactively, remapping IDs, so shared scenarios survive code changes. Replay, scenario capture and sharing, and the fleet runner are shipped crates (`eileen-replay`, `eileen-scenarios`, `eileen-fleet`); the simulator stays development-only. Sharing ships with the first slice. The scenario catalogue and its results are rendered to GitHub Pages and never committed, so pull request checks stay hermetic.
- Why: Open-loop replay broke on any change that minted one more ID, friends' pull requests could not regenerate a committed catalogue, and shipped commands lived in development-only crates.
- Consequences: Fleet PCs run scenarios with no model by default (recorded mode), with a live mode on the contributor's own plan as an option.
- Source: BUILD.md sections 3.3.16 and 4.8; [2026-10-observability.md](research/2026-10-observability.md) section 5.

## D46. The build guard and the gates, revised

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D54, D55 and D57
- Amends: D32 and D33
- Decision: `cargo xtask` admits a build slot by measured free memory per compile job, samples before admitting a second, runs cargo in a kill-on-close Job Object at below-normal priority, and records its holder; agents cannot run cargo directly. Native libraries appear only under Windows target tables, so neutral crates build and test on Linux. Pull requests lead with an Evidence section whose tests must exist, and fix pull requests are checked failing before and passing after where Linux can show it. The house-style denylist is stored as hashes so the names never enter the repository. Each crate's guidance stays its crate doc, with an added heading for what needs a decision record, and is also generated into path-scoped Claude rules. A check registry generates the documented list; each check is marked as a repository check or delegated to a tool.
- Why: The first guard admitted builds on a single 2 GB reading on a PC whose free memory sits near 1 to 2 GB; the native dependencies would have broken the Linux lane, Windows test binaries and cargo-deny; the owner's evidence-first rule had no check.
- Consequences: Thirty checks, listed in BUILD.md section 4b.3 and generated into `CONTRIBUTING.md`.
- Source: BUILD.md sections 4.1, 4b and 6.1; [2026-10-engineering-practice.md](research/2026-10-engineering-practice.md) sections 4 and 6.

## D47. The HUD draws with DirectWrite and counts only physical clicks

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D51
- Amends: D36
- Decision: The HUD draws text with DirectWrite into Direct2D on a DirectComposition surface (GDI text in a per-pixel-alpha layered window is invisible), with a colour-keyed GDI fallback if WP8's first measurement prefers it, and probes capture exclusion on exactly that window type. Its strip accepts a click on Allow, Deny, the mic or a first-run choice only when Raw Input shows it came from a device. It adds a live DWM thumbnail of the window a job works in, a confirm panel for crops, a contact sheet, a settings panel and a drop target for voice clips. The tray and hotkeys move into the core's shell crate, built in WP2, so the first slice has a mute key.
- Why: A worker could otherwise click Eileen's own Allow button; the owner asked for the mini-view, the crop confirmation and settings reachable on the HUD.
- Consequences: `HudInput` lines carry a `physical` flag.
- Source: BUILD.md section 2.9; [2026-10-rust-architecture.md](research/2026-10-rust-architecture.md) section 8.

## D48. Resolve edits: Fusion first, versions as undo

- Date: 2026-10-20
- Status: accepted (owner answer of 2026-10-20); amended by D59
- Amends: D23
- Decision: The benchmark's edit tries, in order, a generated Fusion composition imported on the clip (an ellipse mask keyed from face boxes Eileen tracks itself, feeding a sharpen node), a generated DRX with a window if the format allows placing one, and computer use on the Color page last. Before any edit Eileen adds a color version, so undo loads the previous one, and shows the face crop for confirmation. The bridge also loads projects and timelines, polls readiness after a launch, opens the Edit page before moving the playhead, and reports render progress, which the core tracks as an app task. WP6 runs the spike that picks the route in W1, before anything depends on it.
- Why: The DRX route was unknown and replaced the clip's grade with no undo, computer use on the Color page could never become a model-free recipe, and nothing loaded a project after launch.
- Consequences: An edit op without a recorded version is tier 2.
- Source: BUILD.md section 2.7; [2026-10-app-hooks.md](research/2026-10-app-hooks.md) section 2.

## D49. The first run has a surprise path

- Date: 2026-10-20
- Status: accepted (owner direction of 2026-10-20); amended by D56
- Decision: The first run offers a tour, a skip, and "Show me something cool". With a truthful consent tick for the user's own voice, the surprise path asks for half a minute of free speech, uses it for setup and as a clone reference, runs a short live demo in the user's cloned voice, reveals it, and deletes everything at once if the user does not keep it. If the PC cannot clone fast enough, it runs the demo in the default voice or the tour, and offers the surprise later.
- Why: Owner direction: the moment that makes people understand what Eileen is.
- Consequences: A state machine in the core, the choices and checkbox on the HUD strip, the clone and its timing check in the speech process, and a scenario that asserts no file is left after a decline.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); BUILD.md sections 2.8 and E18.

## D50. A reusable, fully cited engineering playbook

- Date: 2026-10-20
- Status: accepted (owner direction of 2026-10-20); amended by D75
- Decision: `docs/PLAYBOOK.md` documents how this repository is built in a project-agnostic way, with Eileen as the worked example: the modular layout, everything pulled in and why, the CI/CD design, the testing tactics, code maps, guidance for people and agents, observability and replay, the learning loop, how parts stay swappable, and the working methods. Every section cites the research reports, the decision records or primary sources with links and dates. `templates/` holds files another project can copy (guidance files, CI workflows, the xtask checks, pull request and issue templates, the scenario schema), generated from the live files where they mirror them.
- Why: Owner direction: other projects using this style of development should be able to adopt the discoveries.
- Consequences: Check 29 enforces citations and links; check 30 makes a change to this decision log update the playbook in the same pull request. WP0 writes the first version; later changes arrive through amendment pull requests, and WP9 adds the measured results.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); BUILD.md section 4b.6.

## D51. Approvals and the conversation window, revised

- Date: 2026-10-20
- Status: accepted (architect, after the first verification round; the owner's standing rule applies); amended by D62, D76, D81, D108, D109 and D113
- Amends: D42 (who passes inside the conversation window, and what is never suspended), D43 (the forms of a tier-2 voice approval and its order), D47 (the tray is not an approval source)
- Decision: A tier-2 approval by voice needs the action word, and also a speaker match once the speaker check is adopted and the user enrolled; a bare "yes" or "Eileen, yes" answers only clarifying questions, confirm steps and tier-1 asks. The approve, deny and unmute hotkeys count only when Raw Input saw the chord come from a keyboard, and the desktop server refuses to press any of Eileen's hotkeys. The tray offers no approval. When an approval is asked, the core pauses media first, waits for the pause to be confirmed, then decides the voice mode and speaks; the voice window opens after the question has drained plus an echo tail. Inside the conversation window only commands and replies pass without the local addressee score; media-control and stop words are never suspended while other audio plays. Every resolution records its `ApprovalSource`.
- Why: `RegisterHotKey` fires on injected keystrokes, so a worker could press "approve"; "Eileen, yes" from any voice was weaker than the action word the other documents promised; a question could be heard as its own answer; the window answered side talk such as "want coffee?"; and the suspension blocked "pause" while a video played.
- Consequences: Simulator invariant 7 covers the order and the sources; WP1 acceptance 5 tests each case; ROADMAP and ARCHITECTURE no longer say "only the user's own voice" unless the speaker check is enrolled.
- Source: BUILD.md sections 2.5, 2.8 and 2.9; the first verification round (items ab65bc-3 and aedf46-2).

## D52. The learning loop, second revision

- Date: 2026-10-20
- Status: accepted (architect, after the first verification round; the owner's standing rule applies); amended by D61
- Amends: D44 (recipes, attribution, provenance, facts), D41 (how brain actions become phrasings), D28 (L2 always has an on-device model)
- Decision: Every op a recipe may use declares an output schema, and recipes point into outputs with typed operands; branching is one fallback construct with an `ask` step for questions; eligibility allows only vocabulary literals in non-read steps; a replay may call only the act, desktop and apps toolsets and `jobs_dispatch`; a level-3 match reaches the brain as a `[match]` block. Slot values of every skill use have a defined source order. Snapshots are verified and recycled when their skills change; the claim is detection, not prevention. Provenance defines "literal", traces to untainted worker steps too, and one set of observed sources drives both taint and recipe compilation; drafts from jobs that read free text from outside are held whole for review. Facts have a deterministic path from the user's own words, `FactDelta`, and `facts_used` on skills. Fast-path commands and brain act turns are `Act` jobs, and a phrasing serves exact repeats at once and paraphrases after confirmation. L2 uses a transformer model if it meets its budget and a static-embedding model otherwise.
- Why: The verification round found that pointers had nothing to point into, the worked recipes broke their own eligibility rule and needed branching the contract lacked, worker skill uses had no slot values, observed text was never captured for the main injection path, facts had only a name for their path, and the first-run repeat could not be served by the fast path.
- Consequences: BUILD.md section 2.10's three worked recipes lint clean; WP1 acceptance 12 and 13 and WP7 acceptance 5 to 10 test the rules.
- Source: BUILD.md sections 2.3, 2.10, 3.3.10 and 3.3.13; the first verification round (items a6a62e-1, -2, -3, -5, -6, -8 and aedf46-1).

## D53. Model names are aliases in config; the brain and the speech stages are plug-ins

- Date: 2026-10-20
- Status: accepted (owner direction of 2026-10-20, "stay at the frontier" and "the brain is swappable"); amended by D62 and D74
- Amends: D20 (model ids were full ids written into config), D24 (speech stages were wired directly)
- Decision: Config names models through `routing.models` aliases; the harness resolves each to a full id per CLI version, passes only full ids on command lines and records the resolved id beside every timing. `routing.brain`, `routing.deep` and `routing.fallback_brain` are typed config; `BrainBackend` has `route()` and a `brain_for` factory; benchmark B10 (`eileen bench brain`) runs before a backend switch and warns when the candidate is slower or less reliable; a stalled brain falls back to the fallback slot. Voice activity, recognition and turn detection sit behind traits like the voices, each reporting its languages and cost, with the engine per stage a setting.
- Why: The owner asked for aliases in config and for every component AI progress improves to be swappable; D20's reason (aliases drifted between CLI builds) is handled by re-resolving per CLI version and recording the resolved id.
- Consequences: Simulator invariant 15; WP3 acceptance 6; the later language support discovers languages from the components.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); BUILD.md sections 2.3, 2.8 and 3.3.8.

## D54. Memory admission and the build guard read available memory, commit headroom and paging

- Date: 2026-10-20
- Status: accepted (architect, after the first verification round; the owner's standing rule applies); amended by D64, D69, D76 and D99
- Amends: D41 (admission and the warm pool), D46 (the build guard's numbers)
- Decision: Admission reads available memory (free plus standby), commit headroom and the paging rate. A job starts if commit headroom stays above 1 GB and either available memory stays above the reserve (10 percent of RAM, 768 MB to 2 GB), or paging has been low for 30 s, or the user says "start it anyway"; a queued job names the biggest process and asks again after ten minutes. The warm pool starts only by the reserve rule. A per-job memory limit is a Job Object limit that fails the job by name. The build guard admits its first slot by headroom and paging with two compile jobs under 2 GB available, its second only with real room, and waits then exits with code 75 when refused. Eileen's own coding workers run no language server in v0.1.
- Why: With 1 to 2 GB usually available on the owner's PC, the old rules would have admitted no worker and no build at all, contradicting the M6 demo and the owner's answer that one build slot runs on normal days.
- Consequences: WP9 records which rule admitted each M6 job and retunes the defaults by amendment; the documents say plainly that the warm pool and the hot spare are usually absent on this PC.
- Source: BUILD.md sections 2.5, 4.4 and 6.1; owner answer 8 of 2026-10-20.

## D55. The crate graph and the lint bans agree; secrets, volume and app hooks are platform traits

- Date: 2026-10-20
- Status: accepted (architect, after the first verification round; the owner's standing rule applies)
- Amends: D17 (only the supervisor spawns processes), D38 (what sits behind platform traits)
- Decision: Named threads and sleep live in `eileen-stdx`, so every crate, the `-win` crates included, obeys the thread and sleep bans; the `-win` crates may use `eileen-trace`; `eileen-runtime` may use `eileen-replay`; `tools/repo-tools` may use `eileen-trace`'s privacy module. Three listed exemptions may spawn processes: the build guard's cargo spawn, the guard's restart of a hung core, and the development tools, each with one `#[expect]` or its own `clippy.toml`, enforced by check 14. Credentials (`SecretStore`), system volume (`SystemVolume`) and app hooks (`AppHost`) are platform traits with Windows implementations in the `-win` crates.
- Why: The crates that need threads, sleeps, spans and spawns could not reach the wrappers the lints point to, and the owner's "Windows first, not Windows only" entry lists app hooks and credential storage among the things behind traits.
- Consequences: BUILD.md section 3.1's table and section 4b.2's exception list change together; ARCHITECTURE.md's code map follows.
- Source: BUILD.md sections 3.1, 3.4 and 4b.2; [OWNER-DIRECTION.md](OWNER-DIRECTION.md).

## D56. The first run, revised

- Date: 2026-10-20
- Status: accepted (owner direction of 2026-10-20); amended by D61 and D67
- Amends: D49 (the fallback and what the recording does)
- Decision: When cloning is too slow, the first run gives the normal tour and offers the surprise later, as the owner wrote; an unticked box runs the demo in the default voice and records nothing. The prompt asks the user to start with "Hi Eileen", which teaches the name without spoiling the surprise; echo cancellation is calibrated from Eileen's own prompt; the clip sets the mic level, measures the recognizer's confidence and, if adopted, enrols the speaker check; no model is adapted. The choices and consent work by voice. A declined clone deletes the clip and the clone; the listening calibration, which holds no audio, is kept, said aloud, and removed by "forget my voice". The "faster the second time" moment uses the exact-repeat rule of D52.
- Why: The earlier text promised name, accent and echo calibration from a clip that could not provide them, and its fallback did not match the owner's.
- Consequences: WP4 acceptance 12 and WP8 acceptance 5 test the calibration, the voice path and the decline.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); BUILD.md section 2.8 and E18.

## D57. The thin slice is gated on named pull requests; evidence checks from the first pull request

- Date: 2026-10-20
- Status: accepted (architect, after the first verification round; the owner's standing rule applies); amended by D63 and D64
- Amends: D45 (scenario replay rules), D46 (when the evidence checks start)
- Decision: WP2 starts as soon as WP1's minimal core merges, and slice S1 waits only for four named pull requests (`wp2/s1-live`, `wp3/worker-brain`, `wp4/s1-audio`, `wp4/s1-speech`). WP0 pins only the contracts on the S1 path; the others stay provisional until their owner's first pull request. `pr-meta` runs `cargo xtask pr-meta` from WP0's CI bootstrap with the title, template, filled-evidence, test-existence and fix-regression rules, and the before-and-after evidence job follows in phase B with defined mechanics. Scenario replay feeds every input family by one of three rules (scheduled, reactive, synthesized); `bless` belongs to WP2 and `stale` expires.
- Why: The owner's evidence rule applies during the build too, and the first live loop should not wait for the whole of WP3 and WP4 or for every contract to freeze.
- Consequences: BUILD.md section 0's waves, sections 6.1 and 6.2 and checks 8 and 19 change together.
- Source: BUILD.md sections 0, 3.3, 3.3.16, 4b.3 and 6; [OWNER-DIRECTION.md](OWNER-DIRECTION.md) ("Evidence first, then the change").

## D58. The owner's answers of 2026-10-20 applied

- Date: 2026-10-20
- Status: accepted (owner answers of 2026-10-20); amended by D60, D74, D98 and D101
- Amends: D35 (fleet identity and where results go), D24 (the speech build), D39 (the watermark is built as an opt-in)
- Decision: The fleet identifies a machine by a salted one-way hash of its Windows MachineGuid, the same in every result and scenario; results arrive as pull requests from contributors' own accounts to an orphan `devhub` branch (or relayed by the owner), where the results history and the public `RESULTS.md` table also live. The speech build contains no GPL code: sherpa-onnx is built without espeak-ng in this repository's CI and Kokoro gets an espeak-free front end. The opt-in watermark is built with AudioSeal for exported audio and recordings. The remaining answers are applied where BUILD.md section 7 lists them.
- Why: The owner answered every question section 7 asked; these four change contracts or the build.
- Consequences: `MachineHash` replaces the random install id; `native.yml` and `devhub.yml` join the workflows.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md), "Owner answers to BUILD.md's open questions".

## D59. App routes: discovery by Eileen's own tool, remembered per app, and shown without hijacking

- Date: 2026-10-20
- Status: accepted (owner direction of 2026-10-20, "the app's own AI route first"); amended by D62 and D66
- Amends: D21 (the page-structure rung and showing), D22 (route discovery), D48 (undo per Resolve route and ResolveMCP first)
- Decision: Route discovery is Eileen's own `routes_lookup`, which queries the official MCP registry from the apps sidecar, so no worker needs web tools for it; proposals are stored, shown on the HUD and accepted only as a tier-2 Safety setting. A `route_stats` table remembers which route worked per app and task and feeds workers and introspection, and a vision or UI Automation step is never compiled for an app with a higher declared route. The page-structure rung is on-demand UI Automation of a browser window's web content. The screen lease is always announced and handed back, and a window comes forward only when the user should look. Resolve undo follows the route (Eileen's composition deleted and the previous one loaded, or the previous color version), and Resolve's own MCP server serves each op it covers once the owner is on 21.1 or later.
- Why: Discovery was assigned to workers that had no web tools, "remembers the best route" had no store or reader, page structure depended on an optional extension, and color versions do not remove a Fusion composition.
- Consequences: WP5, WP6, WP7 and WP8 each own a part, with tests listed in BUILD.md section 6.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md); BUILD.md sections 2.5, 2.6 and 2.7.

## D60. The fleet's machine hash mixes the OS machine id with a random install id

- Date: 2026-10-20
- Status: accepted (owner answer 6 of 2026-10-20); amended by D74
- Amends: D58 (its consequence that the machine hash replaces the random install id)
- Decision: `MachineHash` is BLAKE3 over a fixed Eileen salt, the OS machine id read through a new `MachineIdentity` platform trait (Windows MachineGuid; Linux `/etc/machine-id`, then `/var/lib/dbus/machine-id`; macOS later, the platform UUID) and a random install id Eileen creates on first run; where the OS has no usable id, the salt and the install id alone.
- Why: The owner's answer asks for exactly this, so that cloned virtual machines and disk images that share an OS id still get distinct hashes and machines without an OS id still have one; D58 read the answer as replacing the install id, which was the opposite.
- Consequences: `fleet\machine.toml` keeps the install id; WP2 implements the trait in `eileen-shell-win`; WP9 tests two installs on one fake OS id and the install-id-only case.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md), owner answer 6; BUILD.md sections 3.3.1, 3.4 and 4.8.

## D61. The learning loop, third revision

- Date: 2026-10-20
- Status: accepted (architect, after the second verification round; the owner's standing rule applies); amended by D65
- Amends: D52 (recipe typing, facts, distillation events, provenance precedence), D56 (the first run's gates and its phrasing)
- Decision: Recipes type every operand, with `$len` for array lengths; a fallback step may point to earlier steps of its own fallback; `call` and `delegate` steps need postconditions while `ask` and `confirm` steps have implicit ones; an `ask` fills a declared, asked slot (kind `Pick` when its options come from an earlier step); a delegate's own check is the worker's report and the objective check is the next `call`; `apps_open_url` can reuse a session already playing the video. The fact patterns match only single declarative statements with a known subject, are said back with "Noted" and are undoable; `CoreCommand` and `FactCommand` are contracts; a correction retires facts by subject key; only `Corrected` and `Forgotten` retirements queue repairs. Which sources gave accepted answers is a statistics table fed by the user's own signals, not a fact kind. Phrasings record their source turn and job, forget plans include them, and first-run phrasings are ephemeral; no-learn never suppresses a phrasing. "Learn from that now" closes the regret window, and every distillation ends in one drafted (with its hold), rejected or skipped event. Provenance and the deny-scan follow one table by literal class. The first run checks setup's clone timing before recording and deletes the clip if rendering misses its limit afterwards.
- Why: The second verification round found the worked recipes broke the linter's own rules, ordinary requests would have been stored as facts, phrasings survived "forget that", `--wait` could time out on a held draft, the deny-scan contradicted provenance, and the first run's clip could outlive a fallback to the tour.
- Consequences: WP1 acceptance 12, WP7 acceptance 3, 5, 6, 8, 9 and 11, WP4 acceptance 12 and WP8 acceptance 5 test the rules.
- Source: BUILD.md sections 2.4, 2.8, 2.10, 3.3.10 and 3.3.13; the second verification round (items a6a62e-1, -3, -5, -6, -8, aedf46-1, aedf46-5, L1 and L8).

## D62. Containment, calls and the brain's slots, revised

- Date: 2026-10-20
- Status: accepted (architect, after the second verification round; owner answer 19 for calls); amended by D66 and D67
- Amends: D40 (git internals, path class order, egress after taint), D51 (the follow-up feature and calls), D53 (how the fallback brain is addressed), D59 (route proposals and installs)
- Decision: Writes to a repository's git directory and git configuration are tier 2 and HUD only, workers run with `core.fsmonitor` off, and hook-running git commands become tier 2 after taint in a repository with hooks. Path classes match most specific first, so a job's own folders and snapshot inside Eileen's data folder are not tier 3 for that job. Apps Eileen opens for the user are started by the shell, outside every Eileen job. One table decides which reads are observed and of which kind, covering the browser and mail trees, Claude in Chrome, third-party MCP servers, egress commands and `routes_lookup`. After taint and a private read, queries to vouched hosts, browser input and files a browser opens are tier 2, and hosts in a brain-dispatched task must pass the brain's URL rule. A route proposal must match a registry entry and is shown and spoken only from registry fields; an approved server is installed once at its exact version. During a call only name-led utterances are addressed and Eileen stays silent. A conversation-window follow-up counts only when it resolves against Eileen's last turn. Brain commands name their slot and brain events carry their process instance, so a stalled brain's late answer is dropped.
- Why: Each closes a gap the second verification round found: git hooks bypassed the taint rule, the data folder contradicted job folders inside it, launched apps inherited a kill-on-close job, poisoned pages read through UI Automation escaped the whole-draft hold, the brain could hand an attacker's URL to a worker, a worker could propose any server in Eileen's voice, calls contradicted owner answer 19, and the core could not tell two answers to one turn apart.
- Consequences: WP0 phase B builds `user_launch`; WP1 acceptance 6 and 12, WP2 acceptance 10, WP5 acceptance 11 and 12, WP6 acceptance 8, WP7 acceptance 9 and WP8 acceptance 7 test them; section 7 names the git hook limit.
- Source: BUILD.md sections 2.1, 2.3, 2.5, 2.8, 2.9, 2.12, 3.3.3 and 3.3.9; the second verification round (items ab65bc-1, -2, -5, -11, aedf46-2, aedf46-7, L3, L4 and L8).

## D63. Evidence has a grammar and its own required check; Dependabot updates cargo; scenario keys are stable

- Date: 2026-10-20
- Status: accepted (architect, after the second verification round; the owner's standing rule applies); amended by D68
- Amends: D57 (the evidence job's home and the bot rule; scenario replay keys and expiry)
- Decision: The Evidence section has field lines (`tests:`, `scenarios:`, `numbers:`, `replay:`, `incident:`, `owner-run:`, `override:`) and only `tests:` and `scenarios:` are read as ids; tests resolve in any workspace member, `xtask` and `repo-tools` included; `type:` sits under its own heading. The evidence job moves to `evidence.yml`, re-runs on description and label edits, and becomes a required check from phase B; cases Linux cannot show fail until the owner labels them reviewed. Dependabot opens the cargo and action update pull requests with a 14-day cooldown, and no workflow creates pull requests. Scenario replay keys reactive families without digesting composed prompts, feeds the brain's and workers' tool calls inside their turn's sequence, schedules environment events, and one shared function applies the stale and quarantine expiry in both checks.
- Why: Ids could not be parsed from prose, W0's own tests could not be named, an edited description kept a stale evidence result, a pull request opened with the workflow token never runs the required checks, and prompt rewording would have made every brain scenario stale.
- Consequences: WP0 acceptance 8 and 11, WP1 acceptance 13 and WP2 acceptance 11 test them; the pull request template follows the grammar.
- Source: BUILD.md sections 3.3.14, 3.3.16, 4.6 and 4b.3; the second verification round (items a184cd-2, a184cd-4, L6 and L8).

## D64. The slice in W1, and memory thresholds from this PC's own measurements

- Date: 2026-10-20
- Status: accepted (architect, after the second verification round; the owner's standing rule applies); amended by D68 and D69
- Amends: D54 (the thresholds and the pool), D57 (when WP4's slice pull requests run)
- Decision: WP4's two slice pull requests run in W1, sharing the desktop lock with WP6's spike, so S1 can pass while WP1 deepens the simulator. The build guard's thresholds come from a baseline day measured on the owner's PC in W0, its job count never falls as memory rises, and guard processes share their samples. Memory admission's paging limit defaults to `auto`, learned from the PC's own week of paging, and WP3's W1 record must show a cold worker admitted on a typical day. The deep pool session is kept first and may start on a quiet minute; deep answers that start cold are a named v0.1 limit with B6 targets. Benchmarks are stratified by how their jobs were admitted instead of excluded below a fixed free-memory figure, and the M6 demo must start its three agents without "start it anyway".
- Why: A live read with several agent sessions showed about 19,400 KB/s of paging and 275 MB available, under which the fixed defaults would refuse every build and admission, and the old exclusions would have discarded most benchmark runs on this PC.
- Consequences: WP0 acceptance 4, WP3 acceptance 3 and WP9 acceptance 2 and 6 carry the checks; section 7 lists the remaining risks.
- Source: BUILD.md sections 0, 2.5, 4.3, 4.6, 4.7 and 6.1; the second verification round (items aedf46-10, a1129a-1, a1129a-5 and a1129a-7).

## D65. The learning loop, fourth revision

- Date: 2026-10-21
- Status: accepted (architect, after the third verification round; the owner's standing rule applies); amended by D70 and D77
- Amends: D61 (shadow agreement, distillation events, provenance of recipe text, facts and phrasings), D41 (when the brain is recycled, and how a paraphrase may run a brain action without a model)
- Decision: Shadow agreement is one table-tested function with a rule per case: asked slots from the user's answer to the worker's question, unobserved reads, shadow checks the core issues for postconditions that call a check op, fallbacks taken where a replay would take them, a delegate's span of worker calls checked by the `call` after it, extra worker calls, and three verdicts. Delegate goals and ask and confirm questions are literals for provenance and the deny patterns, and are held for approval when they trace nowhere. Ops are named the same way whether a tool selects them through `op` or `action`. A job is distilled at most once, `--wait` reads the recorded outcome after subscribing, and every attempt ends in drafted, rejected, skipped (with a typed reason) or deferred. An `Act` job starts with the taint its brain turn's context held, and an approved third-party server's tool names count as provenance `Tool`. "X means Y" lives only in the phrasing store with a subject key, so a correction replaces every alias of that subject; feedback facts take their object as subject and the answer's topic as scope only when they refer to it; the statements-only tests read slot text; a complaint lexicon keeps complaints as requests. An L2 paraphrase of a confirmed phrasing runs only above a measured similarity and when its entity names match the target's. The brain is recycled only on its context threshold, a forget of something it saw, or a crash.
- Why: The third verification round found that shadow agreement could not decide a delegated or fallback run, worked recipes contradicted the eligibility rule, `--wait` could miss an outcome or time out without a cause, brain actions escaped taint, corrections left two live aliases, and a paraphrase could launch the wrong app.
- Consequences: WP7 acceptance 3, 5, 8, 9 and 11, WP1 acceptance 6 and 12 and WP9 acceptance 6 test the rules; WP1 issues shadow checks through `SkillEngine::shadow_checks`.
- Source: BUILD.md sections 2.4, 2.10, 2.12, 3.3.4, 3.3.9, 3.3.10, 3.3.13 and 3.3.15; the third verification round (items a6a62e-1, -3, -5, -8 and aedf46-1).

## D66. Containment and route proposals, third revision

- Date: 2026-10-21
- Status: accepted (architect, after the third verification round; the owner's standing rule applies); amended by D71
- Amends: D62 (git internals and the order of path classes, the observed-read table, the URL rule), D59 (how a route proposal names its publisher)
- Decision: Any `.git` path component is git internals, path classes are tried in one fixed order with credentials first and git internals before the job's folders, the global git options that choose another repository or configuration are tier 2, workers pin `safe.bareRepository=explicit`, and every git command carries the repository it will use and whether that repository has hooks; after taint a git command outside the job's own repository asks. One URL function vouches for URLs everywhere: built by Eileen's code, a host the user named with nothing added, or a full URL the user visited, never a host whose page is in the current turn's own context. A dispatched job whose task repeats ledger lines or out-of-scope facts starts as having read private data. The observed-read table covers window lists, waits, action verification hints, media status, recent work and the ledger, and a free-text op must declare a source or a listed reason. A route proposal names its publisher by the registry-verified namespace of the server name, says whether that namespace belongs to the app's maker by Eileen's own vendor table, never reads the registry's metadata as an endorsement and never says "official".
- Why: Nested repositories, rewritten worktree pointers and in-place `.git` folders escaped the git rules; data split across short path segments, or sent to the visited page that asked for it, passed the URL rule; several reads returning third-party text set no taint; and the registry has no endorsement flag, so the spoken "official" could have been a squatter's.
- Consequences: WP1 acceptance 6, WP2 acceptance 10, WP6 acceptance 8 and WP7 acceptance 9 test them; WP6 maintains `app-vendors.toml`; section 7 names the git exposure that remains for an untainted job.
- Source: BUILD.md sections 2.5, 2.12, 3.3.3, 3.3.9 and 3.3.13; the third verification round (items ab65bc-1, ab65bc-5, ab65bc-11 and a6a62e-5).

## D67. The follow-up rule and the speech level are contracts

- Date: 2026-10-21
- Status: accepted (architect, after the third verification round; the owner's standing rule applies); amended by D113
- Amends: D62 (the conversation window's follow-up feature), D56 (what the first run's calibration feeds)
- Decision: The core fills a record of what its own last turn mentioned and asks the intent resolver whether an unnamed utterance follows up on it; WP7 owns that rule with golden cases, and the slice's resolver answers no until then. Every end of turn carries its speech level, the first run's calibration reaches the core as a typed record, and the addressee score is a defined function whose speech-level check rejects a voice much quieter than the user's reference; without a calibration the reference is the median level of name-led turns.
- Why: The follow-up rule named the slot resolvers, which the core cannot reach except through a port that carried none of the needed data, and the first run's level reference was written to disk with no path into the score.
- Consequences: WP1 acceptance 12, WP4 acceptance 12 and WP7 acceptance 3 test them; section 7 keeps the limit that an equally loud second voice is not greyed without the speaker check.
- Source: BUILD.md sections 2.8, 3.3.3, 3.3.10, 3.3.11 and 3.3.15; the third verification round (items aedf46-2, L1 and L8).

## D68. Evidence, scenario replay and the slice, revised

- Date: 2026-10-21
- Status: accepted (architect, after the third verification round; the owner's standing rule applies); amended by D72
- Amends: D63 (the type rule, the bot rule, the reviewed label, test paths, scenario replay rules and keys, the expiry contract), D64 (what slice S1 needs in W1)
- Decision: A pull request's type must fit its changed files, Dependabot's pull requests are recognised by their author, the `evidence-reviewed` label counts only when applied after the head commit arrived, and integration tests are named by their test target. Every brain and worker event has a replay rule, the replayer mints brain instance numbers, hooks are replayed inside the worker's sequence and a changed decision fails the replay, the expiry rule's types are defined with dates written into the scenario file, and reactive keys use transcript digests and occurrences instead of ordinals. The minimal core includes barge-in, slice S1 gets a minimal real resolver in WP2 that WP7 replaces, and the live run takes the desktop lock.
- Why: A code change typed as docs skipped evidence, the bot template could not exist, a label survived later pushes, several events had no replay rule, the expiry function could not be written from its signature, and S1's fast-path command and barge-in had no owner in W1.
- Consequences: WP0 acceptance 11, WP1 acceptance 13 and WP2 acceptance 1 and 11 test them.
- Source: BUILD.md sections 3.3.1, 3.3.14, 3.3.16, 3.5, 4.6, 4b.3, 6.1 and 6.2 to 6.4; the third verification round (items a184cd-2, a184cd-4, aedf46-10 and L8).

## D69. Memory thresholds are machine-wide

- Date: 2026-10-21
- Status: accepted (architect, after the third verification round; the owner's standing rule applies); amended by D73
- Amends: D64 (the build guard's re-check and floor, where the paging history lives, the clamp, when WP3's admission record is taken), D54 (the paging limit's source)
- Decision: The build guard's baseline ignores samples taken during its own builds, its re-check limit is the 95th percentile plus 25 percent and never under twice the admission limit, one headroom floor between 1 and 2 GB applies after the build's own estimated commit, and its re-check wait is bounded. Memory samples and the 30 s paging averages behind the `auto` paging limit live in a machine-wide folder with one defined format and writer, seeded from the guard's baseline, so a fresh data directory uses what the PC has learned. The clamp ceiling rises to 40,000 KB/s, and WP3's admission record is taken in W2 on the full runtime.
- Why: The re-check limits were undefined and could stall builds on this PC, the floor could admit a build with under 1 GB of headroom, and the M6 demo, benchmarks and tests would have used a 5,000 KB/s fallback against typical paging near 19,400 KB/s.
- Consequences: WP0 acceptance 4, WP3 acceptance 3 and WP9 acceptance 6 carry the checks.
- Source: BUILD.md sections 2.5, 2.15, 3.1, 4.1 and 6.1; the third verification round (items a1129a-1 and a1129a-7).

## D70. The learning loop, fifth revision

- Date: 2026-10-21
- Status: accepted (architect, after the fourth verification round; the owner's standing rule applies)
- Amends: D65 (delegate spans, question matching and call assignment in shadow agreement, distillation outcomes, what a tainted step keeps, fact retirement)
- Decision: A selector tool's recorded arguments keep the fields outside the selector. A delegate's span starts after the latest match of the steps before it in its own list and holds only calls no other rule accounts for; a question with no options agrees with any question the worker asked in the same interval; shadow agreement searches for one consistent assignment of worker calls to steps, within a stated bound. A rejected job is never distilled again, rows left by a stopped runtime or a crashed librarian become deferred outcomes with their event, jobs that never ran on Claude get a stated outcome, and benchmarks judge distillation outcomes by run index, expecting statistics-only or too-short skips after the drafting run. A tainted step keeps vocabulary literals, slots and pointers into fields no outside party wrote, plus match-only pointers, so the worked recipes compile from their own evidence; job status reads carry their jobs' taint; an approved server's tool list is read once after its install. Refinement words take their dimension as subject, and a statement retires its subject's facts in its own scope and in no scope (in every scope when it has none).
- Why: The fourth verification round found that selector steps lost their window or session, a delegate with no pointer had no span start, the ladder table sent drafts with held lines straight to level 1, two identical calls could be matched wrongly, rejected and orphaned jobs had contradictory or missing outcomes, benchmarks would have recorded expected skips as failures, the worked recipes could not compile from their own tainted evidence, and corrections either retired too much or left two contradicting facts active.
- Consequences: WP1 acceptance 6 and 12, WP7 acceptance 3, 5, 8 and 9 and WP9 acceptance 2 test the rules; WP7 records the assignment search's largest count (BUILD.md section 7, "Carried into packages").
- Source: BUILD.md sections 2.4, 2.5, 2.10, 2.12, 3.3.4, 3.3.9, 3.3.10, 3.3.13 and 4.7; the fourth verification round (items a6a62e-1, -3, -5 and -8).

## D71. Git internals, environment assignments and the URL rule's inputs

- Date: 2026-10-21
- Status: accepted (architect, after the fourth verification round; the owner's standing rule applies)
- Amends: D66 (where git internals apply, the URL rule's inputs, private reads in dispatched jobs), D40 (the shell policy)
- Decision: A `.git` path component is git internals only inside the job's own folders, besides the job's own git directories; anywhere else it keeps its class for reads and makes writes ask on the HUD, and the component is recognised the way git's own NTFS protection recognises it. Any environment assignment in a command line makes the command ask on the HUD, except for five variables that name no program, file or folder. The URL rule reads a fact the runtime attaches per URL (whether it is in the media history or recent-work index, and whether the user visited it, from the ledger's browser lines, which now keep the address-bar URL) and a context the core builds (including the address-bar hosts of the pages in the deciding context); an unreadable address bar makes the visited rule vouch for nothing. A dispatched job starts as having read private data whenever its turn held ledger lines.
- Why: The any-`.git` rule had made other repositories' configuration readable without asking, environment prefixes let a worker-written configuration or program run inside an allowed command, the URL function named inputs no contract carried, and the overlap test let a paraphrased ledger line through.
- Consequences: WP1 acceptance 6, WP2 acceptance 10 and WP5 acceptance 13 test them; WP2 and WP5 settle the two measured questions (BUILD.md section 7, "Carried into packages"); section 7 names the paraphrased-fact limit.
- Source: BUILD.md sections 2.6, 2.10, 2.12, 3.3.3 and 3.3.5; the fourth verification round (items ab65bc-1 and ab65bc-5).

## D72. Hook answers are part of a recording

- Date: 2026-10-21
- Status: accepted (architect, after the fourth verification round; the owner's standing rule applies)
- Amends: D68 (scenario replay of hooks, reactive keys, the expiry check)
- Decision: The recorder writes the core's answer to every gating hook as its own line beside the hook input, strict replay compares it, scenario replay fails on a changed answer, and trimming keeps it. A brain turn sent again with an unchanged transcript keeps its key and is told apart by its send ordinal. The expiry check fails a `since` date later than the commit that introduced it.
- Why: The hook-divergence rule compared against a recorded decision that no format stored, one acceptance line still described the old key, re-sends had no defined key, and the commit-date comparison had no pass condition.
- Consequences: WP0 acceptance 8 and WP1 acceptance 13 test them.
- Source: BUILD.md sections 3.3.14, 3.3.16 and 4b.3; the fourth verification round (item a184cd-4).

## D73. The machine-wide memory files have one module

- Date: 2026-10-21
- Status: accepted (architect, after the fourth verification round; the owner's standing rule applies); amended by D76
- Amends: D69 (the paging history's format and writer, the baseline's keys, the tests)
- Decision: `eileen_buildguard::samples` owns the memory samples, the 30 s paging windows (with a mark for windows a build slot held, which the learned limit leaves out, and a rule that keeps two runtimes from writing one window twice), the keys of the guard's baseline file and the computation of the learned paging limit, so the runtime still depends on that one module. Its root comes from `LOCALAPPDATA`, so tests run against a temporary folder, and a runtime with a fake memory source writes nothing there.
- Why: The runtime read a baseline file whose keys and reader were undefined, the paging history had no format, lock or build mark, and no test covered the fallback chain, the clamp or a test runtime writing into the PC's learned history.
- Consequences: WP0 acceptance 4 and WP2 acceptance 12 test them.
- Source: BUILD.md sections 2.5, 2.15, 3.1, 3.3.11 and 6.1; the fourth verification round (item a1129a-7).

## D74. The owner's answers applied in full

- Date: 2026-10-21
- Status: accepted (owner answers of 2026-10-20; the owner's standing rule for the four questions it settles)
- Amends: D60 (where the machine hash is computed and how its inputs are encoded), D58 (how fleet results reach the `devhub` branch, and the operating system named in a result), D53 (the brain and the workers report their languages too)
- Decision: The install id is created by `eileen setup` or the first `eileen run`, and the runtime recomputes the machine hash at every start through the platform layer: the `MachineIdentity` trait (Windows MachineGuid in `eileen-shell-win`; a neutral reader of Linux's machine-id files in `eileen-platform`, tested on Linux from v0.1; macOS later) and one derivation in `eileen_platform::machine`, which normalises the OS id and length-prefixes its inputs so every OS gets the same rule. Scenario saves, voice consent records, fleet results and benchmark lines all read that one value from `fleet\machine.toml`. Fleet results reach the `devhub` branch as a pull request from the contributor's own account, as a contributor's own commit pushed there (for those with write access, validated on push), or relayed by the owner from his account, and each result names its operating system and build. The `ml_project` job kind is reserved in the contracts and refused with one plain sentence until v0.2's Colab connector exists. The brain backend and the worker driver report the languages they support, like the speech stages, from the component itself, never from a list in Eileen's code. Resolve's own MCP server is the primary Resolve route once present, and the Lua bridge stays a tested fallback through a route switch on the Resolve doctor. The owner's nightly lane is unattended from its first night. The four questions section 7 still asked (the two release assets, the memory admission defaults, `evidence` as a third required check, the listening calibration after a declined clone) are settled by the standing rule as recommended, as D54, D56, D58 and D63 already describe. The dated records no longer name the earlier working names or the franchise.
- Why: Owner answers 6, 9, 10, 15 and 21, and the owner's entries after them. Scenario capture ships with WP2 in W1 and W2 and the consent record with WP4, so a hash that only WP9's fleet runner computed in W6 could not appear "in every result and scenario from that machine"; without normalisation, Windows' GUID form and Linux's plain form would follow two rules; a results channel that took only pull requests left out the owner's "commits" and his relays; and a job kind added in v0.2 would change a pinned contract that v0.1 can reserve now.
- Consequences: WP0 acceptance 12, WP1 acceptance 14, WP2 acceptance 8 and 13, WP3 acceptance 6, WP6 acceptance 1 and WP9 acceptance 4 test them; `eileen-runtime` may depend on `eileen-platform`, which its memory sampler already needed.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md), "Owner answers to BUILD.md's open questions" and the entries after it; BUILD.md sections 2.5, 2.7, 2.8, 2.15, 3.3.1, 3.3.2, 3.3.8, 3.3.14, 3.3.16, 3.4, 4.2, 4.6, 4.7, 4.8 and 7.

## D75. The playbook check accepts a stated reason

- Date: 2026-10-21
- Status: accepted (architect, from the suggested guidance changes of pull request #12; the owner's standing rule applies)
- Amends: D50 (its consequence that check 30 makes every change to this log update the playbook in the same pull request)
- Decision: Check 30 passes a pull request that changes this decision log when the pull request also changes `docs/PLAYBOOK.md`, or when its description says under "Playbook" why the playbook is unaffected, and in both cases only if the generated `templates/` copies are current (check 9). The rest of D50 stands.
- Why: Check 30 in BUILD.md section 4b.3 reads this way, and the playbook describes it so; D50's consequence named only the first way and left out the templates. A change that leaves everything the playbook says true, such as a status line that only points forward, can give a reason instead of an edit.
- Consequences: Nothing changes in the build: WP0 phase B implements check 30 as section 4b.3 writes it. The playbook cites this record beside D50.
- Source: BUILD.md section 4b.3, check 30; the description of pull request #12, "Suggested guidance changes"; [PLAYBOOK.md](PLAYBOOK.md) section 1.7.

## D76. Fit the machine, and gate on the speaker only above a measured bar

- Date: 2026-10-21
- Status: accepted (owner direction of 2026-10-21)
- Amends: D54 (the low-memory profile becomes one outcome of the machine profile's plan, chosen from the PC's usual free memory; admission's rules are unchanged), D73 (the `samples` module also owns the hourly memory summaries), D51 (a voice approval needs a speaker match only while the speaker gate is on, which now means the check cleared a measured bar and the user's own shadow period)
- Decision: One mechanism, the machine profile, decides how Eileen runs on the PC it is on. It reads the PC at setup, at every start and when Windows reports a change (memory and its usual free figure from 30 days of hourly summaries, CPU cores by efficiency class, GPU and NPU adapters and the execution providers, disk, the OS build, power, the audio endpoints), runs short benchmarks only at setup, on request and when a fact they depend on changes, and never benchmarks Claude. A pure function in the core turns that into a plan: the speech models, the deep pool session, the hot spare and the computer-use pool session filled in order of value from a memory budget, and the speech threads, the worker cap, build-heavy jobs, the L2 model, residency, disk caps and idle-time work set from the facts and measurements, each with a reason. Memory admission and the build guard keep their rules as the per-job gates; a live re-check lets optional residents go under pressure and brings them back after a hold, and a speech model is reloaded only after a stable new choice, at a quiet moment. Every choice is explained in sentences from Eileen's own templates, once after setup, on request and on a HUD panel, and every fitted setting is `auto` until the user overrides it, which the plan never undoes. A speaker check gates nothing (no utterance, follow-up or approval is refused for voice) unless WP4 measured it on the owner's consented, command-length speech in real room conditions with both the false-reject and the false-accept one-sided 95 percent upper bounds under 1 percent on at least 300 held-out trials each; above that bar it gates a user only after a shadow period shows the same for that user's own turns, and it turns itself off after 3 false rejects in 300 gated turns. Below the bar, the protections that never depended on it stay: echo cancellation, no approval from Eileen's own audio, physical clicks and the hotkey, and confirmation for consequential actions.
- Why: The owner's entries of 2026-10-21, "Run to fit the machine it is on" and "Speaker recognition only if it is really accurate; otherwise respect the command". The design adapted to memory in four places with separate rules and no way to say why, and read nothing else about the PC, so a friend's PC or a 32 GB upgrade would have run with the owner's tight-memory behaviour or needed hand tuning. "Adopted only if it measures well" named no bar, and a check that refuses the owner even rarely breaks the first rule, that Eileen respects the command it hears.
- Consequences: WP0 phase B adds the `machine` contracts, the new top-level variants, the `MachineProbe` platform trait with three fixture machines and the hourly summaries; WP1 builds the plan, the re-check and the speaker gate, with simulator invariant 16; WP2 the probe, the files and `eileen doctor machine`; WP4 the benchmarks, the endpoint listing, the command accuracy of each recognizer and the speaker measurement; WP7 the `auto` keys and the `MachineFit` check; WP8 the panel and chip; WP9 the plan class in results. WP0 acceptance 13, WP1 acceptance 15 and 16, WP2 acceptance 14, WP4 acceptance 13 and 14, WP7 acceptance 12, WP8 acceptance 11 and WP9 acceptance 9 test them. The build guard's job count is also capped at the logical core count.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md), entry of 2026-10-21; BUILD.md sections 1 (E19), 2.3, 2.5, 2.8, 2.15, 2.16, 3.3.17, 3.4, 4.2, 4.4, 4.7, 6.1 to 6.11 and 7.

## D77. Learn the person through the models' own memory, use each tool's native strengths, and adopt the ten learning ideas

- Date: 2026-10-25
- Status: accepted (owner direction of 2026-10-22, with the owner's standing rule for the ten ideas' phasing and the design's recommendations; two narrower parts are proposed until the owner answers: reading his own Claude notes and instruction files under the user's `.claude` folder, which D4 forbids, and letting a session kind drop `--restricted` to keep native notes, which D40 makes a second fence. Two recommendations put to the owner apply by the standing rule until he answers: local first with cloud-side memories opt-in per route, the recommendation put to him on 2026-10-22; and keeping Claude's own note-taking to coding jobs in v0.1, which narrows his ask (the alternative gives the brain and general workers note proposals, each held for Keep or Drop; BUILD.md section 7, "Waiting for the owner")); amended by D103 (the person's notes are kept in Eileen's own format), D106 (one ask covers every AI) and D111 (Eileen reads a repository's instruction files herself)
- Amends: D27 (its consequence that auto memory is off in every session Eileen starts: the claude CLI's own notes now hold the person, by the rules below, and session persistence stays off in v0.1 except for `continue_session`), D44 (the user model's storage: the text of `user`, `feedback`, `project` and `reference` facts lives in the CLI's native notes, and the `learn.sqlite` row becomes a derived index with no note text; the fact rules of D52, D61, D65 and D70 are unchanged), D65 (a forget of a note in the brain's starting index recycles it, make-before-break), D40 (the path guard: the notes folders under Eileen's data directory are a `Notes` class with their own read and write tiers, section 2.12); proposed, pending the owner: D4 (its "no reading `~/.claude`" consequence, narrowed to the user's own Markdown notes and instruction files after a yes; the credential rule stands) and D40 (a session kind may run without `--restricted` to keep native notes)
- Decision: Eileen learns the person through the memory the vendors ship in their official tools and builds on it, uses each route's native strengths wherever they serve the product, and builds itself only what no vendor provides: the fast path that needs no model, permissions and confirmations, and the rules that must hold the same way on every route. On the Claude route the person lives in the claude CLI's own auto memory notes (a `MEMORY.md` index and topic files, in the CLI's own format), kept in Eileen's data directory: one hub per user for `user`, `feedback` and `reference` notes, written only by Eileen's writer and never any session's `autoMemoryDirectory`, and one folder per repository for `project` notes. A coding session that writes natively gets its repository's folder through `autoMemoryDirectory` in its settings file, checked against `system/init`, so nothing lands in the user's own Claude folder. Eileen keeps only a derived index of those folders (the fact rows, with a file reference and hash and no note text). Sessions read the hub as follows: the brain through its system prompt at spawn plus a per-turn `[notes]` block of what changed since, coding sessions through a read-only prompt file, and the web and screen workers and the pool only as note lines the core picks for the job; `continue_session`, whose transcript persists under the user's own Claude folder where a forget cannot reach, gets none in v0.1 unless WP3 shows its fork runs without session persistence, and the librarian, the scribe and one-turn probes get none. The path guard lets a session read only the notes folders its own memory spec names, and a memory folder never goes into `--add-dir`. Only coding sessions write notes natively, with `Write` and `Edit` in their repository's folder, and only once WP3's probe shows every note write passes the `PreToolUse` guard and nothing writes beside it, WP7's note acceptance has passed, and `--restricted` either still allows it or the owner has accepted the trade; every other note is written by Eileen's writer with no model, from the user's own words, a `learned_correct` span, an approved held note or an approved import. The guard holds every model-written note from a tainted job, and from an untainted job unless it traces to the user's words in that job or is a project note about that repository that shares no run of eight tokens with any file text the job read; held notes wait on the HUD for Keep or Drop, and a change no Eileen session or writer made is restored and held the same way. Notes never set a tier, a grant or a vouched URL; reading any note sets `private_read`; a forget reaches every copy (topic file, index line, held copies, the trajectory steps and hook rows that wrote it, the turns that carried it, its source turn) and leaves a tombstone of keyed hashes; and file checkpointing is off, so the CLI keeps no copies of its own. A note-backed fact unconfirmed for 90 days retires as `Stale` and leaves the index the sessions load, keeping its file until the user tidies. Until the owner answers the open point, cloud-side vendor memories are opt-in per route (`privacy.vendor_cloud.<route>`, off by default), through each vendor's own manual export and import only, line by line; Eileen never signs in to a vendor app or drives one to read memory. Codex, Grok, DeepSeek and local routes each have a memory design for when they are built (Codex Memories with per-thread controls and never a global config change, Grok Build's memory set per child with its Claude compatibility switches off, DeepSeek's own notes folder, a local route that shares the hub only on a loopback endpoint), and one derived person file carries the notes the user lets travel to each, through its own per-session channel. Other native strengths join v0.1: `PostToolUse` and `InstructionsLoaded` hooks for receipts, `--fallback-model` for workers, the dynamic boundary in the brain's system prompt, a CLI version floor for the CLI's own note hardening, a measurement of native compaction against recycling the brain, a repository's own instruction files for coding jobs through `--add-dir`, and plugin evals in the owner's nightly lane. Ayham's ten ideas are adopted: receipts (1), typed templates induced from the user's phrasings (3), corrections kept at the step (4), fault-injected recipe checks (8) and re-proving skills after a change (9) in v0.1; the check-in (2), backtesting the ladder (5), undo seen by its effect (6), a rejected attempt paired with the retry that worked (7) and an attacker model for the linter (10) after v0.1.
- Why: The owner's entry of 2026-10-22: "we use how the models learn the person directly" and "we should use every advantage to respect the whole idea of Eileen". The claude CLI already saves the four kinds of notes Eileen's user model had borrowed from it, so a second model of the person rebuilt what the vendor ships, and the reason auto memory was turned off (nothing learned should hide in the user's own Claude folder) has a native answer in a pinned folder inside Eileen's data directory. The critics' review of the first design found that the CLI also recalls and extracts memory outside visible tool calls, that an untainted coding job can still read text asking it to save a note, that web-reading workers holding the whole index could leak it after a page told them to, that note text lands in more places than the forget plan reached, and that a fixed hub path would mix benchmark and test notes into the owner's own; hence the probe gate, the held writes, the narrower loading, the wider forget and a hub that follows `EILEEN_DATA_DIR`. Local first costs almost nothing, because no vendor's CLI can read its app's memory. The alternative the owner can choose, cloud memories as first-class sources (claude.ai synced skills in sessions, Codex cloud tasks, a monthly paste of each app's memory), would leave "what do you know about me" and "forget that" incomplete, put more personal data on vendor servers and need his own amendment of the 2026-10-20 "on the user's PC" line, for little gain. The two narrower parts conflict with D4 and D40, which the owner's words do not address, so by the rule to flag conflicts they wait for him. Keeping Claude's own note-taking to coding jobs in v0.1 follows from the safety findings (the brain's and the other workers' context always holds untrusted text, and recall would sit on the voice path), but it narrows what he asked for, so it is put to him as well, with held proposals from the brain and general workers as the alternative.
- Consequences: BUILD.md sections 0, 1 (E11 and the proposed-ideas tables), 2.3, 2.4, 2.5, 2.9, 2.10 (items 1, 2, 5, 6 and 9 to 13, and the new item 15), 2.11, 2.12, 2.15, 3.3.8's mapping table, 3.3.13's provisional shapes, 3.5, WP1, WP3, WP7 and WP8, section 7 and section 8 change, and ARCHITECTURE.md's state, crate and learning lines follow. WP3 keeps `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` in every session until its memory gate passes, `learning.vendor_memory.claude` stays off until WP7's note acceptance passes, and WP0, WP1, WP3, WP7 and WP8 apply the provisional contract shapes by amendment. WP3 acceptance 4 stands unless the owner approves the D4 part; then CONTRIBUTING.md's hard rule 2 and check 14 take the same narrowing by amendment.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md#2026-10-22), entry of 2026-10-22, and Ayham's section "Proposed 2026-10-22"; [2026-10-learning-the-person.md](research/2026-10-learning-the-person.md); BUILD.md sections 2.3, 2.5, 2.10, 2.12, 2.15, 3.3.13, 6 and 7.

## D78. Three build-time zip advisories are ignored until the sherpa-onnx pin can move

- Date: 2026-10-25
- Status: accepted (WP0, from `wp0/stubs`; the owner's standing rule applies); amended by D80, D85, D89 and D98 (its ignores end when `sherpa-onnx` leaves the lock)
- Decision: `deny.toml` ignores RUSTSEC-2026-0367, RUSTSEC-2026-0368 and RUSTSEC-2026-0369, each entry with its reason naming this record, and nothing else. All three are against `zip` 2.6.1, which `sherpa-onnx-sys` 1.13.8 (pinned exactly in BUILD.md section 4.1) takes as a build dependency. The only patched release is `zip` 9.0.0, which no 1.x release of `sherpa-onnx-sys` accepts. The ignores come out in the pull request that moves the pin to a `sherpa-onnx` release whose build script takes a patched `zip`, once that release is past the cooling-off period; WP4 owns the pin.
- Why: The three advisories are about extracting a hostile archive: symbolic links whose targets leave the destination, and permission bits applied through them. `sherpa-onnx-sys`'s build script calls `zip` only for the iOS `.xcframework.zip` archives. On Windows it unpacks a `.tar.bz2` with `tar` and `bzip2`, Linux never builds it (it sits under the Windows target table), and a build dependency links into no binary. So no Eileen build runs the vulnerable code. The alternatives were worse: leaving `sherpa-onnx` out of the stubs would hide native build failures until WP4's first pull request, which BUILD.md section 3.1 declares the native dependencies in W0 to prevent, and `sherpa-onnx-sys` 2.0.0 (2026-10-23) is a major release inside the cooling-off period that would change WP4's speech build.
- Consequences: `cargo deny check` passes on both targets with the `webpki-roots` license exception and these three ignores (WP0 acceptance 3). Any other advisory, against `zip` or any other crate, still fails the job. `deny.toml`'s `bans` section allows `zip` only as a direct dependency of `sherpa-onnx-sys`, so the ignores cannot cover a `zip` that arrives any other way (amendment of 2026-10-25).
- Source: BUILD.md sections 3.1, 4.1, 4b.3 and 6.2 and its revision log entry of 2026-10-25 from `wp0/stubs`; the three advisories in the RustSec database (read 2026-10-25); `build.rs` of `sherpa-onnx-sys` 1.13.8.

## D79. Keep later connectors, routines and devices possible

- Date: 2026-10-25
- Status: accepted (the owner, in the build session of 2026-10-25, approving the recommendations and asking for a speaker recognition option beside them)
- Decision: Five provisional reservations, written into BUILD.md sections 2.14, 2.12 and the code blocks of section 3.3 as comments, keep later connectors, routines and devices a new plug-in rather than a redesign, without naming any app or service: (1) a general way into the core, `Input::Connector` with `ConnectorEvent::Observed`, and manifests that can wrap an approved third-party MCP server; (2) data classes as open string ids on manifests, ops and taint, with `privacy.classes.<id>` rules for speaking, showing, routes and egress; (3) paired devices whose turns may be addressed, opt-in per device, and room for a device-signed approval with a nonce; (4) a `sink` beside the speech frames' `source` and a reply surface per turn; (5) routines with standing authorization (`TurnSource::Routine`, `Trigger { Time, Event }`) and a budget lane per job. Four conflicts with earlier entries are settled: a draft from a job that runs while nobody watches is a finished artifact, never an open approval; a disclosure rule decides by the audience state (alone, others present, in a call) and a private screen, and may carry an optional speaker condition that takes effect only while the speaker gate is `on`, after D76's measured bar; a model trained on the user's data stays on the PC, records the data it was trained on, and is disabled when any of that data is forgotten, until it is retrained; a continuous scout runs after v0.1 in its own capped budget lane. Third-party names that stood in for a generic capability are made generic where the text allows it now, and the pinned names (`JobSpec.chrome`, `ResolvePlayhead`) change when their modules next change.
- Why: The owner asked on 2026-10-25 that the architecture support capabilities that are not planned yet (personal-data sources linked locally, the phone and the car as ways in, triggers by place, stricter rules for sensitive data, agents that keep looking for better tools, new devices) without hard-coding the apps involved. A review of the design against those capabilities found five places that would force a redesign: `Input::Sidecar` and `ConnectorEvent` know only the built-in sidecars, taint has one bit of privacy, a connector's turns can only be ambient, a reply has no destination, and every job needs an addressed turn. It also found four conflicts. Owner answer 20 says "Unanswered approvals wait on the HUD until the job's 30-minute deadline", while work that runs overnight ends in things to approve in the morning; a draft that is not an approval keeps both. The owner's entry of 2026-10-21 says "Eileen does not need to recognise who is speaking. Mostly it should respect the command it hears", while a rule such as "this class answers only the owner" needs to know who asks; the audience state and the private screen decide without a voice check, and the owner's addition, a speaker condition, applies only once D76's bar is met. ROADMAP said "Eileen composes models and adapts no weights of its own", and ARCHITECTURE says that "forget" "removes the skill, its versions and its evidence from every store", while a private model trained on the user's data cannot have data removed from its weights; disabling it until it is retrained keeps forget true. The entry of 2026-10-20 makes the scout "A weekly routine" that comes "after the main product is built and shipped", and keeps anticipation "off by default, because it spends plan limits"; a scout that runs all the time keeps both only in its own capped lane.
- Consequences: Nothing changes in v0.1's build, its contracts or any acceptance list. The reservations touch the pinned `jobs`, `core_io` and `speech` modules, which change only through a code amendment by the package that owns their producer when it builds the first such connector; until then the prose in BUILD.md section 2.14 is the plan. The provisional `connectors`, `config` and `scenario` modules may take their fields when WP2 and WP7 pin them. ROADMAP's non-goal on training is narrowed to v0.1.
- Source: BUILD.md sections 2.5, 2.8, 2.12, 2.14, 3.3.2, 3.3.3, 3.3.7, 3.3.12 and 3.3.14; [OWNER-DIRECTION.md](OWNER-DIRECTION.md#2026-10-20), the entries of 2026-10-20 (connectors, the frontier scout, owner answer 20) and 2026-10-21 (speaker recognition); D11, D37 and D76; ROADMAP's non-goals; ARCHITECTURE's learning invariant.

## D80. Four build-time zstd advisories are ignored until zip takes zstd 0.14

- Date: 2026-10-26
- Status: accepted (WP10, from `wp10/deny-zstd-advisories`; the owner's standing rule applies); amended by D85, D89 and D98 (its ignores end when `sherpa-onnx` leaves the lock)
- Amends: D78 (its "and nothing else": `deny.toml` also ignores the four advisories below, against crates on the same build-time path, and bans those crates anywhere else)
- Decision: `deny.toml` also ignores RUSTSEC-2026-0391 (against `zstd` 0.13.3), RUSTSEC-2026-0398 and RUSTSEC-2026-0403 (against `zstd-safe` 7.3.0) and RUSTSEC-2026-0410 (against `zstd-sys` 2.1.1+zstd.1.5.7), each entry with its reason naming this record, and nothing else beyond D78's three. The three crates reach the lock only through `zip` 2.6.1, the build dependency of `sherpa-onnx-sys` 1.13.8 that D78 covers. Its `bans` section allows `zstd` below 0.14.3 only as a direct dependency of `zip`, `zstd-safe` only of `zstd` and `zstd-sys` only of `zstd-safe`, so the ignores cannot cover these crates arriving any other way. The `zstd` ban stops at 0.14.3, the release RUSTSEC-2026-0391 lists as patched, because section 4.1 pins `zstd` 0.14.3 for Eileen's own store and blob modules. The four ignores come out in the pull request whose lock holds `zstd` 0.14.3, `zstd-safe` 8.2.0 and `zstd-sys` 2.1.2 or later on this path. That needs a `zip` that takes `zstd` 0.14 (9.0.2 or later, by the crates.io index), which `sherpa-onnx-sys` 1.13.8's `zip = "2"` excludes and the pin move D78 names allows (`sherpa-onnx-sys` 2.0.0 takes `zip = "9"`). RUSTSEC-2026-0410 alone can come out sooner: `zstd-sys` 2.1.2 is semver-compatible with `zstd-safe` 7.3.0, so section 4.1's security-patch rule admits a lock update to it.
- Why: The four advisories are dated 2026-10-16 and had their ids assigned in the RustSec database on 2026-10-26; from then `cargo deny --locked check` failed its advisories step on `main` and on every pull request. None reaches code an Eileen build runs. RUSTSEC-2026-0391 is in `zstd::stream::raw::Encoder::with_context` and `Decoder::with_context`, which `zip` never calls: it decodes with `zstd::Decoder::with_buffer` (`zstd::stream::read::Decoder`) and encodes with `zstd::stream::write::Encoder`. RUSTSEC-2026-0398 is in `zstd_safe::seekable`, behind the `seekable` feature, which nothing on the path enables. RUSTSEC-2026-0403 is in `DCtx::decompress_stream` when a legacy (v0.4 to v0.7) frame fails, reached through `zstd::stream::write::Decoder` and not through `read::Decoder`, `decode_all` or the bulk API; `zip` takes `zstd` with default features off and `zstd` takes `zstd-safe` with `std` only, so the `legacy` feature is off as well. RUSTSEC-2026-0410 affects wasm32 only, and the graph targets are x86_64 Windows and Linux. Around all four stands D78's reason: `sherpa-onnx-sys`'s build script calls `zip` only to read iOS `.xcframework.zip` archives, Linux never builds the crate, and a build dependency links into no binary. The patched `zstd` 0.14.3 and `zstd-safe` 8.2.0 are breaking releases that `zip` 2.6.1's `zstd = "0.13"` excludes, so no lock update reaches them before the pin moves; ignoring the four with bans this tight keeps every other vulnerability advisory failing the job.
- Consequences: `cargo deny --locked check` passes again on both targets, with D78's three ignores and these four. Any other vulnerability advisory, against these crates or any other, still fails the job, and so does a `zstd` below 0.14.3, a `zstd-safe` or a `zstd-sys` that arrives any other way. Ten informational `unsound` advisories from the same batch also cover `zstd-safe` 7.3.0 (RUSTSEC-2026-0395 to 0397, 0399 to 0402 and 0404 to 0406). They are not errors under the current `[advisories]` settings, which set no `unsound` scope, so cargo-deny's default reports unsound advisories only for workspace crates; they need no ignore and go away with `zstd-safe` 8.2.0, and whether `unsound` should cover dependencies too is the owner's choice. BUILD.md section 4b.3 names the seven ignores and the playbook's dependency-policy paragraph counts them; D78 (whose Status only notes this amendment), WP0's record and WP0 acceptance 3 describe the state of 2026-10-25 and stay as written. The pull request that moves the `sherpa-onnx` pin removes these four ignores and their bans with D78's once its lock holds the patched releases.
- Source: the four advisories in the RustSec database (read 2026-10-26); `Cargo.toml`, `src/compression.rs` and `src/write.rs` of `zip` 2.6.1; `Cargo.toml`, `src/lib.rs` and `src/stream/mod.rs` of `zstd` 0.13.3; `Cargo.toml` of `zstd-safe` 7.3.0; `build.rs` of `sherpa-onnx-sys` 1.13.8; the crates.io index entries of `zip`, `zstd`, `zstd-safe`, `zstd-sys` and `sherpa-onnx-sys` (read 2026-10-26); D78; BUILD.md sections 4.1 and 4b.3 and its revision log entry of 2026-10-26 from `wp10/deny-zstd-advisories`.

## D81. The speech pipe: the audio component owns the frames, WP2 the transport, the core the process's life

- Date: 2026-10-31
- Status: accepted (WP4, from `amend/wp4-slice-plan`, before its first code; the owner's standing rule applies); amended by D83 and D98
- Amends: D51 (a turn heard late, whose speech began in replayed audio, never answers an approval, a clarifying question or a confirm step, and is addressed only by the name)
- Decision: The speech pipe of BUILD.md section 3.3.7 has one owner per part. `eileen-audio`'s component, the speech client the runtime starts, owns every frame the core sends or receives: it writes audio from its ring, takes PCM into playback, keeps the heartbeat, turns each `SpeechCmd` into a frame and forwards events, except `Bench` and `Providers`, which reach WP2's machine part over two channels that `eileen-cli` wires. WP2 owns the transport, `eileen_runtime::speech` behind `eileen_audio::SpeechTransport`: the pipe made as its first instance, with remote clients rejected, and kept open for the whole session; the user-only ACL; a per-session token, which the speech process sends in a `Hello` frame only after checking that the pipe's server is the core's process; and the client PID check. The core decides the speech process's life through the `Sidecar` effects and inputs that already exist: `Start` at boot, then `HangDumpThenKill` and `Restart` on a missed heartbeat or after 120 s without `Ready`. The transport reports `Ready` and `Exited`, the audio component a `Heartbeat` for each `Pong`, and neither restarts anything on its own. The speech process holds a connection only while it listens, so start-up, a restart and a reload that stops recognition take one replay path. The frame header's fields gain meanings: an audio frame's `seq` counts captured frames from the core's start; every frame the speech process sends carries in `seq` the newest audio frame it has read, and its `Pong` carries in `turn` the turn open there, so the ring keeps only the frames the speech process has not confirmed, up to 180 s, and a replay never recognises a finished turn twice; audio frames carry four flags (replayed, meaning written more than 250 ms after capture; a break before it; Eileen's playback sounding; other audio playing); the speech process raises no barge-in window on a replayed frame; and `SpeechStarted` gains `replayed`. A mute empties the ring.
- Why: No work package built the core end of the pipe. Section 3.3.15 lists a speech client and section 2.1 has the core replay its ring after a speech restart, but neither WP2's nor WP4's text owned that code, so both or neither could have built it. Frame I/O goes to the audio component because only it can write frames from the ring without a copy; the pipe's security and the process's supervision go to WP2, which builds the same for the dispatcher pipe and the other sidecars. Leaving the speech process's life with the core keeps one rule for every sidecar, which simulator invariant 8 checks and scenario replay already synthesizes. The speech process loads its models for 10 to 20 s, so a start-up path apart from the restart path would be a second, less tested way to lose the first words; one replay path covers start-up, restarts and reloads. Replay brings risks the frames must carry: audio heard late could answer a voice approval that opened after it was spoken, which invariant 7 forbids for speech that began before the window, and replaying a whole ring would run a finished command twice. A process of the same user could also take the pipe's name between restarts and receive the speech process's token and commands. The crate docs of `eileen-contracts` and `eileen-speech` keep the frame header under a decision record, and this is that record.
- Consequences: WP4's first part writes the codec into the pinned `eileen_contracts::speech` module, and the doc comments of `FrameHeader::flags`, `AudioCmd::Duck` and `AudioCmd::SetCapture`, with their schema snapshots, as an amendment to WP0's crate; WP4 acceptance 15 tests the component over an in-memory transport. WP2 builds the transport in `wp2/speech-transport`, which WP2 acceptance 15 tests. WP1's minimal core gains the speech process's life, replies on the HUD while speech is down and the rule for turns heard late, and simulator invariant 7 and WP1 acceptance 5 cover the approval case. No top-level `Input`, `Effect` or `BusEvent` variant changes.
- Source: BUILD.md sections 2.1, 2.5, 2.8, 3.3.3, 3.3.7, 3.3.15, 4.7, 6.3, 6.4 and 6.6, and its revision log entry of 2026-10-31 from `amend/wp4-slice-plan`; [LINUX.md](LINUX.md) section 5 (sockets under `$XDG_RUNTIME_DIR/eileen/` and `SO_PEERCRED`); the crate docs of `eileen-contracts`, `eileen-speech`, `eileen-audio` and `eileen-runtime`.

## D82. The audio callbacks' allocation check runs in test binaries

- Date: 2026-10-31
- Status: accepted (WP4, from `amend/wp4-pins`, before its first code; the owner's standing rule applies)
- Decision: The rule that the audio callbacks never allocate or free (BUILD.md section 6.6, and the invariant in `eileen-audio`'s crate doc) is checked in test binaries, of any build profile, with `allocation-counter` 0.8.1, which only `eileen-audio` takes and only under `[dev-dependencies]`. A test runs a callback's code inside `allocation_counter::measure` and asserts that the `AllocationInfo` it returns is the default, all zeros: no allocation, reallocation or free on that thread while the closure ran. An `owner_pc::` device test, under `desktop.lock`, opens the real capture, loopback and render streams and runs each callback's body inside `measure` on the audio thread; the count is per thread, so the callback stores it in atomics that the test thread reads after the streams stop. Product builds carry no check, debug builds included, so the runtime check in debug builds that the observability report asked for (section 3.8) is not adopted.
- Why: A counting allocator is an `unsafe impl GlobalAlloc`, and `eileen-audio` forbids unsafe code (`#![forbid(unsafe_code)]`, `unsafe = "forbid"` in its manifest), so the 40 lines the observability report proposed writing cannot live there; they would need an `ffi` module in another crate and a new cross-crate item for one test. The report's reference design, `assert_no_alloc` 1.1.2, is BSD-1-Clause, which `deny.toml` does not allow, and an allowed crate does the same job, so no license exception is worth adding. `allocation-counter` 0.8.1 (MIT/Apache-2.0, no dependencies, no features) counts per thread in thread-locals that need no destructor; it overrides neither `realloc` nor `alloc_zeroed`, so both reach its counting `alloc`, and a free of memory allocated before the closure shows as a negative `count_current`, which the comparison with the default catches. Nothing gates it by feature or `cfg`, so the same test checks in debug and release builds. It declares its `#[global_allocator]` inside the crate, and rustc links a crate passed with `--extern` only when code names it, so as a dev-dependency it reaches only the test binaries that call it, never a shipped binary. Its costs: every allocation in those binaries passes a thread-local check, and its last release is from 2023-09-21. A check in product debug builds would put the counting allocator in `eileen.exe` behind a feature, since Cargo cannot choose a dependency by `debug_assertions`, and a violation in a debug run would have no test to fail; the device test checks the same callbacks with a verdict.
- Consequences: BUILD.md section 4.1 and the root `Cargo.toml` pin `allocation-counter` 0.8.1, and `deny.toml`'s license policy does not change. Two checks keep the crate out of shipped binaries: a `bans` entry in `deny.toml` allows it only as a dependency of `eileen-audio`, and check 15 (BUILD.md section 4b.3) fails a member that declares it outside `[dev-dependencies]`, the half cargo-deny cannot see; until WP0's phase B builds check 15, the `bans` entry holds it to `eileen-audio`, whose manifest WP4 owns. Until `eileen-audio` takes the crate, cargo-deny reports the entry's wrapper as not encountered (`unused-wrapper`), a warning that does not fail the check. Section 6.6 and `eileen-audio`'s crate doc say the check runs in test builds. If the check moves to an own allocator or another crate, the pin and the `bans` entry go with it.
- Source: `src/lib.rs`, `src/allocator.rs` and `Cargo.toml` of `allocation-counter` 0.8.1 as published, and the crates.io API entries of `allocation-counter` and `assert_no_alloc` (read 2026-10-31); the rustc book's command-line arguments, on `--extern` (a crate named there is linked only when code uses it), and the Cargo book, platform-specific dependencies, on `cfg(debug_assertions)` (read 2026-10-31); cargo-deny's configuration docs on `bans` `wrappers` and `graph` `exclude-dev` (read 2026-10-31); [observability report section 3.8](research/2026-10-observability.md#38-the-audio-thread); BUILD.md sections 3.1, 4.1, 4b.3 and 6.6 and its revision log entry of 2026-10-31 from `amend/wp4-pins`.

## D83. The core's side of the speech process's life lands after WP1's minimal core

- Date: 2026-11-01
- Status: accepted (WP1, from `amend/wp1-minimal-core`, before its first pull request merges; the owner's standing rule applies)
- Amends: D81 (its consequence that WP1's minimal core gains the speech process's life, replies on the HUD while speech is down and the rule for turns heard late)
- Decision: The core still decides the speech process's life through the `Sidecar` effects and inputs, as D81 says, but WP1 builds that part in its first follow-up, `wp1/speech-life`, not in its minimal core. `wp1/speech-life` also carries replies on the HUD while speech is down or the microphone is muted, and it merges before WP2's `wp2/speech-transport`. The rule that a turn heard late is addressed only by the name, with its replay test, follows in `wp1/speech-late`, once WP4's first part adds `SpeechStarted.replayed` to the contracts. A missed heartbeat is 5 s with no `Heartbeat`, counted from the `Ready` that followed the latest `Start` or `Restart`; the count is suspended from a reload the core ordered until the first `Heartbeat` after it, which must come within the same 120 s as a start. Restarts back off from 1 s, doubling to 60 s, and the backoff goes back to 1 s once the process has stayed up for a minute after its `Ready`.
- Why: The minimal core is the pull request WP2 starts from, and with the speech process's life inside it, it was too large to review in one piece. Part of that life also needs a contract field that does not exist yet. The only pull request that needs the core's side, `wp2/speech-transport`, already waits for the WP4 audio part that defines `SpeechTransport`, so splitting it out does not hold WP2 back if `wp1/speech-life` merges first.
- Consequences: BUILD.md sections 6.3 and 6.4 name the two follow-ups and their order, and the WP1 living file follows. WP1 acceptance 5 and simulator invariant 7 still cover the approval case once `wp1/speech-late` merges. No `Input`, `Effect` or `BusEvent` variant changes.
- Source: BUILD.md sections 6.3, 6.4 and 6.6, and its revision log entry of 2026-11-01 from `amend/wp1-minimal-core`; D81.

## D84. The core may use tracing and serde_json

- Date: 2026-11-01
- Status: accepted (WP1, from `amend/wp1-minimal-core`, before its first pull request merges; the owner's standing rule applies)
- Decision: `eileen-core` has no build dependencies, and in its normal dependencies it depends, of Eileen's crates, only on `eileen-contracts`, `eileen-stdx` and `eileen-trace`, and of third-party crates only on `tracing` and `serde_json`. Dev-dependencies are not limited. Any other normal dependency, and any build dependency, needs an amendment.
- Why: Check 24 as first written allowed only the three Eileen crates, which also ruled out every third-party crate. The core emits its spans through `tracing`, whose subscriber, with its clock and its sinks, `eileen-trace` installs in the runtime, and it reads tool arguments, which the contracts already carry as `serde_json::Value`, through `serde_json`. Neither crate does IO, reads the clock or links a native library itself, so the core stays sans-IO (D31). A build script would run arbitrary code at compile time and could generate the core's source, so the core has none. Its tests need `proptest-state-machine` (WP1 acceptance 3) and `insta` (acceptance 16), which never reach a shipped binary.
- Consequences: BUILD.md check 24 (section 4b.3) and WP1 acceptance 11, ARCHITECTURE.md's invariant for `eileen-core`, the playbook's line on check 24 and the WP1 living file say the same. Both crates are already workspace dependencies, so the lockfile does not change.
- Source: BUILD.md sections 4b.3 and 6.3, and its revision log entry of 2026-11-01 from `amend/wp1-minimal-core`; D31; `crates/eileen-contracts/src/core_io.rs`.

## D85. A fourth build-time zip advisory is ignored until the sherpa-onnx pin can move

- Date: 2026-11-07
- Status: accepted (from `amend/zip-advisory-0429`; the owner's standing rule applies); amended by D89 and D98 (its ignore ends when `sherpa-onnx` leaves the lock)
- Amends: D78 and D80 (their "and nothing else": `deny.toml` also ignores the advisory below, against the same `zip` 2.6.1 on the same build-time path)
- Decision: `deny.toml` also ignores RUSTSEC-2026-0429, against `zip` 2.6.1, with its reason naming this record, and nothing else beyond D78's three and D80's four. `zip` 2.6.1 reaches the lock only as the build dependency of `sherpa-onnx-sys` 1.13.8 that D78 covers, and `deny.toml`'s existing `bans` entry allows `zip` only as a direct dependency of `sherpa-onnx-sys`, so the ignore cannot cover a `zip` that arrives any other way. The ignore comes out with D78's three, in the pull request that moves the pin to a `sherpa-onnx` release whose build script takes a patched `zip`; WP4 owns the pin.
- Why: The advisory is dated 2026-10-22 and had its id assigned in the RustSec database on 2026-11-02; from then `cargo deny --locked check` failed its advisories step, first seen on the pull requests of 2026-11-04. `ZipArchive::extract` sizes a symbolic link's target buffer from the uncompressed size the archive declares, so a hostile archive makes the allocation fail and the process abort; it lists `zip` 9.0.0 as the first patched release. No release section 4.1 admits reaches it: no 2.x release after 2.6.1 exists, so the security-patch rule has no release on the locked minor line to take, and `sherpa-onnx-sys` 1.13.8's `zip = "2"` keeps the lock from `zip` 9 (`cargo update -p zip --precise 9.0.0 --dry-run` fails on that requirement). Unlike D78's three, this advisory is in a function the build script calls: `build.rs` calls `ZipArchive::extract`, but only when the archive name ends in `.xcframework.zip`, which it chooses only for iOS targets. On Windows it unpacks the `.tar.bz2` that `cargo xtask fetch-native` has checked against its SHA256, with `tar` and `bzip2`, Linux never builds the crate (it sits under the Windows target table), and a build dependency links into no binary. So no Eileen build runs the vulnerable code, and if one did, the worst case would be a failed build, not a shipped flaw. `sherpa-onnx-sys` 2.0.0 (2026-10-23), which takes `zip = "9"`, cleared the cooling-off period on 2026-11-06, but moving to it is a major release of WP4's speech build, with a new native archive, hash and DLLs, not a lock update, so it is left to WP4.
- Consequences: `cargo deny --locked check` passes again on both targets, with D78's three ignores, D80's four and this one. Any other vulnerability advisory, against `zip` or any other crate, still fails the job. BUILD.md section 4b.3 names the eight ignores and the playbook's dependency-policy paragraph counts them; D78 and D80 (whose Status lines only note this amendment), WP0's record and WP0 acceptance 3 stay as written. The pull request that moves the `sherpa-onnx` pin removes this ignore with D78's three.
- Source: RUSTSEC-2026-0429 in the RustSec database and its assignment commit (read 2026-11-07); `build.rs` and `Cargo.toml` of `sherpa-onnx-sys` 1.13.8; the crates.io entries of `zip` and `sherpa-onnx-sys`, with the dependencies of `sherpa-onnx-sys` 2.0.0 and 2.0.1 (read 2026-11-07); D78 and D80; BUILD.md sections 4.1 and 4b.3 and its revision log entry of 2026-11-07 from `amend/zip-advisory-0429`.

## D86. Pipes and caller checks live in eileen-supervisor, path probes behind a platform trait

- Date: 2026-11-07
- Status: accepted (WP2, from `amend/wp2-ipc-home`, before its first pipe, endpoint or path pull request; the owner's standing rule applies)
- Decision: The Win32 calls that WP2's pipes, caller checks and path classification need go to two homes, because `eileen-runtime` forbids unsafe code, stays neutral and may not depend on a `-win` crate.
  - `eileen-supervisor` gains a public `ipc` module, which WP2 builds with its calls in the supervisor's `ffi` module. Its types exist on every OS, so the runtime, the speech process and the shim call them with no `cfg`: `PipeServer`, which makes a pipe as its first instance with remote clients rejected and a DACL that grants only the current user, fails closed when the name exists, keeps an instance listening and reports, for an incident, any next instance it cannot make; `PipeConn`, with both ends' process ids; `Peer`, which opens the other end once and refuses a process created after the connection was accepted; `PeerFacts`, the image, the job keys the process is in and whether it is in any Eileen job; a `Jobs` registry the runtime owns and hands to every component that spawns; the process that owns a loopback TCP connection; and writing a file with a user-only DACL, with a read-back for tests. The module decides nothing: the runtime accepts or refuses each role and endpoint with a pure function over `PeerFacts`, table-tested on both OSes.
  - Every client of a core pipe checks the server before it sends anything, because any process of the user can add an instance to a pipe whose DACL lets the core add its own (`FILE_CREATE_PIPE_INSTANCE` cannot be withheld from the user): the speech process and `eileen-shim` in every role send their first line only to the core's process id and `eileen.exe` from their own install folder. The harness puts the core's process id in each Claude session's environment, and `run\session.json` carries it for the session role, so `eileen-shim` may use the supervisor.
  - The token files are `run\bus.json` and `run\session.json`, written through the module; a Claude session's tokens live only in its environment, the MCP config and settings file naming them. Every token is 32 bytes from the OS's generator, written as 64 lowercase hex digits, from `getrandom` 0.4.3.
  - Because process-wrap 10.0.1 keeps its Job Object's handle private, `spawn` makes each child's Job Object itself on Windows, with the same kill-on-close limit: it starts the child suspended, assigns it, resumes its main thread, and waits for the whole job through the job's completion port. This changes WP0's `spawn`, `ChildSpec` and `Child`, which WP2 does in `wp2/supervisor-callers` with WP0 reviewing: `ChildSpec` gains `jobs`, `job_key`, `breakaway_ok` and `job_memory_limit_mb`, all off in `ChildSpec::new`, and `Child` gains `memory_limit_hit`. A job key is a Claude session's `ws_` id, which every session has, each brain instance and the librarian included, set by WP3's harness driver, or a sidecar's id, set by WP2's sidecar component. Each spawn's registry entry is its own, a key may hold more than one live job, and an entry leaves before the job's last handle closes. Only the sidecar component sets `breakaway_ok`, for the desktop and apps sidecars, and WP0 phase B's `user_launch` relies on it. The limits every child gets do not change.
  - `eileen-platform` gains a `PathProbe` trait with a fake, `FakePathProbe`, which `eileen-shell-win` implements and `eileen-runtime` may use: the full and final paths, hard-link names, short names, this machine's shares, shortcut targets read raw, never resolved, and file handlers, each file read under the caller's `Deadline`. The classifier reads nothing itself and works on fully qualified paths only. A probe opens only drive and volume paths (`X:\`, `\\?\X:\`, `\??\X:\`, `\\.\X:\`, `\\?\Volume{GUID}\`), so any other path under `\\.\`, `\\?\` or `\??\`, a pipe under any of them included, is `Unknown`; a UNC path goes to `share` first, which compares names only and never contacts the host; and `final_path` reads each link's target before it opens anything.
  - The composition root fills `CoreConfig.local_time` from `eileen-shell-win`'s zone reader. Linux stays on UTC with the start-up warning until WP10 reads `/etc/localtime`.
  - The root `windows` feature union gains `Win32_System_Time`, `Win32_NetworkManagement_NetManagement`, `Win32_System_SystemServices` and `Win32_System_Ioctl`.
  - The Linux forms of the pipes and caller checks ([LINUX.md](LINUX.md) section 5) are WP10's. Until WP10 builds them, every `ipc` call on Linux answers `Unsupported`, and a path that needs a probe is `Unknown`.
- Why: Sections 2.12, 3.3.7 and 6.4 asked the runtime for calls it cannot make: a user-only pipe made as its first instance with remote clients rejected, `GetNamedPipeClientProcessId` and `GetNamedPipeServerProcessId`, `IsProcessInJob` against the supervisor's own job handles, `QueryFullProcessImageNameW`, `GetExtendedTcpTable`, user-only ACLs on the token files, and for the path classes `FindFirstFileNameW`, the link count, `GetShortPathNameW`, `NetShareEnum`, `IShellLinkW` and `AssocQueryStringW`. That gap blocked every WP2 pipe and endpoint pull request. Review of the first draft found that the first-instance flag only protects the name until the core starts, that a check opening the process once per call could not keep a reused process id out, that a worker's restart could delete its own registry entry, that nothing named who sets a Claude session's job key, and that the probes could open a remote share or a pipe from a worker's path argument. The alternatives, and why each lost:
  - An `ffi` module in `eileen-runtime`. It would end the runtime's `forbid` and bring `windows` into a neutral crate.
  - A new `-win` crate, or `eileen-shell-win`, behind a trait for the pipes and checks. The runtime may not depend on a `-win` crate, so the trait would have to wrap tokio's pipe types and their connections; the speech process and the shim, which check the server, do not link `eileen-shell-win`; and a Job Object's handle exists only where `spawn` made it, in the supervisor, which the runtime, the harness and the speech process already depend on.
  - The caller decisions inside `ipc`. They could then be tested only on Windows with real processes in real jobs; facts plus a pure decision keep the role rules testable on Linux, as the path classifier is over its fake.
  - A process-wide registry behind a free function. Tests in one process would share it; an explicit `Jobs` value keeps them apart.
  - Relying on the first-instance flag alone, or on a fixed set of instances made at start. The flag stops nothing once the core runs, and a fixed set still lets a same-user process add instances up to the limit; checking the server at the client is what keeps a token from a squatter.
  - The path probes in the supervisor as well. They read the user's files under deadlines, and they are what the classifier's table tests must fake on Linux, which is what a platform trait with a fake is for (section 3.4); `eileen-shell-win` already implements the core process's other traits. The full and final paths join the trait although `std::path::absolute` and `std::fs::canonicalize` make the same calls on Windows, because the classifier could not be faked if it called them itself.
  - Keeping process-wrap's Job Object. `JobObjectChild` exposes no handle, so neither `IsProcessInJob`, nor section 2.1's breakaway limit for the desktop and apps sidecars, nor WP3's job memory limit can reach it.
  - `getrandom` 0.3.4, which is also locked. It reaches the lock only as a build dependency of `zip` 2.6.1 on Windows, which leaves with the move of the `sherpa-onnx` pin (D85), so pinning it would add a second copy to every binary. 0.4.3 is the newest release, past the cooling-off period, and already in every binary through `ulid`'s `rand`. Minting tokens from the IDs port (`Ulid::generate`) would tie secrets to the port that replay makes deterministic.
  - `Win32_Security_Authorization` for the DACLs (SDDL strings, `SetSecurityInfo`). `Win32_Security`'s own calls build and read a user-only DACL, so the union stays smaller.
  - The four features are the only ones missing: `Win32_System_Time` holds `GetDynamicTimeZoneInformation` and `GetTimeZoneInformationForYear`; `NetShareEnum`, in `Win32_Storage_FileSystem`, returns a buffer that must be freed with `NetApiBufferFree`, in `Win32_NetworkManagement_NetManagement`; the Job Object messages (`JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO`, `JOB_OBJECT_MSG_JOB_MEMORY_LIMIT`) and the reparse tags are in `Win32_System_SystemServices`; and `FSCTL_GET_REPARSE_POINT` is in `Win32_System_Ioctl`. Every other call named here is in a module the union already has.
- Consequences: BUILD.md sections 2.1, 2.12, 3.1, 3.3.3, 3.3.7, 3.3.9, 3.4, 4.1, 6.2, 6.4, 6.5 and 7 say the same, and the root `Cargo.toml` gains the pin and the four features; `Cargo.lock` does not change. WP2's own pull requests for the supervisor's pipes, its caller checks with the changes to `spawn`, the path probe and the local time follow this record, and `wp2/speech-transport` waits for both `ipc` pull requests. Cross-package: WP3's harness driver (`ClaudeWorker`, `BrainBackend`) sets each session's job key, its memory limit once `wp2/supervisor-callers` has merged, and the core's process id in its environment, with WP2 reviewing (BUILD.md section 6.5); a session spawned with no key fails every caller check. WP0 reviews the changes to `spawn`, `ChildSpec` and `Child`, and its phase B `user_launch` sets breakaway only through `breakaway_ok`. The supervisor's crate doc and `child.rs`'s module doc change with `spawn`, and `eileen-platform`'s crate doc lists `PathProbe`, each in the pull request that builds it. `FakePathProbe` keeps simulated time the way #77 gives the other fakes once #77 merges; until then it builds on `main`'s `Deadline`. LINUX.md section 5 is WP10's to point at the `ipc` module. Same-user code starting a process outside its job through the shell, WMI or the Task Scheduler, and a link swapped during `final_path`, are open risks in section 7. No contract type, `Input`, `Effect` or `BusEvent` variant changes.
- Source: `src/tokio/job_object.rs` and `src/windows.rs` of process-wrap 10.0.1; `Cargo.toml`, `src/lib.rs` and `src/backends/windows.rs` of getrandom 0.3.4 and 0.4.3, `src/generator.rs` and `Cargo.toml` of ulid 3.0.0 and `Cargo.toml` of rand 0.10.3; the module of each named call and constant in windows 0.62.2's sources and its `Cargo.toml` features, `FILE_CREATE_PIPE_INSTANCE` (4, the bit of `FILE_APPEND_DATA` that `FILE_GENERIC_WRITE` holds) among them; the crates.io versions of getrandom (read 2026-11-07); Microsoft's NetShareEnum reference (no group membership for level 0 or 1, and the buffer freed with NetApiBufferFree; read 2026-11-07); `crates/eileen-harness/src/lib.rs` and `src/session/env.rs` on `main`, where the MCP config names `${EILEEN_SHIM_TOKEN}` and the tokens travel in the environment; `cargo metadata --locked` on this branch; BUILD.md sections 2.1, 2.12, 3.1, 3.3.3, 3.3.7, 3.3.9, 3.4, 4.1, 6.2, 6.4, 6.5 and 7 and its revision log entry of 2026-11-07 from `amend/wp2-ipc-home`; LINUX.md section 5; D81 and D85.

## D87. Evaluation is one framework, built by WP9 from W2

- Date: 2026-11-07
- Status: accepted (the owner's direction of 2026-11-07, from `amend/evaluation-framework`; the method was brought up to date on 2026-12-23)
- Decision: Eileen's evaluation is one framework, BUILD.md section 4.9. Its runner lives in `eileen-e2e` (development only, WP9's crate) behind `cargo xtask eval`; suites are data in `evals/`; cases are scenarios (section 3.3.14) with optional graded parts (a rubric, a simulated user, perturbations, an attack); results are `EvalResult` lines in a contracts module `eval` that WP9 pins, written to the `devhub` branch beside the benchmark lines. It runs in four tiers by cost: recorded (no tokens, every pull request), live smoke and live matrix (on the owner's computers, when he starts them and before releases) and the fleet. WP9 builds it in three phases: phase A in W2 (the runner, statistics, reports, the recorded tier, the guards of live runs), phase B once slice S1 has passed (the live tiers and the first live suites), phase C in W6 with the rest of WP9 (the full matrix as packages land, external benchmarks, the release gate). Comparisons take the case, not the run, as their unit. A learned skill is judged against doing the same job without it, and one that does not beat that is archived.
- Why: The owner asked for an opt-in, token-spending pipeline that cross-evaluates routes, modes, skills and models with the best of every known evaluation method (OWNER-DIRECTION.md, 2026-11-07). The plan had benchmarks and a fleet but no matrix, no graded quality, no repeats and no live tier ([2026-11-evaluation.md](research/2026-11-evaluation.md) section 2). No external framework fits: the agent-evaluation harnesses proxy model calls with API keys, which principle 4 rules out, and each benchmark covers one capability. Building it on the scenario format reuses the corpus, the fleet and the results branch, and starting in W2 means the owner can evaluate from the first live slice instead of waiting for W6. A phase of WP9 rather than a new package keeps the package count and puts it beside the benchmarks it generalises.
  Declined on 2026-12-23: McNemar's test over all runs, because repeats of one case are not independent; and Pi's rule that one lost pair withholds the whole comparison, because on a personal plan a usage limit would then void most runs. Up to one pair in ten may be lost, and the report says how many were.
- Consequences: BUILD.md sections 0 and 6.1 (WP9 phases in W2, W3 and W6), the roadmap spine, 4.6 (two lanes), 4.7 (benchmarks become suites), 4.9 (new), 4b.5 (`eval` dispatches to `eileen-e2e`) and 6.11 (WP9 owns `evals/` and `docs/EVAL.md`, with new acceptance lines); ROADMAP M6. Benchmarks B1 to B10 keep their definitions and become suites the runner reports on. No contract changes in this amendment: WP9 pins the `eval` module in its first pull request, as it pins `fleet`.
- Source: OWNER-DIRECTION.md 2026-11-07; [2026-11-evaluation.md](research/2026-11-evaluation.md); BUILD.md sections 4.7, 4.8 and 6.11 before this amendment. Read on 2026-12-23: Pi's [`packages/evals`](https://github.com/badlogic/pi-mono/tree/cd51c3b9780b3e400516f9a58305b7760997929d/packages/evals) (`plan.ts`, `report.ts`: paired arms, blocked pairs, missing telemetry kept missing), Harbor's [`error_policy.py`](https://github.com/laude-institute/harbor/blob/40e942491c849dadf9316b6e8ea66e7735ab33ad/src/harbor/models/trial/error_policy.py) (which errors leave a valid score), tau2-bench's [`agent_metrics.py`](https://github.com/sierra-research/tau2-bench/blob/9daa383b5fe51615248e320759c86a9e100ba5fa/src/tau2/metrics/agent_metrics.py) (the pass^k estimator) and Inspect's [`std.py`](https://github.com/UKGovernmentBEIS/inspect_ai/blob/1d5d48b383e8afe0fbf58cfcf0ef432c52054c11/src/inspect_ai/scorer/_metrics/std.py) (errors clustered by group).

## D88. Live evaluations run on the owner's computers, and CI holds no vendor credential

- Date: 2026-12-24
- Status: accepted (the owner, 2026-12-24, spelling tidied: "for now let's run the tests locally with usage credits, and that should be the method now", and later that day on what pays: "let's not do it on usage credits but do it on, like, sub credits", from `amend/evaluation-framework`)
- Decision: Every evaluation run that calls a model runs on one of the owner's own computers, with the claude CLI he is signed in to, and only after he says yes to what it could spend. No GitHub workflow calls a model or holds a vendor credential, so BUILD.md section 4.7's rule stands without an exception. CI keeps the recorded tier, which needs no model.
- Why: The owner chose it. It is also the safer half of the choice: Eileen under test runs commands beside whatever credential is there, a public repository invites pull requests from anyone, and no guard made a leak from a hosted runner impossible. On his own computer nothing has to be stored. Live runs use the subscription's included limits and never usage credits; section 4.9 says how, and that only turning credits off makes it certain. The cost is that a run stops when the limits he works with run low, that a live run needs his computer awake, and that it does not happen by itself for a pull request or every week.
  Declined for now: the first draft of this record (2026-11-07, "yes that's fine to go in that new direction"), a workflow `eval.yml` holding a `claude setup-token` token in a GitHub environment he approves per run. It never merged. Bringing it back takes a new decision; its guards are in this pull request's history.
- Consequences: BUILD.md sections 4.6, 4.7 and 4.9 and WP9's phases in 6.11 say so. There is no `eval.yml`, no `eval-live` environment and no `--eval-live` flag. Principle 4 is unchanged: Eileen never runs a login and never reads, copies or proxies a credential file.
- Source: OWNER-DIRECTION.md 2026-12-24; the vendor's pages on [usage credits](https://support.claude.com/en/articles/12429409-manage-usage-credits-for-paid-claude-plans) and on [`claude -p` with a plan](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan), read 2026-12-24; [2026-11-evaluation.md](research/2026-11-evaluation.md) section 4 and its updates.

## D89. Two more build-time zip advisories and one against url are ignored

- Date: 2026-11-23
- Status: accepted (from `amend/advisories-nov`; the owner's standing rule applies); amended by D98 (its ignores end when `sherpa-onnx` leaves the lock)
- Amends: D78, D80 and D85 (their "and nothing else": `deny.toml` also ignores the three advisories below, against crates on the same build-time path, and bans `url` below 2.5.9 and `ureq` anywhere else)
- Decision: `deny.toml` also ignores RUSTSEC-2026-0545 and RUSTSEC-2026-0548, against `zip` 2.6.1, and RUSTSEC-2026-0592, against `url` 2.5.8, each entry with its reason naming this record, and nothing else beyond D78's three, D80's four and D85's one. `zip` 2.6.1 reaches the lock only as the build dependency of `sherpa-onnx-sys` 1.13.8 that D78 covers, and the existing `bans` entry allows `zip` only as a direct dependency of `sherpa-onnx-sys`. `url` 2.5.8 reaches the lock only through `ureq` 2.12.1, the download client of the same build script, and new `bans` entries allow `url` below 2.5.9 only as a direct dependency of `ureq` and `ureq` only as a direct dependency of `sherpa-onnx-sys`, so the ignore cannot cover a `url` that arrives any other way, nor one that a crate reaches through a `ureq` of its own (`ureq` hands out `url::Url` values, for example from `Error::url`); the ban stops at 2.5.9, the release RUSTSEC-2026-0592 lists as patched, so any crate may take a patched `url`. The two `zip` ignores come out with D78's three and D85's one, in the pull request that moves the pin to a `sherpa-onnx` release whose build script takes `zip` 9.0.5 or later; WP4 owns the pin. The `url` ignore and its two bans come out in the pull request whose lock holds `url` 2.5.9 or later. That is a lock update with no pin change, since `ureq` 2.12.1 asks for `url = "2.5.0"`. It also moves `form_urlencoded` from 1.2.2 to 1.2.3, which `url` 2.5.9 requires; both were published on 2026-11-20 and leave the cooling-off period on 2026-12-04.
- Why: RUSTSEC-2026-0545 (dated 2026-10-22) and RUSTSEC-2026-0548 (dated 2026-10-17) had their ids assigned in the RustSec database on 2026-11-17, and RUSTSEC-2026-0592 (dated 2026-11-20) on 2026-11-22; `cargo deny --locked check` has failed its advisories step since, first seen on 2026-11-18 and on every pull request from 2026-11-23. None of the three reaches code an Eileen build runs.
  - RUSTSEC-2026-0545: for an AES entry, `zip` checked the authentication code only after it had read exactly the entry's declared size, so an entry cut short, or one with no data, was returned unchecked. The advisory limits it to reading AES-encrypted entries with a password (its example is `ZipArchive::by_name_decrypt`) under the `aes-crypto` feature, and lists 9.0.0 as patched. `sherpa-onnx-sys` takes `zip` with its default features, `aes-crypto` among them, so the code is compiled, but the build script never gives a password. Its only use of `zip` is `ZipArchive::new` and `ZipArchive::extract`; `extract` opens each entry with `by_index`, which passes no password, and `zip` refuses an encrypted entry opened without one before it decrypts anything.
  - RUSTSEC-2026-0548: `ZipStreamReader::visit`, `ZipStreamReader::extract` and `read_zipfile_from_stream` take each entry's name from its local header and never compare it with the central directory, so an archive can show one set of names to code that lists it with `ZipArchive` and write others when extracted as a stream. It lists 9.0.5 as patched, and the patch is a check the caller must turn on. The build script names none of the three, and `ZipArchive::extract`, which it does call, takes its names from the central directory; it also never inspects an archive one way and extracts it another.
  - Around both stands D78's and D85's ground. The build script reaches `zip` only when the archive name ends in `.xcframework.zip`, which it chooses only for iOS targets. On Windows it unpacks, with `tar` and `bzip2`, the `.tar.bz2` that `cargo xtask fetch-native` has checked against its SHA256, Linux never builds the crate (it sits under the Windows target table), and a build dependency links into no binary. No release section 4.1 admits is patched: no 2.x release after 2.6.1 exists, and `sherpa-onnx-sys` 1.13.8's `zip = "2"` keeps the lock from `zip` 9. `sherpa-onnx-sys` 2.0.0 (2026-10-23) and 2.0.1 (2026-10-27), which take `zip = "9"`, are past the cooling-off period, but moving to them is a major release of WP4's speech build, with a new native archive, hash and DLLs, so it stays WP4's.
  - RUSTSEC-2026-0592: `Url::origin` handled a `blob:` URL by parsing its path as a URL and calling itself, with no limit on the nesting, so one long URL overflows the stack and aborts the process; `url::quirks::origin` calls it too. `url` 2.5.9 (2026-11-20) is patched. The only crate in the lock that depends on `url` is `ureq` 2.12.1, a build dependency of `sherpa-onnx-sys`, and no source file of `ureq` 2.12.1 calls either function. The build script asks `ureq` for one URL, which it builds from its own constants and the crate's version, and only when `SHERPA_ONNX_ARCHIVE_DIR` is not set; once `cargo xtask fetch-native` has verified the archive, `cargo xtask` passes it to every cargo invocation it makes on Windows, and CI's Windows jobs take it from `fetch-native --print-env`, so after `fetch-native` an Eileen build downloads nothing through `ureq`, and before it the one download is of that constant URL. Unlike `zip`, a patched release is within reach of the lock, but not yet of section 4.1. `url` 2.5.9 requires `form_urlencoded` 1.2.3, published the same day by the same maintainers, which no advisory lists as patched: the security-patch rule admits `url` 2.5.9 inside the cooling-off period and not the second release it needs. `url` is also not a pin. No manifest names it, so no pin change moves the lock, and `cargo xtask lock` puts the old lockfile back when a third-party version changes; the update is a `cargo update -p url --precise 2.5.9` of its own. The choice was between widening the security-patch rule to the new requirements of a patched release and ignoring, until 2026-12-04, an advisory no build can reach; the ignore changes no rule. Leaving the advisory to fail would have kept every pull request red.
- Consequences: `cargo deny --locked check` passes again on both targets, with D78's three ignores, D80's four, D85's one and these three. Any other vulnerability advisory, against these crates or any other, still fails the job, and so does a `url` below 2.5.9 that arrives other than through `ureq`, or a `ureq` that arrives other than through `sherpa-onnx-sys`. BUILD.md section 4b.3 names the eleven ignores and the playbook's dependency-policy paragraph counts them; D78, D80 and D85 (whose Status lines only note this amendment), WP0's record and WP0 acceptance 3 stay as written. The same amendment takes `rustix` 1.1.6 for RUSTSEC-2026-0486, a pin change that needs no record (BUILD.md section 4.1 and its revision log). A lock update to `url` 2.5.9 and `form_urlencoded` 1.2.3 (`cargo update -p url --precise 2.5.9`), from 2026-12-04 or sooner if the owner admits both, removes the `url` ignore and its two bans, and the pull request that moves the `sherpa-onnx` pin removes the two `zip` ignores with D78's three and D85's one.
- Source: RUSTSEC-2026-0545, RUSTSEC-2026-0548 and RUSTSEC-2026-0592 in the RustSec database and their assignment commits (read 2026-11-23); `build.rs` and `Cargo.toml` of `sherpa-onnx-sys` 1.13.8; `src/read.rs`, `src/read/stream.rs` and `Cargo.toml` of `zip` 2.6.1; `src` and `Cargo.toml` of `ureq` 2.12.1 and `src/origin.rs` of `url` 2.5.8; the crates.io entries of `zip`, `url` and `sherpa-onnx-sys`, with the dependencies of `sherpa-onnx-sys` 2.0.1 and 2.0.3 and of `url` 2.5.8 and 2.5.9, and the versions of `form_urlencoded` (read 2026-11-23); `Cargo.lock` on this branch; `xtask/src/machine.rs` (`native_env`), which sets `SHERPA_ONNX_ARCHIVE_DIR`, and `.github/workflows/ci.yml`; D78, D80 and D85; BUILD.md sections 4.1 and 4b.3 and its revision log entry of 2026-11-23 from `amend/advisories-nov`.

## D90. macOS is a v0.1 platform

- Date: 2026-12-12
- Status: accepted (owner direction of 2026-12-12, from `amend/mesh-first`; the owner's standing rule applies to the details); amended by D98
- Supersedes: ROADMAP.md's non-goal "macOS in v0.1 or v0.2"
- Amends: D38 (its port list, which named Linux only)
- Decision: macOS on Apple Silicon is a v0.1 platform beside Windows 11. It is built the way D38 set out for Linux: new `-mac` crates behind `eileen-platform`'s traits (`eileen-shell-mac`, `eileen-audio-mac`, `eileen-desktop-mac`, `eileen-apps-mac` and `eileen-hud-mac`), each `#![cfg(target_os = "macos")]`, with native libraries declared only under macOS target tables. WP13 builds them (BUILD.md section 6.14), starting with a plan, `docs/MACOS.md`, as WP10 started from LINUX.md; the plan sets the oldest macOS release supported. Slice S1 passes on macOS as well as on Windows before v0.1 ships.
- Why: The owner asked for it, and the owner's main computer is now a Mac. The trait split of D38 makes the port a set of new crates rather than a redesign, and Mesh (D91), the first package from this date, already runs on macOS.
- Consequences:
  - AGENTS.md rule 11 and section 4.1's target tables gain macOS when WP13's first native dependency arrives, by amendment.
  - CI gains a macOS arm64 lane for the neutral crates (WP0's files, by amendment from WP13).
  - `eileen-supervisor` gains a macOS process model (process groups, no Job Objects), by amendment to WP0's files from WP13. The build guard's memory admission is checked on macOS.
  - Section 1's latency and idle targets are measured on the owner's Mac as well as on a Windows PC.
  - The Windows targets and the order of the Windows work do not change, apart from D91's order.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md), 2026-12-12; D38; [LINUX.md](LINUX.md) as the model for a port plan.

## D91. Mesh: OpenHarness inside Eileen, without its company's services, built first

- Date: 2026-12-12
- Status: accepted (owner direction of 2026-12-12, from `amend/mesh-first`; the owner's standing rule applies to the details); amended by D96
- Decision:
  - **Name.** The part of Eileen that runs agents on the owner's other computers is Mesh: the folder `mesh/` and the crate `eileen-mesh`. `eileen-harness` already names the vendor CLI drivers, and rule 2 bars a vendor's product name inside an Eileen name.
  - **Source and updates.** Mesh's code is OpenHarness (MIT, copyright 2026 Autonomous, Inc.) at a pinned upstream commit. A fork, `Sixteen1-6/openharness`, tracks upstream `main` unchanged. Eileen's changes are a short, named series of commits on the fork's `eileen` branch, and `mesh/` holds that branch, brought in with `git subtree`. An upstream release reaches `mesh/` only through a pull request that names the upstream commit and that the owner approves; nothing updates itself.
  - **Kept.** The daemon and CLI (`cli/`, TypeScript on Node 24, with its end-to-end encryption in `cli/src/lib/e2ee/`), `tui/`, `pty/`, `term/`, `serial/`, `installer/`, `daemons/`, `companions/`, `plugins/`, `provider/`, the desktop and phone apps (`desktop/` and `mobile/`, Flutter), the `store/` packages under permissive licenses, and the desk device's firmware (`devices/`, `device-app/`, `os/`), which stays out of every build.
  - **Left out.** `backend/` (the company's server, replaced by D92's relay), `website/`, and the `store/` packages and images under licenses Eileen does not ship: film-viewer, openmontage, strudel's and comfy-mcp's upstream code (AGPL-3.0), blender, circuitjs and yosys's iverilog (GPL), the Store cover images under GPL, LGPL or CC-BY, and simskill's SUMO (EPL-2.0).
  - **Removed from what is kept.** Sign-in through the company's accounts; every connection to the company's hosts and download server; product usage reports and their settings; self-update from the company's manifest; voice sent to the company's server and Deepgram; the routing model; the online Store, Hub and shared links; billing and subscription checks; the company's names and logos. Where upstream already has a setting (`BACKEND_WS_URL`, `HARNESS_BILLING_ENABLED`, `ADAPTER_UPDATE_DISABLE`), the setting is used instead of an edit, whole folders are deleted rather than edited, and Eileen's own logic lives in new files, so that replaying the series on a new upstream release stays mechanical. `mesh/EILEEN.md` lists every removed path and every edited upstream file with its reason.
  - **How Eileen drives it.** The daemon runs as a child of `eileen_supervisor`, on a Node 24 runtime that Eileen ships. `eileen-mesh` is the only crate that knows the daemon's local socket protocol, as `eileen-harness` is the only one that knows vendor CLI flags. It maps the daemon's events to `eileen-contracts` types, and its parser of the daemon's lines is untrusted input with a fuzz target. The brain and workers reach Mesh through Eileen's MCP tools: list machines, start an agent on a machine with a named route, send it input, answer its question, read its status and recap, and stop it. Section 2.5's permission tiers and approval rules apply to these tools unchanged.
  - **Before the runtime exists.** `eileen mesh` subcommands and an MCP server mode, `eileen mesh mcp`, let a Claude Code session on the owner's Mac use the same tools before WP2's live wiring merges.
  - **Order.** WP12 (BUILD.md section 6.13) is the first package started from 2026-12-12, ahead of every package not yet started. Packages with pull requests in review continue, and the owner's review time goes to WP12 first.
- Why: The owner asked for OpenHarness's code in full, without the company's services, and for it to come first. MIT allows copying, changing and shipping it inside Eileen with its notice kept. Node 24 is already a runtime dependency (D7), and OpenHarness ships its own Node runtime, as it does on the owner's Mac today. Upstream merges many pull requests a day (its #5289 merged on 2026-12-12), so the design keeps Eileen's changes small and separable. Alternatives considered:
  - Porting the daemon to Rust. About 4,000 TypeScript source files would take months, and every upstream fix after that would need porting by hand. The Rust parts (`tui/`, `pty/`, `term/`) may join the workspace later, each by amendment.
  - Using the company's hosted service. It needs an account with the company, sends usage reports and can bill per machine, which the owner declined.
  - A git submodule pointing at the fork. A subtree keeps one clone, one CI checkout and the code reviewable in Eileen's own pull requests.
- Consequences:
  - `NOTICE` gains OpenHarness's copyright and license, and `mesh/LICENSE` stays as upstream wrote it.
  - CI gains a Node lane for `mesh/` (OpenHarness's own tests for what is kept, the host check and a license check of its npm dependency tree against `deny.toml`'s allow list), with path filters so the Rust lanes skip `mesh/`; the workflow joins WP0's files by amendment.
  - A repository check fails a pull request that leaves a host of the company under `mesh/`.
  - AGENTS.md rule 10 gains `eileen-mesh` beside `eileen-harness`, proposed as a guidance change in WP12's first pull request.
  - ROADMAP.md gains milestone M0b, and README.md and ARCHITECTURE.md describe Mesh from WP12's import onward.
- Source: OpenHarness's README.md, LICENSE, THIRD_PARTY_NOTICES.md and docs/architecture.md, and the license files under `store/` and `desktop/assets/store/covers/`, at upstream commit e03f8ba3 (2026-12-12); `backend/src/config/env.ts`, `cli/src/config/env.ts` and `cli/src/lib/selfUpdate.ts` there; D7; [OWNER-DIRECTION.md](OWNER-DIRECTION.md), 2026-12-12.

## D92. Eileen's own relay links the owner's machines

- Date: 2026-12-12
- Status: accepted (owner direction of 2026-12-12, from `amend/mesh-first`; the owner's standing rule applies to the details); amended by D96
- Decision: Mesh keeps OpenHarness's end-to-end encryption as upstream wrote it: pinned Ed25519 identities, a six-character pairing code over a CPace-style PAKE, X25519 session keys and ChaCha20-Poly1305 on every frame. It replaces the company's server with an Eileen relay built from the signaling and forwarding parts of upstream's `backend/`, with no accounts, no database, no billing, no voice and no usage counts. A machine joins with the pairing code and its pinned key, and the relay keeps only the list of paired machines. It passes WebRTC offers, and it forwards ciphertext when no direct path forms. It runs on the owner's Mac by default, and another host is one setting. On the home network machines find each other and connect directly. Reaching home from outside goes through a VPN, a port the owner opens or a relay on a host the owner rents; that is configuration, not code. No third party's TURN service is used by default.
- Why: The owner asked for the company's server to go. The encryption does not depend on trusting the server, so removing it loses nothing there. Accounts existed for the company's product (finding one account's machines, billing, sharing); with a single owner, pairing by code replaces them.
- Consequences:
  - The cryptography is not reimplemented. Its design has been read but its code has not been audited, which section 7 lists as a risk.
  - `eileen-mesh`'s tests pair two daemons through the relay on one machine in CI.
  - WP12's acceptance measures pairing and connecting on the owner's Mac and one other computer, directly and through the relay.
- Source: OpenHarness's docs/architecture.md ("Daemon, sessions, and transport" and "Providers, relay, web"), `backend/src/lib/adapterWs.ts` and `backend/src/lib/harnessSession.ts` at upstream commit e03f8ba3 (2026-12-12).

## D93. A yanked lock entry moves to a release past the cooling-off period, else to the oldest unyanked one after it

- Date: 2026-12-12
- Status: accepted (from `amend/advisories-dec`; the owner's standing rule applies)
- Amends: BUILD.md section 4.1's cooling-off rule (a second exception, beside the security-patch rule)
- Decision: When a version in `Cargo.lock` is yanked, the lock moves to the newest release that is past the 14-day cooling-off period and not yanked, as the `tokio` pin did on 2026-10-22, even when that is older than the yanked one. When no release past the cooling-off period is unyanked, because the maintainers yanked every earlier release for the bug a newer one fixes, the lock takes the oldest unyanked release after the yanked one, inside the cooling-off period. The pull request names the yank and the reason the maintainers give, and the revision log records it. Applied on 2026-12-12 to two entries:
  - `serde` 1.0.229 (2026-07-18) and the `serde_core` and `serde_derive` releases of the same number, which it pins exactly, are yanked. 1.0.230 (2026-12-08) is inside the cooling-off period, and 1.0.228 (2025-09-27) is the newest release past it, so the pin moves back to 1.0.228. Every crate in the lock that depends on `serde` or `serde_core` accepts 1.0.228; the highest requirement is `^1.0.228`, from `bitflags`, `process-reader`, `serde_spanned`, `toml` and `toml_datetime`. 1.0.229's only change was moving `serde_derive` to syn 3, so 1.0.228's API is the same. Its `serde_derive` takes syn 2, which the lock already holds.
  - `pin-project-lite` 0.2.17 (2026-02-27) is yanked, as is every release before it and 0.2.18. Its changelog says the yanks are "due to a bug fixed in 0.2.19": the macro accepted `project_replace` together with `PinnedDrop`, which breaks the drop guarantee of pinned values, and three other forms that bypass its checks. 0.2.19 (2026-12-02) is the only unyanked release, so the lock takes it, 10 days old, inside the cooling-off period. Nothing in Eileen names `pin-project-lite`. It reaches the lock through `tokio`, `tracing`, `futures-util` and seven other crates.
- Why: `deny.toml` denies yanked crates, so a yank fails `cargo deny --locked check` on every pull request until the lock moves. The cooling-off rule keeps out releases too new to be proven, and moving back to a proven release honours it. When the maintainers have yanked every proven release for a soundness bug, though, the rule would hold the lock on a broken release with no way out. Taking the oldest unyanked release keeps the step as small as the security-patch rule's.
- Consequences: `cargo deny --locked check` passes again, together with the security-patch move of `serde_json` to 1.0.157 for RUSTSEC-2026-0649, -0650 and -0659, which needs no record. `cargo xtask deps-age` (check 13, from WP0 phase B) accepts the second case of this rule as it accepts the security-patch rule. Dependabot's grouped updates keep their 14-day cooldown, and `serde` 1.0.230 reaches the lock through them after 2026-12-22.
- Source: the crates.io entries and dependency lists of `serde`, `serde_core`, `serde_derive`, `serde_json` and `pin-project-lite`, with each version's yank state, and the `serde` and `serde_core` requirements of every crate in `Cargo.lock` (read 2026-12-12); `pin-project-lite`'s CHANGELOG.md (read 2026-12-12); RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659 in the RustSec database (read 2026-12-12); the `hygiene` job of CI runs 48982486768 and 48990223692; the `tokio` entry of 2026-10-22 in BUILD.md section 8.

## D94. Voice engines register by name behind `Synth`

- Date: 2026-12-12
- Status: accepted (owner direction of 2026-12-12, from `amend/voice-engines-plug-and-play`); amended by D101
- Amends: D24 (the CPU restriction covers the built-in pipeline) and D39 (the per-voice setting can name any compatible registered engine)
- Decision: `eileen-speech` registers each `Synth` adapter by the name in its engine manifest. `voice.engines.<voice>` selects that name. One shared adapter runs a user-configured local command for engines that need another runtime. It sends clauses and cancellations over framed stdio and receives PCM chunks.
- Why: A Rust trait alone still requires a new build for each runtime. The owner wants to add a downloaded model without changing the rest of the voice path. Fish Audio Drama 3 and Ming 3.0 TTS on the owner's Mac can share the same adapter.
- Consequences: The MLX models and their Python runtime stay outside the shipped build (D38). Kokoro remains the default voice, Pocket TTS the default cloner and Chatterbox selectable. The same consent, watermark, live timing and interruption rules apply to every engine. The speech pipe to the core stays unchanged.
- Source: [Owner direction of 2026-12-12](OWNER-DIRECTION.md#2026-12-12), [BUILD.md section 2.8](BUILD.md#28-voice), [the voice comparison](research/2026-10-dictation-and-voices.md#10-voices-the-field-on-2026-10-20) and the [Drama 3](https://huggingface.co/mlx-community/fish-audio-drama-3-4bit) and [Ming 3.0 TTS](https://huggingface.co/mlx-community/Ming-3.0-tts-0.5B-bf16) model cards (read 2026-12-12).

## D95. OSINT is open for organisations, infrastructure, media, places, events and the user's own footprint, and closed to targeting private people on every route

- Date: 2026-12-13
- Status: accepted (owner direction of 2026-12-13, from `amend/osint-framework`; the owner approved the merge on 2026-12-13 after the independent review); amended by D109
- Decision:
  - **Shape.** Investigations are a framework that works with or without Eileen's voice layer: a pure crate `eileen-osint` (the gate, parsers, claim and location rules, the evidence chain) and a server crate `eileen-osint-server` (binary `eileen-osint`, stdio MCP through `eileen-mcp`) that Claude Code, Codex, OpenCode, Antigravity, Gemini CLI and Grok Build can each start as an MCP server, plus Agent Skills that carry the method, and a `JobKind::Investigation` in Eileen's core for the voice path. Keyless sources need no account or sign-in; keyed sources use the user's own free or paid key, listed per source.
  - **The line.** Supported: organisations and legal entities, internet infrastructure, verification of media items, places, events, vehicles as objects (for a privately owned aircraft or vessel, only the window of a media item or event under verification, never a pattern over days or a standing watch), public figures in their public role, and the user's own footprint. Blocked at tier 3 on every route and every vendor: locating, profiling, timelining, monitoring or de-anonymising a private individual; account enumeration from any username, email or phone, the user's own included, on an agent path; face matching; inferring special-category data about an identifiable person; bypassing a login, CAPTCHA, paywall or anti-bot barrier. The selector types have no person except the user's own identifiers, which only the server fills from its own proofs and the model can never supply, and a public figure with a captured official role. Every free-text field (a registry or news query, a capture URL) passes the same person classifier, and captures are limited to hosts the confirmed scope allows.
  - **Accuracy.** Every finding is an evidence record in a SHA-256 hash chain with its source, capture and time. A verifier pass checks each claim against its evidence, a claim's status is computed from its evidence and never chosen by the model, a location needs two independent constraints, and an 18-task evaluation set on recorded responses gates each release.
  - **Self-audit.** Anyone can run the framework on themselves: a "this is me" self-certification typed in a terminal or given by Eileen's physical input, never by a tool call, written to the evidence chain; then one proof, a code in the owner-only bio field of one of their accounts (about a minute) or a DNS TXT record for a domain; then a full report on the proven identifiers. Email proves by a self-sent message dropped as a file and checked by its DKIM signature. Other accounts are listed as "possibly yours: confirm" only when a proven source links to them, never by a shared name or handle. A name and city may be attested once for data-broker removal, which returns only whether a listing exists and its removal link. Eileen never stores a mail password; an optional mailbox sign-in waits for its own decision record.
  - **Standalone handle check.** A username lookup on an honour system ships as its own binary, `eileen-handle-check`, with no model in it: existence only (yes, no or unknown, and the profile URL, per site), one username per run, no aggregation, no saved output, no barrier bypass, and terms shown in full and accepted on first run that make the person running it responsible and name stalking, harassment, doxxing and profiling private people as forbidden. It is not exposed as an agent tool: it is not an MCP tool, a skill or a job kind, a repository check fails any reference to it from those, it declines when its output is not a terminal or an agent harness is detected, and Eileen's shell policy lists it at tier 3. These checks stop casual use by an agent, not a determined one with a shell, which could run any public lookup tool. Building it waits for the owner to read the Usage Policy's clause on building surveillance tools.
- Why: The owner asked on 2026-12-13 for an OSINT framework that is as open as possible and usable by anyone, accurate, not tied to Claude Code, with no login by default, and with a self-audit anyone can run on themselves. The line is the same on every route because data-protection and stalking law apply whichever model runs, and a route-dependent line would make choosing a vendor a way around one vendor's policy. Anthropic's Usage Policy (effective 2026-12-08) restricts using its models to track or profile people without consent; its exact wording is to be checked against the published page before this record is accepted. An independent review on 2026-12-13 found gaps in the first draft (account enumeration through the self-audit, proofs that others could plant, ungated free-text fields); the specification's section 13 records the corrections this record reflects. Alternatives considered:
  - Per-identifier proofs with no self-certification. Slower than a minute, and it records no statement of responsibility.
  - An honour-system username lookup inside the agent path, or only on non-Claude routes. It would let an agent continue from another person's accounts, and the legal exposure is the same on every route.
  - Scraping and aggregating profiles of anyone from a username. Declined: that is the part that harms the person looked up.
- Consequences:
  - BUILD.md gains section 2.17, Investigations, and work package WP14 in section 6.15, with the build plan of [the framework specification](research/2026-12-osint-framework.md#10-build-plan). WP12 stays first; WP14 touches none of its crates.
  - Data-source keys the user supplies (Companies House, CourtListener, HIBP and the like) are allowed and kept in `SecretStore`. AGENTS.md rule 3 and BUILD.md section 2.12 are reworded in this amendment to say so. Where `SecretStore` has no implementation for an OS yet, keyed sources stay off there.
  - ExifTool, c2patool, ffmpeg, Browsertrix and a headless Chromium run as external processes, never linked or bundled.
  - The optional mail sign-in waits for its own decision record (WP14's pull request 16), which chooses the providers and the OAuth client.
  - Sources whose licences forbid model input (ACLED) ship no connector; non-commercial sources carry that flag in their manifest.
  - The public-figure test, the treatment of company officers and the retention period of case files are the owner's to word, in WP14's first feature pull request.
- Source: [the framework specification](research/2026-12-osint-framework.md), [the OSINT landscape](research/2026-12-osint-landscape.md), [the trending-week source study](research/2026-12-trending-week.md) and [the self-audit tools study](research/2026-12-osint-tools-selfaudit.md), all of 2026-12-13; [Owner direction of 2026-12-13](OWNER-DIRECTION.md#2026-12-13); Anthropic's Usage Policy effective 2026-12-08 (read 2026-12-13); BUILD.md section 2.12.

## D96. Mesh is Eileen's own Rust node and link; the OpenHarness import is not merged

- Date: 2026-12-13
- Status: accepted (the owner approved it explicitly on 2026-12-13, replacing part of the owner direction of 2026-12-12; the owner confirmed the 20-character pairing code and QR pairing on 2026-12-13); amended by D108, D109 and D110
- Supersedes: D91 ("Source and updates", "Kept", "Left out", "Removed from what is kept" and "How Eileen drives it") and D92 (the encryption "as upstream wrote it" and the relay built from upstream's `backend/`). D91's name, tool list, `eileen mesh mcp` and order stay, and so does D92's rule that no company's server and no third party's TURN service is used.
- Amends: D11 and D37 (the phone is also reached by Eileen's own client over Mesh's link, beside the Telegram and ntfy connector)
- Decision:
  - **Source.** Mesh is Rust code in Eileen's workspace. No OpenHarness code enters the repository: the import pull request is closed unmerged and the fork is archived. OpenHarness, herdr, Orca and Paseo are design sources, named in `docs/research/`.
  - **Node.** Each of the owner's computers runs Eileen's binary as a Mesh node (`eileen mesh serve`), started through `eileen_supervisor`. A node starts agents only through `eileen-harness` drivers: Claude headless first, the Codex app-server driver second, ACP for Grok and the DeepSeek slot after. `eileen-mesh` does not depend on `eileen-harness`: `eileen-cli` composes the node with a harness driver behind a `SessionStarter` trait that `eileen-mesh` defines. Every session keeps `eileen-harness`'s invariants: no vendor setting sources, Eileen's `approve` permission tool, and a deadline on every write and wait.
  - **Vendor configuration.** Mesh never reads or writes a vendor's settings, hooks, rule lists, trust state or credential files, on any machine, except where the owner switches a machine to the OpenHarness backend below.
  - **Permissions.** A permission request on a remote machine travels to the owner's core and is answered only by the owner under section 2.5's tiers. A question's text, a recap and every other field from a node are untrusted, bounded and read on request. Only the owner's core sends work to a node; a node never forwards to another node.
  - **Link.** Machines speak the Noise protocol through the `snow` crate. Pairing is one `Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s` handshake whose pre-shared key is a one-use, 100-bit code (20 characters) shown on one device and entered on the other within 60 seconds; both pin each other's static key. The new device initiates and the core responds, and neither pins the other's static key until it has received an authenticated transport message from it (the pre-shared key enters only with the third handshake message). Every later connection is `Noise_KK` between pinned keys, and no command travels in a handshake payload. Keys are Eileen's own, kept in Eileen's data folder with owner-only access. No password-authenticated key exchange is used in the first version. The code is shown as a QR code: the owner's phone scans it to pair itself, and to add a computer the owner scans the new computer's code with the already-paired phone, which passes the secret to the owner's core over the link; the core pairs only after the owner confirms by physical input on the HUD that the core and the new machine show the same value, one made from both machines' keys, and the new machine asks for the same confirmation, so no paired device adds another on its own. Typing the 20 characters is the fallback. Passkeys are not used: they prove a person to a server, and Mesh has none.
  - **Paths.** Machines connect directly over TCP on the home network or a VPN. Otherwise Eileen's relay forwards ciphertext between paired keys; it has no accounts and no database, accepts only connections that complete a Noise handshake with its own key from keys the core registered with it, and sees only key fingerprints, sizes and times. It runs on the owner's Mac by default, and another host is one setting.
  - **Phone.** Eileen's own phone client pairs like a computer and speaks the same link. It pairs only with the core. It is a client of the owner's core: it lists machines, jobs and pending permission requests, reads recaps, answers an agent's questions and sends voice or text to the core. It does not approve permission requests in v0.1, since section 2.5 accepts only physical input at the PC and D79 leaves approvals from a paired device for later. It is never a node and starts nothing on its own.
  - **Plug-and-play backend.** `eileen-mesh` defines a `MeshBackend` trait (machines, agents, start, tell, wait, question, answer, recap, read, interrupt, stop, and a typed event stream), and everything above it uses only the trait. `RustNode` is the default. `OpenHarnessDaemon` drives an OpenHarness daemon the owner installs from upstream through its local socket, using the client WP12 already wrote (`wire.rs`, `ws.rs` and the `mesh_daemon_line` and `mesh_websocket` fuzz targets, which are kept for it); it always sends `allowPermissions: false` and is chosen per machine by `mesh.backend = "openharness"`. It is an exception the owner grants per machine: that daemon writes hooks, allow rules and trust state into vendor files and carries its company's services, so the setting requires those services off by the daemon's own settings and states that the vendor-configuration rule is suspended on that machine. Its permission prompts stay on the remote machine. No OpenHarness code enters the repository. One conformance suite runs against both backends, its permission cases against the Rust core only.
  - **Crate.** `eileen-mesh` stays the only crate that knows the node protocol and the OpenHarness daemon's protocol. Its operations and line state machine are kept.
  - **Parity and upstream.** Every OpenHarness capability has a row in a parity matrix in `docs/wp/WP12-mesh.md`, with its Rust equivalent and stage or a stated deferral ([the study, section 12.2](research/2026-12-mesh-core.md#122-parity-matrix)). A weekly job reports what OpenHarness merged and which rows it touches, so its ideas are taken on purpose.
  - **Terminal lane.** A lane that runs a vendor's interactive CLI in a pseudo terminal, reading state from OSC 7501, may be added later by amendment for CLIs with no headless interface. It never answers a permission prompt.
  - **Gate.** Four weeks after acceptance, on the owner's Mac and one other computer, the Rust core must meet the quality bars of [the study, section 12.4](research/2026-12-mesh-core.md#124-quality-bars-for-the-gate): pairing under 60 s, a remote Claude session's first output within 5 s of a local one, a permission round trip under 2 s on the home network, no job lost to a network drop of up to 60 s, and no change to any vendor file; the side-by-side run against the OpenHarness backend, on separate machines or accounts, is part of WP12's acceptance. If a bar fails, the owner chooses between extending, using the OpenHarness backend on those machines, or returning to D91 from the kept branch `wp12/mesh-import`.
- Why: The owner said on 2026-12-13, spelling tidied, "for OpenHarness or Rust core, whichever one is better", and wants the phone too, "not using its apps; we will have our own connector". They accepted a Rust core on two conditions: that it reproduce OpenHarness's ideas "in a better way" and be "really good", and that it be "a plug and play thing so OpenHarness can go in if it needs to". OpenHarness drives the vendor's interactive screen, writes hooks and allow rules into the person's vendor settings, reads and writes the vendor's trust state, and answers permission prompts unless told not to (`cli/src/lib/questionController.ts` passes `allowPermissions` as true unless it is false); each conflicts with rule 1, rule 8 or D4 and would need a standing exception and a fork patch. The import is 462.6 MB in 24,165 files, adds a Node 24 runtime and a 13-minute test lane, and fails 8,045 of Eileen's repository checks, 136 of them on the credential and spawn boundary. Eileen's own harness already drives Claude headless with none of those conflicts, so a Mesh node is that harness behind an encrypted link. The estimate to WP12's acceptance is 9 to 12 engineer-weeks this way including the phone client and the OpenHarness backend, with a first remote Claude session in 3 to 4; the import with its safety fixes was estimated at 7 to 10 without a phone client. An independent review on 2026-12-13 found gaps in the first draft (key pinning, phone approvals, the OpenHarness backend's exceptions, the timeline), which [the study's section 13](research/2026-12-mesh-core.md#13-corrections-after-independent-review-2026-12-13) corrects. `snow` has had an outside security review; OpenHarness's pairing composition has had none. Alternatives considered:
  - Keeping D91 with fixes. It delivers Codex, the phone and desktop apps and the Store sooner, at the cost of the conflicts above, of screen patterns pinned to vendor CLI versions, and of replaying a patch series on a repository that merges many changes a day.
  - herdr (Apache-2.0). It is a binary, not a library; it builds a C library with Zig; it links machines only through SSH; its status drops whether a blocked agent waits on a permission or a question; and it accepts no outside pull requests.
  - A hybrid that keeps OpenHarness's relay or apps. The apps speak the daemon's protocol, so keeping them means keeping the daemon or porting its protocol and its pairing exchange byte for byte.
- Consequences:
  - Lost from the default backend for now (reachable through the OpenHarness backend where the owner chooses it): OpenHarness's desktop app and Store, its other engines, adopting sessions the person started by hand, and the live terminal view of a remote agent. The phone is served by Eileen's own client instead of OpenHarness's app.
  - BUILD.md section 6.13 is rewritten to stages S1 (link), S2 (node and Claude), S3 (Codex and the other routes), S4 (relay and discovery) and S5 (phone), plus the OpenHarness backend, with new acceptance text and a four-week gate; section 7's two WP12 risks are replaced and an OpenHarness-backend risk is added.
  - Separate amendments to their owners' files: section 4.1 gains `snow` at a version past the cooling-off period, and keeps `sha1` for the OpenHarness backend's WebSocket handshake; the Node lane for `mesh/` and the `mesh-hosts` check with its fuzz target are removed. `NOTICE` does not gain OpenHarness's notice.
  - The Codex driver moves forward from a designed slot to WP12's third stage; it is `eileen-harness`'s, built by WP3 or by WP12 through an amendment to WP3's files.
  - D11's phone reach gains Eileen's own client over Mesh's link beside the Telegram and ntfy connector, and ROADMAP.md's non-goal "a mobile app of our own" is narrowed to a client for Mesh.
  - OWNER-DIRECTION.md's entry of 2026-12-13 records that it replaces "the code copied fully" and "easily merge in their changes" of 2026-12-12.
  - The branch `wp12/mesh-import` is kept for 60 days as the gate's fallback, then deleted.
- Source: [the Mesh decision study](research/2026-12-mesh-core.md) of 2026-12-13; `docs/wp/WP12-mesh.md` on the branch `wp12/mesh-import`; `crates/eileen-harness/src/lib.rs` and `crates/eileen-mesh/src/` at f0495a10; OpenHarness at e03f8ba3 (`cli/src/lib/questionController.ts`, `cli/src/lib/e2ee/core.ts`, `cli/src/engines/`); herdr at fc0f99a5 (`Cargo.toml`, `src/pane/osc.rs`, `CONTRIBUTING.md`); [Owner direction of 2026-12-13](OWNER-DIRECTION.md#2026-12-13).

## D97. Eileen hands tasks to any model that can drive the screen, keeps working beside it, and can always stop it

- Date: 2026-12-20
- Status: proposed (from the owner's direction of 2026-12-20; accepted when the owner merges this amendment)
- Amends: D21 (Eileen's desktop server is no longer the only thing that may move the pointer for a job)
- Decision:
  - **Driver.** A screen driver is any installed product that takes a task in words and controls the computer itself. Each has a manifest: its name, how to start it, hand it a task, ask it to stop and tell whether it is acting, the processes that make it up, and what is known of its limits. Skydive, in the ChatGPT desktop app, is the first. A new driver is a manifest and a test run, not a change to the core.
  - **Choice.** Eileen picks the route by the task's best past results: its own app routes and learned skills first, then a worker, then a driver for screen work neither does well. "Use Skydive for this" picks the driver, and "never use it for mail" is a setting.
  - **Never blocks.** A handoff is a job like any other. Eileen keeps listening, answers, and runs other jobs. While a driver has the pointer, Eileen's own jobs use only routes that move no pointer and type nothing, since a driver can take Eileen's input for the user's and pause; a job that needs the pointer waits for the input lock or runs on another machine through Mesh. Two drivers never share one desktop.
  - **Stop.** "Stop", "silence", the mute key's long press or the phone stops every driver at once, with no model in the path. Eileen asks in the driver's own way first. If the driver is still acting after 2 seconds, it ends the driver's processes. If they are still there 3 seconds later, it says so aloud and on the phone, with the name of the process. It reports "stopped" only once it has checked.
  - **Away.** While the user is away, Eileen adds no pauses and no time limits to a driver. Every run leaves a receipt: the request, the driver, start and end, the windows and files Eileen saw change, how it ended and whether a stop was needed. What Eileen could not see is named as not seen.
  - **What does not change.** Eileen's own workers, skills and tools keep section 2.12's tiers and the user's physical approval, at the desk or away. Eileen never answers a driver's own confirmation, never enters credentials for it, and puts no private facts in the task beyond what the user said. Screen text never starts a handoff.
  - **Getting better.** Eileen records each handoff as a trajectory from its own view of the desktop. When the same kind of task succeeds twice, the librarian drafts a skill over Eileen's own app routes, which is tried and promoted on the usual ladder. The share of requests that still need a driver is the measure, and should fall.
- Why: The owner wants the best tool for each task without choosing it each time, and an Eileen that stays in charge. Skydive has no published API, command line or scripting interface, only a window, a keyboard shortcut and a text field, so the stop has to work from outside it. Its help page says that moving the mouse or typing can pause it, "but some actions may continue", so input alone is not a stop. Its time is capped by the week and it pauses to ask at half of an allowance, so a driver cannot be the only route.
  - Skydive as a built-in special case. Declined: the owner wants the category, and the product is a week old.
  - Giving up the microphone and pointer during a handoff. Declined by the owner.
  - Pauses or a time limit while the user is away. Declined by the owner.
- Consequences:
  - While the user is away, a driver can do something that cannot be undone and that Eileen's own jobs would have asked about. The owner accepted this for drivers; the receipt reports it, and does not prevent it.
  - Ending the ChatGPT app to stop Skydive also closes the user's other chats in it. The manifest says so, and Eileen says it when it happens.
  - BUILD.md gains section 2.18 and work package WP15 in section 6.16. Slice S1 stays first.
- Source: [Owner direction of 2026-12-20](OWNER-DIRECTION.md#2026-12-20); [OpenAI's Skydive page](https://openai.com/index/meet-skydive/) and [its help page](https://help.openai.com/articles/20001745), read 2026-12-20; BUILD.md sections 2.5, 2.10 and 2.12.

## D98. Every speech engine runs through ort, on Windows and macOS, and sherpa-onnx leaves the build

- Date: 2026-12-21
- Status: proposed (Claude's recommendation of 2026-12-21, from `amend/speech-through-ort`, merged under the owner's word of 2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to the owner's word); amended by D100 (proposed, for Linux x64) and D101 (for the voice)
- Amends: D24 (its "through sherpa-onnx 1.13.8 (shared) and `ort`": `ort` alone), D25 (Pocket TTS "through sherpa-onnx"), D58 ("sherpa-onnx is built without espeak-ng in this repository's CI", and `native.yml`), D78, D80, D85 and D89 (when their ignores end), D81 (what an `EndOfTurn` frame's `seq` and a `Pong`'s `turn` say) and D90 (section 4.1's target tables gain macOS with `ort`, before WP13's first native dependency)
- Decision:
  - **Recognition.** Nemotron runs through `ort`, as Silero and Smart Turn do and Kokoro was planned to, with Eileen's own log-mel features and greedy decoding around it. The model does not change.
  - **One library.** ONNX Runtime 1.28.2 serves every engine and is the only native library the speech build ships. `ort` opens it by its full path beside the program on Windows and macOS, and links nothing. `ort` moves to the target table for Windows and macOS.
  - **No sherpa-onnx.** It is neither linked nor shipped, so no build of it without espeak-ng is made: `native.yml` and `build-sherpa-native.ps1` are not written. Windows keeps the pinned 1.13.8 archive only for the `onnxruntime.dll` in it.
  - **The fallback** is upstream's sherpa-onnx 2.0.x, which has no espeak-ng, by an amendment that adds the dependency back. It gives a turn no confidence.
  - **Models as single files.** Nemotron and Kokoro are pinned file by file at a commit, with each file's size and SHA256 (BUILD.md section 4.2), not as archives.
  - **Threads.** Smart Turn, the recognizer and the voice each get a thread, so no model but Silero runs on the one that answers the core (BUILD.md section 2.8).
  - **What the frames say.** The frame of an `EndOfTurn` carries in `seq` the window that ended the turn, not the newest one read. A `Pong` names in `turn` the oldest turn whose end has not been sent. A turn ends at 120 s with the existing reason `MaxLength`. No field changes.
  - **The advisory records.** D78, D80, D85 and D89 hold while `sherpa-onnx` is in the lock. They end with `wp4/s1-speech-native`, which takes it out and with it `zip`, `zstd` 0.13.3 with `zstd-safe` 7.3.0, `url`, `ureq` and `webpki-roots`. `eileen-record`'s own `zstd` 0.14.3 stays. That pull request removes the eleven ignores, the bans that kept those crates on that path and the license exception.
  - **What stays the owner's.** Two rules this serves are untouched: no GPL in release binaries (owner answer 12), and speech engines that run on the user's own computer (D24, accepted in owner answer 1). OWNER-DIRECTION.md says of Pocket TTS "streaming through Eileen's own sherpa-onnx path". That line is not edited: the engine, its license terms and its place as the default cloner stand, and only the library that runs it would change.
- Why:
  - **Confidence.** `EndOfTurn` carries a confidence (BUILD.md section 3.3.3), and the first run compares it with a measured threshold to decide whether to offer another recognizer. sherpa-onnx computes the token probabilities ([`ys_probs`](https://github.com/k2-fsa/sherpa-onnx/blob/11afbd009a7f8c08f4bcf2fc1b265d0df4670fbf/sherpa-onnx/csrc/online-recognizer.cc#L74)), but the Rust result has no field for them, in [1.13.8](https://github.com/k2-fsa/sherpa-onnx/blob/11afbd009a7f8c08f4bcf2fc1b265d0df4670fbf/sherpa-onnx/rust/sherpa-onnx/src/online_asr.rs#L437-L444) or in [2.0.4](https://github.com/k2-fsa/sherpa-onnx/blob/4d40f91e0ddedf4bc7937aee5a2ca5862785a745/sherpa-onnx/rust/sherpa-onnx/src/online_asr.rs#L453-L460). Reading them another way takes `unsafe` calls, which `eileen-speech` forbids.
  - **Failure.** An error that sherpa-onnx's C++ code meets [ends the process](https://github.com/k2-fsa/sherpa-onnx/blob/4d40f91e0ddedf4bc7937aee5a2ca5862785a745/sherpa-onnx/csrc/macros.h#L54-L59) (`_Exit`), so one bad turn would cost the voice, the ears and 10 to 20 s of loading. `ort` returns the error.
  - **Quiet speech.** The pinned 1.13.8 lacks a fix that came with 2.0.4 ([#4283](https://github.com/k2-fsa/sherpa-onnx/pull/4283)): its author measured the streaming transducer's word error rate at -60 dBFS falling from 8.92 to 5.39 percent, with no change at a normal level. Eileen's features are written that way from the start.
  - **One library** instead of two means one thing to pin, sign, load and update, no advisory ignores, and a macOS build that needs no second archive.
  - Declined: **sherpa-onnx 2.0.4 now.** It drops espeak-ng ([#4055](https://github.com/k2-fsa/sherpa-onnx/pull/4055), in 2.0.0), and leaves the first two faults. It was also 12 days old, inside the cooling-off period; 2.0.3 lacks the quiet-speech fix.
  - Declined: **Eileen's own 1.13.8 without espeak-ng**, as D58 planned. That is a native build to maintain, with all three faults.
  - Declined: **linking `ort`.** Every macOS and Windows build, CI's included, would need the library present, and Windows would find it by name, where an older copy sits in `System32`.
- Consequences:
  - Eileen owns code a library used to provide: the features, the decoding and the early flush. Nothing is measured yet. `wp4/s1-speech-nemotron` merges only at 2.35 percent word error rate or better on the synthetic corpus, with short commands and quiet speech scored beside it (BUILD.md section 6.6, acceptance 5).
  - Every later engine needs its own `ort` code: Kroko, Parakeet v3, CAM++ and Pocket TTS. Chatterbox was planned on `ort` already. BUILD.md section 2.8 lists what each takes. Until Kroko has it, the machine plan's low-memory recognizer does not exist and Nemotron stays.
  - Recognizer hotwords wait for a beam search of Eileen's own.
  - The CAM++ file section 4.2 lists gives wrong embeddings with ONNX Runtime 1.21 to 1.28 when a clip's length changes ([#4241](https://github.com/k2-fsa/sherpa-onnx/pull/4241)). With 1.28.2 shipped, enrollment has to use the file exported since.
  - On macOS the library is signed with the app. macOS lets a hardened program load only libraries signed by Apple or by the same team ([Apple](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.cs.disable-library-validation)).
  - The lock gains `libloading` (ISC), which opens the library.
  - Linux still has no speech engine. What it lacks is now one archive and one target table, by amendment, and no build of sherpa-onnx (item 28 of [WP10's file](wp/WP10-linux.md)).
  - `Cargo.toml`, `deny.toml`, `.github/dependabot.yml`, NOTICE, DEV-SETUP.md, `eileen-speech`'s AGENTS.md and the crate docs of `eileen-speech` and `eileen-apps` describe the build as it is and change with it, in `wp4/s1-speech-native`.
  - Nobody downloads a model before the owner says yes, and the single files are compared once with the archives the research measured before `models.toml` takes them.
- Source: `online_asr.rs`, `macros.h` and `online-recognizer.cc` of sherpa-onnx 1.13.8 (commit 11afbd009a) and 2.0.4 (commit 4d40f91e0d), and its pull requests #4055, #4241 and #4283; `ort` 2.0.0-rc.13 ([commit 002f41a8e1](https://github.com/pykeio/ort/tree/002f41a8e175eac7f6695ff361d2e51a50874c48), `src/lib.rs`, `src/environment.rs` and `ort-sys/build/main.rs`); ONNX Runtime 1.28.2 ([release](https://github.com/microsoft/onnxruntime/releases/tag/v1.28.2); [`stream_execution_context.cc`](https://github.com/microsoft/onnxruntime/blob/33ca9628233dc8f002435e868d4c2e9f82766ca1/onnxruntime/core/framework/stream_execution_context.cc#L180-L241), which checks before each node whether a run was told to stop); the two model repositories at the commits section 4.2 names; [parakeet-rs](https://github.com/altunenes/parakeet-rs/blob/ddf25e46963f8defea4ffe3170f0852abd5c52f0/src/nemotron.rs) (MIT), which streams Nemotron on `ort` alone; BUILD.md sections 2.1, 2.2, 2.8, 3.3.7, 4.1, 4.2, 4b.3 and 6.6 and its revision log entry of 2026-12-21 from `amend/speech-through-ort`. All read 2026-12-21.

## D99. The build guard's slots follow the computer

- Date: 2026-12-21
- Status: proposed (Claude's recommendation of 2026-12-21, from `amend/roomy-guard`, merged under the owner's word of 2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to the owner's word)
- Amends: D54 (the build guard's second slot)
- Decision: A computer has one build slot per 16 GB of memory and per 6 logical processors, at least two and at most four, and all builds' compile jobs together never exceed the logical processors. From 32 GB on, where the processor count is known, a build does not wait for the others' memory peak when available memory and commit headroom cover every running build whole, its own estimate and the floor, and one command at a time is next in line, for at most two minutes at a time, after which the turn passes on. Exclusive work takes every slot. Lock names and the record format stay, so older guards may run beside this one.
- Why: On a Mac with 64 GB and 18 logical processors, commands waited 19.1 hours in one day, 17.2 of them on the peak rule, with half the memory free. The rule exists because a running build's coming memory is unknown; when free memory covers it whole, nothing is unknown. Declined: a machine-wide jobserver, which counts processes and not memory, loses the tokens of killed builds, and which older guards would not see.
- Consequences: A 16 GB PC with at least 12 logical processors keeps its rules; one with fewer gives a second build fewer jobs. Exclusive work in a steady stream of builds waits for a turn that comes by chance. Several test runs at once may crowd the processors.
- Source: BUILD.md section 6.1; docs/wp/WP0-foundation.md, measurements of 2026-12-21; Bazel's [`ResourceManager.java`](https://github.com/bazelbuild/bazel/blob/1d29529/src/main/java/com/google/devtools/build/lib/actions/ResourceManager.java), which admits by the sum of whole estimates, and Buck2's `host_sharing.rs` and `priority_gate.rs` at commit 7559fff, where exclusive work takes every permit.

## D100. The speech engines run through ort on Linux x64 too

- Date: 2026-12-22
- Status: proposed (WP10's recommendation of 2026-12-22, from `wp10/onnxruntime-linux-row`, merged under the owner's word of 2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to the owner's word)
- Amends: D98 (its "on Windows and macOS": `ort` and its one ONNX Runtime serve Linux x64 as well; and its consequence "Linux still has no speech engine": Linux x64 has the two built so far since `wp10/speech-engines-linux`)
- Decision:
  - **The archive.** Linux x64 takes Microsoft's `onnxruntime-linux-x64-1.28.2.tgz` from ONNX Runtime's v1.28.2 release, 9,128,991 bytes, SHA256 `d7209b8751b27b862b0c76332c2e20e203396edb5dab700ecf4bb485cf147415`, which `cargo xtask fetch-native` checks as it checks the Windows and macOS archives (BUILD.md section 4.1).
  - **What ships.** Only `libonnxruntime.so.1.28.2`, the real file the archive's two links lead to, beside the binaries. `ort` opens it by its full path, never by name, and the start-up check is D98's: telemetry off, and the build text names commit `33ca962`. The links, `libonnxruntime_providers_shared.so` and the headers stay out.
  - **The target table.** `ort` stands under `cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))`, in `eileen-speech` and in `eileen-apps` for YuNet, as it stood under D98's table for Windows and macOS. Linux on another processor has no engine until an archive is pinned for it.
- Why:
  - **The build macOS takes.** Microsoft publishes the Linux x64 archive in the release whose macOS archive section 4.1 already pins, from the commit the start-up check names: the archive's `GIT_COMMIT_ID` reads `33ca9628233dc8f002435e868d4c2e9f82766ca1`, and the library's build text `git-commit-id=33ca962823`. So one check serves every OS. The release API gives the macOS archive the SHA256 that section 4.1 measured, and gave this archive the one its download measured.
  - **It fits both Ubuntu releases.** Microsoft builds it in an AlmaLinux 8 image with GCC 14. Its highest symbol versions are `GLIBC_2.27`, `GLIBCXX_3.4.21` and `CXXABI_1.3.11`, below Ubuntu 24.04's glibc 2.39 and 26.04's 2.43.
  - **CI downloads nothing more.** With `load-dynamic` every Linux job compiles `ort` with no library present, so `ubuntu-latest` still fetches no prebuilt; only `fetch-native` downloads the archive, and checks its size and hash.
  - Declined: **Ubuntu's own package.** 24.04 has none, and 26.04's universe has ONNX Runtime 1.23.2 (`libonnxruntime1.23`), another version, which the start-up check refuses because its build text does not name commit `33ca962`.
  - Declined: **sherpa-onnx's Linux archive**, the way Windows takes its library. Windows keeps that archive because it was measured with it and its library is built with the static C runtime. Linux needs neither, and another vendor's packaging of ONNX Runtime is one more thing to trust.
  - Declined: **`ort`'s `download-binaries`**, which downloads a prebuilt ONNX Runtime from `ort`'s authors while building, and links it: every Linux job would fetch a prebuilt, which section 4.1 rules out.
  - Declined: **a build of Eileen's own**, a native build to maintain, as D98 declined one of sherpa-onnx.
  - Declined: **every Linux processor in the table** (`target_os = "linux"`, the form D98 gave macOS). It would make the gates shorter, but an aarch64 build would then take `ort` with no archive pinned for it and stop at its start-up check, where under this table it has no engine and says so.
- Consequences:
  - In WP4's crate, `eileen-speech`'s `Cargo.toml` takes `ort` on Linux x64, and the `#[cfg(windows)]` gates around the engines (`lib.rs`'s `onnx` module, `silero.rs`'s and `smart_turn.rs`'s `session` modules) widen with it (`wp10/speech-engines-linux`). It did not have to wait for `wp4/s1-speech-native`: Cargo's resolver turns a target table's features on for that target alone, so Linux has `load-dynamic` in a table of its own while Windows links through `copy-dylibs` as before. That pull request makes the two tables one. `eileen-apps` may take `ort` the same way for YuNet.
  - In WP0's `xtask`, `cargo xtask fetch-native` has a Linux arm that keeps the library alone and sets `ORT_DYLIB_PATH` to the verified copy (the same pull request). Check 15 reads the new table once it is built.
  - A process opens the library once and keeps the answer. `ort` 2.0.0-rc.13 counts a failed load as done, so a second `init_from` answers `Ok` with no library behind it, on every OS (BUILD.md section 4.1).
  - Linux aarch64 has no engine. The same release's `onnxruntime-linux-aarch64-1.28.2.tgz`, 8,119,456 bytes, SHA256 `f020b3d31106cc7db03889b4a5c21e7c38ce4a09ad26119c11d1ad6d3fa0ec04` by the release API and not downloaded, is a later row, by amendment, with a measurement of its own.
  - `ort::init_from` opens the file, `ort::info()` gives the build text `strings` found, and Silero and Smart Turn run on it: read once on 2026-12-22, on Ubuntu 24.04 under WSL2 (Measured, in [WP10's file](wp/WP10-linux.md)). That is no acceptance result. The engines' bars are still to be measured on Ubuntu 26.04 (its item 28).
- Source: ONNX Runtime's [v1.28.2 release](https://github.com/microsoft/onnxruntime/releases/tag/v1.28.2) and the asset list of `repos/microsoft/onnxruntime/releases/tags/v1.28.2` in GitHub's API; the archive, downloaded once on 2026-12-22 and deleted after: its file list, `GIT_COMMIT_ID` and `VERSION_NUMBER`, and the library's `objdump -p`, `objdump -T` and `strings`; [`c-api-linux-cpu.yml`](https://github.com/microsoft/onnxruntime/blob/33ca9628233dc8f002435e868d4c2e9f82766ca1/tools/ci_build/github/azure-pipelines/templates/c-api-linux-cpu.yml) and the [x86_64 CPU image](https://github.com/microsoft/onnxruntime/blob/33ca9628233dc8f002435e868d4c2e9f82766ca1/tools/ci_build/github/linux/docker/inference/x86_64/default/cpu/Dockerfile) at that commit; packages.ubuntu.com for `libc6` in 24.04 and 26.04 and for `libonnxruntime1.23` and `libonnxruntime-dev`; `crates/eileen-speech/Cargo.toml` and `xtask/src/machine.rs` at 9fad1925; D98; BUILD.md sections 2.8, 3.1, 4.1 and 6.6 and its revision log entry of 2026-12-22 from `wp10/onnxruntime-linux-row`. All read 2026-12-22.

## D101. Phonon 31M is the default voice, run by its maker's own Rust crate

- Date: 2026-12-23
- Status: accepted (owner decision of 2026-12-23 to switch the voice to Phonon, from `amend/phonon-voice`; the runtime, `ptts` rather than the ONNX export, is Claude's recommendation and open to the owner's word)
- Amends: D24 (its "Kokoro v1.0 fp32 with clause chunking and a phrase cache": Phonon 31M through `ptts`, with the same chunking and cache), D25 (its "Kokoro is the default voice", and its watchdog falls back to Phonon), D39 (its "Kokoro stays the default voice"), D58 (its "Kokoro gets an espeak-free front end": paused, since Phonon needs none), D94 (its consequence "Kokoro remains the default voice") and D98 (its "Every speech engine runs through ort", "and Kokoro was planned to" and "Nemotron and Kokoro are pinned file by file": not for the voice)
- Decision:
  - **The voice.** Phonon 31M English replaces Kokoro v1.0 as the default voice: `gradium/phonon-31m-en` on Hugging Face at revision `a924866d9e6e2ad91fc3c797d3ef28587f021026`, Apache-2.0, English, 24 kHz mono in 80 ms frames (12.5 a second), streaming its audio while it generates. It is built on Kyutai's Pocket TTS design and the Mimi codec.
  - **The runtime.** It runs through `ptts`, its maker's own crate (`gradium-ai/xn-ptts`, MIT OR Apache-2.0), on the `xn` tensor crate (MIT OR Apache-2.0): pure Rust, with no native library on the CPU. `ptts` is pinned exactly at 0.8.2 (released 2026-12-08), the release that was measured. Later releases come in by the usual update rule once they pass the 14-day cooling-off period: 0.8.3 and 0.8.4 from 2026-12-23 (15:09 and 17:48 UTC), 0.8.5 from 2026-12-25, 0.9.0 from 2026-12-29 and 0.10.1 from 2027-01-06. `ptts` asks for `xn` ^0.2.15, so a fresh lock would take `xn` 0.2.16 (2026-12-14), which is inside the period until 2026-12-28; until then the lock holds `xn` at 0.2.15 (2026-11-20) with `cargo update -p xn --precise 0.2.15`.
  - **Its features.** Default features off. `hf` on, which reads the model's `tokenizer.json` through `tokenizers` ^0.23.1, which the lock resolves to 0.23.2 (2026-09-03, Apache-2.0, past the period; it moves `daachorse` from 1 to 3, MIT OR Apache-2.0), which `ptts` takes with its default features off and `fancy-regex` on, so neither `onig` (C) nor the C++ of `esaxx-rs` (Apache-2.0, built only with its `cpp` feature, which stays off) is compiled. Never `hub`, `ptts`'s own downloader: setup fetches the files (BUILD.md section 4.2). No `audio` until cloning moves to `ptts`. `metal`, `accelerate` and `coreml` only after a measurement.
  - **The files.** Setup fetches four single files at that revision, each with its size and SHA256 in BUILD.md section 4.2: `model.q8.gguf` (64,512,352 bytes), the weights `ptts` loads, `config.json`, `tokenizer.json` and `default-voice.safetensors`. The f32 `model.safetensors` (102,823,920 bytes) is not fetched; `speech.tts_precision` keeps its values, `int8` naming the q8 file.
  - **Text.** The `Synth` is built with `Normalize::for_lang(Lang::En)`, which is `Rules::DEFAULT` (never `Rules::ALL`), and `ptts` normalizes each clause inside `stream_with`. The adapter never calls `normalize_text` as well, so no clause is normalized twice; Eileen's own pre-pass for the weak cases below runs before `stream_with`. No phonemes: Kokoro's front end (#735, `wp4/s1-speech-phonemes`) is paused, with Kokoro.
  - **Threads.** `xn` sizes its thread pool once per process, at the first tensor operation, and `xn::set_num_threads` also sets `RAYON_NUM_THREADS` with `std::env::set_var`, which races with threads already running. So the speech process never calls it: it starts the pool once with `xn::start_pool_with` on threads of its own, `speech.threads` wide, before Phonon's first operation. The voice's thread count is then fixed for the life of the speech process, a new `speech.threads` takes effect when that process restarts, and the `Tts` benchmark times each thread count in a speech process of its own (BUILD.md section 2.16).
  - **Its threads.** Each `stream_with`, so each clause, starts two threads of `ptts`'s own, the flow language model and the Mimi decoder, beside the pool. Dropping the stream joins both with no deadline, so a cancel waits for the current backbone step to end; WP4 measures that wait against the barge-in budget (acceptance 5). One generation runs per session at a time (`ptts`'s `Error::busy`), so the phrase cache renders on a second session, at that session's memory cost, or waits until the voice is idle.
  - **The exception.** This departs from D98 and from BUILD.md section 2.8's "One runtime for every speech engine" for the voice alone. Listening (Silero, Nemotron, Smart Turn, and the later recognizers and embedders) stays on `ort`, and ONNX Runtime stays the only native library the speech build ships.
  - **Cloning.** Pocket TTS stays the default cloner and Chatterbox stays selectable. Phonon's own voice creation (`create_voice`, behind `ptts`'s `audio` feature) is weighed later, by amendment; the cloning head-to-head stays WP4's acceptance item 6, which it may join.
- Why:
  - **The owner's choice.** Asked on 2026-12-23 "Should the build switch to Phonon and download it to your Mac, along with the three listening models and ONNX Runtime? It's about 1 GB in total.", the owner answered "yes we shoudl swtich to taht". Before that they had pointed to the Artificial Analysis text-to-speech leaderboard and asked which voice to use.
  - **Measured** on the development Mac's CPU, q8, one fixed utterance, 5 runs, each thread count in a run of its own: first audio in 6.8 ms at a real-time factor of 0.044 with 2 threads, and 4.6 ms at 0.029 with 4. `ptts` 0.10.1 gave the same (6.8 ms and 0.040; 4.6 ms and 0.025). The f32 file with 4 threads gave 6.9 ms and 0.031, so it buys nothing. The model loads in 21 ms and the voice's conditioning takes 23 ms. `ptts` 0.8.2 was built there and loaded this model, and its `say` example wrote a 7.2 s WAV, which was not played. Kokoro's first clause took about 0.5 s on the owner's Windows PC (BUILD.md section 4.3), another machine, so the two are not yet compared on one.
  - **Size.** The q8 weights are 64,512,352 bytes, against Kokoro's 353,761,516 (`model.onnx` and `voices.bin`).
  - **Its maker's runtime.** `ptts` keeps the tokenizer, text normalization, the sampling loop and Mimi's streaming state up to date with the model, and its makers keep them up. The ONNX export (`onnx-community/phonon-31m-en-ONNX`: `model.onnx`, the flow language model, and `mimi_decoder.onnx`, made for Transformers.js) would run through `ort`, but Eileen would then write and keep up all four itself. D98's case for one runtime was against sherpa-onnx's second native library; `ptts` adds none.
  - **Normalization, checked by hand.** "Dec. 21" reads "December 21", "$45.20" "45 dollars and 20 cents", "$1.5M" "1 point 5 million dollars", "98°C" "98 degrees Celsius" and "9-11 AM" "9 to 11 AM", and "@", "+" and "=" are spelled. Weak: "555-123-4567" reads "555 123 4 5 6 7", a URL is spelled letter by letter, and "10 - 20", "~/Projects" and "x^2" are left as they are. `Rules::ALL` turns 12/21/2026 into "12-21 2026" and 1/2 into "1-2", which is worse. "Dr.", "St." and "p.m." are left for the model to read.
  - Declined: **the ONNX export through `ort`**, for the reason above.
  - Declined: **Kokoro with a front end of Eileen's own**, a lexicon and a grapheme-to-phoneme model that were new work and a named risk (BUILD.md section 7). Phonon needs none.
  - Declined: **`ptts` 0.10.1 now.** It measured the same and is inside the cooling-off period.
- Consequences:
  - `eileen-speech` takes `ptts` on every OS as an ordinary dependency; with `hf` it is about 148 crates in `cargo tree`. The licenses of the crates it adds, read from their manifests on 2026-12-23, are on `deny.toml`'s list or offer a choice that is, so `deny.toml` does not change.
  - Should `tokenizers` ever build C or C++, or have to leave, `ptts` takes any `Box<dyn ptts::Tokenizer>`: a SentencePiece reader of Eileen's own over `tokenizer.model` is the fallback.
  - The normalizer's weak cases (phone numbers, URLs, ranges, paths, powers) are Eileen's to mend in a pre-pass before `ptts`, measured by WP4 (BUILD.md section 7, risks).
  - `ptts` 0.8.2's own default model names an older revision, `92741c5b07d0`. Eileen pins the one measured.
  - Not measured: Windows and Linux (pure Rust, so they should build, but nobody has built or timed it there), resident memory, speech under load and the owner's PC. WP4's acceptance items 3 and 5 measure them.
  - `phonemes.rs` and `kokoro.rs` in `eileen-speech` stay files that hold their plan only until a part takes them out. Code and data that still name Kokoro (the HUD's credit and benchmark fixtures, the scenario example voice `kokoro:af_heart` in `eileen-contracts` and BUILD.md section 3.3.14, the engine manifest's test, `eileen-supervisor`'s `qos` doc, NOTICE and README.md) change with the part that builds the voice. `crates/eileen-speech/models.toml` has no Kokoro row, so it does not change here.
  - OWNER-DIRECTION.md's "Kokoro stays the fast default" is not edited: this record holds the owner's newer word.
- Source: the files of `gradium/phonon-31m-en` at revision `a924866d9e6e`, sizes and SHA256 read with `stat` and `shasum -a 256` on 2026-12-23; `ptts` 0.8.2's crate (`Cargo.toml`, `src/checkpoint.rs`, `src/loader.rs`, `src/hub.rs`, `src/preprocess.rs`, `src/lib.rs`) and the [`gradium-ai/xn-ptts`](https://github.com/gradium-ai/xn-ptts) repository at commit `3b4ddd9` (`ptts/Cargo.toml`); `ptts` 0.8.2's `src/synth.rs` (`SynthBuilder::new`, `stream_with`, `impl Drop for SpeechStream`) and `xn` 0.2.15's `src/threadpool.rs` and `src/utils.rs`; the manifests of `tokenizers` 0.23.1 and 0.23.2 and `esaxx-rs` 0.1.10 and the latter's `build.rs`; crates.io's release dates of `ptts`, `xn` and `tokenizers`, read on 2026-12-23; the file list of `onnx-community/phonon-31m-en-ONNX` as recorded on 2026-12-23; the measurements of 2026-12-23 on the development Mac; BUILD.md sections 2.8, 2.16, 4.1, 4.2, 4.3, 4.4, 4b.3, 6.6 and 7 and its revision log entry of 2026-12-23 from `amend/phonon-voice`.

## D102. Routes are open names, and everything saved says its format

- Date: 2026-12-23
- Status: accepted (the owner's answer of 2026-12-23 to "Core definitions: fix the three stuck parts now, or after version 0.1?": "you canf ix the 3 stuck parts"; the details are Claude's)
- Decision:
  - **Routes.** `Route` is any name that matches `^[a-z][a-z0-9-]{0,30}$`, not one of five. The five stay as constants with their proper names. A route nobody here knows is read, kept, shown by its own name and refused when a job asks for it, as a route with no driver is today. What a route may do is not read from its name: permission tiers stay the same for every route.
  - **Saved things.** Each carries a format number. An older format is brought up to today's when read. An ordinary save never writes over an unknown one; only a forget, an age limit or a newer plan usage does. A release writes a new format only when the release before it could already read it, except for what the old format cannot hold. Samples of every format stay in the tests.
  - **Databases.** A database says which older Eileen may still open it. A change older statements do not notice does not lock the previous release out, unless a forget or an age limit must reach what it adds.
  - **Between computers.** WP12 gives Mesh's messages a version of their own, apart from the link's, and machine ids apart from keys. A computer names its routes with `Route`.
- Why:
  - The public ACP registry listed 46 agents on 2026-12-23, and the owner wants any AI to plug in. With a closed list, one job run by a new agent made the whole saved row unreadable to a build without it, and each new agent needed a change to a pinned contract.
  - Both changes are free while nobody has saved jobs, and need a migration of people's data later.
  - Declined: a list with an "other" member. The same route then has two forms, and code that matches on "other" breaks when a name moves into the list, a trap of the enums in the AWS SDK for Rust.
  - Declined: letting an older Eileen open any newer database, as Codex does. It is simple, but a change the older one cannot work with then damages the file.
- Consequences:
  - The compiler no longer lists every place that treats routes one by one. There were four: `worker_for` and `brain_for` refuse what they do not know, and `display_name` and the console's own name for a route fall back to the route's name.
  - A mistyped route in the settings is a valid name. WP7's settings check must say so, with the setting's line, when a configured route has no driver.
  - The brain's tool schema gives the known routes as examples and no longer as the only values; the dispatcher refuses an unbuilt one, as it did.
  - An older Eileen that updates a row a newer one wrote loses fields it does not know, if the format is the same. A field that must survive that, or that changes what the others mean, gets a new format.
  - The core does not yet show the jobs it passed over; the store logs how many. WP1 shows them when it loads saved jobs.
- Source: `Method` in the [`http`](https://github.com/hyperium/http/blob/fcb93d90bb/src/method.rs) crate (constants over an open name, short ones held inline); the ACP registry's [`agent.schema.json`](https://github.com/agentclientprotocol/registry/blob/5b7d69eb1c/agent.schema.json) (the rule for an id) and its [published list](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json), whose longest id is 18 characters; Zed's [`AgentId`](https://github.com/zed-industries/zed/blob/0608a2c2d0/crates/project/src/agent_server_store.rs); smithy-rs' [`ClientEnumGenerator.kt`](https://github.com/smithy-lang/smithy-rs/blob/e3f32f4ffc/codegen-client/src/main/kotlin/software/amazon/smithy/rust/codegen/client/smithy/generators/ClientEnumGenerator.kt); Chromium's [`meta_table.h`](https://github.com/chromium/chromium/blob/f30270620c/sql/meta_table.h) (a version and the oldest compatible version); Codex's [`migrations.rs`](https://github.com/openai/codex/blob/11be221f5a/codex-rs/state/src/migrations.rs) (`ignore_missing`); Kubernetes' [deprecation policy](https://kubernetes.io/docs/reference/using-api/deprecation-policy/) (read a format one release before writing it).

## D103. Eileen keeps the person's notes in her own format, and Claude's is one rendering of it

- Date: 2026-12-23
- Status: accepted (the owner's answer of 2026-12-23, "yes thats fine", to "should Eileen keep your notes in her own format? I'd say yes, because then any AI can use them and you're not tied to Claude."; the details are Claude's); amended by D106 (one ask covers every AI, in place of a yes for each)
- Amends: D77 (the person's notes no longer live in the claude CLI's own format; its rules on who writes, reads, sends and forgets them are unchanged)
- Decision:
  - **Whose format.** The notes about the person (`user`, `feedback` and `reference`) are Eileen's own, in a format with a version number (D102). The hub folder in Claude's format, and later `person.md` for other routes, are renderings that Eileen's writer makes from them. A rendering can be deleted and made again.
  - **v0.1.** The hub is written in Claude's format as planned, and slice S1 does not change. WP7 puts Eileen's own notes behind it.
  - **Proof.** After v0.1, a second route must read the same notes before this counts as done.
  - **Unchanged.** Only Eileen's writer writes the person's notes. Another AI gets them only after a yes for its route, and never a line marked "keep this one local". A repository's `project` notes stay as D77 has them.
- Why: With Claude's format as the only copy, a change by its vendor, or a move to another AI, puts what Eileen knows of the person at risk. Declined: keeping Claude's files as the source and converting them for each other AI. What Claude's format cannot say would then be lost for all of them.
- Consequences:
  - A forget must reach Eileen's own notes and every rendering of them. WP7's forget test covers both.
  - An edit the user makes in a rendered file is taken in by Eileen's writer and never lost to the next rendering. WP7 designs how, after reading how other projects do it.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md#2026-12-23), entry of 2026-12-23; D77 and D102; BUILD.md section 2.10, item 15.

## D104. An AI that Eileen cannot stop before each action works on a copy

- Date: 2026-12-23
- Status: accepted (the owner's answer of 2026-12-23 that an AI does not have to ask permission, "thats fine", read back as "they can work freely on a copy of your files, and nothing touches your real files until you accept it", with no objection; the details are Claude's)
- Decision:
  - A worker whose actions Eileen cannot check before they happen gets a separate copy of the files. Nothing it does there reaches the user's own files until the user accepts the result.
  - Which way a worker runs comes from a test Eileen runs on it, never from what the worker says of itself. A worker that has not passed works on a copy.
  - The copy covers files only. Everything else, such as sending, buying, publishing or signing in, keeps the tiers of BUILD.md section 2.12. A worker that could do such a thing unchecked is not started until its way there is closed.
- Why: Most agents do not offer a check before every action, and refusing them would leave Eileen with few AIs. A copy keeps the user's files safe without a question at every step. Declined: trusting an agent's own claim that it asks first.
- Consequences:
  - Claude is unaffected: its hooks stop each action before it happens, so its jobs run as they do today.
  - Screen drivers stay under D97. They act on the screen and not on a folder, so a copy does not contain them.
  - A git worktree is a copy of a repository's files, but it does not stop a program from writing elsewhere. The first such worker needs a fence around its folder and network too, designed when it is built.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md#2026-12-23), entry of 2026-12-23; D40, D97 and D102; BUILD.md sections 2.5 and 2.12.

## D105. An outside agent the user connects may use Eileen's desktop and app tools, under Eileen's own controls

- Date: 2026-12-24
- Status: accepted (the owner's "Yes that's fine" of 2026-12-24 to "Should outside agents be allowed to use Eileen's desktop and app tools?", and "Merge it" the same day after a summary of this amendment, with the stop changed as the owner asked; the details are Claude's); amended by D109
- Amends: D86 (the caller checks gain one more kind of caller; the rules for the others do not change)
- Decision:
  - **Who.** An outside agent is any program that speaks MCP and that Eileen did not start: Codex, Claude Code, an editor, a script. The user connects each one: Eileen asks once, and after the user's own yes shows the entry to paste into that agent's settings, with a key of its own. Without that yes it can do nothing.
  - **What it gets.** Two levels, each with its own yes. *Actions*: open apps, files and pages, arrange windows, and control media, sound and Resolve's timeline and renders. No Eileen model runs for these, so they are quick and cost no plan. *See and control*: the rest of the desktop and app tools, which read the screen, click and type. Actions is built first.
  - **What it never gets.** Answering an approval, Eileen's settings, notes, ledger and learned skills, the other jobs, and starting a worker.
  - **The same controls.** Every call passes the dispatcher and the desktop server, so the permission tiers, the refusals (passwords, blocked keys, private windows), the consent for each app, the one input lock, the journal and undo hold for it as they do for Eileen's own workers. A risky step asks the user, in a sentence that names the agent. A web page asks once for each agent and site.
  - **Stop.** One "stop" from the user reaches Eileen's own jobs, every handoff (D97) and every connected agent at work. Eileen closes its tools to the agent at once, then tells the agent itself to stop the way the user would, by its Stop button or by writing "stop" in its chat. It ends no program for this, as it does when a screen driver goes on: the owner trusts the agent to stop when told, and its app may hold other work. Where Eileen cannot reach the agent's stop or see that it worked, it says so.
  - **Local only.** The agent starts `eileen-shim` on the same computer. Eileen opens no network port for this, and never writes another program's settings.
- Why: Eileen is meant to be plug and play with any agent, and a tool only Eileen's own sessions can call is not. The rule that blocked this was made for the owner's Claude sessions, before any tool was meant for others. NOCA, Peekaboo, Playwright's MCP server and Windows-MCP all let an outside agent act on the computer. In NOCA, only the controls in the program that acts hold for every agent, while its approvals hold for its own loop alone; Eileen's already sit in the program that acts.
  - Declined: all tools on at once with no question, as Windows-MCP does over stdio. One yes for each agent costs a few seconds, and it is the only moment the user learns that what the agent sees goes to that agent's maker.
  - Declined: leaving the asking to the agent. Codex can ask before a tool runs, but the user can turn that off, and it says nothing of the target Eileen sees.
  - Declined: telling agents apart only by the program that connects, as Peekaboo's bridge does by its signer. Agents that run in Node or Python would all be one program. The key says which agent, and the HUD shows the program that used it first.
  - Declined: giving these tools to the `session` role. The plugin puts that role in every Claude session of the owner's, with no question for each.
  - Declined: asking before every page, and never asking. The first would interrupt all day, and an outside agent has its own way to the web anyway. The second would let a page it read open others in the browser the user is signed in to.
  - Declined for now: an HTTP server. Any page or program on the computer can try a local port, and Codex and Claude Code both start MCP servers over stdio.
- Consequences:
  - This is consent and a record, not a wall against malware. A program running as the user can already move the mouse itself, and one that takes an agent's key gains that agent's level. BUILD.md section 7 lists what stays open.
  - At See and control, what is on the screen goes to the agent's maker under the user's own account there. The question says so before the yes.
  - The names and arguments of these tools become something others build on. They are documented, and change only by addition.
  - BUILD.md gains section 2.19 and work package WP16 in section 6.17. The contracts change in WP16's own amendment. Slice S1 stays first.
- Source: [Owner direction of 2026-12-24](OWNER-DIRECTION.md#2026-12-24); [NOCA](https://github.com/NVIDIA/NOCA/tree/0807956d52a0da2664259973ceb5d1e9122dd00f/controllers) at 0807956 (`controllers/`); [Playwright's MCP extension](https://playwright.dev/mcp/configuration/browser-extension) and playwright-core 1.66.1 (`extensionContextFactory`: a token for each browser profile); 1Password's [SSH agent](https://www.1password.dev/ssh/agent/security) and [CLI](https://www.1password.dev/cli/app-integration-security) (the prompt names the calling program, and a yes lapses); Peekaboo 4.11.1's bridge (`docs/bridge-host.md`); [Windows-MCP 0.8.5](https://pypi.org/project/windows-mcp/0.8.5/); [Codex's MCP settings](https://learn.chatgpt.com/docs/extend/mcp?surface=cli); the official TypeScript MCP SDK as bundled in playwright-core 1.66.1 (a request has 60 s by default); all read 2026-12-24. BUILD.md sections 2.5, 2.6 and 2.12.

## D106. One ask at the start covers private sources and the person's notes, for every AI

- Date: 2026-12-23
- Status: accepted (the owner's words of 2026-12-23 that Eileen gives one initial ask whatever AI is connected, and "i gowith your recommendation" to "should the one question at the start also cover the personal notes Eileen keeps about you? I'd say yes"; the details are Claude's)
- Amends: D77 and D103 (their yes for each route before it gets the person's notes)
- Decision:
  - **One ask.** Eileen asks once, at the start, whether the AIs she runs may read the private sources the user connects and the notes about the person. The yes holds for every such AI and source, connected then or later. Before it, no connected private source is read and no notes go to another AI.
  - **Made to be read.** The ask stands alone, in plain words, with nothing ticked beforehand. It names the notes and the kinds of sources, says that what an AI reads goes to that AI's maker, and says that the yes covers AIs and sources connected later. Only the user's own input answers it.
  - **After a no.** Eileen goes on without them and does not ask again. The user can say yes later in the settings.
  - **Connecting later.** Connecting an AI or a source is still the user's own act, and nothing is connected by this yes. When one is, Eileen says in one line what it can now read or who can read it, and how to turn that off. That is a notice, not a question.
  - **Turning off.** The user can turn off one source or one AI at any time. `learning.person_view.<route>` is the switch for the notes: unset, it follows the ask.
  - **Unchanged.** A line marked "keep this one local" never leaves the computer. Only Eileen's writer writes the person's notes. D79's class rules can narrow what each route gets. An outside agent that connects to Eileen's tools never gets the notes (D105).
- Why: The owner wants one question that is read, not one for each AI. A question that keeps coming back gets a yes without being read. Declined: a yes for each AI, as D77 and D103 had it. It would tell the user at the time which company is added, which the notice now does.
- Consequences:
  - A yes given once also covers a company the user had not thought of then. The ask says so, and the notice names it when it is connected.
  - The ask covers only what it names. Native memories shared with a vendor, a vendor's cloud, the user's own Claude notes and the setting for reviewing notes keep their own questions (BUILD.md section 2.10, item 15).
  - v0.1 does not change: it has one AI and no such source. The first package to add either builds the ask, and a user who set Eileen up earlier is asked once then.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md#2026-12-23), entry of 2026-12-23; D77, D79, D103 and D105; BUILD.md sections 2.10 item 15, 2.11, 2.12 and 3.3.13.

## D107. The core judges call speech by the capture frames a turn was heard in

- Date: 2026-12-23
- Status: accepted (WP1, from `amend/call-frame`, before the core judges calls by frame; the owner's standing rule applies)
- Amends: D81 and D98 (what the speech pipe's events say: `SpeechStarted` and `EndOfTurn` now name their own frames, however late each is sent)
- Decision:
  - **The turn's frames.** `SpeechStarted` carries `frame`, the `seq` of the Audio frame its turn's ID was minted at, and `EndOfTurn` carries `frame`, the `seq` of the turn's last frame. Both are required: a missing frame must not read as "before every call".
  - **The call's frames.** On `MicInUseElsewhere` the core sends `AudioCmd::MicElsewhere`, and the audio component answers with `VoiceEvent::MicElsewhereAt`, stamped with the next frame it will capture and sent in order with the events it forwards. The core keeps the spans from 16 frames before each take's stamp to its release's stamp, at most 32, the oldest two merging.
  - **The rule.** A turn is call speech when any frame from the recognizer's pre-roll before its start's frame to its end's frame meets a span, whatever order its events arrive in. The rule by arrival stays beside it: a start or end that arrives while another app holds the microphone is call speech too.
  - **Until it is measured.** The outbox's late mark (a start held 8 frames or more says `replayed`) stays until the time from a real grab to its stamp is measured on each OS.
- Why: The core marked a turn as heard during a call by when its events arrived, but the speech process can hold a start behind an earlier turn's late words, for room in its outbox, or in a ring replay. So call speech could arrive after the call as if live, and a command said after a call could arrive behind a late end and be dropped. Only the audio component knows the capture frame of a grab, and it forwards the speech process's events in the same task, so a frame it stamps comes before every event caused at or after it. A review of the first design found that judging by the start's frame alone lost speech that ran into a call and ignored the recognizer's 10 frames of pre-roll, so the rule judges the whole span, which needs the end's frame too. Declined: the same answer on `PlaybackEvent`, which the audio component already sends, since this is about listening and the recorder already keeps voice events in order.
- Consequences:
  - The core's wiring (`eileen_core::call_frames`) follows in its own pull request; until then the audio component logs `MicElsewhere` as not served yet and the core ignores `MicElsewhereAt`.
  - A turn whose end arrives before the take's stamp is judged without that call, and a stamp later than the 16-frame guard misses speech in between. Each OS's latency is measured before `TAKE_GUARD` is set from it and the late mark goes.
  - Recorded inputs and simulator regressions name both frames.
- Source: BUILD.md sections 2.8, 3.3.3 and 3.3.7; D81 and D98; the review of `wp1/call-by-frame`; Home Assistant's [`audio_input.py`](https://github.com/home-assistant/core/blob/825424ff94/homeassistant/components/assist_pipeline/audio_input.py) (stream position), LiveKit Agents' [`audio_recognition.py`](https://github.com/livekit/agents/blob/9592e041/livekit-agents/livekit/agents/voice/audio_recognition.py) (wall-time start) and Pipecat's [`function_call_user_mute_strategy.py`](https://github.com/pipecat-ai/pipecat/blob/bf3cf086/src/pipecat/turns/user_mute/function_call_user_mute_strategy.py) (mutes by arrival).

## D108. The system's own check of the person can answer an approval

- Date: 2026-12-24
- Status: accepted (the owner's "I should approve it with Touch ID" of 2026-12-24, spelling tidied, to the question whether the yes to an agent on another computer should be Touch ID or a button in a window; the details are Claude's); amended by D109
- Amends: D43 and D51 (which forms of the user's input answer an approval) and D96 (how a request from another computer is answered)
- Decision:
  - **One more form.** Beside the click, the hotkey and the action word, the system's own check of the person answers an approval: Touch ID or the Mac's password, Windows Hello, polkit. It answers whatever a click could, a change of a Safety setting included, and records `ApprovalSource::PersonCheck`.
  - **One check, one question.** A check passed for one question is the yes to that question only. An earlier one never counts, nor does the finger that has just unlocked the screen.
  - **Asked by whoever holds the question.** The core, or the Mesh node at home, asks for the check itself, in a sentence that Eileen's code built, and hears the answer from the system alone. The whole request stands in Eileen's own window or terminal at the same time, and one that does not fit the sentence is never cut.
  - **Opened by the person.** The check opens only when the person opens it on the request, so no agent chooses the moment. One is open at a time on a computer, whichever of Eileen's programs asks, and for two minutes at most; the request itself waits as long as any other. Only a yes or a no ends it before that: a try not recognized, a closed window or an error is no answer.
  - **Agents on another computer.** Their requests are answered by this check and by nothing else, on the person's own computer. If that computer cannot ask, the agent hears a no at once and is not kept waiting. After three denials in a row its requests are refused without a question, until the person lets it ask again.
- Why: A request from another computer reaches the person before the Mac has a HUD, hotkeys or a voice approval, and none of them says who is there. The system's check does. Its window belongs to the system, and it takes a finger or the account's password.
  - Declined: a button in a window of Eileen's. A program that moves the mouse can press it, and an agent that controls the screen is one.
  - Declined: a word typed in the terminal. A program that can write to the terminal can type it.
  - Declined: the check for every approval on the person's own computer. A physical click is quicker there and stays.
  - Declined: a check that opens by itself with each request. The agent would choose when and how often, a finger meant for `sudo` could answer it, and desktop work would stop each time. polkit asks its callers for the same: only for an event that stems from something the user did.
  - Declined: one check that opens a few minutes of yes, as `sudo` does. A yes that lasts is a choice of its own, never a side effect of answering one question.
- Consequences:
  - `eileen-platform` gains the trait `PersonCheck` with a fake. The Mac's implementation comes first, with WP12's requests. Windows and Linux follow, and until then a request that has only this answer is refused there.
  - It shows that somebody who can unlock this account said yes. It does not show that they read the words. What a program that runs as the user could still do is a risk that BUILD.md section 7 names: a window that looks alike, the request covered in the terminal, code put into Eileen's own process, a known password typed into the system's window.
  - **macOS**: a context that passed once lets the next question pass unasked, so each question takes a new one, kept until its reply. An empty text ends the program. Asking whether the check is available from inside a reply can hang.
  - **Windows**: ask whether Windows Hello is available before asking for it, or the request can hang. A desktop program has to say which window the check stands before. Its answer does not say whether the person said no or closed the window, so either one leaves the request open, and Eileen's own window has the no. We found no call that closes the check's window, so a question there counts as open until that window has gone, and what is passed after its time is dropped.
  - **Linux**: polkit shows the text of an installed policy file and never Eileen's words, and a rule on the machine can say yes without asking anybody, so Eileen checks that the action asks before it relies on it.
  - The desktop server sends no input and acts on no element while a check is open, which a lock file tells it, since the core and a Mesh node are two programs. It never touches a window in which the system asks for the person's finger or password.
  - To measure with the Mac's implementation: how much of a long sentence the window shows, and whether a program can type into its password field. If one can, Eileen asks for the finger alone where the Mac has a sensor in reach.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md#2026-12-24), entry of 2026-12-24; read in code on 2026-12-24: robius-authentication ([`sys/apple.rs`](https://github.com/project-robius/robius/blob/f5dec09145dfee714387d0c9e92cd872a9d292dc/crates/authentication/src/sys/apple.rs), [`sys/windows/mod.rs`](https://github.com/project-robius/robius/blob/f5dec09145dfee714387d0c9e92cd872a9d292dc/crates/authentication/src/sys/windows/mod.rs), [`sys/linux/mod.rs`](https://github.com/project-robius/robius/blob/f5dec09145dfee714387d0c9e92cd872a9d292dc/crates/authentication/src/sys/linux/mod.rs)), Bitwarden ([`biometric/src`](https://github.com/bitwarden/clients/tree/6fdd01bf2bdcee11012e77942ebdff66062b3296/apps/desktop/desktop_native/biometric/src)) and Secretive ([`AuthenticationHandler.swift`](https://github.com/maxgoedjen/secretive/blob/4a5439939ac42916ed1470f2c5a236a11737004a/Sources/Packages/Sources/SecretAgentKit/AuthenticationHandler.swift): one window at a time, Cancel named Deny, a taken back question closes its window), polkit ([`polkitauthority.c`](https://github.com/polkit-org/polkit/blob/d19a62d5f94add1beb325fe29e5fba4fb5e9f126/src/polkit/polkitauthority.c#L883): interaction only for something the user did); Apple's [LAContext](https://developer.apple.com/documentation/localauthentication/lacontext); BUILD.md sections 2.5, 3.4 and 6.13.

## D109. For a while, the user can allow everything

- Date: 2026-12-24
- Status: accepted (the owner asked for it on 2026-12-24, confirmed how it is turned on and chose which limits stay; how it works is Claude's design)
- Amends: D14 and D29 (tier 3 could never be lifted), D43 and D51 (what a call above tier 1 needs), D95 (its line on private people and on anti-bot barriers holds everywhere but in this mode), D96 and D108 (what the home answers to a request from another computer) and D105 (what an outside agent that the user names in this mode is not refused)
- Decision: The full rules are BUILD.md section 2.20.
  - **What it does.** For one task, one computer or named paired computers, and for one hour unless the user says otherwise, Eileen asks nothing and refuses nothing. What a call is stays sorted as ever; only what follows changes, in one table.
  - **Whose switch.** Only the system's check of the person turns it on (D108), for a question that the user's own act brought up, and with the finger alone where the computer has a sensor and knows a finger. While that sensor cannot be used, the question is refused and no password takes its place. It is off after a restart, always seen while on, and turned off at once and without a check.
  - **Two limits**, both the owner's choice. No agent reaches the mode's own switch or its log, which Claude reads as Eileen's own windows, data folder and program files, and wiping the home folder or a whole disk needs the check again each time. Two others that Claude proposed are not in it: the vendors' sign-in files, and the rule against tracking down private people and solving "are you human" tests. In the mode those are left to the agent's own judgment.
  - **On record.** Every call it lets through is recorded with the tier it has. It leaves no grant, no setting and no skill behind.
- Why: The owner, spelling tidied: "with bypass permissions, there may be gaps that models cannot accomplish due to passwords etc., but Eileen should be able to fully allow anything and act fully capable at our choice". Other ways:
  - Declined: the claude CLI's own bypass in place of the mode. It has to be allowed when a session starts, so one that runs already cannot enter it, and it covers one vendor. A session that starts under Eileen's mode enters it as well, for as long as the mode lasts and with Eileen's guard in front of every call, because the CLI refuses more than the two limits otherwise.
  - Declined: relaxing tiers one by one in the settings. A setting outlives the moment it was wanted for, and a model that edits settings would reach it.
  - Declined: a permit with an end time, given to another computer. "Off" could not reach it over a cut link.
- Consequences:
  - The table of what is allowed is kept apart from the rules that sort calls, so desktop control keeps its rules. The shell parser and the path classes also say two things that change no tier: whether a call wipes, and whether it touches the switch or the log.
  - With everything allowed, only an agent's own judgment stands between a page that misleads it and the user's files, accounts and money. The mode says so when it is turned on.
  - `eileen mesh serve` gets it first, since the core's own permission gate is not built.
  - Windows and Linux can have it once their check of the person is built.
- Source: [OWNER-DIRECTION.md](OWNER-DIRECTION.md#2026-12-24), entries of 2026-12-24; read in code on 2026-12-24: Codex ([`shared_options.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/utils/cli/src/shared_options.rs), [`approval-presets`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/utils/approval-presets/src/lib.rs)), Gemini CLI ([`yolo.toml`](https://github.com/google-gemini/gemini-cli/blob/65067659da4db7a7f354379b7aa118b3cf2b749a/packages/core/src/policy/policies/yolo.toml)), Zed ([`tool_permissions.rs`](https://github.com/zed-industries/zed/blob/51241d4560e98778bbf56a645655652b45993e96/crates/agent/src/tool_permissions.rs)), Happy ([`permissionMode.ts`](https://github.com/slopus/happy/blob/ec72c10f565fe8bfbb703b9dd8f93fa2b55c1a33/packages/happy-cli/src/claude/utils/permissionMode.ts)), browser-use ([`session.py`](https://github.com/browser-use/browser-use/blob/68dd14f0b5203a086dac0f50acee6b3322e4bd7f/browser_use/repl/session.py)), Skyvern ([`context_manager.py`](https://github.com/Skyvern-AI/skyvern/blob/689a01adb40399a9b9552e5198ac11a9858aab5d/skyvern/forge/sdk/workflow/context_manager.py)) and Playwright MCP ([`config.d.ts`](https://github.com/microsoft/playwright-mcp/blob/5c51bcf7ed3e6125c0980dffa02faf5257677779/config.d.ts)); what was taken from each and what is better here is in [WP12-mesh.md](wp/WP12-mesh.md#prior-art); Claude Code's [permission modes](https://code.claude.com/docs/en/permission-modes) (read 2026-12-24).

## D110. Codex is stopped by its own hook, which calls Eileen's guard

- Date: 2026-12-24
- Status: accepted (WP12, from `amend/codex-guard`, before the Codex driver is built; Claude's design, and the owner's standing rule applies)
- Amends: D96 (two things that it asks of every session cannot hold for Codex. One is "no vendor setting sources", since Codex always reads the user's settings. The other is "Eileen's `approve` permission tool", which a Codex session does not have: its hook calls `guard`, and Eileen then asks the person itself.)
- Decision: The full rules are BUILD.md section 3.3.8.
  - **The same door as Claude's.** Eileen gives each Codex it starts one hook. Before every call the hook calls `guard`, a tool of Eileen's, and waits for the answer. The rules that judge Claude's calls judge these too, a denial reaches the model in Eileen's words, and a call that needs the person's yes asks for it as one of Claude's does. When the hook fails, Codex stops the call.
  - **Only the hook calls it.** No list shows `guard` to a model, and a call with the id that Codex puts on a model's own calls is refused.
  - **A hook that drops out is noticed.** Codex passes over a hook that it does not trust, and says nothing. So a session begins only when Codex lists Eileen's hook for that very thread as trusted and on, and no other hook that could change a call after it. A command, a patch or a call of an MCP tool that starts without having been let through ends the session.
  - **What Codex asks by itself** is answered at once from that decision, for that one call. No answer lasts, writes a rule or changes a setting.
  - **Its sandbox is a second wall and never the judge.** The hook does not say whether a command will leave the sandbox, so the tiers judge each as if there were none.
  - **Tried before it is offered** (D104). A computer offers Codex only after the program installed there has obeyed the guard in a trial. Eileen plays the model in it, on the same computer, so it takes no account and no tokens. A hook of a user's own and a server of the project's stand ready there, and neither may run. The oldest Codex that counts is 0.175.0. There is no newest, since a new one comes out about every week and the trial decides.
  - **The user's Codex settings.** Eileen opens none of these files and writes none, as D96 says. Codex itself always reads them, and its app server has no switch that leaves them out. So each session switches off by name what would act beside the guard or outlive the session: the user's own hooks and `notify` program, subagents, apps and plugins, memories, goals, web search, the tool that makes pictures, typing into a program that runs, a command's request for more rights of its own, and the tool with which a model proposes changes to the settings. It also says itself what a command gets of the environment, since a rule of the user's could take away what keeps git from starting a repository's programs. The rest stays as the user set it: the model and its provider, their own `AGENTS.md`, skills, command rules, the MCP servers (a call of their tools asks), the shell's start files, and what an administrator set. Before a session begins, Codex has to show that all this holds. One of its answers has the whole of the user's settings in it. Eileen takes from it what the session set, and neither keeps nor logs the rest.
  - **A project's own Codex settings count for nothing**, like a repository's Claude settings (BUILD.md section 2.5). In a repository that the user trusts, Codex would start the servers that the repository's `.codex/config.toml` names, and no hook sees that. So each session marks its own folders as untrusted, for itself alone, under the name by which Codex itself knows them. Codex then leaves out the repository's `AGENTS.md` as well, so Eileen reads it and hands it to the model, as text from outside together with a word on what it is.
- Why: Claude's hooks let Eileen stop a call before it runs. One of Codex's hooks can do the same: it calls a tool, waits as long as a person takes and, since 0.173.0, stops the call when it fails. So one set of rules holds for both, and nothing depends on what Codex chooses to ask. Other ways:
  - Declined: to answer only what Codex asks, as Happy, Paseo, vibe-kanban and the ACP adapter for Codex do. Inside its sandbox Codex runs commands without a question, and one `allow` rule in the user's files lets a command out of the sandbox without one ([`exec_policy.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/core/src/exec_policy.rs#L494-L516)).
  - Declined: `codex exec`. It refuses whatever it would have to ask about ([`exec/src/lib.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/exec/src/lib.rs#L2757-L2853)).
  - Declined: a hook that starts a program. That is one more process for every call, started through a shell, with a token within its reach.
  - Declined: Codex's dynamic tools in place of Eileen's MCP server, as [the harness study](research/2026-12-harness-internals.md) suggests (A10). A hook cannot call them.
  - Declined: a Codex folder of Eileen's own, which would leave the user's settings out. Nobody is signed in there, and Eileen copies no sign-in.
  - Declined: to turn off a project's servers one by one, by their names. Eileen would have to read the project's settings just as Codex does, and the project's hooks and command rules would still count.
  - Declined: Codex's `--dangerously-bypass-hook-trust`. It trusts every hook, the user's own too.
- Consequences:
  - The contracts gain the tool `guard` with `Guard` and `GuardShell`. A worker's commands and events and Mesh's messages stay as they are.
  - A tool that Eileen does not know by its name is refused, so a new Codex can lack one until Eileen's table has it.
  - On Windows Codex runs PowerShell, so every command there asks until Eileen can read PowerShell.
  - Where an administrator has set a `PreToolUse` hook, Eileen starts no Codex: it cannot turn that hook off, and such a hook could change a call after the guard judged it.
  - Of a repository's instruction files Eileen hands over those that Codex reads by default, `AGENTS.override.md` and `AGENTS.md`. Other names that the user has set for them in Codex are unknown to Eileen.
  - The user's own MCP servers start with a session of Codex's, while one of Claude's has none of them. To switch one off, Eileen would need its name, and Codex gives the names only together with all of the user's settings, from which Eileen takes nothing but what it set itself.
  - In the bypass mode (D109) the guard lets each call through and the driver says yes to what Codex asks about it. No setting of Codex's changes for it, so what a command rule of the user's own or an administrator forbids stays forbidden there.
  - None of this has been tried with a real Codex. The trial shows, without an account, what the program does. What only a signed-in one can show, such as how many requests to the model a long wait for a yes costs, waits for a first run on the owner's plan, after their yes.
- Source: BUILD.md sections 2.5, 2.10, 2.12, 2.20, 3.3.8, 3.3.9 and 6.13; D96, D104 and D109; read in code on 2026-12-24: Codex ([`registry.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/core/src/tools/registry.rs#L1265), [`mcp_runner.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/hooks/src/engine/mcp_runner.rs), [`pre_tool_use.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/hooks/src/events/pre_tool_use.rs#L216-L283), [`config_rules.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/hooks/src/config_rules.rs), [`discovery.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/hooks/src/engine/discovery.rs#L998-L1005), [`loader/mod.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/config/src/loader/mod.rs#L427-L499), [`mcp_tool_call.rs`](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/core/src/mcp_tool_call.rs#L1580-L1592)), Happy ([`codexAppServerClient.ts`](https://github.com/slopus/happy/blob/ec72c10f565fe8bfbb703b9dd8f93fa2b55c1a33/packages/happy-cli/src/codex/codexAppServerClient.ts)), Paseo ([`codex-app-server-agent.ts`](https://github.com/getpaseo/paseo/blob/bc15df20e4a9a95697404548427af2f5954cad1c/packages/server/src/server/agent/providers/codex-app-server-agent.ts)), vibe-kanban ([`client.rs`](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6589abe3ee11d090fc1abd506bc39272/crates/executors/src/executors/codex/client.rs)) and the ACP adapter for Codex ([`CodexApprovalHandler.ts`](https://github.com/agentclientprotocol/codex-acp/blob/17f365649b0fdda2a473268d67d3b62ad8539430/src/permissions/CodexApprovalHandler.ts)); what was taken from each and what is better here is in [WP12-mesh.md](wp/WP12-mesh.md#prior-art).

## D111. An agent gets a copy of the repository, and nothing goes that is not kept

- Date: 2026-12-25
- Status: accepted (WP12, from `amend/mesh-folders`, before its code is built; Claude's design, and the owner's standing rule applies. The owner may want two parts otherwise and is told of them: a start from another computer in their own files, the checkout itself or a folder without git, asks them first, and a question about a repository's hooks offers, as a choice of its own, a yes for all of them until the job ends)
- Amends: D77 (a repository's own instruction files were to reach coding jobs through `--add-dir`; Eileen reads them herself, as D110 has it for Codex)
- Decision: The full rules are BUILD.md section 2.5, "Work folders", and section 2.12, "Git runs code too".
  - **A copy.** In a git repository, an agent started from another computer works in a worktree of its own, on a new branch from the commit that is checked out there. A start that wants the checkout itself, or a folder without git, asks the user at the home like any tier 2 call. `eileen run` keeps its rule, by which one coding job alone works in place and several work in copies. Both use the same code.
  - **Eileen starts no program of the repository's** while she makes, looks at, keeps or clears a work folder. When she merges an agent's branch into the user's checkout, the user's filters run and hooks do not.
  - **Nothing goes that is not kept.** A copy with anything new in it goes only on request, never by its age. Eileen ends its agents first, moves it aside, looks at it there, and keeps for 90 days what nothing else holds, in a folder that only the user can read and may delete before. Once its first file is gone, a clearing only goes forward. A request brings the work back as a new copy. So clearing a copy is tier 1, where it was tier 2: the AI decides when, and nobody is asked.
  - **Undo goes file by file.** A file that somebody else has changed since stays as it is and is named. In the user's own checkout only what the agent's file tools wrote goes back, call by call, because two states of a folder do not say who changed a file.
  - **Git says what came of the work**, and not the agent.
  - **What Eileen keeps lies in her own data folder.** The user's repository gets the branch and git's note of the copy, and nothing else.
- Why: Nobody sits at the other computer to see that an agent writes into files that are half done, or that a clean-up takes something. About half of the projects that were read have lost people's work, by their own issues and change logs, and mostly in one of three ways: a removal after a look that saw too little, an undo of the whole folder, or a timer. Git gives no warning either: `git worktree remove` deletes the files that git ignores without a word. Other ways:
  - Declined: a repository of the agent's own, as container-use makes ([`repository.go`](https://github.com/dagger/container-use/blob/3d952216c982ee5ce26fcb9205b4cdb82212f4f2/repository/repository.go#L129-L226)). The branch is then not where the user looks for it.
  - Declined: to clear by age. A weekly sweep of OpenHarness took worktrees that people had chosen to keep, with the `.env` files and databases in them ([#711](https://github.com/autonomous-ai/openharness/issues/711)).
  - Declined: an undo of the whole folder. By one report an undo in OpenCode, with the redo after it, wrote 15,232 files of a repository again, for a conversation that had changed none ([#53560](https://github.com/anomalyco/opencode/issues/53560)).
  - Declined: kept states as refs in the user's repository, as this plan had them. `git push --mirror` sends them along, and a folder without git can have none.
  - Declined: a detached `HEAD`, as Codex makes. Its commits are on no branch, so they go with the worktree.
  - Declined: the remote's default branch as the base, as Claude Code takes it. What the user has not pushed yet would be missing.
  - Declined: a yes before each clearing. An AI can give back whatever a tool asks it to confirm ([coder/xum #3950](https://github.com/coder/xum/issues/3950)), so only the user's own approval would count, which is the first remedy that this issue names. For clearing we take its third, to lose nothing: what is new is kept and comes back on request, so there is nothing to approve. For the checkout itself we take the first, because an undo there cannot tell everything that the agent changed.
  - Declined: to trust that the user's words asked for the checkout. Only the AI at the home says so, and nothing can check it.
- Consequences:
  - A copy is no fence. A program that an allowed command starts can write wherever the user can (D104).
  - The branches stay in the user's repository, so `git push --all` sends them along.
  - All copies share the user's stash and branches, as git's worktrees do, so a call that takes one of these away asks.
  - `Registry::checkout`, `SessionSpec` and the messages between two computers change with the code that needs it. Until then a node refuses a folder by name, as now.
  - Real use begins on Windows and Linux. On macOS an agent has no file tools before Eileen can tell there where a path leads.
  - Git itself was tried, at version 2.54.0 on macOS. No agent has worked in such a copy yet, and Windows and Linux were not tried.
- Source: BUILD.md sections 2.5, 2.12, 2.15, 3.3.18 and 6.13; D77, D96, D102, D104 and D110; read in code on 2026-12-25: Paradev ([`checkpoints.ts`](https://github.com/ParadevAI/Paradev/blob/e593fe57e33f9782ffc95aa4d2ba044650aae57f/packages/host-service/src/workers/tasks/checkpoints.ts#L727), [`save-uncommitted-changes.ts`](https://github.com/ParadevAI/Paradev/blob/e593fe57e33f9782ffc95aa4d2ba044650aae57f/packages/host-service/src/runtime/git/save-uncommitted-changes.ts#L61)), OpenHarness ([`worktreeDeletion.ts`](https://github.com/autonomous-ai/openharness/blob/da149ec3aba3202cd813ea3146dcdcbac33d272f/cli/src/lib/worktreeDeletion.ts#L100-L172), [`gitProject.ts`](https://github.com/autonomous-ai/openharness/blob/da149ec3aba3202cd813ea3146dcdcbac33d272f/cli/src/lib/gitProject.ts#L376-L550)), worktrunk ([`remove.rs`](https://github.com/max-sixty/worktrunk/blob/df715edf81dcbb4a0ba091bc919df9614bda360f/src/git/remove.rs), [`working_tree.rs`](https://github.com/max-sixty/worktrunk/blob/df715edf81dcbb4a0ba091bc919df9614bda360f/src/git/repository/working_tree.rs#L1269-L1335)), workmux ([`cleanup_tree.rs`](https://github.com/raine/workmux/blob/ed6f3ac961a3ffb132f547fbc3e72603a8322250/src/workflow/cleanup_tree.rs#L26-L56)), OpenCode ([`snapshot.ts`](https://github.com/anomalyco/opencode/blob/16cf4bee32b7d609fbd7e6116464d10e2fff60dc/packages/core/src/snapshot.ts#L107-L172)) and Codex ([`lib.rs`](https://github.com/openai/codex/blob/f8cc658d4616a071489aa0d2d67a04b57cb20412/codex-rs/worktree/src/lib.rs#L87-L149), [`git.rs`](https://github.com/openai/codex/blob/f8cc658d4616a071489aa0d2d67a04b57cb20412/codex-rs/worktree/src/git.rs#L164-L181)); what was taken from each and what is better here is in [WP12-mesh.md](wp/WP12-mesh.md#prior-art); Claude Code's pages on [worktrees](https://code.claude.com/docs/en/worktrees), [memory](https://code.claude.com/docs/en/memory) and its [environment variables](https://code.claude.com/docs/en/env-vars) (read 2026-12-25).

## D112. Eileen's own control of the screen stays small, and harder work goes to a model that drives it

- Date: 2026-12-25
- Status: accepted (the owner's answer of 2026-12-25 to whether the program that lets Eileen control real windows should be built next; which tools it has, which system comes first and the rest are Claude's)
- Amends: D21 (a part of the desktop server is built now, and the rest only when something needs it)
- Decision:
  - **What Eileen does herself.** Ten tools, each of which makes one direct call to the system or to an app's accessibility interface: see what is open, read a window's controls and the selection, wait for something to appear, press a control by its name, set a field, open an app, arrange, show and close a window, and set the volume. None of them moves the pointer, sends a key or takes a picture of the screen, so they work beside the user. When a press brings its window forward all the same, the user's window is put back, and such a press counts as one that needs the screen from then on.
  - **What goes to a driver.** A drawing, a drag, an app whose controls cannot be read and a long way through a program's windows go to Skydive or another model that drives the screen (D97).
  - **What waits.** The eight tools for the mouse, the keyboard and pictures keep their design, their contracts and the rules that are built. Each is built when something that Eileen has to do herself needs it, as dictation will need the one that inserts text.
  - **When and where.** Ahead of slice S1, on macOS first and then on Windows, and tried on GitHub's computers with windows that the tests open. What needs the owner's PC, the mouse, the keyboard or a picture stays behind S1.
  - **The same rules.** The tiers, the refusals, the consent for each app and the check that a control is still the one its caller saw hold as BUILD.md section 2.6 has them.
- Why: The owner wants work on the screen done by the models that are best at it, and some control in Eileen herself. A direct call takes a fraction of a second, uses none of a plan's allowance and can be checked. What lies past it is what whole products are built for. A handoff needs this control too: Eileen presses a driver's own Stop button and fills in its text field with it.
  - Declined: no control of her own. To open an app or to snap a window Eileen would have to wait for another company's model, on a plan that may have run out, and without a driver installed she could not do it at all.
  - Declined: all eighteen tools before S1. The mouse and keyboard half has to borrow the screen, needs the owner's PC to be tried, and is what a driver does better.
  - Declined: Windows first. The owner's main computer is a Mac (D90).
  - Declined: to use cua's driver instead of building this. It does the most of any open project we read, and since D21 it lists three tools by default and can be held to a reviewed list of them. But it fills in password fields, reports its use unless it is told not to, and would put a second set of rules beside Eileen's own. What it has found out about macOS is taken as ideas, with its source named.
- Consequences:
  - In an app whose controls cannot be read, Eileen can do nothing herself but arrange its windows, and she says so.
  - On macOS the text of a document is not set this way: its app would not take that for an edit, so it would neither save it nor ask about it. No app there says in a way that can be trusted that its work is saved either, so closing a window asks first unless its app is known to hold no documents.
  - On macOS a window on another desktop is listed, but it cannot be read or changed while it is there.
  - `eileen-platform` gains the trait `WindowControl`, `Automation::states` and `Grounding::app_id`, each with its fake.
  - On macOS the user has to allow Eileen under Accessibility in System Settings. Without it she sees which apps have windows and where, opens apps and sets the volume, and names the permission for the rest.
  - One call on macOS is not documented by Apple: `_AXUIElementGetWindow`, which says which window an element belongs to. If it goes away, Eileen matches by app and frame, and refuses when two windows fit.
- Source: [Owner direction of 2026-12-25](OWNER-DIRECTION.md#2026-12-25); BUILD.md sections 2.6, 2.18, 3.4 and 6.7; D21, D90, D97 and D105; read in code on 2026-12-25: cua's driver ([`ax`](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax), [`windows.rs`](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/windows.rs), [`set_window_frame.rs`](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_window_frame.rs), [`launch_env.rs`](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/apps/launch_env.rs)), Rectangle ([`AccessibilityElement.swift`](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/General/AccessibilityElement.swift), [`StandardWindowMover.swift`](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/WindowMover/StandardWindowMover.swift)) and Peekaboo ([`DetachedAXActionRunner.swift`](https://github.com/openclaw/Peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/DetachedAXActionRunner.swift), [`WindowManagementService+StateOperations.swift`](https://github.com/openclaw/Peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/WindowManagementService%2BStateOperations.swift)); [`open(1)`](https://keith.github.io/xcode-man-pages/open.1.html).

## D113. In quiet nobody needs her name: a small local model judges first, then the brain

- Date: 2026-12-26
- Status: accepted (the owner's answers of 2026-12-26: Eileen judges everything said to her or near her without the name, and a small yes, no or not sure model does it first, so that Claude's use stays low; how it is built, its limits and the bar for the model are Claude's)
- Amends: D42 and D51 (which unnamed speech reaches the brain, inside the conversation window and outside it), D67 (a quiet voice passes on a clear yes)
- Decision:
  - **A judge ahead of the brain.** What is said without the name, and is no command, reply or follow-up that the core knows by itself, goes to a small model on the computer. It answers no, not sure or yes. A no stays on the computer. A yes or a not sure goes to the brain, which can still find that it was not meant for Eileen.
  - **At all times, in quiet.** Inside the conversation window and outside it. During a call, and while a video or music plays, the name is needed as before.
  - **It fails toward today's rule.** With no judge installed or loaded the name is needed outside the window, and Eileen says so. A slow answer counts as not sure, and with three in ten the name is needed for a while.
  - **It approves nothing.** It says whether words reach the brain, never whether a step may run, whose voice it was or what the answer to an open question is.
  - **The model comes from a measurement.** Laya, Kev 0.8B and Strands Decider 2B are compared on the same sentences, and the bar they have to pass is in BUILD.md section 2.8. Nothing is downloaded to a user's computer before a yes.
  - **A setting.** `conversation.unnamed`: the judge first, every such turn to the brain, or the name as before.
- Why: On their first live run the owner had to say the name again and again, and asked why Eileen could not reason about who was meant. The local score cannot: it counts four features of the words, so most requests without the name fail it. The brain can, but asking it about everything said near a microphone uses up the plan, and sends other people's talk to its vendor. A small model answers the one question for free and keeps the clear cases at home.
  - Declined: everything to the brain. The owner chose it first and then asked for a cheaper way. It stays as a setting.
  - Declined: Jev, the hosted decision model the owner named. It runs only on its maker's servers, so it would need a key and a bill of its own, and everything said in the room would go to one more company.
  - Declined: a higher score instead of a model. More features and points would still not tell "can you open the window?" said to a friend from the same words said to Eileen; what was said before does, and reading that takes a model.
  - Declined: the score on every end of turn. The recognizer's process could rate each turn before it sends it, but every command would then wait for a rating that it does not need.
  - Declined: a wake word engine or a key to hold. Both are the name in another form.
- Consequences:
  - More of what is said in the room reaches the brain's vendor than before: every line that may have been for Eileen. What the judge says no to never does.
  - Until the speaker check is adopted, another person or a television in the room can start a turn. It can do what an unsure turn can do today, and steps that need a yes ask for one. Under the bypass mode, where nothing asks, words that only the judge could let through need its clear yes; what passes the local score there passes as before.
  - A question without the name waits for the judge, under 300 ms at p95, before it reaches the brain. Commands, replies and turns with the name do not wait.
  - The speech process takes up to 1 GB more memory once a judge is adopted, so the machine profile's plan leaves it out where memory is short.
  - Decision D42's two numbers stay the bar for the gate as a whole.
- Source: [Owner direction of 2026-12-26](OWNER-DIRECTION.md#2026-12-26); BUILD.md sections 2.2, 2.8, 2.12, 3.3.3, 4.7, 6.3 and 6.6; D42, D51, D62, D67 and D107; read on 2026-12-26: [smart-listening](https://github.com/mike-nott/smart-listening) (MIT; asks a decision model whether a line was a request for the assistant, or goes on with what it just said, with a threshold for each; without the name it asks only in the seconds after an answer), [Kev](https://github.com/jaredpalmer/kev), [Laya](https://systemonemodels.org/models/laya/), [Strands Decider 2B](https://huggingface.co/StrandsAgents/strands-decider-2B-hobson-v19), and the [Selective Attention System](https://arxiv.org/abs/2604.08412), a paper that decides on the device whether speech was meant for it, going by what was heard just before.

## D114. The advisory against zbus is ignored until its fix is 14 days old

- Date: 2026-12-27
- Status: proposed (Claude's recommendation; it merges only on the owner's yes)
- Decision: `deny.toml` ignores RUSTSEC-2026-0724, against every `zbus` before 6.9.0, and no other advisory. A new `bans` entry allows `zbus` below 6.9.0 only as a direct dependency of the five Linux crates that use it today (`eileen-dbus-linux`, `eileen-shell-linux`, `eileen-apps-linux`, `eileen-audio-linux` and `eileen-desktop-linux`), so the ignore cannot cover one that arrives any other way. Both come out in the pull request that moves the pin to 6.9.0 or later. That one can merge from 2027-01-09, 03:16 UTC, when 6.9.0 and the `zbus_macros` 6.9.0 it requires are 14 days old.
- Why: The advisory was issued on 2026-12-27, and since then `cargo deny --locked check` has failed on every pull request.
  - **The flaw.** Such a `zbus` stops reading from its connection at a message with a header field whose code it does not know, where the D-Bus specification says to ignore the field. So one message from a program that may send to Eileen ends that connection. The calls under way fail, and no signal comes any more. Nothing is read, changed or run through it.
  - **What Eileen loses.** `eileen-dbus-linux` connects again at the next call, and the tray comes back when the mute next changes. The mute hotkey does not: once the desktop has taken it, it is not registered again, so it is off until the next run, as the log says.
  - **Where it can happen.** The bus has to hand the field on. By the advisory dbus-broker does, and so does `dbus-daemon` before 1.13. Ubuntu 26.04, the reference desktop, has `dbus-daemon` 1.16.2, which should drop it: 1.14.10, Ubuntu 24.04's, did, as a signal sent with a field of code 42 reached another client without it. Ubuntu 26.10 [changed to dbus-broker](https://discourse.ubuntu.com/t/ubuntu-26-10-is-switching-to-dbus-broker/84060/). Eileen has no release yet, for Linux or for any other system.
  - **Why not 6.9.0 today.** Section 4.1's security-patch rule takes the oldest patched release on the locked minor line. The advisory lists none on the line of 6.5: the first is 6.9.0, four minor releases later. It requires `zbus_macros` 6.9.0 of the same day, which no advisory lists. `cargo xtask deps-age` holds back both. The choice was to widen the rule and its check to another line's fix and to what that fix requires, or to wait 13 days with an ignore. As in D89, the ignore changes no rule. Leaving the advisory to fail would keep every pull request from merging until then.
- Consequences:
  - `cargo deny --locked check` passes again. Any other vulnerability advisory still fails it, and so does a `zbus` below 6.9.0 that another crate brings in.
  - Until the pin moves, a program of the same user can cut Eileen off on a Linux system whose bus hands such fields on, Ubuntu 26.10 among them, and any local user can on the system bus.
  - Nothing ends the ignore by itself: cargo-deny 0.20.2 knows no end date for one. Releases from 0.21.0 on do (`expiry`), and an ignore should carry one once the checks use such a release.
- Source: [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) and the fix, [zbus #2251](https://github.com/z-galaxy/zbus/pull/2251) (both read 2026-12-27); the package lists of Ubuntu 26.04 and 26.10 (read 2026-12-27); the crates.io entries of `zbus` 6.5.0 to 6.9.0 and `zbus_macros` 6.9.0, with their dependencies (read 2026-12-27); `src/bridge.rs` of `eileen-dbus-linux`, and `src/host.rs` and `src/component.rs` of `eileen-shell-linux`; cargo-deny's [changelog](https://github.com/EmbarkStudios/cargo-deny/blob/main/CHANGELOG.md) (read 2026-12-27); BUILD.md sections 4.1 and 4b.3; D89.
