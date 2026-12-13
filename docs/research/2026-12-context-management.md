# H. Context management: NVIDIA's work, trending repos, vendor-native features, and what Eileen should do

Research date 2026-12-13. Eileen read at `main` f0495a1. Tags: **[primary]** = read in the source, paper or vendor documentation; **[secondary]** = a third party's account; **[inferred]** = my reasoning. Nothing was built or run. Measured effects are the authors' own unless marked independent. Clones are under `/tmp/claude-0/-home-claude/0c593664-f9bb-51f0-a92b-6661a453765f/scratchpad/repos-H/`.

## 0. Findings that change Eileen's plan

1. **The NVIDIA "context one" is almost certainly NOOA** (`NVIDIA-NeMo/labs-OO-Agents`, Apache-2.0) and its November paper "Letting Models Manage Their Own Context". Its results argue *against* model-managed context for Eileen's brain: the gain depends on a strong model, Opus rarely used the API, and Microsoft's FreeHand shows the same approach loses to first-party harnesses on small models. Three NOOA ideas do transfer: pass-by-reference tool results, append-only "live context" snapshots, and archive-with-retrieval instead of delete.
2. **Claude Code defers MCP tools behind tool search by default** [primary]. Eileen's harness sets nothing for this (grep of `crates/` and `docs/BUILD.md` finds no `alwaysLoad`, `ENABLE_TOOL_SEARCH` or output cap) [primary]. Unless Eileen marks the brain's tools `alwaysLoad`, the brain may pay a search round trip before its first `desktop_launch_app`.
3. **Report B understated Claude Code's result spilling.** Any successful text MCP result over 50,000 characters, or over 25,000 tokens, is replaced by a file path [primary]. The brain has no `Read` tool, so a spilled result is unreadable to it. Eileen's own tools must bound their output well below that.
4. **Compaction is no longer the expensive path it was.** Claude Code's summary request reuses the cached prefix (about one tenth of the price while warm) [primary]. For a machine with no hot spare, where a recycle is a 39 to 48 s cold start (BUILD.md section 2.3), an in-place `/compact` at a quiet moment is the likely winner; WP3 should measure it first.
5. **Default summaries drop early constraints.** One small ablation measured constraint text surviving compaction at 8%, rising to 83% with one added instruction, and to 90% when tool results were cleared before summarising [primary, small sample]. Eileen's 300-token recycle summary and Mesh recap need a "standing constraints, verbatim" field.
6. **The trending "token saver" tools mostly solve a problem Eileen should not have**, because Eileen writes its own MCP tools. The right move is to build bounded, paged, referenceable results into `eileen-mcp`, not to bundle context-mode (ELv2), RTK or claude-mem.

## 1. NVIDIA's context work

Searched: the `NVIDIA`, `NVIDIA-NeMo`, `NVlabs`, `NVIDIA-AI-Blueprints` and `ai-dynamo` organisations and 2026 posts. Candidates, most likely first.

