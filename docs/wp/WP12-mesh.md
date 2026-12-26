# WP12: Mesh

The living plan for work package 12 of [BUILD.md section 6.13](../BUILD.md#613-wp12-mesh-agents-on-every-computer).
The design is decision [D96](../DECISIONS.md#d96-mesh-is-eileens-own-rust-node-and-link-the-openharness-import-is-not-merged)
and [the Mesh study](../research/2026-12-mesh-core.md).

## Goal

Claude on one of a person's computers starts and drives coding agents on another. Each computer runs
Eileen's own node, and they talk over Eileen's own encrypted link.

## Files

WP12 owns `crates/eileen-mesh`, the `eileen mesh` subcommands, Mesh's fuzz targets with their corpora,
`scenarios/mesh/` and this file. Contracts types, the supervisor's node mode, the `eileen mesh` entry in
`eileen-cli` and every pin go in by amendment.

## Stages

| Stage | State |
|---|---|
| S1, link | the link itself, without IO, is built (2026-12-23); its fuzz target `mesh_link` too; the file of keys and paired computers (`eileen_mesh::roster`) too; it runs over a real TCP connection (`eileen_mesh::conn`), tried on one computer only, and over a simulated network that cuts, falls silent and damages bytes (`tests/it/sim.rs`); when to dial again is `eileen_mesh::redial`. What a fault lost is made good on the next connection, by S2's requests |
| S2, node and Claude | built: the node with its connections and pairing (`eileen_mesh::serve`), its book of agents and their host (`agents`, `host`), the way to another computer (`remote`, `backend`), the MCP tools (`tools`), Claude on a node and what it may do there (`eileen-cli`'s `mesh::{starter, hub, agent}`), the question to the person about what an agent wants (`mesh::asks`), the bypass mode where the orders come from (`mesh::asks`) and where the agents work (`mesh::mode`), and the command `eileen mesh`. `eileen-cli`'s `tests/it/mesh/e2e.rs` pairs two computers on one and runs an agent on the other one through the real `eileen-shim`, with a stub in place of the claude CLI. No real Claude has run on another computer yet |
| S3, Codex and the other routes | begun: the messages of the Codex app server are read and written (`eileen_harness::codex::wire`, 2026-12-26); no driver sends them yet |
| S4, relay and discovery | not started |
| S5, phone | not started |
| OpenHarness backend | its protocol client is built (#308, #340, #364, #419), and so is the trait it is to serve (`eileen_mesh::backend`); the two are not joined |

Acceptance and the gate's measurements go here as they are taken. None has been taken yet. The gate falls
on 2027-01-10, four weeks after D96. Until a row changes, the parity matrix stays in
[the study, section 12.2](../research/2026-12-mesh-core.md#122-parity-matrix).

## The link, as built

`eileen_mesh::link` holds it; its module docs say how it works and what each limit is. The choices the
study left open:

- **The version is chosen, not announced.** Before any encryption the dialer lists the link versions it
  speaks and the listener picks one. A version covers everything after that, the cipher included, so the
  whole link can be replaced while the two computers run different releases. Both messages are bound into
  the handshake, so nobody on the path can force an older version. Every dialer also offers a version
  that will never exist, so that no listener comes to rely on knowing them all.
- **The listener is not told who calls.** `Noise_KK` needs both keys before the first message. A
  fingerprint sent in the clear would tell an onlooker which machines a person has, so the listener tries
  its pinned keys, at most 16.
- **Two proofs and two approvals.** After either handshake each end sends an encrypted record that proves
  it finished. Pairing then waits for both people to approve, and only then does either end learn a key
  to pin. A pairing line carries no message. The computer that shows the code sends its record second,
  once the code is used up ("Pairing, as built" says why).
- **Only a computer that holds the code uses it up.** Every connection that asks to pair within the code's
  minute tries it, and the first that proves it holds the code takes it. A wrong code costs nothing, since
  nobody guesses 100 bits in a minute. At first a code was gone with the first connection that asked, and
  the next one waited, up to 5 minutes. So ten bytes from anybody on the same network kept two people from
  ever pairing.
- **Typing mistakes.** Letters that look alike read as one, and a wrong one is typed again. A check letter
  would catch it sooner, but would take 5 of the 100 bits.
- **An order cannot be held back for long.** Whoever carries the bytes can neither read nor change an
  order, but could deliver it hours late. Each end gives a sign of life every 5 s, inside the encryption,
  that says how many of the other's came. An end whose sign is not confirmed within 60 s ends the
  connection, and so does one that hears no record for 30 s. A computer that slept counts that time too,
  so it does not wake to orders from before. It reads it from a clock that goes on during sleep
  (`eileen_mesh::elapsed`), since the time of day can be set back, also on waking.
- **Failures and refusals are counted apart.** A computer that is away is dialled every few seconds for as
  long as it takes; one that refuses, or greets and leaves again at once, ever more slowly, up to half a
  minute. Only refusals in a row count, and only a connection that lasted for ten seconds clears the count
  (`eileen_mesh::redial`).

The `mesh_link` fuzz target feeds either end a stranger's bytes, and lets the input drive two honest ends
with someone on the path. It cannot yet play a paired machine that breaks the rules, nor one that is
wrong in the same way at both ends; the unit tests in `link::tests` hold those.

## Prior art

Read in their code on 2026-12-23.

| Project | Read | Taken | Better here |
|---|---|---|---|
| Tailscale (`control/controlbase`, 71dd0c8) | `conn.go`, `messages.go`, `fuzz_test.go` | a failed decryption ends the connection for good; the version is bound into the handshake | the version is chosen from a list; a close is told apart from a cut |
| rust-libp2p (`transports/noise`, d1d9a59) | `io/framed.rs`, `io/handshake.rs` | a two-byte length before each Noise message | a frame past its limit is refused from its header, not held up to 64 KiB |
| rust-lightning (`ln/peer_channel_encryptor.rs`, e1f7f04) | the whole file | a new key every so many records in each direction | none needed |
| rust-lightning (`ln/peer_handler.rs`, e1f7f04) | its pings and timers | a peer that does not answer a ping while it goes on sending is given up all the same | the end that listens is protected from what is held back, not only the end that sends the ping |
| WireGuard for Linux (`drivers/net/wireguard`, torvalds/linux at a79543c) | `timers.h` | the age of a key is told by the clock that counts sleep | timers still go by the ordinary clock, so a test can pause them; the same on macOS, whose ordinary clock stands still too |
| Paseo (`packages/relay`, bc15df2) | `crypto.ts`, `encrypted-channel.ts` | refusing an all-zero key agreement | keys with forward secrecy on both sides, counters instead of random nonces, and the listener proves itself before the dialer sends anything |
| `snow` 0.10.3 | `builder.rs`, `handshakestate.rs`, `resolvers/default.rs` | the handshakes and the ciphers | the caller's randomness, served once; the all-zero check, which `snow` leaves to its caller |
| Paseo (`packages/server/src/server/agent`, [bc15df2](https://github.com/getpaseo/paseo/tree/bc15df2/packages/server/src/server/agent)) | `tool-policy.ts`, the Claude provider | a question is held until somebody answers it or its turn ends | whoever starts an agent there picks what it may do unasked. Here a start names no permissions: one rule in the core's code says it for this computer's workers and for the agents of another |
| Codex (`codex-rs`, [1c48bf8](https://github.com/openai/codex/tree/1c48bf8/codex-rs), read on 2026-12-24) | `app-server/src/request_processors/thread_processor.rs`, `config/src/config_requirements.rs`, `config/src/constraint.rs` | the computer that runs the agent has the last word: a start whose approval policy or sandbox its own list does not have is refused | a start names a folder and nothing else to refuse. There, a start that may write also marks its folder as trusted for good in Codex's own settings, so the driver of stage S3 has to ask Codex not to |
| Codex (`codex-rs/hooks`, [1c48bf8](https://github.com/openai/codex/tree/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/hooks), read on 2026-12-24) | `engine/mcp_runner.rs`, `engine/discovery.rs`, `events/pre_tool_use.rs`, `config_rules.rs` | a hook that calls a tool, stops the call when it fails, and can belong to one session with no file written (decision D110) | an empty answer, or one that is not JSON, lets the call run there, so Eileen's `guard` gives neither; a hook that lost its trust is passed over there without a word, so the driver asks for the session's own list before the first turn, and ends a session in which a call starts that the guard never let through; and a trial on each computer shows that the hook holds |
| Codex (`codex-rs/config/src/loader`, [1c48bf8](https://github.com/openai/codex/tree/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/config/src/loader), read on 2026-12-25) | `mod.rs` | a repository's own settings count only where the user trusts it, and a session's own word on that comes before the user's file | here they count nowhere: a session calls its folders untrusted for itself alone, under the name that Codex looks up first, and Eileen hands over the `AGENTS.md` that Codex then leaves out |
| Happy (`packages/happy-cli/src/codex`, [ec72c10](https://github.com/slopus/happy/tree/ec72c10f565fe8bfbb703b9dd8f93fa2b55c1a33/packages/happy-cli/src/codex), read on 2026-12-24) | `codexAppServerClient.ts` | Codex's app server on standard input and output; one turn ends before the next begins, so a late interrupt cannot hit the new one | there only what Codex asks about is stopped, here every call is judged first; a request that nobody knows gets an empty answer there, and here an error, which Codex takes as a no |
| Paseo (`packages/server/src/server/agent/providers`, [bc15df2](https://github.com/getpaseo/paseo/tree/bc15df20e4a9a95697404548427af2f5954cad1c/packages/server/src/server/agent/providers), read on 2026-12-24) | `codex-app-server-agent.ts`, `codex/app-server-startup.ts` | one app server starts at a time, since they share a database; what still runs after an interrupt is ended | it reads the user's Codex settings to join their instructions with its own, because `developerInstructions` takes their place; here `additionalContext` adds words and reads nothing |
| vibe-kanban (`crates/executors`, [09576b3e65](https://github.com/BloopAI/vibe-kanban/tree/09576b3e6589abe3ee11d090fc1abd506bc39272/crates/executors), read on 2026-12-24) | `executors/codex/client.rs` | nothing; it shows that a `decline` brings the model no words, so the reasons go after it as a new turn | the hook's denial brings its reason with it; and there Codex's own crates are linked at one release, here the few messages in use are written by hand and compared with the schema a Codex prints |
| The ACP adapter for Codex ([17f3656](https://github.com/agentclientprotocol/codex-acp/tree/17f365649b0fdda2a473268d67d3b62ad8539430), read on 2026-12-24) | `CodexApprovalHandler.ts`, `CodexElicitationHandler.ts`, `CodexHookTrust.ts`, `mock-responses-server.ts` | a lowest version that a CI job proves; a real Codex in tests, on a model that the test plays, which becomes Eileen's trial | it trusts a hook by writing the user's settings, here the session alone says so; it finds the call behind a question about an MCP tool by the server, here by the server, the tool and the input |
| Paseo (`packages/server/src/server/access`, bc15df2, read on 2026-12-24) | `index.ts`, `pairing-offer.ts` | an invitation is good for one computer and can be taken back | it is good for a minute, not for a day, and whoever has it still needs two people's yes, where Paseo lets them in |
| KDE Connect (`core/backends`, [45e8557](https://github.com/KDE/kdeconnect-kde/tree/45e8557/core/backends), read on 2026-12-24) | `pairinghandler.cpp`, `pairinghandler.h` | both screens show one value made of both keys, whichever way round (`verificationKey()`, `pairinghandler.cpp:188-209`), and both people say yes | the value has 125 bits, too many to search for keys that make both screens agree. There it has 32, the first 8 hex digits of a hash of the keys and the time. The side whose yes is last waits to hear that it arrived. There it counts as paired once the answer is handed to the socket. The other side waits 10 s longer than an answer may take. There both give up after the same 30 s, so an answer in the last second pairs only one |
| magic-wormhole ([fbe1a35](https://github.com/magic-wormhole/magic-wormhole/tree/fbe1a35), read on 2026-12-24) | `src/wormhole/_dilation/connector.py`, `connection.py` | all ways to the other side are tried at once; one side picks the connection, and the other learns which one it is by what is sent on it | the pick needs no message of its own, since the code can be used up on one connection only |
| Happy (`packages/happy-cli`, [ec72c10f](https://github.com/slopus/happy/tree/ec72c10f/packages/happy-cli), read on 2026-12-24) | `src/claude/utils/permissionHandler.ts` | what waits is a state that the person's other device reads, and is answered by the request's number | an answer is a yes or a no to what was shown. There it can carry another input, and a yes to a command can hold for all that begin with it, `git log; rm -rf ~` after `git log`. Here every request ends by itself |
| vibe-kanban ([09576b3e65](https://github.com/BloopAI/vibe-kanban/tree/09576b3e65), read on 2026-12-24) | `crates/services/src/services/approvals.rs`, `crates/executors/src/executors/claude/client.rs` | the person's own words go to the model with their no | the person reads the whole call. There they get the tool's name. An agent goes on when nobody answered, where its turn ends there. What waits has a maximum |
| opencode ([c9250701](https://github.com/anomalyco/opencode/tree/c9250701400f698837b916e5707cd6d86f3f3ce9), read on 2026-12-24) | `packages/core/src/permission.ts` | when nobody can be asked, the no comes at once and has words | each call has an answer of its own. There a no to one call refuses all that the same message asked for, a request waits for ever, and "always" stores a pattern for the project |
| Codex (`codex-rs/tui`, [1c48bf8](https://github.com/openai/codex/tree/1c48bf8/codex-rs/tui), read on 2026-12-24) | `src/bottom_pane/approval_overlay.rs` with `clipping_tests.rs`, `src/exec_command.rs` | one request stands at a time, and one that is settled elsewhere leaves | each row of a request has a mark. There only the first line of a command has one, so any other stands as Codex's own lines do. What draws nothing is dropped there without a word, and a long command is cut while its yes can be chosen. Of those that wait the newest comes next, and nothing says how many there are |
| Happy ([ec72c10f](https://github.com/slopus/happy/tree/ec72c10f), read on 2026-12-24) | its apps' `ChatPermissionButtons.swift` and `PermissionFooter.kt` | while one answer is on its way no other can be given | one that did not get there says so. There the request stays, without a word |
| Paseo (`packages/cli`, [bc15df2](https://github.com/getpaseo/paseo/tree/bc15df2/packages/cli), read on 2026-12-24) | `src/commands/permit`, `src/output/table.ts` | nothing | a yes is for one request that was read, and the system checks who gives it. There `permit allow <agent>` allows all that is open at that moment, also what nobody has seen, and `permit ls` shows no call |
| Claude Code (closed), by [its changelog](https://github.com/anthropics/claude-code/blob/9ad4ed1ac70bf7f2569c45300b7312759e055d38/CHANGELOG.md), and [Trail of Bits](https://blog.trailofbits.com/2025/04/29/deceiving-users-with-ansi-terminal-codes-in-mcp/) on it, read on 2026-12-24 | its fixes of commands that hid a part of themselves: behind tabs, invisible characters or a comment in the first line | something is shown in place of an escape byte | each blank and each character that draws nothing is told, so what a new Unicode brings hides nothing either |
| sudo ([3d19f16](https://github.com/sudo-project/sudo/tree/3d19f16a6b4e3dbc6c04c1756bd333f45a77b113), read on 2026-12-24) | `lib/util/lbuf.c`, `lib/eventlog/eventlog.c`, `lib/util/term.c`, `src/tgetpass.c` | it breaks its rows itself, writes a control character as its number, and throws away what was typed before its question | it reads bytes, so what hides or reorders text in Unicode passes there. It throws that away before its question is on the screen, so what is typed meanwhile into a terminal that stands still is a part of the answer. Here that goes only once the question can be read |
| polkit's agent for a terminal ([d19a62d](https://github.com/polkit-org/polkit/tree/d19a62d5f94add1beb325fe29e5fba4fb5e9f126/src), read on 2026-12-24) | `polkitagent/polkitagenttextlistener.c`, `programs/pkexec.c` | no second question opens while one is open | a call is never cut and never written as it came. There the message is written as it is given, and `pkexec` cuts the middle out of a command of more than 80 characters |
| magic-wormhole (fbe1a35) | `src/wormhole/cli/cmd_send.py` | the whole command for the other computer is shown, ready to type | the code is not part of that command |
| croc (2008063) | `src/cli/cli.go` | the same | croc calls a code in the arguments insecure, and offers a variable; here it is typed |
| OpenSSH ([fd66e88](https://github.com/openssh/openssh-portable/tree/fd66e88554), read on 2026-12-25) | `confirm` in `sshconnect.c` | `yes` goes on, an empty line, `no` and the end of the input stop, and anything else is asked again. There the pasted fingerprint goes on too | the whole line counts. There its first word does, so `yes but` goes on |
| sudo ([3d19f16](https://github.com/sudo-project/sudo/tree/3d19f16a6b4e3dbc6c04c1756bd333f45a77b113), read on 2026-12-25) | `src/tgetpass.c`, `lib/util/term.c` | what was typed before a question is thrown away | that goes once the question is on the screen. There it goes before the question is written, so what is typed into a terminal that stands still is a part of the answer |
| Tailscale (71dd0c84d, read on 2026-12-25) | `Warnable.TimeToVisible` in `health/health.go` | a fault is shown only once it has lasted for a while | the line names the address that is dialled, so its person sees when it is an old one |
| tracing ([17d0fa5](https://github.com/tokio-rs/tracing/tree/17d0fa510b), read on 2026-12-25) | `tracing-appender/src/non_blocking.rs` | a thread of its own writes, and the end waits for it for a short time only | whether a home is missing is looked up when the line can be shown. There a line is written as it was, however late |
| Syncthing (3875bc4) | `cmd/syncthing/main.go` | one lock on the data folder for whoever changes it | the second process says what to stop, in place of waiting |
| Matter ([connectedhomeip 5a205d1](https://github.com/project-chip/connectedhomeip/tree/5a205d1), read on 2026-12-24) | `src/app/server/CommissioningWindowManager.cpp`, `src/app/FailSafeContext.cpp` | nothing. A timer there undoes a pairing that was half made; here the half does no harm and pairing again replaces it | a wrong code costs nothing, since nobody guesses this one. There 20 of them close the window, so any stranger can |
| Paseo (`packages/server/src/server/agent`, bc15df2) | `agent-manager.ts`, `agent-timeline-store-types.ts` | one book of agents for every vendor; numbered entries, read from the last one a reader has | what is kept is bounded, and a reader is told what was dropped; a session is one future, so none runs on that the book calls ended; a request made twice acts once |
| Codex (`codex-rs/core/src/tools/handlers/multi_agents*`, [1c48bf8](https://github.com/openai/codex/tree/1c48bf8/codex-rs/core/src/tools/handlers), read on 2026-12-24) | the tools for its own sub-agents: `spawn`, `wait`, `message_tool`, `interrupt_agent` | starting returns at once, and to wait is a call of its own; an interrupt keeps the agent; its last message is its report; an argument the tool does not take is refused, and so is an empty message | a start, a message or an interrupt whose answer was lost is made again by the same call, and is done once; a wait gives the recap of whoever is ready, and says who works, whose computer is away and who is lost |
| Paseo (`packages/server/src/server/agent`, [bc15df2](https://github.com/getpaseo/paseo/tree/bc15df2/packages/server/src/server/agent), read on 2026-12-24) | `tools/paseo-tools.ts`, `activity-curator.ts` | an agent is started, told more, interrupted and stopped by tools of their own; what it did is shown by each tool's name and what that was used on | an answer keeps to its budget however much there is to tell, and says what it left out; an error says what to do next; the same use is shown once and counted; any caller can wait for agents, where no tool there waits and only a caller that Paseo runs itself is sent a message later |
| Paseo ([bc15df2](https://github.com/getpaseo/paseo/tree/bc15df2), read on 2026-12-24) | `docs/timeline-sync.md`, `packages/client/src/daemon-client-core.ts`, `packages/client/src/creation` | a gap is read page by page until nothing newer is left; a request that comes to nothing says whether it may have been carried out | there only what creates an agent or a workspace is taken up again after a cut, and every other request ends with its connection; here each outlives it and is made again on the next, under the ids that make it safe |
| Syncthing ([3875bc4](https://github.com/syncthing/syncthing/tree/3875bc4), read on 2026-12-24) | `lib/protocol/protocol.go` | nothing: a request ends with its connection there | the same as above |
| rust-libp2p ([d1d9a59](https://github.com/libp2p/rust-libp2p/tree/d1d9a59), read on 2026-12-24) | `swarm/src/connection`, `protocols/request-response` | nothing: a request ends with its connection there too | the same as above |
| Tailscale ([71dd0c84d](https://github.com/tailscale/tailscale/tree/71dd0c84df5ff1b85cbe07bf5bdcef1a51b48238), read on 2026-12-24) | `derp/derphttp/mesh_client.go` | a new connection starts with all there is, then only news follows | a computer that returns tells only what is new, and nothing known is taken back |
| Syncthing (3875bc4, read on 2026-12-24) | `lib/connections` | all addresses of a computer are dialled side by side, each a little after the one before | the newest connection takes the place of the older. There it is refused until the old one has been silent for five minutes |
| Tailscale (71dd0c84d, read on 2026-12-24) | `control/controlhttp`, `derp/derphttp/mesh_client.go` | the first address on which the computer proves itself wins | a quiet connection is replaced before it is given up. There and in Syncthing its end comes first |
| rust-libp2p (d1d9a59, read on 2026-12-24) | `swarm/src/connection/pool/concurrent_dial.rs` | either a limit on how many addresses are dialled at once, or a short delay before each | both together |
| robius-authentication (`crates/authentication/src/sys`, [f5dec09](https://github.com/project-robius/robius/tree/f5dec09145dfee714387d0c9e92cd872a9d292dc/crates/authentication/src/sys), read on 2026-12-24) | `apple.rs`, `windows/mod.rs`, `linux/mod.rs` | Touch ID, Windows Hello and polkit behind one trait (decision D108); a new context for each question on macOS, since a used one lets the next pass unasked | a question can be taken back and has a deadline; its words are refused when a person could not read them whole |
| polkit (`src/polkit`, [d19a62d](https://github.com/polkit-org/polkit/tree/d19a62d5f94add1beb325fe29e5fba4fb5e9f126/src/polkit), read on 2026-12-24) | `polkitauthority.c` | the person is asked only for something they did themselves | there it is advice to the program that asks. Here the request waits in Eileen's own window, and only the person opens the check, so no agent chooses when |
| Bitwarden (`desktop_native/biometric/src`, [6fdd01b](https://github.com/bitwarden/clients/tree/6fdd01bf2bdcee11012e77942ebdff66062b3296/apps/desktop/desktop_native/biometric/src), read on 2026-12-24) | `linux.rs`, `windows.rs`, `windows_focus.rs` | the check says only yes or no, and polkit shows none of the program's words | the whole request stands in Eileen's own window or terminal beside the system's |
| Secretive (`SecretAgentKit`, [4a54399](https://github.com/maxgoedjen/secretive/blob/4a5439939ac42916ed1470f2c5a236a11737004a/Sources/Packages/Sources/SecretAgentKit/AuthenticationHandler.swift), read on 2026-12-24) | `AuthenticationHandler.swift` | one window at a time, the button that closes it says Deny, and a question that is over closes its window | none of its lasting yes: one check answers one question |
| Codex (`codex-rs/utils/cli`, [1c48bf8](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/utils/cli/src/shared_options.rs), read on 2026-12-24) | `shared_options.rs` | everything allowed is a choice of its own, with a name nobody picks by accident (decision D109) | theirs, a flag at a session's start or Full Access in `/permissions`, has no end; Eileen's mode has one, and off holds from the next call of every session |
| Gemini CLI (`packages/core/src/policy`, [6506765](https://github.com/google-gemini/gemini-cli/tree/65067659da4db7a7f354379b7aa118b3cf2b749a/packages/core/src/policy), read on 2026-12-24) | `policies/yolo.toml`, `config.ts` | a question to the person stays a question when all is allowed | it ends after an hour unless the person says otherwise, it is always seen, and what it let through is on record |
| Zed (`crates/agent`, [51241d4](https://github.com/zed-industries/zed/blob/51241d4560e98778bbf56a645655652b45993e96/crates/agent/src/tool_permissions.rs), read on 2026-12-24) | `tool_permissions.rs` | deleting the root or the home folder is held back even when all is allowed | it asks for one more finger instead of refusing, and reads a variable as its value and as empty |
| Happy (`packages/happy-cli/src/claude/utils`, [ec72c10](https://github.com/slopus/happy/tree/ec72c10f565fe8bfbb703b9dd8f93fa2b55c1a33/packages/happy-cli/src/claude/utils), read on 2026-12-24) | `permissionMode.ts`, `permissionHandler.ts` | nothing: any message from the phone can set its bypass, and choosing the default mode later does not end it | only the system's check turns it on, and off holds from the next call |
| browser-use (`browser_use/repl`, [68dd14f](https://github.com/browser-use/browser-use/tree/68dd14f0b5203a086dac0f50acee6b3322e4bd7f/browser_use/repl), read on 2026-12-24) | `session.py`, `worker.py` | a password by its name, tied to a site if wanted, taken out of the text the model reads | there, code that the model writes runs in the process that holds the value and can read it; here the value goes to the process that types and to no other |
| Skyvern (`skyvern/forge/sdk/workflow`, [689a01a](https://github.com/Skyvern-AI/skyvern/blob/689a01adb40399a9b9552e5198ac11a9858aab5d/skyvern/forge/sdk/workflow/context_manager.py), read on 2026-12-24) | `context_manager.py` | the value takes the name's place at the last moment | the same, for a command too, through its own askpass program |
| Playwright MCP ([5c51bcf](https://github.com/microsoft/playwright-mcp/blob/5c51bcf7ed3e6125c0980dffa02faf5257677779/config.d.ts), read on 2026-12-24) | `config.d.ts` | it says that hiding secrets from the model is a convenience and not a security feature | the same is said here of the whole mode: a rule and not a wall |
| Zed (`crates/agent_servers`, [51241d4](https://github.com/zed-industries/zed/tree/51241d4/crates/agent_servers), read on 2026-12-24) | `acp.rs` | each message finds its session by its id | there all sessions share one queue without a maximum, and somebody has to ask for the end of one that nobody took; here each has a queue of its own with a maximum, and a session that nobody holds is always told to end |
| vibe-kanban (`crates/executors`, [09576b3e65](https://github.com/BloopAI/vibe-kanban/tree/09576b3e65/crates/executors), read on 2026-12-24) | the executors | each vendor's CLI behind one trait | there a start hands back a process that somebody else has to end, and only the start shows that a CLI is missing; here one future is the whole agent, and a node offers only what is there |
| RustDesk (`src`, [c73b624](https://github.com/rustdesk/rustdesk/tree/c73b624d422036047cab7e3b6b0b67e624806423/src), read on 2026-12-24) | `server/connection.rs`, `ui_cm_interface.rs` | whoever sits at the controlled computer takes a permission away in its window; that computer looks at it itself before each act, and tells the other one | nothing counts where nothing shows it. There the connection goes on without the window on macOS and Linux, and what was switched off in it is on again once the other computer has reconnected |
| Teleport (`lib/srv`, [1283425](https://github.com/gravitational/teleport/tree/1283425b60ec5f60d509ba4c791183d452923ff7/lib/srv), read on 2026-12-24) | `sess.go`, `sessiontracker.go` | what needs somebody there stops once nobody can say that somebody is | who is there is told by one connection and one clock on each side. There it is told by comparing the times of day of two computers |
| etcd ([f85a0b3](https://github.com/etcd-io/etcd/tree/f85a0b355cd1fc7a80dd6bc58e0ecde7e41262c1), read on 2026-12-24) | `server/lease/lessor.go`, `client/v3/lease.go` | a grant is a number of seconds that each side counts from when it heard of it, what is left is told rounded up, and a client without an answer gives it up | the clocks count sleep, which Go's does not on Linux; and saying it again gives no time back, where a renewed lease starts anew |
| Privileges by SAP (`PrivilegesAgent`, `PrivilegesTile`, [cbac78c](https://github.com/SAP/macOS-enterprise-privileges/tree/cbac78c232751f7f4cc3c7c503ec6f0a3a1b20cf), read on 2026-12-25) | `AppDelegate.m`, `PrivilegesTile.m` | rights that end by themselves after some minutes, and the minutes that are left in sight on the Dock | the end is a time of day in the user's settings there, so whoever sets the clock or that setting moves it, and the rights outlast a restart. Here it is counted in memory by a clock that no program sets, and the person says each time for whom and for how long |
| sudo (3d19f16, read on 2026-12-25) | `plugins/sudoers/timestamp.c`, `lib/util/gettime.c`, `lib/eventlog/eventlog.c` | a yes lasts for some minutes by a clock that counts sleep | how long is a setting, and nothing says that it is on. A line of its log is handed to the system and not waited for, and `ignore_logfile_errors` runs a command that could not be logged. Here the row is on the disk first, and without it nothing goes through |
| Teleport (`lib/srv`, 1283425, read on 2026-12-25) | `sess.go` | a session whose recording fails is stopped | its administrator can choose that it goes on without one. Here there is no such choice |
| Codex (`codex-rs/tui`, [f8cc658](https://github.com/openai/codex/blob/f8cc658d4616a071489aa0d2d67a04b57cb20412/codex-rs/tui/src/terminal_title.rs)), neovim (`src/nvim/tui`, [eb2e20e](https://github.com/neovim/neovim/blob/eb2e20ec92756d35aed572af91e16fec3f4cbd06/src/nvim/tui/tui.c)), read on 2026-12-25 | `terminal_title.rs`, `tui.c` | what hides is left out of a title (Codex), and the terminal keeps the old one and takes it back (neovim) | both ways to give a title back are taken, so no terminal goes on saying that everything is allowed. Codex leaves an empty one |
| Paseo (`packages/server/src/server/agent/providers/claude`, bc15df2, read on 2026-12-24) | `agent.ts` | what comes late from an interrupted turn is nobody's | there a flag and the result's words tell a late one; here a message goes to the CLI only once the turn before it is over, so nothing has to be guessed |
| Happy (`packages/happy-cli/src/claude/utils`, [ec72c10](https://github.com/slopus/happy/tree/ec72c10f565fe8bfbb703b9dd8f93fa2b55c1a33/packages/happy-cli/src/claude/utils), read on 2026-12-24) | `permissionHandler.ts` | what an agent waits for is a state that both sides hold, not a message that can be lost | a yes carries a digest of what was shown. There, in Paseo and in Codex it names the request and no more, so an app that shows half of a command says yes to all of it |
| Paseo (`packages/server/src/server/agent`, bc15df2, read on 2026-12-24) | `tools/paseo-tools.ts` | nothing: a tool there lets one agent permit another what it asks for | an answer is a request of its own kind, and what the tools hold refuses to carry it |
| Codex (`codex-rs/app-server-protocol`, [1c48bf8](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/app-server-protocol/src/protocol/v2/item.rs), read on 2026-12-24) | `protocol/v2/item.rs` | the reason comes as data beside the call, and every question has a number of its own | what a later release says and this one does not know counts as something that nobody here can allow |
| Paradev (`packages`, [e593fe5](https://github.com/ParadevAI/Paradev/tree/e593fe57e33f9782ffc95aa4d2ba044650aae57f/packages), read on 2026-12-25) | `tools/src/operations/workspaces/create.ts`, `host-service/src/workers/tasks/checkpoints.ts`, `host-service/src/runtime/git/save-uncommitted-changes.ts` | a start on another computer names a worktree or the folder itself (decision D111); an undo puts back only what still is as the turn left it; the marks by which git overlooks a change are lifted before anything is kept | a removal that somebody asks for keeps what is new as well, where theirs only warns; the work comes home without a remote; and a folder without git can be undone too |
| OpenHarness (`cli/src/lib`, [da149ec](https://github.com/autonomous-ai/openharness/tree/da149ec3aba3202cd813ea3146dcdcbac33d272f/cli/src/lib), read on 2026-12-25) | `projectFolder.ts`, `gitProject.ts`, `worktreeDeletion.ts` | making a folder reserves its name; the branch comes first, and only where there is none; one worktree at a time, with ten minutes for it | it looks twice before it removes, and something can change after the second look. Here the copy's agents end first, it is looked at where it was moved to, and each file is compared again right before it goes |
| worktrunk (`src/git`, [df715ed](https://github.com/max-sixty/worktrunk/tree/df715edf81dcbb4a0ba091bc919df9614bda360f/src/git), read on 2026-12-25) | `remove.rs`, `repository/working_tree.rs` | everything is kept before anything is forced, by a copy of the index, so the user's own stays as it is; a branch goes only while it still names the commit that was looked at | what git ignores is kept as well, which its backup leaves out |
| workmux (`src`, [ed6f3ac](https://github.com/raine/workmux/tree/ed6f3ac961a3ffb132f547fbc3e72603a8322250/src), read on 2026-12-25) | `workflow/cleanup_tree.rs`, `remote/git.rs` | a folder that was moved aside is known again by its device and file number before it is deleted, and no link in it is followed | on Windows as well, where others' removals [went through a junction](https://github.com/openai/codex/issues/34702) and deleted files outside |
| OpenCode (`packages/core/src`, [16cf4be](https://github.com/anomalyco/opencode/tree/16cf4bee32b7d609fbd7e6116464d10e2fff60dc/packages/core/src), read on 2026-12-25) | `snapshot.ts`, `git.ts` | a git store of its own that borrows the repository's objects, so nothing is written into the user's | its undo takes back all that changed meanwhile, whoever did it. Here only the agent's files go back, byte for byte, since git converts nothing in the store |
| Codex (`codex-rs/worktree`, [f8cc658](https://github.com/openai/codex/tree/f8cc658d4616a071489aa0d2d67a04b57cb20412/codex-rs/worktree), read on 2026-12-25) | `src/lib.rs`, `src/git.rs` | the filters that the settings name are emptied; the files come in a step of their own; the agent starts in the same subfolder | its worktrees are on no branch, and a hook that the settings name still runs there with git 2.54 |
| xum ([4e49573](https://github.com/coder/xum/tree/4e4957398f238c21654dc8d82da97d200013050d), ideas only, read on 2026-12-25) | `src/node/utils/gitNoHooksEnv.ts` | every hook and driver that the settings name is turned off by its name | the committed attributes still count, so a file that should have Windows' line ends gets them |
| Claude Code (closed), by its page on [worktrees](https://code.claude.com/docs/en/worktrees), read on 2026-12-25 | | `.worktreeinclude`, a lock while an agent works, and a worktree without changes goes by itself | the base is what is checked out and not the remote's branch; a name used again overwrites no branch; a file that git ignores counts as something new |
| Rashomon ([390731a](https://github.com/altrace-dev-role/rashomon/tree/390731ad80), read on 2026-12-25) | `internal/report/report.go`, `docs/design-notes.md` | the ids of all results are held against those that the hook recorded; a call that the CLI refused before its hooks is no gap | there a report says so afterwards; here each result is looked at as it comes, and against what was let run, not only against what was asked about |
| Kontext ([3d790bf](https://github.com/kontext-security/kontext/tree/3d790bf144)) and Gensee Crate ([0a47b53](https://github.com/GenseeAI/gensee-crate/tree/0a47b53c4a)), read on 2026-12-25 | `docs/hook-installation.md`, `docs/macos-app.md` | healthy settings do not show that a session uses its hook; only what comes from the hook does | no settings are read, which come from many places; what ran shows it |
| RustDesk ([c73b624d42](https://github.com/rustdesk/rustdesk/tree/c73b624d42), read on 2026-12-25) | `src/server/connection.rs` | whoever sits at the computer that is controlled sees it, and can end it there | without the window that shows it, a connection there ends on Windows alone. Here the mode ends everywhere, also when the terminal only stands still |
| Codex (`codex-rs`, [f8cc658d46](https://github.com/openai/codex/tree/f8cc658d46/codex-rs), read on 2026-12-25) | `prompts/src/permissions_instructions.rs`, `core/src/session/world_state.rs` | the model is told in words what has changed, and not the whole again | there it waits for the next turn. Here it comes with the next result |
| opencode ([16cf4bee32](https://github.com/anomalyco/opencode/tree/16cf4bee32b7d609fbd7e6116464d10e2fff60dc), read on 2026-12-25) | `packages/core/src/session/instruction-state.ts`, `packages/core/src/instructions/agent.ts` | what the model was last told is kept, and it hears what differs, in the middle of a turn too. The end of a mode says what still holds | what an interrupt may have lost is said again |
| Gemini CLI ([65067659da](https://github.com/google-gemini/gemini-cli/tree/65067659da4db7a7f354379b7aa118b3cf2b749a), read on 2026-12-25) | `packages/core/src/config/config.ts`, `packages/cli/src/utils/windowTitle.ts` | nothing: it writes its system prompt anew | what a model has read stays as it was, so a mode that is over is told as over |

## What nodes say to each other

Two computers are never updated at the same moment, so the layer above the link has to bend too.
`eileen_mesh::node` holds what every message shares; its module docs have the rules and the prior art.

1. **Built.** The first message each way names the versions of this layer, apart from the link's, and what
   the node can do, as open names with a version each. What a node does not know is passed over, a request
   it does not serve is answered `not_supported`, and neither ends the line. `node::tests` pins the bytes of
   version 1 and plays an earlier and a later release. Once a release ships, its recorded messages join
   `fuzz/corpus/mesh_node/`.
2. **Built.** A machine is a random id that owns keys. `eileen_mesh::roster` keeps each with its type, so a
   key or an algorithm can change without pairing again. A pairing gives a key and no id; the first greeting
   over that key's link gives the id, which is held to that key from then on. Nothing announces a new key to
   the other computers yet; that is a request of its own.
3. **Built.** Each start of a node draws a random name for that run and says it in the greeting. A node
   remembers what it was asked only while it runs, so a request that got no answer may be made again only
   where the run is the same. Otherwise a restart in between would start a task twice. The same goes for a
   request that somebody else makes again later.
4. **Next.** An agent's route is an open string that a node lists with its version and what it can do, the
   contracts `Route` once that is an open name. Nothing in the requests or in `MeshBackend` is one vendor's
   or OpenHarness's own.
5. **Stage S4.** The relay forwards by an opaque id and a length, and reads nothing else.

Section 6.13's acceptance 4 wants the node protocol's types in `eileen-contracts`, pinned by snapshots. The
requests' types go there, by amendment. The envelope stays here, since only this crate reads it.

## The host, as built

`eileen_mesh::host` drives the sessions behind the book of agents. What the plan left open:

- **Any AI plugs in as one future.** `SessionStarter::run` is given the task and a line to its host, and
  ends with why the agent is gone. There is no list of methods that each vendor must have, and dropping
  the future ends the agent, so a session that panics or hangs is still recorded as ended, once.
- **Only a home gives orders.** Which computer that is, is this computer's own note, made when it joined
  that one. Any other computer is refused, whatever it asks.
- **Nothing one computer does can fill another's memory.** A request counts as open until its answer has
  left, so a computer that asks on and does not read is cut off. A home that reads too slowly is cut off
  too, and reads on from its last entry over the next connection.
- **Closing is told.** The agents end first, each home that has read all it missed hears how, and only
  then do the connections say goodbye. From the closing on nothing new is settled, and nothing is read. So
  a home that is still reading, or that comes later, hears only that its agents are gone, once Eileen has
  started again there. What was settled before still gets its answer.
- **The agent that ended first makes room.** The book keeps 128 agents, and at most 32 run. What ended
  while a home was away is the last to go, so the home still finds how.

## Requests over a cut link, as built

`eileen_mesh::remote` is another computer as its home sees it, kept across every connection to it. What
the plan left open:

- **A request outlives its connection.** It waits for up to a minute after the computer was lost, two
  minutes in all, and the next connection makes it again, unchanged and in its order. That is safe because
  whoever asks makes the ids: a computer that has done it already gives the same answer and does nothing. An
  interrupt has an id for the same reason. Without one, "stop that, do this instead" could end the work that
  was just given.
- **What one run may have done is never asked of the next.** The next one does not know what the last one
  did. Whoever waits is told that Eileen started again there, and so is whoever asks the same again: the
  last 1,024 requests are remembered for that. What was refused was not done, so it may be asked of any run.
- **Nobody hears "too busy" of what may have been done.** An order can be done just before a cut, and asked
  again of a computer that is closing by then. Whoever heard that it was refused would give it once more,
  under another id. So a computer that closes looks whether it settled a request before, and a home that
  asked for the same before takes "too busy" for no answer.
- **A list, then pages, then news.** Each connection starts with a list. What is missing is read in pages
  from the last entry known, and an entry that comes by itself is told only if it is the next. So each is
  told once and in order, what the other computer no longer has is told as lost, and an agent that is gone
  stays gone.
- **A slow connection stays usable.** An answer has 20 s, and waits behind all that was sent before it. So
  no more than two pages are on their way at once, those that people read among them, and an entry or a
  request is sent only while less than 16 KiB wait besides answers. Nor does a page ask for more entries
  than lately came in 5 s, or for more than one after a page that was late: whole, that one would be late
  each time.
- **How slow it may be** was tried with agents that wrote two megabytes each, over a simulated connection
  and by a simulated clock, so what else the computer did meanwhile does not count. At 20 KiB a second
  everything arrived, every order had its answer within 14 s, also while twelve people read at once, and an
  agent's question was heard within 13 s while the home read what it missed. It does not pass what other
  agents wrote just before it, though: behind three that wrote at once it took close to ten minutes. At
  40 KiB orders took 7 s at most. Down to 2 KiB the entries went on arriving and no order went without an
  answer, though some took up to 89 s. At 1 KiB orders end without one: a long text of an agent takes
  nearly as long as an answer may. With eight pages and a megabyte, as it was first built, that happened at
  40 KiB already when twelve agents had written while the home was away, and a quarter of an hour later it
  had less than a fifth of their entries.
- **The other computer may be broken or hostile.** Whatever it says, no entry is told twice or out of
  order, none is told that it did not give for that agent, nobody gets the answer to another's request, and
  what is kept has a limit. The `mesh_agents` fuzz target holds the home to this, and the book of agents
  too. A property test drives the same checks with input that mostly makes sense.

Not tried yet over a real slow network, where the system's own buffers hold some more in front of an
answer.

## The node, as built

`eileen_mesh::serve` keeps a connection to each paired computer up. What building it settled:

- **The newest connection counts**, once it has greeted, and no other one to that computer runs. A quiet one
  is dialled beside after 9 s and goes on until the new one is up. With 12 s, as planned at first, an outage
  of one second cost 11.
- **A computer is back within 10 s of the network**, also when the network goes once more during a dial. So
  each step of a dial has 5 s: finding the addresses, opening a connection, the proof and the greeting. Only
  a home that is known by a name can take longer: while the network is gone the system may need a minute to
  give up on a name, and no more than 8 are looked up at once.
- **A stranger elsewhere keeps no computer out.** 128 connections may be unproven at once, for 10 s each,
  and a newcomer gets the oldest place of whoever holds the most. Somebody at the computer's own address,
  behind the same router for one, or with an address for each place, has to take all of them while it
  proves itself. Where what is sent takes 50 ms that is about 500 connections a second. Each place is an
  open file, of which a program that was started from a terminal on macOS often has 256, so there are no
  more. The plan's limit of 4 for each address would shut out computers behind one router.
- **Forgetting counts at once**, also while the disk does not answer. It is stored even if nobody waits for
  that any more, and in its turn, so a forgotten computer does not return with the next start. A node that
  ends waits a second for it, and tries again what could not be stored. Computers that meet for the first
  time do not wait for their disks either: one whose id could not be stored gives the same one again.
- **A fault in this program costs a connection and no computer.** A starter that panics when it is asked
  what can start offers nothing. A task that keeps a computer and panics is begun again after 5 s, or every
  10 s if it panics at once each time. Whoever connects is answered inside the task that runs the node, so a
  panic there is caught, and ends that connection and nothing else.
- **The log says who came and went, and why**, but for each computer only every 10 s. One that comes and
  goes without end would else push everything else out of it. The same holds for whatever else can happen
  without end: a computer that says it is another one, connections that cannot be taken, and faults.
- **Closing takes 18 s at the most.** The agents end within 12 s, the homes hear how and goodbye within 5,
  and who is paired is stored within 1.

## Permissions between two computers, as built

An agent runs on one computer and its person sits at another (BUILD.md section 3.3.18, rule 4). `agents` and
`host` keep what it waits for where it runs, `remote::wants` and `serve::permits` where the person is. What
building it settled:

- **What is open is a state, not a message.** A message can be lost, come twice, or reach a computer that
  has just started again. So the home keeps what its agents' entries say, and whatever the other computer
  says of an agent names the oldest thing that it waits for. A question that ended while the home was away
  is gone here too with the next word about its agent. Whoever asks the person looks at all that is open,
  after each thing that happens. Known limit: one that ended behind an older one that is still open, in an
  entry which the other computer no longer keeps, is shown until the older one ends too, or until somebody
  answers it and hears that it is not open.
- **A yes names what was shown.** It carries the BLAKE3 digest of the call as this Eileen read it, without
  the reasons, the time and what more a yes could be for. A release that leaves out a field which it does
  not know comes to another digest, and its yes is refused, so nobody says yes to a part of a command. A no
  needs no digest.
- **A yes says what it is for**: this one call, or the same call again until its agent ends. Only the person
  gives the second, and only where the request offers it. At first the request alone said that. Then a build
  that the bypass mode had allowed could run again without a question once the mode was over.
- **Who may answer is settled at both ends.** The agent's computer takes an answer only from the computer
  that started the agent, and only to something the agent still waits for. The home sends none that came by
  way of a tool, so no model can answer for the person.
- **A question ends once**: with its answer, its time, its turn or its agent, and the first of these counts.
  A session whose question runs out of time is told when somebody had answered it just before
  (`Session::give_up`), and takes that answer.
- **An agent has at most 16 questions open**, and the next is denied at once. So is one that nobody could
  answer: the home has not been heard since this node started or was forgotten since, its Eileen knows no
  permissions, or the question says of nothing that it would be enough. One that was open already when its
  home was forgotten waits until its time is over. The home has room for all that a whole computer can have
  open, 512, or it would leave one out that nobody could settle.
- **Nothing that is shown is cut.** A call of more than 16 KiB is denied, with words that say why.

`tests/it/permits.rs` lets two whole nodes ask and answer over 30 drawn bad networks, about 600 questions in
all: each ends once, the same way at both ends. The fuzz target `mesh_agents` holds both books against a
simpler one that is written beside them.

## The bypass mode between two computers, as built

The user turns the mode on where they started the agents. On another computer it counts only while that one
shows it to whoever sits there (BUILD.md sections 2.20 and 3.3.18, rule 5). `mode` says how the two agree,
`agents::modes` and `serve::modes` are the side of the agents, `remote::modes` and `serve::permits` the side
of the user. What building it settled:

- **Each time the mode is on has an id, and an id is on once.** It ends at either computer, with its time or
  with its agent. Each computer remembers the latest 1,024 ids that were on there, also when it forgets the
  other one, and takes none of them for a new one: not from a message that comes late or twice, not after the
  two were paired anew, and not from another home. So neither side has to tell an old message from a new one.
  Which agents an id is for never changes either, nor whether it has an end, since nobody at the node would
  be told that. Named again it has no more time than before: a word that was long on its way would say too
  much. More time is a new id, which the person at the node can read again.
- **It counts once it can be read.** What the node has to show and what stands on its screen are two things:
  a terminal takes its time, and takes nothing while somebody marks text in it. So whoever shows a mode says
  when it can be read there (`Modes::stands`). Before that it covers no agent, and the home's answer waits.
- **Home says all of it, as it is now.** After each greeting that goes ahead of everything else, the list of
  agents too, with the seconds that are left by then. So a yes that a cut held up comes to a node that knows
  what is on. After its first greeting home says it also when nothing is on: the node may have a mode still
  from before home had forgotten it and paired with it again.
- **A newer word waits for no screen.** The answer to the one before may, so that the mode is off goes out at
  once. The answer to the newest alone counts, and at most two are on their way at a time.
- **One for a single agent waits for that agent.** Home names it once it has heard of the agent there. Named
  too early it would be left out of the answer, and that counts for good.
- **Home knows its agents by name while they run** (`Permits::agents`), so that the user can say for which one
  the mode is. It has them from the list after each greeting, and one that it has just started from the answer
  to that. One of a computer that is away counts until that computer says otherwise.
- **The node's answer counts for one connection.** After a cut the home knows nothing until the next answer.
  A yes by the mode that waited is looked at again and goes out only behind an answer that covers its agent.
  The node looks too. What it refuses stays open for the person.
- **A yes that comes too late is a no.** One that the node has taken may wait there until its agent is ready
  for it, and the mode may end meanwhile. So the node looks once more as it hands the yes over, and else the
  agent hears a no, with words that say why. The entries then have both: that it was allowed, and that it was
  denied after all. A yes that waited for more than five seconds is a no as well (`expired`), also while the
  node still shows the mode: home may have turned it off over a cut link, or while the node's computer slept,
  and could not say so. The agent is told to try again, and home answers by what is true then. A person's yes stays as
  it is.
- **No run speaks for another.** A node that starts again has forgotten what was ended there, so its home
  never names to it what the run before may have heard of: the user turns the mode on anew. A home that
  starts again has none on, and with its first greeting the node drops what the run before had said.
- **What ends by itself is told as well**: by its time, with its agent, or since nothing shows it any more.
  Home hears of each once, or finds it missing in the next answer.
- **A word that is unknown turns nothing on.** A later release may narrow the mode in a way that an older one
  could not keep to. So either side takes a mode for over when it cannot read all of it: the node leaves it
  out, and home does not count an answer with such a word.
- **What the mode allows is one call.** The same build asks again once the mode is off, also where the request
  offers a yes that lasts.
- **Both count the time, on clocks that count sleep.** Each says what is left in whole seconds, rounded up,
  so it is home that stops first.
- **An agent knows until when.** A session looks (`Session::covered`), and is told when that has changed
  since (`Told::Mode`). While the link is cut the node goes on showing the mode, and nothing is allowed by it, as
  each yes comes from home.
- **Known limit: a node that its home forgot goes on showing the mode.** Nothing tells it that it is off.
  Nothing is allowed by it either, as after a cut. It is gone with its time, once somebody there ends it, or
  when the two are paired again.

`remote::modes::tests::drawn` sets the two books against each other over 1,000 drawn orders of messages, cuts,
restarts and new pairings. `tests/it/modes.rs` runs two whole nodes over 12 drawn bad networks, with a screen
that takes its time and agents that do not listen for a while. Once all is quiet both say the same, so do the
agents, and home knows which of them still run. The fuzz target `mesh_agents` holds both against a simpler
model, which never forgets an id that was on.

## Claude on a node, as built

`eileen-cli`'s `mesh::agent` decides for one agent, without IO. What the plan left open:

- **One end for each message.** The home counts ends to know when an agent is idle, and the CLI promises
  none: what it is given during a turn can join that turn. So a message goes to it only once the turn
  before is over, and that turn's one result ends it, failed and interrupted turns too. A result does not
  say whose it is. The harness lets nobody but Eileen begin a turn, so one that comes during a message's
  turn counts as that message's.
- **An interrupt is repeated.** The CLI may pass over one that comes before it began with a message. So
  another follows every 10 s while the turn goes on, and after six the agent is ended.
- **A session has a minute to begin.** One that has a message and has shown no init by then is ended, so
  that it does not keep a place of the node's for nothing.
- **A question belongs to one use of `ask_user`.** The vendor gives each use an id, the hook brings it
  before the call does, and only the turn that let a use through can open its question. So a call that an
  interrupted turn left behind asks nobody, and of two questions in the same words the right one closes.
  An answer that crosses with the end of its question comes to the agent with its next message.
- **Nobody is asked for a secret.** A question for a password, a PIN, a one-time code or a card number is
  refused, and the agent is told to let the person do that step. `mesh::question` knows the common
  ways to ask for one in English, and not all of them. It is a net and not a proof.
- **The drivers of `eileen run`, without its core.** A node has its own harness, loopback endpoint and
  dispatcher, and `mesh::hub` stands where the core does for them. It joins each agent to its session by a
  line with a queue of its own, so one that falls behind holds up no other. What no agent can take now is
  refused at once, and the driver answers it.
- **No CLI outlives its agent.** A line that is dropped cancels its session, whatever waits before the
  cancel. A node whose run is dropped ends its drivers in order, as one that is told to end does.
  A driver that ends while the node is being told to has not failed: the shutdown wakes them one after the
  other, and the hub may be the last to hear.
- **One tool of Eileen's for the model, `ask_user`.** Its answer may take 12 hours. The tool, the CLI's
  own limit for a call and the agent take that time from one constant. An answer has at most 40,000 bytes,
  since a tool's result has room for no more in every script. The CLI is served `approve` as well, because
  it ends when it needs that tool and finds none.
- **The person's own sessions come in by a door, or not at all.** `mesh::starter::make` takes the tools
  behind it and who takes the calls. Without a door none of their tools is served, and a call of theirs is
  refused at once. Section 6.13 says on which system a node may have one.
- **On Windows a node and `eileen run` take turns.** A node there always takes the owner's pipe under its
  one name, with a door or without. Nothing else keeps the two apart: what the one started would pass for
  the person's own at the other. So whichever starts second fails and says so.
- **A node offers what it can start.** It lists Claude only when the CLI and `eileen-shim` are both there.
- **A folder of its own.** An agent works in `run/<session>/cwd` in the node's data folder. Its home hears
  the whole path, and what the agent made there stays.

`crates/eileen-cli/tests/it/mesh.rs` runs a whole node with the real `eileen-shim`, and with a stub in place
of the claude CLI. No real Claude has run on one yet.

## What an agent may do, as built

`eileen-cli`'s `mesh::agent::permits` holds the permissions of one agent, without IO too. What building it
settled:

- **One rule judges every call**, `eileen_core::tiers::claude_tool_tier`. The agent counts as one that has
  read from outside from its start, since nobody here knows where its task came from. What the rule finds
  harmless runs. For the rest the agent's home asks its person.
- **What was shown is what runs.** The CLI's hook hears `ask`, and the use is kept with its input. Then the
  CLI asks for the permission itself. That call has to name a use that was kept, with the same tool and the
  same input, or it is denied and the log says so. A yes runs the input that was kept, in the folder that the
  request names: a `cd` ends with its line (BUILD.md section 2.12), so none stays for a later one.
- **Nothing is left out of a request, and nothing is cut.** The main parts of a call have names. Whatever
  else its input holds stands beside them as it is. The agent's own description of a command is marked as
  its words. The home knows these two by the names `command` and `the agent says`, so those stay. A call
  over 16 KiB is refused, and the agent is told to take smaller steps. So is one with more than 16 reasons
  to ask, which it is to split: the reason left out could be the one that matters.
- **Only a build may run again unasked, and only where the yes says so.** Of a call that needs a yes for
  nothing but running the project's own code, the person can let the same one run again until the agent
  ends. What the agent says about it may differ then, and nothing else: a model finds other words for the
  same command each time. The answer decides, never the request, so a build that the bypass mode allowed
  asks again once the mode is off. 64 such calls are remembered.
- **Such a yes ends when the agent may have read what is not its own**, whether that needed a yes or not.
  A build is code that the agent wrote and could send it out, and the person did not know of it. Each
  request says so from then on, so a yes to one can last again.
- **What no yes allows goes home as well**, for 20 s, since the person may have switched the bypass mode on
  there (BUILD.md section 2.20). If not, the agent hears why it may not. Eileen's own files are refused at
  once: her data folder but for what the agent works in, and the programs and the library in the folder of
  her own one, each as it is named and where its links lead. Not that whole folder, which can hold the
  programs of others (`agent/place.rs`, `starter.rs`).
- **What wipes a home folder or a disk takes the person's finger**, each time, and waits half an hour for
  it. One that does so only if a variable is empty says how to write it so that it needs none.
- **Nobody is asked about what can be written better.** The agent hears how, as `cd ./x` for `cd x`, and
  tries again. What it hears at the start (`shell::FOR_AGENTS`) says so too.
- **Every request closes**: with its answer, after half an hour, with its use, its turn or its agent. The
  CLI's call has one answer whatever closes it, and never an error, which the CLI reads as a broken tool. At
  most eight calls of an agent wait.
- **An answer that came just before the time was over counts**, also when the agent hears it after that.
  The host says whether giving up still counted (`Session::give_up`), so no agent hears that nobody
  answered while its home has the yes.
- **A no says how to go on**: what was refused and why, that the same in another way is not wanted, that the
  agent can ask with `ask_user` what to do instead, and the person's own words.
- **A tool that ran although Eileen had not let it ends its agent.** A policy on a computer can switch the
  CLI's hooks off (`disableAllHooks`, `allowManagedHooksOnly`, `allowedHttpHookUrls`), and the CLI runs
  the tools of a coding job by itself. So each result without an error is held against what was let run,
  by the hook's answer or by a yes. A use that nobody asked about, that was refused or that still waits
  must not have one. Its home hears where to look, and the log has the tool's name. A result with an error
  says nothing: the CLI sees by itself that a tool does not exist or that its input is wrong, and asks no
  hook then. One call has run by then, so a check before anything runs is to come (BUILD.md section 2.5).
- **An agent has the shell.** It gets the tools of a coding job that the core's own workers do not have yet,
  since those cannot wait for a person.
- **On Windows every shell line waits for a yes where the CLI is older than 2.1.333**, or of a version that
  nobody knows. Such a one answers some reading commands itself, by its own reading of the line, and does not
  know the switch that turns this off (BUILD.md section 2.12). No such line runs again unasked either.

The drawn test plays shell calls, permissions that fit no use, reads that may be private, tools that run
unasked, and what the person and the bypass mode say to them, in any order beside everything else. It
checks that each hook and each call has one answer, that nothing runs without a yes to that very request,
that only a lasting yes to a build holds for the next one, and only until the agent reads something that
its person did not know of, and that an agent whose tool ran unasked is ended.
`crates/eileen-cli/tests/it/mesh/permits.rs` does one yes and one no between two nodes over TCP.

## The bypass mode at an agent's computer, as built

What whoever sits at an agent's computer sees of the mode, and what the agent hears of it. `eileen-cli`'s
`mesh::mode::node` shows it in the terminal of `eileen mesh serve`, and `mesh::agent::permits::mode` tells
the agent. What building it settled:

- **Nothing goes on that nobody could see.** Where the output of `serve` is no terminal, no mode counts
  there at all. All that is on ends once the terminal has gone, takes a line no more, or has stood still
  for ten seconds with a line to show, as while somebody selects text in a Windows console or has stopped
  it with Ctrl+S. At first only a mode whose first line had not come to the screen ended then. One that was
  on already went on unseen until its time was over, and an `off` that was typed meanwhile was not heard.
- **The lines say for whom, from where, until when and how it ends.** One comes when the mode begins, one
  when it is over, and one every five minutes. The title of the window has the time that is left. What
  stands there is looked at every second, since a timer rings late after a sleep.
- **`off` ends all that is on here**, without a question, whoever types it and whether the home can be
  reached or not. Typed while nothing is on, it ends nothing later. What already runs goes on.
- **Two halves show it.** One waits beside the node, and the other shows on the terminal's own thread. An
  agent hears that the time is over only while somebody waits for that, and a terminal can stand still for
  as long as somebody selects text in it.
- **Nothing here says yes.** What only the mode allows still goes home, and each yes comes from there, for
  one call. So the mode has one judge, and with the link cut it lets nothing run that needs a yes. What
  needs none goes on. In the CLI's own bypass that is also what the CLI itself would have asked about, as a
  write to `.claude/settings.json` in the agent's own folder. Eileen's own files stay refused at once.
- **An agent hears it once, and as soon as it can**: beside the result of its next call, or before its
  next message. The words are Eileen's own and hold no name of a computer or an agent. They say until when
  it lasts, that what the agent does is left to its own judgment, and, once it is over, what holds again.
  What an interrupt may have lost is said again. Of a mode that began and ended between two calls an agent
  hears nothing. Nor does it hear of more time, or of a new mode after one that ended between two calls. So
  the time that it knows can be wrong.
- **What the CLI asks for by itself goes home as well.** In its own bypass it still asks before some
  things, without a word of its hook before, and nobody has the whole list of them. The mode answers each.
  Only its `AskUserQuestion` is denied, since that needs an answer and not a yes: the agent hears to use
  `ask_user`.
- **An agent that starts under the mode starts in the CLI's own bypass**, leaves it with the mode and
  enters it again. Any other cannot enter it later. It hears that the CLI still refuses a few things, and
  that a new agent could do them.
- **A request has a limit here too.** One that is too long is refused also under the mode, since the home
  could not say what it had allowed. Of one with too many reasons the strongest go home.

The drawn test plays all of it against the agent, with the CLI's own questions, in any order.
`tests/it/mesh/permits.rs` lets one node turn the mode on for an agent of another over TCP, runs what no
yes allows, and ends it where the agent works.

## Pairing, as built

One computer shows a code (`eileen_mesh::serve::Node::invite`), and it is typed on the other
(`Node::join`). The one that showed it gives the other one orders from then on. What building it settled:

- **Both people compare one value and say yes.** D96 wants both of them asked, since the code alone cannot
  stand for the yes of whoever typed it. Somebody who saw it on the screen could join first and be given the
  orders, answer at the home's address and give them, or sit between the two and do both. At first each
  computer showed the fingerprint of the one it met, as D96 says, and its person was to see whether the other
  one showed the same. With somebody in between, both did: the stranger's. So both now show one value made of
  both keys (`eileen_mesh::link::Comparison`), which is the same on both only if they met each other. It has
  25 characters because a stranger can look beforehand for keys that make the two values agree. With 125 bits
  that takes about 2^62 keys for each side.
- **A code can be taken back until it is proved.** It is good for one computer and one minute. A newer
  code, or closing the question, takes it back also from a connection that has asked to pair already.
- **All addresses of a name are tried at once.** A stranger at one of them can take the connection and say
  nothing. One address after the other, each such stranger cost 10 s of the code's minute. Now the other
  computer dials them side by side, and is through with all of them within 21 s. The home proves itself
  only on the connection that used up the code, so both always settle on the same one.
- **The last yes has to arrive.** Each person has 120 s, and the computer whose person said yes first waits
  10 s longer. The one whose person says yes last is paired only when the other one has hung up, as that
  one does when it hears the yes. Only a clean end within 10 s says so, and time asleep counts. A connection
  that was reset may have lost the yes, and one that ended later may have been given up.
- **One of the two can still end up paired alone**, if the connection breaks at that moment. No exchange of
  messages rules that out. Mostly it is the one whose person said yes first: it heard the last yes and hung
  up, and the other one did not learn that in time. It is the other one if the first hung up without
  pairing, because it gave up while that yes was on its way, or because nothing came after that yes, not
  even a goodbye.
- **Pairing again puts that right**, and the two talk at once. Until then two that were not paired before
  cannot talk. Two that were, and wanted to change their roles, each count the other as their home, or each
  as the one that takes their orders, and neither can give the other any.
- **The last yes cannot be taken back**, since the other computer may have heard it. So the rest is done
  even if the person closes the question then, for as long as the program runs: one that is told to stop waits
  for it (`Node::settled`). Before that yes is sent, the computer makes sure that it can pair: it keeps a
  place for the other one among the 16, so two that pair at once never get the same place.

`serve/tests/pairing/drawn.rs` draws pairings from a seed, with a network that cuts, holds, delays, damages
and doubles messages, slow people, newer codes and others who come with the code or without. It checks that
only computers whose people both said yes are ever paired.

## The question to the person, as built

What an agent elsewhere wants a permission for is read and answered in the terminal of `eileen mesh serve`,
on the computer that gives the orders. `eileen-cli`'s `mesh::asks` decides what is shown and sent, without
IO. What building it settled:

- **Only the system's check is a yes.** A typed `yes` opens it for the request that stands, and only a check
  that was passed for that very request allows anything. One that was taken back counts for nothing, whatever
  still comes of it. A `no` needs no check, and can be typed while one is open.
- **A yes is for one call.** `always` is for the same call again too, until the agent ends. It is offered only
  where the request says that it can be given, and the system's window then says so as well. What takes the
  finger takes it each time. Words go to the agent only with a no, since the claude CLI has no place for them
  beside a yes. So a `yes` with more behind it is none, and the request is shown again.
- **One request stands at a time**, in the order in which this computer first saw them, and a line says how
  many more wait. What was typed before a request could be read for a second is no answer to it. Each line
  brings the time at which the first of it came, since a terminal stands still while somebody selects text in
  it, and then shows all at once. A line that was only begun when the request came is thrown away once that is
  on the screen, or it would become a part of the answer. Ctrl+D hands over the first part of a line, so what
  was begun so is no answer either.
- **No yes is for the next request.** When one leaves by itself, the person may be about to answer it, and the
  next one can look just like it. A second to read is not enough then: a `yes` that came 1.1 seconds later
  opened the check for a request that nobody had read. So the first `yes`, `always` or `no` after that answers
  nothing, however late or soon it comes. A line says why, and what waits is shown again. One that came within
  that second hears the same, not only that it was too early: whoever reads no more than that types it again.
  The bell rings for every request that is shown.
- **Nothing an agent wrote passes for a line of Eileen's.** Those begin at the left edge. What comes from the
  other computer is set in, in rows that Eileen breaks, with what each part is before a bar and its text
  behind it. What draws nothing or moves the cursor is told by its name or its number, and so are blanks that
  nobody would see. Nothing is dropped and nothing is cut, and a property test reads each text back from its
  rows. These are as wide as the window when they are written. In one of fewer than 40 columns no request
  stands, and a line asks for more room. Where the beginning of a request has left the window by the time that
  its end is there, the end says in how many rows all of it stands. Where letters in it are written from right
  to left, a line says that this window may show parts of a row in another order.
- **The system's window has one sentence.** It holds the whole command and its folder's whole path, if a person
  can read both as they are and they fit. Otherwise it names the agent and its computer, and says that the
  request stands in Eileen's window. So it does with letters that are written from right to left: `cat A > B`
  with two such names reads as `cat B > A` there.
- **No two agents look alike.** Two on one computer can have one name. Whoever comes after the first is shown
  with five characters of its id, as in `Claude on studio (fix-login #7QK2M)`, and so is the first one from its
  next request on.
- **Every request ends.** It is answered, its computer closes it, or its time is over. That time runs here
  too, since what a computer wants that is away stays open. An answer that does not get there is told, and the
  request is shown again after the others that wait. These wait for an answer that is on its way for three
  seconds only. So one computer that is away or silent does not keep the person from the rest.
- **What nobody knows is not told as known.** An answer may have counted there although nothing came back. The
  person reads that at once and again when the request ends, and a yes of that kind is not counted as a no.
- **What nobody here can allow is a no at once**, with the reason for the agent: what this release cannot
  show, what Eileen blocks, whatever comes while the system cannot ask the person, and everything once nobody
  can type here any more. The system is asked when a request comes, and one look does for all that came until
  it says so. Only its plain "you cannot be asked", as on an account without a password, is a no. Any other
  error may be over by the time that the person types `yes`, and so may a locked screen, of which a Mac tells
  only when its check is to open. The request stands then, and its `yes` says what is in the way.
- **After three noes in a row an agent's questions stop**, until the person types `ask again`. A request that
  ran out is a no too, and a yes sets the count back. A line says that it stopped. Where its computer has no
  line left for that, the next line that somebody types brings it, with the names of such agents.
- **No computer fills the terminal or takes the place of another one**, however much its agents want, and
  however many agents it invents. Each computer has a share of its own: 32 requests that wait at once, eight
  lines about what the person is not asked about, three of them for one agent, and eight requests that stood
  and left with nobody typing. What is over the first two is told no or not told, and what is over the third
  waits. One line says so for each, and the first request that waits so rings the bell once. Any line that
  somebody types gives all of them a new share. As many agents of one computer are known here as it can have,
  so none makes this one forget that another's was stopped. And after eight lines in ten minutes about one that
  comes and goes, the person reads how it is once these are over.
- **Where nobody can be asked, the others hear that at the greeting**, and an agent is told no at once: when
  nobody is at the terminal, when `eileen mesh serve` was started in the background, where the system would
  stop it for reading the terminal, and on Windows and Linux, whose checks Eileen does not have yet. An
  account without a password or a closed lid is no such reason, since that may be over by the time that an
  agent asks. The person reads it at the start, with what comes of an agent that asks before it is.
- **One check is open on the whole computer.** `person-check.lock` is held from before its window opens until
  that has gone. While another program of Eileen's holds it, the request stands and a line says so.
- **The terminal has a thread of its own**, so one that stands still holds up neither the node nor an answer
  that is on its way. The end takes an open check back first, and waits for its window. A fault of that thread
  ends `serve` with the reason, since nobody would be asked any more, and no agent would hear so.
- **A sleep of this computer counts.** The time of a request runs on meanwhile, as it does at the other
  computer. Before anything typed after the sleep counts, what ran out in it is over.

`mesh::asks::tests::drawn` lets agents, their computer, the person and the system's window do anything in any
order, and goes by what was shown, typed and sent.

## The bypass mode at home, as built

In the same terminal the person can have everything allowed for a while (BUILD.md section 2.20, decision D109):
for all agents on their other computers, for those on one computer, or for one agent. `mesh::asks` decides this
as well. `allow` reads what is typed, `bypass` turns the mode on and off, `marks` keeps for whom it is on, and
`record` writes down what it let through. What building it settled:

- **Only the system's check turns it on, passed with the finger.** A typed `allow everything` brings up a
  question that says for whom, for how long, and what can follow from it. The check opens a second later, when
  that can have been read. As with a request a line comes just before it, so no window opens for a terminal
  that has gone. No request stands beside this question, and after a no it stays away for a minute.
- **No answer to that question is one to a request.** Where its check came to nothing it has left by itself.
  So the first `yes` or `no` after it answers nothing, just as after a request that did, and the same goes
  where the request left that had stood until the question came up.
- **The time is read first, from the end of the line**, and what stands before it is a name, whatever words
  are in it. A name that fits nobody who is there allows nothing, and the person reads which names there are.
  Of agents that share one the person picks by number, from a list that says where each runs and how long ago
  it was started. Or they type the piece of the id that they read with its name (`#7QK2M`). Where another
  computer made one that fits as well, that is a list too.
- **Each computer and each agent has a mark of its own**, so the mode can end for one of them and go on for the
  rest. Allowing the same for longer takes the place of the mark that was there.
- **It covers what a yes would allow, and what Eileen blocks otherwise.** Whatever wipes a home folder or a disk
  still takes the finger, each time. What this release cannot show is still told no.
- **It covers nothing before the other computer shows it**, which that one says once somebody there can read
  it. What an agent there wants waits for that, since a moment later nobody has to be asked. After three
  seconds a line says where the mode has not begun, whatever holds it up: no connection, or a terminal there
  that takes no line just now. From then on the person is asked again about whatever they can allow, since a
  request that waits in silence is one that nobody knows of. The same goes where the mode was shown and is not
  any more, as soon as something waits for it. A computer that never shows it is told of with the way out.
- **A no comes before the mode.** Where the mode begins on the other computer just as the person says no to a
  request that they were asked about meanwhile, the no counts, typed or in the system's window. Where a no does
  not get there, the person is asked again, and the mode does not let that request through instead.
- **Nothing goes through that is not on record.** The row is on the disk before the yes goes out. Where that
  fails the mode is over everywhere, and a line says why. A call is there once for each time of the mode that
  let it through, also where two of them did so in turn, and is counted once for each.
- **Off is off at once**, for all, without a check and also when it was typed too early to answer a request.
  One call goes through in each turn of the terminal, whatever else that turn brings, so `off` is heard between
  them, however many wait for the disk. The other computers hear of it before anything is written here. What
  waits is judged again. What runs goes on.
- **`off` names what may still run.** A yes can be on its way by then, and nobody can call it back. So the line
  that says how many calls the mode let through is followed by the first five of these, and the record names the
  rest. One that went out before the person allowed everything anew is among them. The same goes wherever this
  computer is the first to know that the mode is over.
- **What is left of `off` ends it too.** The terminal throws away what was typed just before a question comes
  up. Where that takes the first letter or two, `ff` or `f` arrives. While the mode is on, that is `off`.
- **One terminal has one title and one `off`.** A computer can give orders to some agents and run those of
  another home, so the mode can be on there in both ways at once. Whatever has something to show in the
  terminal is a `Side` of it (`asks::terminal`). The title tells of what is on with any of them, and `off` goes
  to each.
- **It is seen for as long as it is on**: in the window's title with the time that is left, and in a line when
  it begins, every five minutes, and when it ends. The line every five minutes says apart where nothing
  goes through by it for now. The last one says why it ended, how many calls it let through, and in which files they stand.
- **The clock is looked at, not waited for.** No timer rings while a computer sleeps. So the time is read before
  anything is let through, and each second.
- **The record is a file for each day** in Mesh's folder, kept for 30 days, which only this user can read. Its
  rows say when the mode began and for whom, what it let through with the whole call, and when and why it ended.
  Each is one line of JSON, in which whatever nobody would see is written as its number.

The same drawn test plays the mode as well, with computers that show it late, no more or never, with a disk that
takes no more rows and with a sleep. `serve::tests::nodes` runs it between two whole nodes.

Known and left as it is:

- **A wipe under a link that comes and goes.** The person said yes with the finger, the yes did not get there,
  and the same wipe is shown again, as often as that happens. What an agent asks for anew has a limit
  (`MAX_LEFT`), and this has none. It takes the finger each time.
- **A terminal that can be typed at and not read.** Where only its output goes away, the bell and the title fail
  without a word to anybody. So the mode ends with the next line that cannot be written, which is up to five
  minutes later. It ends at once where the input goes too, as it does with a window that is closed.

## The command, as built

`eileen mesh serve` is a node; `pair`, `join`, `list`, `forget` and `mcp` are what a person or their Claude
does with one (`eileen-cli`'s `mesh` module). What building it settled:

- **One folder, one process.** What a computer keeps for Mesh is in the folder `mesh` of Eileen's data
  folder, and whoever changes it holds its lock. So `pair`, `join` and `forget` say that `serve` has to be
  stopped first, rather than write behind its back. `list` only reads.
- **Only the word `yes` is a yes.** Both screens show one value made of both computers' keys and what a yes
  allows, and then ask whether both show the same. An empty line, `no` and the end of the input are a no.
  Anything else is asked again. After the yes, each person gives the other computer a name, and a second `yes`
  is none. At first that name was the yes. A letter that was typed too early and the Enter that was to refuse
  then paired the two, and so did `no`. On the computer that joins, that lets the other one run programs.
- **What was typed before a question is no answer to it.** All of the question is on the screen first. Then
  the lines typed until that moment are thrown away, and so is one that was only begun. A key that is no
  text, such as Esc, is no part of a line. So `laptop` and the same with Ctrl+G are one name, and a name
  stands for one computer.
- **What can come to nothing is said before anybody compares anything.** An address is checked as it is
  typed, and the whole command that the other computer shows can be pasted in its place. A computer that
  has 16 others says at the start that it takes no more, whichever computer was to come.
- **Ctrl+C is a no, until both have said yes.** From then on the other computer may count the two as
  paired, so `pair` and `join` finish that first, within ten seconds. Where one of the two may have
  ended up paired alone, both say so and what to do. Nothing says "nothing changed" when that is not
  known.
- **The code is never an argument.** Other programs can read a program's arguments, and a shell keeps them.
  The command to run on the other computer is shown without the code.
- **`eileen mesh mcp` is the shim.** It gives its place to `eileen-shim --role session` with the path of the
  node's session file, so nothing of Eileen's stands between Claude Code and the shim.
- **A computer that only joined opens nothing.** It dials its homes, listens on no port, and has no door for
  its person's own Claude, since nobody there may give orders.
- **A computer keeps the address at which it paired.** So a home whose port is taken cannot just use another
  one: its computers go on dialling the old one. `serve` says to end the program that has the port, or to
  take another one in both `pair` and `serve` and pair again. On a computer that joined, it says where it
  looks for each home. When one was not there for 15 seconds after the start, one line says why and what to
  look at there. It comes once, and the computer goes on trying.
- **A terminal that stands still holds up nothing.** Whoever writes to one waits while somebody selects text
  in it or has stopped it with Ctrl+S. At first the node itself wrote: it was away for the others after half
  a minute, and did not end when it was told to. Now a thread of its own writes what a person reads, and the
  end waits for that one for four seconds at most. In these it first closes a window of the system's.
- **It ends in order.** The node says goodbye and its agents end first, since they work through the servers.
  Those and the run's mark end then. The door is one of them, so it closes last, and a call that comes
  meanwhile still gets its answer.

A person's Claude Code gets the tools with

    claude mcp add --scope user eileen-mesh -- /path/to/eileen mesh mcp

`eileen-shim` has to stand beside that `eileen`, and `eileen mesh serve` has to run from the same folder,
since the shim and the node check each other's program.

## The backend trait, as built

`eileen_mesh::backend` is what the tools, the core's jobs and the HUD see: computers and agents, never how
they are reached. Section 6.13 lists what it offers. What building it settled:

- **There is no recap in it.** Every backend would make the same one. It is made above them, of what
  `read` gives, so a new backend has less to build and no two recaps differ.
- **`wait` and `question` come with it.** Both are made of `read` and the events, so a backend only
  carries requests. A backend may still bring its own.
- **A reader gets what it asked for, or less.** Whatever the other computer sends, a page holds the next
  entries, no more than were wanted, each within the limits of the contract. It may hold fewer, over a slow
  connection down to one.
- **An event is a hint.** Whoever waits looks at the agent itself, at once when something is told of it
  and every 10 s in any case, so a lost event costs seconds and nothing else.
- **What was seen before is not told of a computer that fell silent.** A wait that ends then says so.
- **An agent that is being ended counts as working** until it is gone, since it takes neither words nor
  answers any more.

`crates/eileen-mesh/tests/conformance/backend.rs` holds every backend to this.

## The tools, as built

`eileen_mesh::tools` answers the nine `mesh_*` calls of a person's own Claude, over any `MeshBackend`.
What the plan left open:

- **An answer fits its tool's budget whatever a computer sent.** Room is counted as the budget counts it,
  per character of the JSON, and shared out: a short text stays whole, and a long one keeps its start and
  its end and says how much is left out between them. A computer with hundreds of agents leaves the others
  their room, and says how many it left out.
- **An error says what to do next.** A model reads it as it reads an answer, so it names the computer, says
  what was done, what was not and what nobody knows, and which call helps. What the other computer says
  stands in quotes. A text is cut before it is quoted, never after, so no words of another computer end
  their quotes early and pass for Eileen's. The advice is Eileen's own: it goes by the code of a refusal,
  never by its words.
- **A lost call is made again by the same words.** Its caller sees no id it could repeat. So the tools keep
  a start, a message and an interrupt, with the ids they were asked with, for five minutes after the answer
  was lost, those that this computer slept counted, and a computer that has done one already does nothing.
  The computer of a start may be named otherwise the next time. The call stays kept while nobody knows what
  came of it, also when the computer cannot be reached the next time, is busy or sends what cannot be read.
  A call that was answered is not kept: three equal starts, one after the other, make three agents. If that
  Eileen has started again meanwhile, the call says so and asks nothing, since the next one does not know
  what the last one did.
- **Whoever means a lost call twice words it otherwise**, and its error says so. The same words within the
  five minutes are the lost call, whatever a list showed meanwhile. If the agent of a lost start has ended
  by then, the call says that it ran, and the next one starts another: one that starts by itself could do
  the work twice, and the ended one for an answer would read as if none could be started.
- **A call made again while the first still waits is that one.** `eileen_mcp` cannot tell a tool that its
  caller gave up, so a cancelled call runs on, and the client makes it again meanwhile. Equal calls made
  side by side are therefore one too: whoever wants several agents at once names them apart. The other way
  round, a second agent would work unseen.
- **An interrupt that is meant anew can be taken for a lost one**, since it names its agent and nothing else.
  It then ends nothing, shows the agent as working, and the next one is new. The other way round, the repeat
  of an old interrupt could end work that was just given.
- **An interrupt ends one turn.** Its answer waits up to twelve seconds for that turn to end, and not for
  the next one, with which an agent goes on that has messages waiting. If the end was not seen, because it
  takes longer or the computer went away, words beside the answer say so, and the same call asks about the
  same turn, also after its end. But only once: the one after that is new, or nobody could end the next
  turn. The answer of `mesh_stop` says the same of the agent's end. When the agent is gone meanwhile, with
  its Eileen or with the pairing, both say that, and never show it as working.
- **An argument that a tool does not take is refused by its name.** An agent that was given `dir` for
  `folder` would otherwise start in an empty folder, and nobody would hear why. Neither Claude nor Codex
  adds arguments of its own: what is theirs travels in `_meta`, beside them
  (`docs/research/fixtures/wp3-approval/mcp-approve.json`; Codex's `core/src/mcp_tool_call.rs`).
- **An agent stays on the computer it was first known to be on**: the one it was started on, or the one that
  had it when every paired computer said what it has. Another one that says so later is not believed: calls
  go to the first, and a list leaves the claim out and says that it did. While a computer cannot be asked,
  nothing is remembered, since it may have the agent first. If just one of the others has it, that one is
  asked for this call only. When two say so of an agent that is new to the tools, neither is asked
  anything, and the error names both.
- **A computer's name comes before its id.** The person gives the name. The id is the computer's own choice,
  so it could be the name of another one.
- **One silent computer costs little.** A look at all of them ends after ten seconds, a wait's last look
  after five, and the answers of the others are given.
- **A wait with nothing to tell has used its time.** A model that hears nothing at once asks again at once.
  So an agent whose computer refuses, or sends what cannot be read, is looked at again every ten seconds,
  and what ended a wait is told even when the look after it fails. A lost agent ends a wait at once, since
  nothing brings it back.
- **A permission ends a wait, and then no other for ten minutes.** Only the person can give it, in Eileen,
  so the caller has nothing to decide. But the person may sit in front of their Claude, not of the window
  that asks them, and an agent waits for half an hour at most. So a wait ends when an agent has needed one
  for two seconds, and says what it wants, on what, why, and for how much longer it waits. What a rule or
  the bypass mode answers is over by then, and nothing to tell the person. From then on the caller counts as
  knowing it: the agent is among those that work, as one that needs a permission. Ten minutes later the same
  request ends a wait again. The person may have passed it over, and nobody may have read the answer of a
  wait that was given up, which the tools do not hear. Of two waits side by side, each tells its own caller.
- **What an agent needs a permission for is told as soon as it can be read.** A wait goes on while that
  cannot be read yet, and tries again after ten seconds. Once its time is over, or beside something else that
  it tells, it says that the agent waits, with `wants` null, and a later one says what for. What can never be
  read is told with null at once, like any other request.
- **Known limits of these.** Of several things that one agent wants at the same time, a wait tells the oldest,
  and the next one once that is answered; the window that asks the person shows them all. An agent that
  another home started asks there, which the tools do not say. If the other computer's clock is wrong, so is
  `waits_another_s`, and what its agent wants may be told one wait late when another agent is ready, and by
  no wait of two seconds or less. What takes more than five seconds to read, as a long text over a very slow
  line, is told with `wants` null once the wait is over. What one wait has told, one that begins after that
  does not tell for the ten minutes either, though another session may ask: `mesh_recap` says it to each.
  The ten minutes stop while this computer sleeps, on macOS and Linux.
- **A recap is computed, from the newest entry back.** However few entries a page brings, the last ones come
  first, so nobody takes old words for them. It covers what can be read in its time, as a rule no more than
  1,000 entries, and counts the others in `older`. How the last turn went can lie before what it covers, and
  so can the start of a tool that failed only now. For those it looks as far back once more. When the first
  is not found in time, or the agent wrote on faster than it was read, `failed` is null: a recap never says
  that a turn went well because it could not look. When only the second is not found, the recap leaves out
  that the tool failed.
- **An error is what an agent said only until another turn begins.** From then on a recap shows what the
  agent wrote itself. Otherwise a turn that ends without a word would be shown with the error of the one
  before it.
- **An agent that is lost while it is read is not shown as one that is there.** When its Eileen starts again
  or the pairing ends between two pages, `mesh_recap` and `mesh_read` say so, and leave out what they had
  read. Anything else that goes wrong between two pages only makes their answer shorter. A wait tells what
  it had read all the same: the agent was ready, which is what ended the wait.
- **Known limit: an answer that nobody heard ends a call.** A cancelled call may be answered before it is
  made again. It is over then, and the same call after that is a new one: a start that is cancelled,
  carried out and repeated later makes two agents. Closing this takes a word of the cancellation from
  `eileen_mcp`.

## Work folders, as planned

An agent on another computer is to work in the person's own folder or repository. Decision D111 and
BUILD.md section 2.5, "Work folders", have the rules. None of it is built yet (2026-12-25). Trying git
2.54.0 on macOS, in new repositories, settled this:

- **A hook has a second home.** One that stands in the settings (`hook.<name>.command`) ran at
  `worktree add`, at `update-ref` and at `git status` although `core.hooksPath` named an empty folder.
  `hook.<name>.enabled=false` stops it, through `GIT_CONFIG_COUNT` also for a hook called `a=b`, which `-c`
  cannot name. An `includeIf` for worktrees or for a branch brought in a hook and a filter that only the new
  copy had. After `worktree add --no-checkout` they could be read there, before any file came.
- **A filter can be required.** `git lfs install` sets `filter.lfs.required=true`: with the driver emptied git
  made no copy and left the branch behind; with `required=false` it made one. git-lfs 3.8.1 took the pointer
  for unchanged at `add -A` and at a merge. With a stand-in for git-crypt, `git add -A` scrambled the files a
  second time and stored that. Marked `skip-worktree` they stayed as they were, after a merge and a `touch` too.
  In a sparse checkout git lifts that mark from every file that is there. `assume-unchanged` held against
  `git add -A`, but not against a `git commit` with a path once the file was touched or was as young as the
  index. Files with an older time held in the second case, and a look for new versions of such files in the
  agent's commits found each one that had slipped through.
- **Git deletes without a word.** `git worktree remove` without `--force` ended with 0 and took ignored
  files, new files that `status.showUntrackedFiles=no` or a `core.excludesFile` hid, changes to files that
  are marked assume-unchanged, and a whole repository inside an ignored folder.
- **A kept state can come back changed.** With `core.autocrlf=true`, which the installer of Git for Windows
  picks by itself, files with LF or mixed line ends came back with other bytes. In a store whose
  `info/attributes` says `* -text -filter -ident -working-tree-encoding`, with an index that starts empty,
  every byte came back, and the person's `.git` stayed as it was.
- **One stash for all.** With nothing to stash of its own, `git stash` and `git stash pop` in a copy took the
  person's entry, and of two agents each popped the other's. The stash's log names the branch an entry came
  from ("WIP on eileen/1"), but for one that an autostash left.
- **Borrowed objects go.** Forty days after a squash merge and a deleted branch, `git gc` took what the store of
  a kept state had borrowed. A store that held only the five files which a turn had changed, before and after it,
  took 28 KiB of a checkout of 2.4 MB and gave every byte back after `git gc --prune=now`. A bundle that was cut
  against such a commit could not be read any more either, since it holds only what differs. Packed without
  `--thin`, each new version was there whole and could be read alone, with its commit's message.
- **Who changed a file** two states do not say: the person's own edit during a turn, and all files of a
  branch that they switched to, looked like the agent's. Where both had edited one file in a turn, going back
  to the state before it took the person's line along.
- **A copy that was moved aside** can still be read by git (`GIT_DIR`, `GIT_WORK_TREE`), and
  `git worktree remove <old path>` then forgets exactly that one. `prune` would forget every worktree whose
  folder is away, such as one on a drive that is not plugged in. A program that had a file open there went on
  writing after the look. A submodule's commits lay in `.git/worktrees/<copy>/modules` and went with the copy.
  Half deleted and put back, a copy looked as if the agent had deleted the rest: the next `git add -A` and a
  merge took those files out of the person's checkout.
- **What comes back.** From one bundle came the branch, a commit that only the copy's own log had named, what
  was staged and what lay on the disk on top of it, after the repository had forgotten all of it. The autostash
  of a merge that had stopped at a conflict was named by no ref and no log, only by a file of the copy's git
  folder.
- **Capitals.** On a disk that does not tell them apart, a new branch `eileen/fix` hid an older `eileen/Fix`
  that git had packed.
- **Home without a remote.** The checkout held a commit that nobody had pushed. A bundle made with
  `<branch> --not --remotes` could be fetched at home, one against the base alone could not.
- **A commit where nobody sits.** Where the settings knew no name, `git commit` put the computer's name into
  the address. With `user.useConfigOnly=true` it fails instead.

Not tried by anybody yet: an agent in such a copy, git-crypt itself, Windows, Linux and any other version of
git.

The order of the work, a pull request or two each:

1. Git starts nothing of the repository's (`eileen_harness::git`).
2. The check of a folder that a setting, a job or a start names.
3. Work folders with their records, and new folders in the jobs folder.
4. The repository's git folder counts as the agent's own (until then every git command there asks), the settings
   for a worker's environment, and whose stash entry a `git stash apply` would take.
5. Copies, then what comes along into one. A start can name a repository, and a second agent joins the first
   by naming its copy. From here on an agent can be sent into a project.
6. A repository's `CLAUDE.md` and `AGENTS.md` for Claude, read by Eileen.
7. Kept states, with what git says came of a turn, and the home's question before an agent works in the person's
   own files. From here on a folder without git can be named.
8. Undo, and with it the checkout itself.
9. The look at what changed (`mesh_changes`), clearing and bringing back (`mesh_folder`), and the removal after
   90 days, which a node does itself, since it has no core.
10. The second yes for a repository's hooks, with the digest of them.
11. The coding jobs of `eileen run`.
12. The work comes home without a remote.

The first real use is tried on a copy of a small test repository and not on anybody's work.

## Not covered

- Secret keys are not wiped from memory when a line ends; `snow` copies them where Eileen cannot reach.
- Whoever recorded the first message of a connection can send it again, and learns from the answer whether
  the computer there is still the same one. While a code is open, whoever connects learns this computer's
  public key. Neither gives them a line.
- The link is Eileen's own composition and has had no outside review.
- A start that names a folder is refused. "Work folders, as planned" says what it waits for.
- On macOS a person is asked about each use of a file tool, since Eileen cannot tell there yet where a path
  leads. No system says yet where the paths in a shell command lead, so a person is asked about every one,
  each time: a build that waits for that reason too does not run again unasked.
- After a yes nobody looks up again where the paths of a call lead. A link that was changed while the person
  read the request leads elsewhere by then. That needs a look by the runtime that no hook asks for.
- A person has half an hour for a request, whatever their `approvals.deadline_min` says, since a node reads
  no settings yet.
- Whether the real CLI asks for a permission with the very input that its hook had is known for its shell
  only. For another tool, a difference would be a no.
- No person has answered the system's real window for an agent yet. The tests play it.
- What a person reads of a request marks no letter that looks like another one, as a Cyrillic a does, and the
  order of letters that are written from right to left is the terminal's. A window that is made narrower
  afterwards breaks the rows that stand in it itself.
- The record of the bypass mode holds each call word for word, so a secret that stands in a command stands there
  too. It says that Eileen let a call through, and not that it ran. A time of the mode without a row for its end
  ended with the program. Nothing shows the record yet but a program that shows text.
- An `eileen mesh serve` that is sent to the background after it began (Ctrl+Z, then `bg`) is stopped by the
  system, as every program is that reads its terminal there. Until it is brought back, this computer is away
  for the others.
- After Eileen started again on the computer that gives the orders, the time that it shows for a request counts
  from then. The agent's computer still closes the request when its own time is over.
- The tools say that an agent needs a permission, and not yet that its person gives it in the terminal of
  `eileen mesh serve`.
- A mode that begins and ends while the terminal of an agent's computer stands still is told in the log
  alone. That a terminal stands still shows once it has something to show, which can take five minutes.
- A terminal in a tmux or a screen that nobody is attached to counts as seen, since it takes every line. The
  mode goes on there, and its lines and its title wait for whoever attaches to it again.
- On Windows no window's title says yet that a mode is on, at either computer. A console there shows what
  sets a title as text until a call of the system that Eileen does not make yet.
- What an agent hears of the mode beside a call is lost when the node answers the call's hook too late: the
  loopback server has denied the call by then. The node takes it for heard, since the call has a result. It
  sees only that this is an error, as that of a command that failed is. The CLI's `hook_response` line holds
  the answer that it took, so the harness could tell the node.
- On Windows a node and `eileen run` cannot run at the same time. That needs a way for each to know what
  the other started, such as one Job Object for the whole logon that every child joins first.
- What the real CLI does with an interrupt, how long it waits for an answer, and whether it sends its id of
  a tool use with every call, needs a run on a signed-in computer.
- The first run between two computers pairs with a typed code. Section 6.13's acceptance 1 names a QR code,
  which needs the phone of stage S5 to read it.
- Nobody can pair or forget a computer while `serve` runs.
- On Windows a line that was only begun before a question still becomes a part of its answer, since Eileen
  does not empty the console there yet.
- On macOS a program that has ended stays in the list of processes until its terminal has shown the rest of
  what it was given, also an `eileen mesh serve`. Its port and its folder are free by then.
- Cancelling a call of a tool stops the wait and not what it asked for (`eileen-mcp`'s `bridge`).
- On macOS a node that crashes leaves its agents to end by themselves once their input closes.
