//! Eileen's driver for Mesh (BUILD.md section 6.13, decisions D91 and D92): the daemon of
//! `OpenHarness` in `mesh/`, run on each of the owner's computers, which starts and follows
//! Claude Code, Codex and the other agents there. This crate is the only one that knows the
//! daemon's local socket protocol. Its frames ([`wire`]) and the typed requests and answers of
//! the Mesh tools ([`ops`]) are built; the supervised daemon, the connection, the mapping to
//! `eileen-contracts` types, the MCP tools and `eileen mesh` are still to come (M3).
//!
//! # Owns
//!
//! - The daemon's local socket protocol, version 1 ([`wire`]): reading every frame the daemon
//!   sends, encoding `machine_select` and Eileen's requests, and each request the Mesh tools
//!   make with its typed answer ([`ops`]).
//! - Later in M3: the daemon as a supervised child, its events as contract types, the Mesh MCP
//!   tools of D91 and `eileen mesh` with `eileen mesh mcp`.
//! - The `mesh_daemon_line` target in `fuzz_entry`.
//!
//! # Does not own
//!
//! - Mesh's code itself (`mesh/`, the fork's `eileen` branch), the relay of D92
//!   (`mesh/eileen/relay/`), vendor CLI flags (`eileen-harness`), starting processes
//!   (`eileen-supervisor`), or the MCP plumbing (`eileen-mcp`).
//!
//! # Invariants
//!
//! - Every frame from the daemon is untrusted. A frame past [`wire::MAX_DAEMON_FRAME_BYTES`] is
//!   refused before it is read, an id is 1 to [`wire::MAX_ID_BYTES`] bytes of printable ASCII, a
//!   refusal's message is cut to [`wire::MAX_MESSAGE_BYTES`] at a character boundary, and every
//!   list the parser reads is bounded; an answer stays JSON, bounded by the frame's size
//!   (`wire::tests`, the `mesh_daemon_line` fuzz target).
//! - A reply that names its request always settles it: a refusal whose code is unusable is
//!   [`wire::UNREADABLE_ERROR`]. JSON `null` reads as an absent field (`wire::tests`).
//! - A `connected` at a local protocol version other than [`wire::PROTOCOL_VERSION`] is refused,
//!   and a pushed frame whose two agent ids differ is malformed (`wire::tests`).
//! - Eileen selects a machine as a tool, never as a window, so the daemon never counts it as a
//!   person looking, and never encodes a request past the daemon's limit (`wire::tests`).
//! - Request ids come from a counter; creation and input ids, which the daemon keeps across
//!   restarts, from nonces the caller draws. The crate reads no randomness, so a session replays.
//! - A typed answer cuts every text, drops an id that does not fit and bounds every list
//!   ([`ops::MAX_AGENTS`] and the rest); a request the daemon would refuse for its form is not
//!   built (`ops::tests`, the fuzz target).
//! - A start names no permission mode, and an answer never keys a permission prompt
//!   (`allowPermissions` is false): permissions stay the person's, on that machine.
//!
//! # Boundaries
//!
//! - Called by `eileen-runtime` and `eileen-cli` once M3 wires them, by amendment.
//! - May depend on `eileen-contracts`, `eileen-rt`, `eileen-stdx`, `eileen-supervisor`,
//!   `eileen-trace` and `eileen-mcp`.
//! - Must not depend on `eileen-core` or `eileen-harness`, nor on a `-win`, `-linux` or `-mac`
//!   crate (check 15).
//! - Wire types: the daemon's own JSON frames; only `eileen-contracts` types leave the crate
//!   across a process (rule 10).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-mesh`.
//! - Layers: unit tests of every frame type, shaped as upstream builds them, and every byte
//!   prefix of each `mesh_daemon_line` seed; `it::fuzz_corpus` replays the corpus and
//!   regressions on every OS. M3 adds the daemon under the supervisor and two daemons paired
//!   through the relay.
//!
//! # Traps
//!
//! - The daemon answers a request with `<type>_result`, but a question's `requestId` is the
//!   daemon's own: a reply is matched by its type's suffix, never by the id alone.
//! - An answer to a question goes out under the question's own `requestId` and its reply comes
//!   back under it, so it never takes a counter id.
//! - A watch tells only names and states. What an agent wrote, its question's words included,
//!   is read with a request, never from a pushed frame.
//! - Upstream adds frame types often. An unknown type is [`wire::Frame::Other`] and an unknown
//!   activity word [`wire::Activity::Unknown`], never an error; only a `_result` type is read
//!   as a reply, and needs a `requestId`.
//!
//! # Logs and tracing
//!
//! - None yet; M3 logs each connection, refusal and reconnect, never a frame's text.
//!
//! # Do not change without a decision record
//!
//! - That only this crate knows the daemon's protocol (D91), and the local protocol version.

#![forbid(unsafe_code)]

pub mod fuzz_entry;
pub mod ops;
pub mod wire;