| Candidate | What it is | Why it might be the one meant |
|---|---|---|
| **NOOA** `NVIDIA-NeMo/labs-OO-Agents`, 2,426 stars, Apache-2.0, created 2026-07-20 | A Python agent harness whose event history and context blocks are APIs the model can call | A widely shared November paper is titled exactly about context management; a post by "elvis" called it a "banger paper from NVIDIA on context management for agents" [secondary, search result title for https://x.com/omarsar0/status/2125961781743075565] |
| **Auto Ontology** `NVIDIA/auto-ontology`, 20,056 stars, Apache-2.0 | A semantic "context layer" over databases, served by MCP | Trended in November (about 1,100 to 16,000 stars in the month; Hacker News front page 9 November) [secondary, https://explainx.ai/blog/nvidia-auto-ontology-open-source-context-layer-agents-mcp-text-to-sql-2026] |
| **Dynamo, KVCR, RadixShmem** `ai-dynamo/*` | KV-cache-aware serving for agent traffic | "Context" as cached state; infrastructure, not a harness feature |

**Verdict [inferred]:** the owner said it in the same breath as "context trending repos", so the agent-harness one, NOOA, is the best match. Auto Ontology is the runner-up by star count but is about text-to-SQL over enterprise databases, which Eileen does not do.

### 1.1 NOOA at source

Repository layout [primary]: `src/nooa/runtime/event_manager.py` (909 lines), `src/nooa/context_blocks/` (renderer, live context), `src/nooa/agents/summarization.py` (991 lines), `src/nooa/overflow` (described in `docs/overflow.md`), and docs `context.md`, `summarizing-history.md`. Windows is unsupported outside WSL 2 (README).

- **Events are numbered and collapsible.** `EventManager.collapse(start_tag, end_tag, summary_text=None)` archives a range and puts one `Summary` in its place: keys go from `["1","2",...,"40","41"]` to `["1","2..40","41"]`, and `manager["5"]` "still returns the original event" [primary, `event_manager.py:648`]. With no text it is truncation; with text it is summarisation. The model calls this itself from its Python REPL (`self.events.collapse("3","17", summary_text="Explored the repo.")`).
- **Context is a view, with an explicit cache boundary.** A `ContextView.assemble()` yields `Block | EventBase | CacheBoundary`; the default view emits static blocks, then history, then `CacheBoundary()`, then the live blocks, and evicts live blocks first under budget [primary, `docs/context.md`].
- **Live context is appended, not rewritten.** The default `AppendedLiveContext` policy records a snapshot of the dynamic blocks (state, todo status, context usage) into history "at least every N turns" and replays "that text, byte for byte, where the request carried it, so every request is a strict prefix-extension of the previous one and provider prompt caching covers the whole history" [primary, `context_blocks/live_context.py` docstring]. The older policy regenerated a trailing block on every request.
- **Harness summariser reuses the cache.** `TokenBudgetSummarizer` resends the request just sent "with one added instruction", so "the provider can reuse its cached copy"; originals "are archived, not deleted"; after two failures in a row it stops [primary, `docs/summarizing-history.md`].
- **Large output goes to bounded files.** `OverflowDir(max_files=20, file_bytes=64 MiB)`, private 0700 folder, files created `O_EXCL | O_NOFOLLOW`, "a gone path says so" [primary, `docs/overflow.md`].
- **Pass by reference.** Tool results become live Python variables; the model sees "a typed, bounded preview". NVIDIA reports SWE-bench Verified runs needed no compaction at all, with median peak prompts of 22 to 72k tokens, 29 model calls and about 1.1M tokens per task against 66 calls and 2.2M for a comparison harness [primary for the claim, https://developer.nvidia.com/blog/six-agent-harness-capabilities-for-higher-model-performance/, 2026-07-27].

### 1.2 The paper (arXiv 2611.34147, NVIDIA, 2026-11-23)

Sources: https://arxiv.org/abs/2611.34147 and https://nvidia-nemo.github.io/Applied-Research/dev-notes/posts/2026-11-23-model-driven-context-management/ [primary].

- Setup: model-driven compaction (the `collapse` API plus a live usage indicator and an instruction to consider compacting at 85%) against harness compaction at 80% keeping the first instructions and the last 10 events. Budgets 8K to 512K. No training.
- Results: on OfficeQA Pro v2 at 32K, one GPT model went from 21% to 56%; Kimi K3 at 32K scored 43% against 41% with 41% fewer cumulative input tokens. On MLE-bench Lite the effect was "much smaller and limited to the tightest budgets".
- Model differences: three models compacted in 42 to 53% of tasks; Opus in 4%. Median compression per call 1.5x to 3.7x. Archived content was fetched back after only 3 to 19% of compactions.
- "Context anxiety": without the 85% instruction, Kimi's median first compaction fell from 84% of budget to 29%, and two models lost about 8 points at 128K and above.
- Serving: a prototype in SGLang reuses the KV cache of the unchanged *suffix* after an edit, saving 4 to 15% of prefill compute. Related work cited: SideQuest (arXiv 2602.22603, up to 65% lower peak tokens), Context Language Models (arXiv 2609.37725, 35% less server compute from "Suffix Cache Reuse"), and Tsinghua's Cache Engineering for Agents (arXiv 2610.28577), which found KV cache reads were 82.4% of API cost in its traces and that dropping old tool-response KV cut cost 27.7% against no management.
- Limits stated by the authors: 90 and 22 tasks; context pressure simulated by shrinking the budget; four models.

### 1.3 Dynamo, KVCR, RadixShmem

- Dynamo accepts `nvext.agent_hints` (`priority`, expected output length, `speculative_prefill`), routes by which worker holds the KV blocks, and honours Anthropic-style `cache_control` with a TTL by pinning the prefix. It serves `v1/messages` and `v1/responses`, so Claude Code and Codex can point at it. NVIDIA reports 85 to 97% cache hit for managed Claude Code sessions after the first call [primary for the claim, https://developer.nvidia.com/blog/full-stack-optimizations-for-agentic-inference-with-nvidia-dynamo/, 2026-04-17].
- `ai-dynamo/kvcr` (Apache-2.0, created 2026-08-21): KV cache as a cluster resource with a "KV Hint Protocol" for vLLM, SGLang and TensorRT-LLM, and a guard sidecar that survives an engine crash [primary, README]. `ai-dynamo/radixshmem`: a radix-tree KV index in POSIX shared memory with a cross-node hash table [primary, README].

**Relevance to Eileen [inferred]:** none for the subscription routes, where the vendor owns serving. It matters only if the owner later runs a local model server for the Fallback brain; on a Mac that is omlx (report G), not Dynamo, which targets GPU clusters. Skip.

## 2. Trending context-management repositories

Stars from the GitHub search API on 2026-12-13 [primary].

| Class | Repository | Stars | Licence | What it does | Measured effect (authors' unless noted) |
|---|---|---|---|---|---|
| Tool-output offload | `mksglu/context-mode` | 38,859 | **ELv2** | Sandbox tools return only what a script prints; FTS5 index of the rest | "99% fewer bytes"; no independent measure |
| Command-output filter | `rtk-ai/rtk` | 89,772 | Apache-2.0 | Rust binary; a hook rewrites `git status` to `rtk git status`; per-command filters | "up to 90% less command output"; README itself says this "is not a 90% cut in cost" |
| Dedup + filter | `ojuschugh1/sqz` | 684 | MIT/Apache | Per-command formatters; repeated output becomes a 13-token `§ref§` | 24.7% average over 3,003 real compressions; 0% on source and stack traces |
| Terse replies | `JuliusBrussee/caveman` | 126,554 | Apache-2.0 | Skill for short answers plus a local proxy | 33.2% fewer input tokens in its own benchmark [secondary] |
| Decision-model compaction | `tamaratran/fast-jev-compaction` | 8,072 | MIT | Replaces the summary with keep/truncate/drop verdicts per tool call from a hosted model | Compaction in about 0.5 s against about 35 s (a fork's claim) |
| Cache-reading compaction | `nicobailon/pi-cached-compaction` | 121 | none stated | Summarises by appending one instruction to the unchanged request | 99% of 667k tokens read from cache; $0.19 against about $1.4 |
| Compaction survival | `big0lives/codex-task-pointer` | 213 | MIT | Hooks keep a "goal + next step" pointer and re-inject it after compaction | none |
| Session memory | `thedotmack/claude-mem` | 122,798 | Apache-2.0 | Captures sessions, compresses with a model, injects later | none; analytics on by default (report G) |
| Session memory | `rohitg00/agentmemory` | 30,910 | Apache-2.0 | Cross-agent memory, BM25 | 398 of 470 LongMemEval-S questions had sources in top five, grep 339 |
| Code graph | `DeusData/codebase-memory-mcp` | 49,977 | MIT | C binary, 17 MCP tools, tree-sitter plus LSP graph in SQLite | Linux kernel indexed in 3 min; queries under 10 ms |
| Semantic code search | `MinishLab/semble`, `thiagodmont/greeg` | 6,563 / 758 | MIT | CPU-only search returning ranked snippets | "99% fewer tokens than grep+read"; 35x on one search |
| LSP tools | `oraios/serena` | 32,192 | **GPL-3.0** app, MIT `solidlsp` | Symbol-level read and edit through language servers | none |
| Tool discovery | `activeing123/mcptoon` | 451 | Apache-2.0 | CLI that fetches tool schemas on demand | 640,606 to 905 tokens over 7 servers, 209 tools |
| Proxy archive | `lastreload/mnemonic-proxy` | 86 | MIT | Old tool outputs leave the prompt, stay on disk, `recall` tool | 86 of 100 questions right in a 32K window, 47 with a summary, 69 with full history |
| Context engine | `TobiasLogic/stratavell` | 87 | Apache-2.0 | Journal plus per-request view, background summaries, pinned instructions | simulated only (its own caveat) |
| Cache diagnosis | `tejachavali/prefixwise` | 35 | MIT | Names which block broke the prompt cache and prices it | example: tool reorder cost 12.5% of prompt tokens |
| Model-managed context | `microsoft/FreeHand` | 11,301 | MIT | One bash tool, a 200-word prompt, the transcript as an editable file | +5.1 points at 45% lower cost against first-party harnesses on frontier models; **worse on smaller models** |
| KV serving | `LMCache/LMCache`, `sgl-project/sglang`, `jundot/omlx` | 12,629 / 39,790 / 25,646 | Apache-2.0 | KV cache layers, radix prefix cache, SSD tier on Apple Silicon | serving-side only |
| Measurement | `Qin-sor/agent-context-lab`, `chroma-core/context-rot`, `NVIDIA/RULER` | 41 / 327 / 1,653 | none / MIT / Apache-2.0 | Ablations and benchmarks | see section 3 |

### 2.1 Code-level notes on the eight most useful

**1. NOOA.** Section 1.1.

**2. fast-jev-compaction** [primary, README, `hooks/README.md`, `src/`]. Each `tool_use` is paired with its `tool_result`. The first message and the newest six are pinned. A "state" (the whole conversation with each tool result replaced by a note such as `ok, 4213 chars (omitted)`) is fitted into 25k tokens in stages, then sent to a hosted decision model with two questions per call: should the call stay, should the result stay verbatim. Decisions against a 0.5 threshold: keep both, keep the call and the first 300 characters of the result, or drop both. User and assistant text is never touched. It installs as a Claude Code **mod**: a plugin "function hook" on `session.compact` (early access, `CLAUDE_CODE_ENABLE_FUNCTION_HOOKS=1`, Claude Code 2.1.274 or later), and falls back to the built-in summary on any error or when the reduction is under 25%. Cost for Eileen: the whole conversation state goes to a third-party API (`api.typesafe.ai`) under a separate key, which Eileen's privacy rules do not allow by default. The *design* (verbatim keep or drop of tool pairs, pinned head and tail, fail to the vendor's summary) is the part worth keeping.

**3. pi-cached-compaction** [primary, README]. Keeps system prompt, tools and messages byte-identical and appends one "summarise" instruction as the next turn, after checking "that the request repeats your last one byte for byte up to the new part". The summariser therefore reads full tool output from cache; Pi's own compaction would have shown it only the first 2,000 characters of each result, which in the author's large sessions was 35 to 57% of tool output. It also compacts 20 seconds before the cache expires. Claude Code and NOOA already do the first part natively.

**4. agent-context-lab** [primary, README]. A stdlib-only harness with three strategies (`full`, `compact`, `compact_clear`), five tasks with three hard constraints each, and two probes per constraint: is the text still in context after each compaction, and was the constraint obeyed. Results over 90 runs: constraint text survived 8% of plain compactions, 15% with tool-result clearing first, 83% and 90% when the summary prompt said to keep hard constraints item by item; token cost was level. Behavioural violations were 0%, because tasks were only 4 to 7 steps. The author also found the first token estimator under-counted Chinese threefold and hid the effect.

**5. sqz and RTK** [primary, READMEs]. Both filter at the tool boundary, deterministically, with no model. sqz's distinctive rule is dedup: output the model already has returns as a short reference, "unless the output is too small to beat the reference". It never caches output mentioning credentials, stack traces or migrations. RTK's three promises are a good contract: never blocks (filter failure returns raw output), never worse, nothing hidden (cut output says where the full version is). Both state that filtering once before the output enters the conversation does not break the prompt cache.

**6. codebase-memory-mcp** [primary, README]. Native C, vendored grammars, "Hybrid LSP" type resolution, persistent graph, 17 tools returning "compact, paged results". Its installer writes into 47 clients' configuration, including hooks and agent profiles, which is the part Eileen must not let happen unasked.

**7. mnemonic-proxy and stratavell** [primary, READMEs]. Same shape as NOOA's archive: an immutable journal on disk, a per-request view with recent work verbatim and older work masked, exact retrieval by id. Both must sit between the agent and the model as a proxy, and prefixwise's README states the blocker for Eileen: "An agent signed in with a subscription cannot be routed through a proxy."

**8. prefixwise** [primary, README]. Classifies each cache miss with a named cause (`tool_reserialize`, `first_write`, and so on), the index of the first changed block and its price. It has an offline mode that reads Claude Code's and Codex's logs on disk with no key. As a diagnostic vocabulary it is exactly what Eileen's brain benchmark needs.

## 3. What the research says

- **Cheap rules before summaries.** An empirical study of 176 harness settings found context management matters more as the window shrinks; "rule-based elision before LLM-based summarization" was the most efficient strategy; making elided content recoverable "added no accuracy gain" [primary, abstract of arXiv 2609.20804, 2026-09-17]. NVIDIA's retrieval rates of 3 to 19% agree.
- **Context rot is real and predates the limit.** Chroma's report covered 18 models, all degrading with length, with distractors worse than filler; a reviewer cites a usable region near 300 to 400K for 1M-window models [secondary, https://www.tmls.nyc/research/context-rot-mechanistic]. Anthropic's own default now compacts 1M-window models "near 400K" [primary, section 4]. RULER's finding that effective length is well below the advertised window still stands [secondary, same page].
- **Less prompt is better on current models.** Anthropic removed over 80% of Claude Code's system prompt for its Claude 5 generation with no measured loss; a 9,100-character tool description became one sentence plus an enum; guidance moved from the system prompt into tool descriptions and skills loaded on demand [primary, https://claude.dev/blog/the-new-rules-of-context-engineering-for-claude-5-generation-models/, 2026-07-24].
- **Skills are not free.** SkillsBench: of 84 tasks, 49 improved with skills, 16 regressed, and self-generated skills gave no average gain [secondary, https://www.askaibrain.com/en/posts/context-engineering-why-600-skills-make-agents-less-effective/, citing arXiv 2602.12670].
- **Model-managed context needs a frontier model.** FreeHand beat Claude Code with Opus 5.5 on Terminal-Bench 4 (61.9% against 54.9%) and lost with Sonnet 5.5 (34.9% against 41.6%) [primary, README; paper arXiv 2612.02442].
- **Cache discipline.** Anthropic's rules: order content from most to least stable; pass updates as messages, never by editing the system prompt; never add or remove tools or change model mid-session; run compaction as a "cache-safe fork"; "monitor cache hit rate like uptime" [primary, https://claude.dev/blog/lessons-from-building-claude-code-prompt-caching-is-everything/, 2026-04-30].

## 4. What the vendor CLIs already do

### 4.1 Claude Code (documentation fetched 2026-12-13; all [primary])

| Feature | Behaviour | Source |
|---|---|---|
| Auto-compaction | On native 1M models (including Haiku 5.5) `auto` is 400K and fires at about 367K. Set with `--autocompact`, `autoCompactWindow`, per-model `modelSettings`, or `CLAUDE_CODE_AUTO_COMPACT_WINDOW`; minimum 100K. Per-subagent `autoCompactWindow`. | https://code.claude.com/docs/en/model-config.md |
| Compaction cost | The summary request repeats the system prompt, tools and history, so it reads the prefix from cache while warm. Afterwards the conversation layer and project context are rebuilt. | https://code.claude.com/docs/en/prompt-caching.md |
| What survives | System prompt; root CLAUDE.md and auto memory reloaded from disk; skill listing rebuilt (2.1.304+); up to five recently modified files; invoked skill bodies, 5,000 tokens each within 25,000 total, newest first, start of file kept; `SessionStart` hooks with source `compact` re-run. Path-scoped rules and hook-added context are summarised away. | https://code.claude.com/docs/en/context-window.md, skills.md |
| Idle compaction | Interactive sessions only, one-hour TTL, context over 200,000, about an hour idle. Not `-p`. | settings-reference.md `idleCompaction` |
| Stream signals | `system` / `compact_boundary` with `compact_metadata {trigger: "manual" \| "auto", pre_tokens}`. | agent-sdk/typescript.md |
| Context usage request | `getContextUsage({detail: 'summary' \| 'full'})` returns per-category tokens (`system_prompt`, `mcp_tools`, `mcp_tools_deferred`, `skills`, `memory_files`, `messages`, `autocompact_buffer`...), `totalTokens`, `maxTokens`, `percentage`, `autoCompactThreshold`, and `apiUsage` with cache read and creation counts. `'full'` makes token-counting requests; `'summary'` does not. | agent-sdk/typescript.md |
| Tool search | On by default: only MCP tool *names* and server instructions load; schemas load on demand. Works on Haiku 4.5 and later. `ENABLE_TOOL_SEARCH` = unset/`true`/`auto`/`auto:N`/`false`. Per server `alwaysLoad: true`; per tool `_meta["anthropic/alwaysLoad"]`. Server instructions and upfront tool descriptions are cut at 4,096 characters; deferred descriptions at 16,384. With deferral on, a server connecting mid-session does not break the cache. | https://code.claude.com/docs/en/mcp.md |
| MCP result limits | Warning at 10,000 tokens. Over `MAX_MCP_OUTPUT_TOKENS` (default 25,000) **or** over 50,000 characters, a successful text result is saved under the session's `tool-results` folder and replaced by a path. `_meta["anthropic/maxResultSizeChars"]` raises the character threshold per tool up to 500,000. Error text over about 11,000 characters keeps its first and last 5,000. Images are also saved at full resolution. | mcp.md |
| Images | Past the API's per-request limits the oldest batch of images is removed, which reprocesses the conversation from the earliest affected message. | prompt-caching.md |
| Prompt cache TTL | On a subscription within plan usage the main conversation, **including `-p` runs**, gets the one-hour TTL; subagents, forks and compaction get five minutes. `promptCacheTtl`, `subagentPromptCacheTtl`. The result's `usage.cache_creation` reports `ephemeral_1h_input_tokens`. | prompt-caching.md |
| Cache scope | Effectively one machine and directory, because the prompt embeds memory paths, cwd, platform and a git snapshot. Parallel sessions in the same directory share a prefix. | prompt-caching.md |
| Cache-safe actions | Skills, commands, output style, permission mode, `/recap`, `/rewind` and edits to CLAUDE.md all append or do nothing. Model switch, effort change on older models, upfront tool changes, compaction and upgrades invalidate. | prompt-caching.md |
| Skill listing | Budget of 1% of the context window; descriptions cut at 1,536 characters; least-invoked skills lose their descriptions first; `skillOverrides` can set `"name-only"`. | skills.md |
| Code Mode | Experimental, off by default (2.1.323+): the model writes JavaScript that makes several tool calls and returns only what it needs. No Remote Control, Chrome or computer use; hooks behave differently. | https://code.claude.com/docs/en/code-mode.md |
| Mods | In-process function hooks, including `session.compact`, `$.session.usage().promptCache`. Early access. | hooks.md, changelog |

### 4.2 Codex (source at 9596d6e, 2026-12-13; [primary])

- Three compaction paths in `codex-rs/core/src`: local inline summary (`compact.rs`, user messages capped at `COMPACT_USER_MESSAGE_MAX_TOKENS = 20_000`), remote v2 (`compact_remote_v2.rs`, with `RETAINED_MESSAGE_TOKEN_BUDGET = 64_000`), and a `TokenBudget` feature that "skips model/server summarization and installs a fresh context window instead" (`compact_token_budget.rs`), which is a native recycle.
- Tool outputs can be marked `retain_across_windows` in history metadata (`history/src/lib.rs:161`), so chosen results survive compaction verbatim.
- Tool search is built in: the `tool_search` and `tool_search_always_defer_mcp_tools` feature keys are in stage `Removed` (no longer optional), with a client-side BM25 scorer (`core/src/tools/handlers/tool_search.rs`). `code_mode` is `UnderDevelopment`, off by default.
- Per-model `TruncationPolicy` in bytes or tokens; `PreCompact` and `PostCompact` hooks (report B).

### 4.3 OpenCode and others

Report B stands: OpenCode starts a background summary 60k tokens early while the cache is warm, degrades the transcript in five levels and spills tool output past 2,000 lines or 50 KiB to a file for seven days [primary, report B].

### 4.4 What Eileen must not rebuild [inferred]

Compaction, the summary prompt, tool deferral, result spilling, cache breakpoints, skill re-attachment and image eviction all belong to the vendor CLI. Eileen's job is to *shape what goes in* (its own tool results, its turn blocks, its skills' size and order) and to *read the signals out* (`compact_boundary`, usage, context usage).

## 5. Recommendations for Eileen

Eileen's design already gets the large things right [primary, `docs/BUILD.md` section 2.3]: a fixed brain prompt above `__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__`; per-turn state in the user message, capped near 1,200 tokens; personality in the turn, not the system prompt; connectors off; recycle at 60,000 tokens (`RecycleThresholds::default()`, `crates/eileen-contracts/src/config/sections.rs:290`); a 300-token handover summary. The items below are what the research adds.

### 5.1 The brain

| # | Recommendation | Verdict | Pri | Where |
|---|---|---|---|---|
| H1 | **Load the brain's tools upfront.** In the brain's `--mcp-config`, set `"alwaysLoad": true` on the `eileen` server (its `brain` and `act` toolsets are small), or set `_meta["anthropic/alwaysLoad"]` per tool in `eileen-mcp`. Leave workers on default deferral. Add a spawn-snapshot test that the brain's `system/init` lists its tools as loaded. | adopt | **P0** | `eileen-harness` (session spec), `eileen-mcp` |
| H2 | **Decide recycle against compact by one measurement, then encode the rule.** WP3 already plans this. Measure on the owner's Mac at 20k, 40k, 60k context: (a) `/compact <focus>` sent as a stream-json user turn while the cache is warm, (b) recycle with a hot spare, (c) recycle cold. Expected rule [inferred]: with a spare, recycle (instant, clean, no rot); with no spare, compact in place at a quiet moment (no turn for 20 s) once past about 40k, and keep recycle for forget and crash. Parse `compact_boundary` and reset the notes baseline there. | adapt | **P0** | WP3 brain benchmark, `eileen-harness` (`stream`), `eileen-core` |
| H3 | **Pin the brain's auto-compact window** so the vendor never compacts by surprise mid-utterance: `--autocompact 100k` (the minimum) and Eileen acts at 60k. Without it Haiku 5.5 would run to about 367K, far into rot and, on API billing, past the 100K price step. | adopt | P0 | `eileen-harness` flags constant |
| H4 | **Give the handover summary fixed fields**, whoever writes it: `Standing constraints (verbatim)`, `Open question to the user`, `Jobs in flight`, `Last three exchanges (verbatim)`, `Corrections the user made`. The 8% to 83% result says the first field is the one that gets lost. For `/compact`, pass the same list as the focus instruction. | adopt | P0 | `eileen-core` (recycle summary), `eileen-contracts` |
| H5 | **Treat cache hit rate as a tracked health number.** The trace span already has `cache_read` (`eileen-trace/src/names.rs:94`). Add cache creation and a per-turn miss cause in prefixwise's vocabulary: first write, TTL expiry, tools changed, prompt changed, model changed, compaction. Alert in `eileen doctor` when warm-turn hit rate drops under about 90%. | adapt | P1 | `eileen-trace`, `eileen-harness`, brain benchmark |
| H6 | **Keep the turn block append-only and send deltas.** Eileen already appends. Take NOOA's refinement: do not resend the full `[desktop]` and `[jobs]` blocks every turn; send them in full when they changed since the last turn or every N turns, otherwise one line ("desktop: unchanged"). At 1,200 tokens a turn the saving is modest, but it roughly doubles the turns before 60k and reduces repeated stale window titles, which act as distractors. | adapt | P1 | `eileen-core` (turn builder), `eileen-sim` invariant |
| H7 | **Do not hand the brain its own context controls.** No `collapse` tool, no editable transcript. NVIDIA's and Microsoft's results both show this needs a frontier model; the brain is Haiku-class and latency-bound. Context stays harness-managed. | skip | n/a | n/a |
| H8 | **Brain prompt audit against Anthropic's July rules:** one sentence per tool description plus enums, no worked examples, no repeated guidance between prompt and tool descriptions, judgement over rule lists. Check the fixed part exceeds the model's minimum cacheable prefix (512 tokens on Haiku 5.5, 4,096 on Haiku 4.5 [primary, Anthropic API reference via the bundled `claude-api` skill]) so the stopgap model does not silently lose caching. | adopt | P1 | brain prompt file, context snapshot test (report B, B1) |
| H9 | **Idle behaviour.** The subscription gives `-p` sessions a one-hour TTL, so "never recycle on idle" is right. After more than an hour of silence the next turn is a cold read of at most 60k tokens; measure that time to first text. Only if it is audibly slow, consider one keep-warm turn when the microphone shows the user is back; never a timer. | adapt | P2 | WP3 benchmark |
| H10 | **Never switch the brain's model or effort mid-session**; route "think harder" to a worker, as BUILD.md already does. Record this as an invariant so a later "smart brain" toggle does not break the cache. | adopt | P1 | `eileen-sim` invariant, DECISIONS |

### 5.2 Workers

| # | Recommendation | Verdict | Pri | Where |
|---|---|---|---|---|
| H11 | **Let the vendor compact workers; make instructions survive it.** Put a worker's hard constraints (job folder, forbidden paths, "stop and ask before X") where compaction reloads them: the appended system prompt, not the first user turn. Optionally a `SessionStart` hook matched on `compact` that re-emits the job card (goal, constraints, next step), which is codex-task-pointer's design using a native event. | adopt | P1 | `eileen-harness` (worker spec), `eileen-shim` hooks |
| H12 | **Surface compaction.** On `compact_boundary` or `PostCompact`, mark the job's trajectory with a boundary and show "context was summarised" in the HUD (report B, A6). The librarian should treat steps before a boundary as lower-confidence evidence. | adopt | P1 | `eileen-harness`, `eileen-learn` |
| H13 | **Skills written for compaction:** key instructions in the first 5,000 tokens, most important first, since re-attachment keeps the start. Add a lint: SKILL.md body over about 4,000 tokens warns; description plus `when_to_use` over 1,536 characters fails. | adopt | P1 | `eileen-skills` lint |
| H14 | **Code graph and search tools are optional connectors for coding jobs**, proposed through the existing route-discovery approval (#398), never installed by default: codebase-memory-mcp (MIT) or semble (MIT). Run codebase-memory-mcp's binary with `--skip-config` so it does not write into the user's agent settings. Serena's application is GPL-3.0: connector only, never bundled. | adapt | P2 | `eileen-apps` route table |
| H15 | **Do not bundle RTK, sqz, caveman, context-mode or claude-mem.** They filter built-in tools' output, which is the vendor's surface, and several install hooks into user settings. If the user already runs one, Eileen's sessions should be unaffected because Eileen passes its own settings; verify with the spawn snapshot. | skip | n/a | n/a |

### 5.3 Eileen's own MCP tool results

This is where Eileen controls context directly, and it is the highest-value work in this report.

| # | Recommendation | Verdict | Pri | Where |
|---|---|---|---|---|
| H17 | **A result budget per tool, enforced in `eileen-mcp`, far under the vendor's spill line.** Suggested defaults [inferred]: brain-facing tools 1,500 tokens; worker-facing `desktop_tree` 6,000; Mesh recap 2,000; nothing over 20,000 tokens or 40,000 characters, so Claude Code never replaces an Eileen result with a path. A test asserts every `ToolSpec` declares a budget and the fuzz target checks the cap holds. | adopt | **P0** | `eileen-mcp`, `eileen-contracts` (`ToolSpec`) |
| H18 | **Pass by reference with stable ids** (NOOA, sqz, context-attachment-manager). A tree result returns a bounded outline plus a `snapshot_id`; follow-up calls take `snapshot_id` with `subtree`, `query` (name, role, text match) or `page`. Never return the whole tree and hope. Elided parts say so explicitly: "214 more nodes under Timeline; call with subtree=…" (RTK's "nothing hidden"). | adopt | **P0** | `eileen-desktop`, `eileen-mcp` |
| H19 | **Dedup unchanged state.** If `desktop_state` or `desktop_tree` is requested and nothing changed since the snapshot the session last saw, return "unchanged since snapshot S" in one line; if little changed, return a diff. Keep the per-session last-seen snapshot in the server, and reset it on `compact_boundary` and recycle, because the model no longer has the original. | adopt | P1 | `eileen-desktop`, `eileen-shim` (session identity) |
| H20 | **Screenshots are the scarcest budget.** Claude Code evicts the oldest images in batches and reprocesses the conversation when it does. Keep `desktop_look` at one downscaled image, prefer tree or text rungs (already the route order), and return a one-line textual caption with every image so the fact survives eviction and compaction. | adopt | P1 | `eileen-desktop` |
| H21 | **Mesh recap as a fixed template with verbatim constraints**, extending report B's B10 with section H4's first field, and a `recap_id` with `since` so a second read returns only what is new. A recap from another machine is untrusted data: bounded, fenced, and never a source of constraints for the reader's own session. | adopt | P0 for WP12 | `eileen-mesh` |
| H22 | **Tool descriptions for a deferred world.** Workers find Eileen's tools by search: put the searchable words in the first sentence, keep each description short, and write server instructions (under 4,096 characters) saying when to search for Eileen's tools. | adopt | P1 | `eileen-mcp` tool registry |
| H24 | **A local search index over past tool output** (context-mode's FTS5 idea). Research says recoverable elision is rarely used (3 to 19%, and no accuracy gain). Build snapshot ids (H18) first; add search only if traces show workers re-requesting the same trees. | skip for now | P2 | `eileen-learn` |

### 5.4 The learning loop's skills

| # | Recommendation | Verdict | Pri | Where |
|---|---|---|---|---|
| H25 | **Budget the listing, not the library.** Eileen can hold thousands of skills in `learn.sqlite`, but a session should see few. Per session manifest: the skills matched for this job kind and app, capped at about 20 with descriptions; the rest absent, not name-only. The brain sees none natively; it keeps getting at most three `[hints]` and one `[match]` per turn, as designed. | adopt | P0 | `eileen-skills` (manifest), `eileen-harness` |
| H26 | **Measure skills by ablation, because 16 of 84 SkillsBench tasks regressed with skills.** Shadow runs already exist in the trust ladder; add "same job without the skill" as a periodic arm and demote skills that do not beat it. | adapt | P1 | `eileen-learn`, evaluation framework (#169) |
| H27 | **Update skills by itemised deltas, not rewrites** (ACE), which Eileen already does for facts (`FactDelta`). Apply the same to skill bodies so repeated edits do not erode detail the way repeated summaries do. | adapt | P1 | `eileen-skills` |

### 5.5 One strategy across Claude Code, Codex and OpenCode

The portable layer is everything Eileen owns; the vendor layer is read through a small trait.

| Concern | Portable (same everywhere) | Per-harness adapter in `eileen-harness` |
|---|---|---|
| Result size | H17 to H22 in `eileen-mcp` | Claude: `maxResultSizeChars` not needed if budgets hold. Codex: mark job-card results `retain_across_windows` if the app-server exposes it. |
| Tool loading | Short descriptions, searchable first sentence | Claude: `alwaysLoad` for the brain. Codex: tool search is always on; verify the brain route there with a spawn snapshot. |
| Instructions | `AGENTS.md`-format job card and constraints | Claude: appended system prompt plus `SessionStart(compact)`. Codex: `AGENTS.md` and `PostCompact` hook. OpenCode: plugin `session.compaction` hook. |
| Signals | `ContextSignal { tokens_used, window, compacted_at, cache_read, cache_write }` in `eileen-contracts` | Claude: `result` usage, `compact_boundary`, `getContextUsage`. Codex: `thread/compact/start`, token events. Mesh PTY sessions: parse the transcript, or report "unknown". |
| Reset | `Recycle { summary }` with the H4 template | Claude: new process, or `/compact`. Codex: `thread/compact/start`, or the token-budget fresh window. |
| Skills | SKILL.md with H13 lint | All three read SKILL.md natively. |

Add **H29 (adopt, P1, `eileen-contracts` + `eileen-harness`)**: define `ContextSignal` and a `ContextPolicy { act_at_tokens, prefer: Recycle | Compact }` per route, so the core's rule is written once and a driver that cannot report usage degrades to turn-count thresholds. **H30 (adopt, P1, WP12)**: a Mesh agent on another machine keeps its own vendor compaction; Eileen only bounds what crosses machines (H21) and never forwards raw transcripts.

### 5.6 Order of work [inferred]

1. H1, H3, H17, H18: small, mechanical, and they remove two latent failures (deferred brain tools; unreadable spilled results).
2. H2 with H4: one benchmark run decides the recycle rule for no-spare machines.
3. H21 and H25 as WP12 and the learning loop land.
4. H5, H6, H11 to H13, H19, H29.

## 6. Corrections and limits

- **Correction to report B (rows "Tool-output cap" and B9):** Claude Code spills foreground MCP text results too, at 25,000 tokens or 50,000 characters; the 50,000-character rule is not limited to background calls [primary, mcp.md "MCP output limits"].
- **Correction to report G (2.4):** "natively, large foreground output enters the context" is true only below those limits.
- I could not fetch the X post; the NOOA identification rests on the paper, the dev note and the search result's title. If the owner meant Auto Ontology, the conclusion for Eileen is unchanged: skip.
- Star counts and effects are as published. The only third-party evidence across tools is arXiv 2609.20804. agent-context-lab is one author, 90 runs, one model.
- Version-sensitive facts (tool search defaults, thresholds, TTL buckets, mods) were read from live documentation on 2026-12-13 and move quickly; the drift job should watch `mcp.md`, `prompt-caching.md` and `model-config.md`.
- Suggested token budgets in H17 are starting values, not measurements.
- Not examined at source: LMCache, SGLang HiCache, Headroom, caveman, ACE implementations (report D covers ACE), context-attachment-manager, Auto Ontology internals. NVIDIA's RULER, kvpress, SparDA and RocketKV are background research only.

## 7. Sources

NVIDIA: https://github.com/NVIDIA-NeMo/labs-OO-Agents · https://arxiv.org/abs/2611.34147 · https://nvidia-nemo.github.io/Applied-Research/dev-notes/posts/2026-11-23-model-driven-context-management/ · https://developer.nvidia.com/blog/six-agent-harness-capabilities-for-higher-model-performance/ · https://developer.nvidia.com/blog/full-stack-optimizations-for-agentic-inference-with-nvidia-dynamo/ · https://github.com/ai-dynamo/kvcr · https://github.com/ai-dynamo/radixshmem · https://github.com/NVIDIA/auto-ontology · https://github.com/NVIDIA/RULER

Papers: https://arxiv.org/abs/2609.20804 · https://arxiv.org/pdf/2610.28577 · https://arxiv.org/abs/2609.37725 · https://arxiv.org/abs/2602.22603 · https://arxiv.org/abs/2612.02442 · https://arxiv.org/html/2510.04618

Repositories: https://github.com/tamaratran/fast-jev-compaction · https://github.com/nicobailon/pi-cached-compaction · https://github.com/Qin-sor/agent-context-lab · https://github.com/big0lives/codex-task-pointer · https://github.com/rtk-ai/rtk · https://github.com/ojuschugh1/sqz · https://github.com/mksglu/context-mode · https://github.com/DeusData/codebase-memory-mcp · https://github.com/oraios/serena · https://github.com/MinishLab/semble · https://github.com/rohitg00/agentmemory · https://github.com/thedotmack/claude-mem · https://github.com/lastreload/mnemonic-proxy · https://github.com/TobiasLogic/stratavell · https://github.com/activeing123/mcptoon · https://github.com/chipfighter/context-attachment-manager · https://github.com/tejachavali/prefixwise · https://github.com/microsoft/FreeHand · https://github.com/LMCache/LMCache · https://github.com/openai/codex

Vendor documentation: https://code.claude.com/docs/en/prompt-caching.md · https://code.claude.com/docs/en/context-window.md · https://code.claude.com/docs/en/model-config.md · https://code.claude.com/docs/en/mcp.md · https://code.claude.com/docs/en/skills.md · https://code.claude.com/docs/en/code-mode.md · https://code.claude.com/docs/en/agent-sdk/typescript.md · https://code.claude.com/docs/en/settings-reference.md · https://claude.dev/blog/lessons-from-building-claude-code-prompt-caching-is-everything/ · https://claude.dev/blog/the-new-rules-of-context-engineering-for-claude-5-generation-models/

Secondary: https://ai.dosa.dev/blog/context-compression-tools-for-ai-coding-agents · https://explainx.ai/blog/nvidia-auto-ontology-open-source-context-layer-agents-mcp-text-to-sql-2026 · https://www.tmls.nyc/research/context-rot-mechanistic · https://www.askaibrain.com/en/posts/context-engineering-why-600-skills-make-agents-less-effective/

