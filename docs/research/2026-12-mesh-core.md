# Mesh: OpenHarness subtree, herdr, or a Rust core. Decision study

Date: 2026-12-13. Scope: WP12 (BUILD.md section 6.13), decisions D91 and D92.

Numbering note: the draft record of section 10 was the starting point for D96 in DECISIONS.md (D95 went to the OSINT framework the same day); D96 as entered differs from it after the owner's conditions (section 12) and an independent review (section 13), and those sections govern where they differ from sections 1 to 11. Since this study, the owner said they want phone access through Eileen's own client rather than OpenHarness's apps, so D96 adds a phone stage. "Report C" and the other letters refer to companion reports of the same research pull of 2026-12-13, which are not in the repository.

## 1. Recommendation

**Build Mesh as a Rust core inside Eileen (option c), and do not merge the OpenHarness import.** Each of the owner's computers runs Eileen's own binary as a Mesh node. The node starts agents through the drivers `eileen-harness` already has (headless Claude sessions today, the Codex app-server and ACP slots next), and the machines talk over a link that Eileen owns: the Noise protocol through the `snow` crate, with pinned machine keys and Eileen's own small relay. herdr is not taken as a dependency, a subtree or a supervised binary. OpenHarness, herdr, Orca and Paseo are design sources only.

The three facts that decide it:

1. **Eileen already has the safe half of a Mesh daemon.** `eileen-harness` drives Claude headless with `--setting-sources ""`, `--strict-mcp-config`, `--permission-mode dontAsk` and Eileen's own `approve` permission tool (`crates/eileen-harness/src/lib.rs`, line 86). It writes nothing to the person's vendor configuration and every permission goes through Eileen's tiers. OpenHarness does the opposite on every point: it drives the interactive screen, writes hooks and allow rules into `~/.claude/settings.json`, reads and writes `.claude.json`, and answers permission prompts unless told not to (report C, sections 1.2 to 1.5).
2. **The import is not merged yet, and it is large.** `mesh/` is 462.6 MB in 24,165 files, needs a 13 minute Node test lane (44,452 tests), and trips 8,045 of Eileen's repository checks, 136 of them on the credential and spawn boundary (`docs/wp/WP12-mesh.md` on `origin/wp12/mesh-import`). Once merged, that weight stays in git history. Today, backing out costs four small merged Rust pull requests' worth of rework and nothing else.
3. **The estimated time to the same acceptance is not longer.** My estimate is 7 to 10 engineer-weeks to finish option (a) with the P0 fixes report C requires, against 6 to 8 for option (c), with a first working remote Claude session in 3 to 4 (section 6).

What is lost: OpenHarness's desktop and phone apps, its Store, its sixteen engines, and watching the live terminal screen of an agent from another machine. See section 7.

This reverses a direct owner instruction of 2026-12-12 ("the code copied fully"), so it needs the owner's explicit approval, not the standing rule. Section 10 has a draft record, D96; a two-week gate (section 8) keeps the OpenHarness branch as a fallback.

## 2. How this was checked, and its limits

- Eileen at `/home/claude/sixteen1-6/eileen`, `main` at f0495a10: D91, D92, BUILD.md 6.13, AGENTS.md, `crates/eileen-mesh/src/*`, `crates/eileen-harness/src/lib.rs`, `crates/eileen-supervisor/src/lib.rs`, and `docs/wp/WP12-mesh.md` on `origin/wp12/mesh-import`.
- herdr at a shallow clone, commit fc0f99a5 (2026-12-05), which `git ls-remote` on 2026-12-13 shows is still upstream `HEAD`. Nothing was built or run.
- OpenHarness at a sparse clone, commit e03f8ba3. That clone is sparse (`cli/`, `daemons/`, `docs/`, `plugins/`, `provider/`), so facts about `backend/`, `pty/`, `desktop/` and `mobile/` come from report C and the WP12 file, not from my own reading.
- Orca at a shallow clone; Paseo through report C section 2.3; crates.io for crate versions and dates. The GitHub API was not reachable, so herdr's star and contributor counts are not given.
- Not verified: the OSC 7501 specification itself (I rely on two implementations and Orca's live test table); why `snow` shipped three releases on 2026-11-30 and 2026-12-01; that the import pull request is #261 (git shows only the branch `wp12/mesh-import`).
- All effort figures are my estimates, not measurements.

## 3. The four options

(a) The OpenHarness subtree as planned, with report C's fixes (R1 to R4) and OSC 7501 added on the fork. (b) herdr as a crate dependency, a vendored subtree, or a supervised binary driven through its socket API. (c) A Rust core: `eileen-mesh` grows a node mode, agents run through `eileen-harness` drivers, the link and relay are Eileen's on `snow`, and a PTY lane with OSC 7501 is an optional later addition. (d) A hybrid: Rust core or herdr on each machine, with OpenHarness's relay, encryption or phone app kept.

## 4. Comparison

Scores are 1 (poor) to 5 (good) and are my judgment from the evidence in section 5.

| Criterion | (a) OpenHarness subtree + fixes | (b) herdr | (c) Rust core in Eileen | (d) Hybrid |
|---|---|---|---|---|
| Safety against Eileen's rules | 2. Daemon reads and writes vendor config, adds allow rules, pre-answers Codex's hook review; each needs a fork patch that upstream will keep touching | 3. Hooks are opt-in and it adds no allow rules, but it cannot tell a permission prompt from a question | 5. No vendor config written; permissions go through Eileen's `approve` tool and tiers; deadlines and bounds are Eileen's | 3. Inherits (a)'s crypto and account-trust code, or (b)'s limits |
| Windows, macOS, Linux | 3. tmux on macOS and Linux; a separate pty host on Windows, not yet exercised by Eileen | 4. Native on all three (ConPTY on Windows) | 4. Headless lane needs only pipes and the supervisor, which exists for Windows and Linux; macOS supervisor is WP13 work that (a) needs too | 3 |
| Holds up when vendor CLIs update | 2. Screen patterns pinned to named CLI versions; Mesh updates only by owner-approved pull request | 3. Screen patterns too, but in small TOML manifests, plus OSC 7501 | 4. stream-json and app-server are documented interfaces; Eileen already has a nightly CLI drift job and a version floor | 2 to 3 |
| Fit with the Rust workspace and tests | 1. TypeScript; 8,045 check findings; no sans-IO, simulator or fuzz coverage of the daemon | 2. Rust, but a binary crate with 957 `unsafe` uses, a Zig-built C library and its own runtime | 5. Sans-IO link, `eileen-sim` scenarios, fuzz targets, contracts types | 2 |
| Effort to WP12 acceptance 4 and 5 | 7 to 10 weeks | 5 to 7 weeks, and acceptance 4's "answer one question" is not met safely | 6 to 8 weeks; first remote Claude session in 3 to 4 | 8 to 11 weeks |
| Upstream-merge burden | 1. Replay a growing series on a repository that merges many pull requests a day | 2 as a subtree; 4 as an unmodified binary | 5. None | 2 |
| Runtime footprint | 2. Node 24 plus the daemon tree on every machine | 3. One extra binary plus Eileen | 5. Eileen's binary only | 2 |
| What is lost | Nothing from the owner's original ask | Phone and desktop apps, Store, own relay; gains a terminal UI | Phone and desktop apps, Store, sixteen engines, live screen view | Little, at the highest cost |

## 5. Evidence

### 5.1 OpenHarness (option a)

From `docs/wp/WP12-mesh.md` on `origin/wp12/mesh-import`:

- Size after the strip: 462.6 MB, 24,165 files. The fork's series is 16 commits and `mesh/EILEEN.md` lists 1,549 removed or edited upstream paths.
- The Node lane took 798 s for `cli` alone on the owner's Mac with 4 workers.
- `cargo xtask lint-repo` reports 8,045 problems under `mesh/`: house style 6,810, `unsafe` outside `ffi` 781, nested guidance files 197, spawns and the credential boundary 136, test rules 121. The plan is to exclude `mesh/` from the numbered checks. Eileen's rules 1, 5, 6 and 7 would then go unchecked on the code that runs agents on unattended machines.
- Still open before M2: names and logos, docs, Flutter code that "has not been compiled", and 96 npm license entries.

From my read of the clone: `cli/src` has 1,673 non-test TypeScript files and 318,863 lines. `cli/src/lib/e2ee/` is 7,209 non-test lines in 20 files, of which the cryptographic core (`core.ts`) is 439 lines. The rest includes `deviceLogSyncer.ts` (1,355 lines) and `trustGroup.ts`: the account-wide device log that report C (1.7) says must not stay reachable once accounts are gone. `core.ts` states that its PAKE is "not wire-compatible with the IETF CPace draft" and that the file must be byte-identical to the browser client's copy. No non-test file under `cli/src` mentions OSC 7501.

From report C, section 1:

- Input is typed into a tmux pane; questions are found by hooks plus regular expressions over the drawn screen, citing exact Claude Code and Codex versions (1.2 to 1.4).
- The daemon writes hooks, `permissions.allow` rules for its own verbs, Codex `rules/harness.rules` with `decision="allow"`, Codex `trusted_hash` entries, and folder trust into `.claude.json` and Codex's `config.toml` (1.5).
- `allowPermissions !== false`: a permission prompt is answerable unless the caller forbids it (1.3). Eileen's crate already sends `false` (`crates/eileen-mesh/src/lib.rs`, invariants), but the safety then rests on one field in a protocol upstream changes often.
- There is no DeepSeek engine (1.6).

What (a) does well: Codex, Grok and other CLIs work today, the apps exist, and it is what the owner first asked for.

### 5.2 herdr (option b)

- **License and size.** Apache-2.0 (`LICENSE`, `Cargo.toml`). 292,841 lines of Rust in `src/`, 12,331 in `crates/ghostty-vt`, 22,518 in `tests/`. Version 0.9.5.
- **Not a library.** There is no `src/lib.rs`; the package is one binary. The only library crate is `crates/ghostty-vt`, `publish = false`, a binding to a vendored copy of libghostty-vt that `crates/ghostty-vt/build.rs` builds by running `zig build` (Zig 0.16 minimum per `vendor/libghostty-vt/build.zig.zon`). A crate dependency is therefore not possible without forking and restructuring. A vendored subtree would bring a Zig toolchain and a native library into every build, against AGENTS.md rule 11, plus 957 `unsafe` uses and about 8,100 `unwrap` or `expect` calls against rules 4 and 5.
- **Socket API.** Real and documented: `docs/next/api/herdr-api.schema.json` (272 KB JSON Schema) with 128 methods and events, among them `agent.start`, `agent.prompt`, `agent.read`, `agent.wait`, `agent.send_keys`, `events.subscribe`. The socket is owner-only (0600 on Unix, `src/server/socket_paths.rs`; a private named pipe on Windows, `src/ipc.rs`). There is a headless server (`src/server/headless.rs`). `agent.prompt` refuses an agent that is already blocked without typing anything (`agent-automation.mdx`), which is a good default.
- **Windows and macOS.** Native Windows is described as generally available, on ConPTY (`windows-beta.mdx`). herdr vendors `portable-pty` 0.9.0 with a patch because the stock crate "probes a bare `conpty.dll` through the DLL search path" (`vendor/portable-pty.patches.md`). Option (c) should note this weakness of plain `portable-pty` on Windows.
- **Agent state.** Three sources: per-agent TOML manifests of screen rules (`src/detect/manifests/claude.toml`, 242 lines of regular expressions over the bottom lines and the title), OSC 7501 (`src/pane/osc.rs`, line 540 onward), and opt-in hooks. Its OSC 7501 parser keeps only the state and drops the blocked kind: `"blocked" => AgentState::Blocked` with no `kind` field (`parse_program_status`, `src/pane/osc.rs`). **herdr therefore cannot say whether an agent waits on a permission prompt or on a question.** Eileen's rule is that a question may be answered and a permission prompt may not, so answering through herdr would need `agent.read` screen text plus `agent.send_keys`, with untrusted screen text deciding what is safe to press. That is the pattern rule 8 forbids.
- **Remote machines.** SSH only. `connecting-machines.mdx`: "You need normal SSH access to the remote machine". `src/cli/machine.rs`: "SSH credentials and key material remain owned by OpenSSH". No pairing, relay or encryption of its own. That meets "no third-party servers" if the owner runs an SSH server on each machine, Windows included, and it gives no relay path.
- **Vendor config.** Hooks only, installed by `herdr integration install <agent>` or from its settings screen (`src/integration/claude_settings.rs`, `src/cli/integration.rs`). I found no allow rules, no trust writes, no `trusted_hash`, and no credential or keychain access in `src/`.
- **Network.** No telemetry found. Two default-on fetches through a `curl` child: the self-update manifest (`https://herdr.dev/latest.json`, `src/update.rs` line 25) and the detection catalog (`https://herdr.dev/agent-detection/index.toml`, `src/detect/manifest_update.rs` line 16). Both default to true (`src/config/model.rs` lines 43 and 44) and can be set false. The catalog download has a version check but I saw no signature check, so the party serving that URL can change what herdr calls "blocked" or "idle".
- **Maintenance.** About 28 tagged releases between 0.5.9 (2026-05-15) and 0.9.5 (2026-10-14) in `CHANGELOG.md`; no stable tag since, `HEAD` dated 2026-12-05; issue and pull request numbers above 6,400. `CONTRIBUTING.md`: "Herdr does not accept unsolicited pull requests". A change Eileen needs, such as keeping the blocked kind, would live in a fork.

Verdict on (b): a good terminal workspace and a poor component. As a supervised binary it is the least work, but Eileen would read the screen to answer questions, would have a second product's update and catalog channel to switch off, and would get no relay.

### 5.3 What a Rust core can reuse (option c)

**Already in Eileen.**

- `eileen-harness` (crate doc, `crates/eileen-harness/src/lib.rs`): the typed stream-json parser with fuzz targets, the stdio control protocol with interrupt, single-session `ClaudeWorker` and `ClaudeBrain`, worker sessions in the harness component (merged as #416), `eileen doctor claude` (CLI found, version, `claude auth status` by exit code, never a credential file), and the model alias table per CLI version. Its invariants already say every write and wait has a deadline and every vendor process starts through `eileen_supervisor`.
- BUILD.md section 2.3 (line 444) and 3.3.8 (table at line 2107) already design the Codex app-server driver and a generic ACP driver for Grok's `grok agent stdio`. `agent-client-protocol` 3.4.0 is already declared in section 4.1.
- `eileen-mesh` (2,582 lines, four merged pull requests): `ops.rs` holds the tool vocabulary (list, create with an idempotent creation id, tell with typed and taken waits clamped to 1 to 120 s, answer, recent, watch, close) and its bounds; `session.rs` holds the line state machine (no request before the handshake, at most 32 open requests, a deadline on each, every open request failed when the line ends). Both are independent of who is on the other end. `wire.rs` and `ws.rs` are specific to OpenHarness's JSON frames and WebSocket.

**From the other projects, as ideas.**

- Paseo (report C 2.3): structured adapters instead of panes, Noise with a counter-nonce record layer, a relay that sees only keys, sizes and timing, and "a routed API cannot select a second hop".
- Orca (`src/main/agent-hooks/README.md`): the OSC 7501 table last updated 2026-11-17. Claude Code 2.1.302 sends all five states and all three blocked kinds; Grok 1.0.60 sends states and kinds; Codex 0.163.0 sends states but **no kinds**. So OSC 7501 alone cannot make a Codex pane safe to answer, and for Claude its `msg` text ("approve Write: …") is agent-written and untrusted. Orca's PTY host (`native/orca-terminal-host`, 8,273 lines of Rust) shows the size of a minimal PTY owner.
- herdr: `parse_program_status` as a model for a bounded OSC 7501 parser (4,096 byte cap, control bytes refused), and refusing a prompt while the agent is blocked.

**Cryptography.**

- `snow` 0.10.3 (Apache-2.0 OR MIT, 35 million downloads) implements the Noise framework and is sans-IO by construction: handshake and transport states read and write caller buffers. Its README records one security review by Trail of Bits (2024-03) "finding only a few minor issues". OpenHarness's composition has had none (D92 says so). Versions 0.10.1 to 0.10.3 and 0.9.7 were all published on 2026-11-30 and 2026-12-01, inside Eileen's 14 day cooling-off period until 2026-12-15; I could not find the reason; several releases in two days can mean a security fix, so check the advisory database before pinning.
- A six-character code needs a real PAKE. A Noise pre-shared key is not one: an active attacker who answers the first handshake can test guesses of a short code offline. RustCrypto's `spake2` 0.4.0 exists, but its README says it "has never received an independent third party audit", and its last stable release is from 2023.
- So the recommendation is to avoid a PAKE in the first version: the pairing code is 20 base32 characters (100 bits), shown in four groups of five on one machine and typed or pasted on the other, valid 60 seconds and for one use. It is the pre-shared key of a `Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s` handshake in which both machines exchange and pin their static keys. Every later connection is `Noise_KK` between the pinned keys. That uses only the reviewed library and no home-grown composition. A six-character code through `spake2` can be added later if typing 20 characters twice a year proves annoying.

**What the node looks like.** `eileen mesh serve` on each machine accepts links from paired machines, runs `eileen-harness` sessions locally and forwards their events as contracts types. A remote worker's permission request goes from its `approve` tool over the link to the owner's HUD, under section 2.5's tiers and the 30 minute deadline of owner answer 20. The draft record in section 10 has the rest.

### 5.4 Hybrid (option d)

OpenHarness's relay is in `backend/`, which the fork deletes; D92 planned to rebuild it from two files. Its phone and desktop apps speak the daemon's protocol (agent rows, panes, the device log), so without the daemon they have nothing to talk to, and with a Rust node Eileen would have to reimplement that protocol and the non-standard PAKE byte for byte. That is the port D92 chose not to do, to save a relay that in Rust is a few hundred lines. No version of (d) is cheaper than (a) or safer than (c).

## 6. Effort

Assumptions: one engineer-equivalent (the owner's coding agents under review), Eileen's rule of about 500 logic lines per pull request, owner review time not counted, the owner's Mac and one other machine available for acceptance, and the macOS process model of `eileen-supervisor` (WP13 phase A1, needed by every option that runs under the supervisor on the Mac) counted separately at about 1 week.

**(a) OpenHarness, 7 to 10 weeks to acceptance 5.**

M0 and M1 leftovers (five WP0 amendments, names, docs, Flutter compile and tests): 1.5 to 2. P0 fixes on the fork with tests (C: R1, R2, R4, R8): 1.5 to 2. Engine canary, version matrix and OSC 7501 reading (C: R3): 1 to 1.5. M2 relay in TypeScript, pairing, discovery: 1.5 to 2. M3 (Node runtime shipped on three systems, supervised daemon, socket IO, contracts, MCP tools, Windows pty host checks): 2 to 3. Then upstream replay, 0.5 to 1 day a week for as long as Mesh lives.

**(b) herdr as a supervised binary, 5 to 7 weeks, short of acceptance 4.** Client for its socket API (1.5), supervision and packaging with update and catalog off (1), remote over SSH including Windows OpenSSH setup (1 to 1.5), tools and tests (1 to 1.5), a safe way to answer questions through per-vendor hooks (1 to 2, and it recreates what (a) and (c) do).

**(c) Rust core, 6 to 8 weeks to acceptance 5.**

| Stage | Content | Weeks |
|---|---|---|
| S1 | Link, sans-IO: Noise handshakes through `snow`, pairing, framing, replay and reorder bounds, key store; fuzz target; `eileen-sim` scenarios for drop, reorder, wrong code, reconnect | 1.5 to 2 |
| S2 | `eileen mesh serve`, direct TCP on the home network, remote Claude worker sessions through `eileen-harness`, contracts types, `eileen mesh` and `eileen mesh mcp` tools including `mesh_wait` (C: R6). **First demo: Claude on the second machine** | 1.5 to 2 |
| S3 | Codex app-server driver in `eileen-harness`, types generated from `codex app-server generate-json-schema` as BUILD.md already plans | 2 to 3 |
| S4 | Relay (forwards ciphertext between paired keys, no accounts, no database), discovery on the home network, acceptance 5 | 1 to 1.5 |
| Later | Grok through ACP, DeepSeek slot, optional PTY lane with OSC 7501 | 2 to 3 each |

S3 is the largest unknown, and it is work the plan already owes: Codex is a designed slot whether or not Mesh exists.

**(d) Hybrid, 8 to 11 weeks**: (c)'s S1 to S3 plus a byte-compatible port or a kept Node relay.

## 7. What is lost with (c), and what replaces it

- **Phone and desktop apps (Flutter).** Lost. They are not compiled or tested in the fork yet, and they still show the company's Hub, Store and sign-in screens. Eileen's own HUD and voice are the product's interface. A phone client can later speak the same Noise link.
- **The Store and companions.** Lost. Half of the Store was already left out for license reasons (D91).
- **Sixteen engines.** Reduced to Eileen's routes: Claude first, Codex next, Grok through ACP, DeepSeek. Report C (R5) already recommended restricting the list to these.
- **Watching and typing into the live terminal screen from another machine.** Lost in the headless lanes. The person can still resume a session on that machine with the vendor's own resume command. The optional PTY lane restores a view for CLIs with no headless mode, with state from OSC 7501 and no answering of permission prompts.
- **Adopting sessions the person started by hand, and WebRTC paths through home routers.** Lost. Mesh knows only sessions it started, and connects by direct TCP on the home network or a VPN, else the relay.
- **"The code copied fully" and easy upstream merges.** Given up. In exchange nothing upstream can break Mesh.

## 8. Migration from the current state

1. **Pull request #261 (the import, `wp12/mesh-import`).** Do not merge. Close it with a link to D96. Keep the branch for 60 days as the fallback of step 7, then delete it. Nothing from `mesh/` has reached `main`, so no history cleanup is needed.
2. **The fork `Sixteen1-6/openharness`.** Archive it read-only. Its `eileen` branch records the 16-commit strip and `EILEEN.md`, which stay useful as a map of what OpenHarness sends where.
3. **Amendment pull request (owner review):** D96; D91 and D92 marked amended by D96; BUILD.md 6.13 rewritten to stages S1 to S4 with new acceptance text; section 7's WP12 risks replaced; OWNER-DIRECTION.md, ROADMAP.md M0b and PLAYBOOK.md updated.
4. **Merged `eileen-mesh` (#308, #340, #364, #419).** Keep the crate, its name and its ownership. `ops.rs` and `session.rs` carry over: the operations become contracts types on the node protocol, and the state machine keeps its limits and deadlines over a new frame type. `wire.rs`, `ws.rs`, the `mesh_daemon_line` and `mesh_websocket` fuzz targets and their corpora are kept as the OpenHarness backend (section 12.1, superseding the deletion first proposed here). The crate doc's "do not change without a decision record" line is satisfied by D96.
5. **Merged CI pieces.** Remove the Node 24 lane for `mesh/` (#223) and the `mesh-hosts` check and its fuzz target (#222), each by amendment; `sha1` (#387) stays for the OpenHarness backend to its owner's files. Add `snow` to section 4.1 at a version past the cooling-off period.
6. **NOTICE.** The OpenHarness lines exist only on the import branch. No code is copied from any of the four projects, so no notice is owed; `docs/research/` credits them.
7. **Gate.** Two weeks after D96 is accepted, S1 and the Claude half of S2 must show a Claude worker session started from the Mac on a second machine over the Noise link. If not, the owner chooses between extending and returning to (a) from the kept branch.
8. **Then** S2's tools, S3, S4, and acceptance on the owner's Mac and one other computer, with times recorded in `docs/wp/WP12-mesh.md`.

## 9. Risks

- **Codex app-server changes.** It is younger than Claude's stream-json. Mitigation: generated types, the contract comparison Eileen already runs for Claude, and a version floor per machine shown in `mesh_machines`.
- **Cryptography written wrong around a good library.** Noise through `snow` removes the primitive and handshake risk, not the framing, key storage, replay or pairing-flow risk. Mitigation: the link is sans-IO with a fuzz target and simulator scenarios; pairing cases follow report C's R10 (a paired machine cannot pair another, reconnect cannot widen authority, a wrong code gets one try then backoff, the relay never sees plaintext); section 7 of BUILD.md keeps "not audited" as a listed risk.
- **`snow`'s late-November releases.** Unknown cause. Check before pinning; if they fix a flaw, take the patched release under the security-patch rule.
- **A remote machine with nobody at it.** A permission request waits on the owner's HUD up to 30 minutes, then the job ends: correct under Eileen's rules, slower than OpenHarness's pre-allowed verbs. A per-machine start mode set by the owner's physical input (report C, R7) is the planned answer.
- **The owner wanted the apps.** If the phone or desktop app was the point, (c) does not deliver it soon. Ask directly before approving.
- **The macOS supervisor is not built.** This blocks acceptance on the Mac for (a) and (c) alike.
- **Sunk work.** Two CI amendments are discarded; `wire.rs` and `ws.rs` (about 1,070 lines with tests) are reused by the OpenHarness backend (section 12.1).

## 10. Draft decision record

```markdown
## D96. Mesh is Eileen's own Rust node and link; the OpenHarness import is not merged

- Date: 2026-12-13
- Status: proposed (needs the owner's explicit approval: it reverses part of the owner direction of 2026-12-12; the standing rule does not apply)
- Supersedes: D91 ("Source and updates", "Kept", "Left out", "Removed from what is kept", "How Eileen drives it") and D92 (the encryption "as upstream wrote it" and the relay built from upstream's `backend/`). D91's name, tool list, `eileen mesh mcp` and order stay, and so does D92's rule that no company's server and no third party's TURN service is used.
- Decision:
  - **Source.** Mesh is Rust code in Eileen's workspace. No OpenHarness code enters the repository: the import pull request is closed unmerged and the fork is archived. OpenHarness, herdr, Orca and Paseo are design sources, named in `docs/research/`.
  - **Node.** Each of the owner's computers runs Eileen's binary as a Mesh node (`eileen mesh serve`), started through `eileen_supervisor`. A node starts agents only through `eileen-harness` drivers: Claude headless first, the Codex app-server driver second, ACP for Grok and the DeepSeek slot after. Every session keeps `eileen-harness`'s invariants: no vendor setting sources, Eileen's `approve` permission tool, a deadline on every write and wait.
  - **Vendor configuration.** Mesh never reads or writes a vendor's settings, hooks, rule lists, trust state or credential files, on any machine.
  - **Permissions.** A permission request on a remote machine travels to the owner's core and is answered only by the owner under section 2.5's tiers. A question's text, a recap and every other field from a node are untrusted, bounded and read on request. Only the owner's core sends work to a node; a node never forwards to another node.
  - **Link.** Machines speak the Noise protocol through the `snow` crate. Pairing is one `Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s` handshake whose pre-shared key is a one-use, 100-bit code shown on one machine and entered on the other within 60 seconds; both machines pin each other's static key. Every later connection is `Noise_KK` between pinned keys. Keys are Eileen's own, kept in Eileen's data folder with owner-only access. No password-authenticated key exchange is used in the first version.
  - **Paths.** Machines connect directly over TCP on the home network or a VPN. Otherwise Eileen's relay forwards ciphertext between paired keys; it has no accounts and no database and sees only key fingerprints, sizes and times. It runs on the owner's Mac by default and another host is one setting.
  - **Crate.** `eileen-mesh` stays the only crate that knows the node protocol. Its operations and line state machine are kept; its OpenHarness frame and WebSocket modules and their fuzz targets are removed when the link lands.
  - **Terminal lane.** A lane that runs a vendor's interactive CLI in a pseudo terminal, reading state from OSC 7501, may be added later by amendment for CLIs with no headless interface. It never answers a permission prompt.
  - **Gate.** Two weeks after acceptance, a Claude session started from the Mac must run on a second machine over the link; if it does not, the owner chooses between extending and returning to D91 from the kept branch `wp12/mesh-import`.
- Why: The owner said on 2026-12-13, spelling tidied, "for OpenHarness or Rust core, whichever one is better". OpenHarness drives the vendor's interactive screen, writes hooks and allow rules into the person's vendor settings, reads and writes the vendor's trust state, and answers permission prompts unless told not to; each conflicts with rule 1, rule 8 or D4 and would need a standing exception and a fork patch. Its import is 462.6 MB in 24,165 files, adds a Node 24 runtime and a 13 minute test lane, and fails 8,045 of Eileen's repository checks. Eileen's own harness already drives Claude headless with none of those conflicts, so a Mesh node is that harness behind an encrypted link. The estimate to WP12's acceptance is 6 to 8 engineer-weeks this way against 7 to 10 for the import with its safety fixes. `snow` has had an outside security review (Trail of Bits, 2024); OpenHarness's pairing composition has had none. Alternatives considered:
  - Keeping D91 with fixes. It delivers Codex, the phone and desktop apps and the Store sooner, at the cost of the conflicts above, of screen patterns pinned to vendor CLI versions, and of replaying a patch series on a repository that merges many changes a day.
  - herdr (Apache-2.0). It is a binary, not a library; it builds a C library with Zig; it links machines only through SSH; its status drops whether a blocked agent waits on a permission or a question; and it accepts no outside pull requests.
  - A hybrid that keeps OpenHarness's relay or apps. The apps speak the daemon's protocol, so keeping them means keeping the daemon or porting its protocol and its non-standard pairing exchange byte for byte.
- Consequences:
  - Lost for now: OpenHarness's desktop and phone apps, its Store and companions, its other engines, adopting sessions the person started by hand, and the live terminal view of a remote agent.
  - BUILD.md section 6.13 is rewritten to stages S1 (link), S2 (node and Claude), S3 (Codex) and S4 (relay and discovery) with new acceptance text; section 4.1 gains `snow` and loses `sha1`; section 7 replaces WP12's two risks with: the link's framing and pairing are Eileen's own and unaudited, and the Codex app-server interface is young.
  - The Node 24 lane for `mesh/`, the `mesh-hosts` check and its fuzz target are removed by amendment. `NOTICE` does not gain OpenHarness's notice.
  - The Codex driver moves forward from a designed slot to WP12's third stage.
  - OWNER-DIRECTION.md records the owner's words of 2026-12-13 and that they replace "the code copied fully" and "easily merge in their changes" of 2026-12-12.
  - Playbook: section 2.4's crate table changes `eileen-mesh`'s row; no other section is affected.
- Source: `docs/wp/WP12-mesh.md` at `origin/wp12/mesh-import`; `crates/eileen-harness/src/lib.rs` and `crates/eileen-mesh/src/` at f0495a10; OpenHarness at e03f8ba3 (`cli/src/lib/e2ee/core.ts`, `cli/src/engines/`); herdr at fc0f99a5 (`Cargo.toml`, `crates/ghostty-vt/build.rs`, `src/pane/osc.rs`, `src/detect/manifest_update.rs`, `src/update.rs`, `CONTRIBUTING.md`, `docs/next/api/herdr-api.schema.json`); Orca's `src/main/agent-hooks/README.md` (table of 2026-11-17); Paseo's `SECURITY.md`; the `snow` README and crates.io (read 2026-12-13).
```

## 11. Questions for the owner before approving

1. Is the phone or desktop app part of what you wanted from OpenHarness, or only "my Claude runs agents on my other computers"? The recommendation assumes the second.
2. Is typing a 20 character code once per pair of machines acceptable, or is the six-character code worth an unaudited PAKE crate?

## 12. The owner's conditions of 2026-12-13, and how the design meets them

The owner accepted the Rust core on conditions, spelling tidied: "I like the OpenHarness thing because people are always updating it, but if Eileen can take all the ideas and reproduce them in a better way, then it would be acceptable, but it must be really good", and "make it a plug and play thing so OpenHarness can go in if it needs to". Three additions answer them: a backend boundary that OpenHarness can plug into, a parity matrix with an upstream watch, and measured quality bars for the gate.

### 12.1 A plug-and-play backend

`eileen-mesh` defines one trait, `MeshBackend`, and everything above it (the MCP tools, the core's jobs, the HUD, the phone client) talks only to that trait:

- **Operations:** `machines`, `agents`, `start`, `tell`, `wait`, `question`, `answer`, `recap`, `read`, `interrupt` and `stop`, each with a deadline. There is also an event stream of typed `MeshEvent`s: turn started, tool call, question, permission waiting, turn ended, agent gone.
- **Invariants every backend keeps:** an answer never keys a permission prompt, and every field from a machine is untrusted and bounded. The tests are one conformance suite in `eileen-mesh` that runs against each backend, in the way the platform traits of BUILD.md section 3.4 have conformance suites.
- **`RustNode`, the default:** Eileen's own node and Noise link as D96 describes.
- **`OpenHarnessDaemon`, an alternative:** it drives an OpenHarness daemon that the owner installs from upstream, through its local socket.
  - The client written in WP12's first pull requests is kept for this adapter, not deleted: `wire.rs`, `ws.rs` and the `mesh_daemon_line` fuzz target.
  - No OpenHarness code enters Eileen's repository.
  - The adapter always sends `allowPermissions: false`, restricts engines to Eileen's routes, and is selected by `mesh.backend = "openharness"` in the owner's configuration.
  - Its known conflicts are stated on the setting's help text: the daemon writes hooks and allow rules into vendor settings (section 5).
- **Mixing:** one machine can run one backend and another the other. The core sees machines and agents, not backends.

So if the Rust core falls short, or OpenHarness ships something Eileen wants before Eileen has it, OpenHarness goes in as a setting, with nothing above the trait changing.

### 12.2 Parity matrix

Each OpenHarness capability (report C, sections 1.2 to 1.8, and upstream's README at e03f8ba3) maps to the Rust core's equivalent, its stage, and why it is equal or better, or it is listed as deferred. The matrix lives on in `docs/wp/WP12-mesh.md` and is updated with each stage.

| OpenHarness capability | Rust core equivalent | Stage | Equal or better, and why |
|---|---|---|---|
| A daemon on each machine | `eileen mesh serve` under `eileen_supervisor` | S2 | One binary, no Node runtime, the supervisor's restart and memory rules |
| Agents in tmux or a pty host, driven by keystrokes | Headless drivers: stream-json for Claude, app-server for Codex, ACP for the rest | S2, S3 | Typed protocol frames instead of screen patterns pinned to CLI versions |
| Sixteen engines | Claude, Codex, then any ACP agent: Grok, OpenCode, Goose, Pi and others that speak ACP | S3 | One generic ACP driver covers most of the list without per-engine screen code |
| Question detection by hooks plus screen reading | Questions arrive as typed events (`AskUserQuestion` tool use, app-server and ACP requests) | S2 | No regex over drawn text, so no silent break when a CLI redraws a dialog |
| Answering a question | `mesh_answer`, matched to the question id | S2 | Same exact-match rule; a stale id is refused |
| Permission prompts answerable by default | Permission requests go to the owner's core and HUD, answered by the owner only | S2 | Safer: nothing answers a permission for the owner |
| Writes hooks and allow rules into vendor settings | Nothing written to vendor settings; per-session flags only | S2 | No conflict with Eileen's rules, and nothing to undo on uninstall |
| Transcript tailing and per-engine normalisers | Events from the protocol stream, mapped to `MeshEvent` | S2 | One mapping per protocol, not per engine version |
| Recaps by background `claude --print` workers | A recap built from the event stream in OpenCode's template (report B, B10), with an optional model summary only on request | S2 | No hidden model calls on the remote machine's plan |
| `harness_wait`, `harness_read`, `harness_search`, `harness_whoami` | `mesh_wait`, `mesh_read`, `mesh_agents` with a filter, and `mesh_machines` | S2 | Same set; `wait` carries a deadline |
| Interrupt (Esc) and close | `mesh_interrupt` and `mesh_stop` | S2 | Same |
| Agents starting agents (switch, default off) | Only the owner's core starts work; one hop | S2 | Deliberately stricter |
| New project folder created and trusted | The node creates the folder; Eileen's worktree code (#394) for coding jobs | S2 | No write to vendor trust state |
| Pairing: 6-character code, CPace-style PAKE, pinned Ed25519 | Noise XXpsk3 with a 20-character one-use code, then Noise KK with pinned keys | S1 | An audited library (`snow`) instead of an unaudited PAKE composition |
| Persistent remote password | Not offered; pinned keys replace it | S1 | Removes a long-lived human secret |
| Company relay with accounts, WebRTC paths | Eileen's relay, no accounts; direct TCP on the home network or a VPN | S4 | No third party; WebRTC hole punching is deferred |
| Discovery on the home network | mDNS discovery of paired nodes | S4 | Same |
| Phone app (Flutter) | Eileen's own phone client on the same link | S5 | The owner's choice: Eileen's own connector |
| Desktop app | Eileen's HUD and voice | n/a | Eileen's interface already covers this |
| Live terminal view and typing into a remote agent | Deferred: a PTY lane with OSC 7501 state, view first | after S5 | Deferred; the vendor's own resume command works meanwhile |
| Adopting sessions started by hand | Deferred: list them read-only (`claude agents --json`) | after S5 | Deferred |
| Store and companions | Eileen's skills and plugins | n/a | Not reproduced; Eileen's learning loop is its equivalent |
| Engine install-if-missing | `eileen doctor` names what is missing; the owner installs | S3 | Deliberately stricter: no `curl | bash` from a daemon |
| Fast upstream updates | The upstream watch below, plus the OpenHarness backend for anything wanted sooner | ongoing | Ideas are taken on purpose instead of code replayed blind |

### 12.3 Keeping up with OpenHarness

- A weekly job in the repository reads OpenHarness's release notes and merged pull requests since the last commit it saw (through `git ls-remote` and the public release feed; it clones nothing into Eileen).
- It writes a short report to the `devhub` branch: what is new, and which parity row each change touches or whether it is a new row.
- An item the owner wants becomes a row in the matrix and a WP12 pull request, or the owner switches that machine to the OpenHarness backend until it lands.
- The adapter's conformance suite runs against a pinned OpenHarness release in the owner-run lane, so a daemon update that breaks the adapter is seen before the owner relies on it.

### 12.4 Quality bars for the gate

"It must be really good" becomes numbers. At the gate (four weeks after D96 is accepted, section 13) bars 1 to 5 and 7 must hold for the Rust core; bar 6 is measured at WP12's acceptance. Each holds on the owner's Mac and one other computer, recorded in `docs/wp/WP12-mesh.md`:

1. **Pairing** takes under 60 seconds from starting it to the first command, including typing the code.
2. **A remote Claude session's first output** arrives within 5 seconds of the same session started locally, on the home network.
3. **A permission request round trip** (raised on the remote machine, shown on the Mac's HUD, answered, resumed) adds under 2 seconds on the home network, excluding the owner's own time to decide.
4. **Recovery:** a dropped network for up to 60 seconds loses no job. The link reconnects within 10 seconds of the network returning, and the core sees every event in order.
5. **No vendor configuration changes:** a test hashes the vendor settings, rules and trust files on both machines before and after a full session and finds them unchanged.
6. **Side by side:** the same three tasks run through the OpenHarness backend and the Rust core, the OpenHarness runs on separate machines or separate user accounts so its vendor-file writes never touch the machines bar 5 checks. The Rust core matches or beats OpenHarness on pairing time and time to first output, and completes every task OpenHarness completes.
7. **Robustness:** the link's fuzz targets are clean for 10 minutes, and the simulator's pairing, reconnect, replay and silent-node scenarios pass on the pull request seeds.

If a bar fails, the owner chooses between extending, switching those machines to the OpenHarness backend, or returning to D91.

### 12.5 Pairing without typing

The owner asked on 2026-12-13 whether pairing could be easier, "like passkey or something". Passkeys (WebAuthn) prove a person to a relying party, a server, and Mesh deliberately has none, so they do not fit device-to-device key exchange. The easy path keeps the same 100-bit one-use secret and moves it by camera:

1. **Phone.** The device being paired shows the secret and its key fingerprint as a QR code; Eileen's phone client scans it and runs the same `Noise_XXpsk3` handshake.
2. **Another computer.** The new computer shows its QR code; the owner scans it with the already-paired phone, which sends the secret to the owner's core over the existing link, and the core and the new computer pair. The pairing counts only when started by the owner on the new machine and scanned by the owner, so report C's rule that no paired machine pairs another on its own still holds.
3. **Fallback.** Typing the 20-character code, for a machine with no phone at hand.

Not chosen: comparing a short number on two screens (Bluetooth's numeric comparison). With six digits it is safe only with a commitment step before the keys are revealed, which Noise's XX pattern does not give; getting that right is extra cryptography for little gain over a scan.


## 13. Corrections after independent review (2026-12-13)

An independent review of D96 and this study found gaps. Where this section differs from an earlier one, this section governs.

- **The OpenHarness backend is an owner-granted exception.** An upstream OpenHarness daemon writes hooks, allow rules and trust state into vendor files (section 5.1) and carries its company's services. So the backend runs only on machines the owner switches to it, with the company's sign-in, usage reports, self-update and relay turned off by the daemon's own settings (D91's removal list is the checklist), and on those machines D96's vendor-configuration rule is suspended by the owner's choice, shown on the setting. With `allowPermissions: false` its permission prompts stay on the remote machine and are never routed to the core, so the conformance suite's permission cases and WP12 acceptance 1's permission step apply to the Rust core only. Its side-by-side runs use separate machines or separate user accounts.
- **Pinning needs key confirmation.** In `Noise_XXpsk3` the pre-shared key enters only with the third message, so a side must not pin the other's static key until it has received an authenticated transport message from it. The new device always initiates and the core responds; each pins only after that confirmation, and the key fingerprint carried in the QR code must match.
- **Pairing a computer needs physical confirmation on both ends.** When the phone relays a scanned secret, the core shows the new machine's key fingerprint on its HUD and pairs only after the owner's physical confirmation there; the new machine shows the core's fingerprint and asks for local confirmation. This also defeats someone who photographs the QR code and races to pair first. The phone pairs only with the core, and a node accepts work only from the core's key.
- **The phone shows permission requests; it does not answer them in v0.1.** Section 2.5 accepts only the owner's physical input at the PC, and D79 leaves device-signed approvals from a paired device for later. The phone lists jobs and requests, reads recaps, answers an agent's questions and sends voice or text to the core; approving from the phone waits for an amendment to section 2.5, `ApprovalSource` and D79.
- **Timeline.** Section 6 puts a first remote Claude session at 3 to 4 weeks, so the gate is four weeks after acceptance, not two, and checks the bars of section 12.4 other than the side-by-side run. With S5 (phone), the backend trait and its two-backend conformance suite, the weekly watch and the ACP routes, the estimate to WP12's acceptance is 9 to 12 engineer-weeks, not 6 to 8; the import's 7 to 10 did not include a phone client either.
- **Where the node is composed.** `eileen-mesh` must not depend on `eileen-harness`. It defines the `MeshBackend` trait and a `SessionStarter` trait; `eileen-cli`'s `eileen mesh serve` composes `RustNode` with an `eileen-harness` driver behind `SessionStarter`. The Codex app-server driver is `eileen-harness`'s, built by WP3 or by WP12 through an amendment to WP3's files.
- **Link rules.** No command is carried in a Noise handshake payload, since a KK first message is replayable and not forward-secret. The relay accepts only connections that complete a Noise handshake with the relay's own key from keys the core registered with it, so an exposed relay is no open forwarder.
- **Fuzz targets kept.** Both `mesh_daemon_line` and `mesh_websocket` stay with the OpenHarness backend.
- **Stale text above.** Sections 1 and 7 still say the phone app is lost; the owner's phone is served by Eileen's own client (S5). Section 11's questions are answered: the phone matters through Eileen's own connector, and the 20-character code, shown as a QR code, is accepted. Section 8 step 7's gate is replaced by the four-week gate.

## Sources

- The repositories and reports named in section 2.
- [snow on crates.io](https://crates.io/crates/snow) and its [README](https://github.com/mcginty/snow) (Trail of Bits review); [spake2 README](https://github.com/RustCrypto/PAKEs/tree/master/spake2); [RUSTSEC-2024-0011](https://rustsec.org/advisories/RUSTSEC-2024-0011.html), the earlier `snow` advisory; [portable-pty on crates.io](https://crates.io/crates/portable-pty).
