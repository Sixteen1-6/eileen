//! Mesh: Claude on one of a person's computers starts and drives coding agents on another
//! (BUILD.md section 6.13, decision D96). Built so far: the encrypted link between two computers
//! ([`link`]), what their nodes say over it ([`node`]), the node that keeps the links ([`serve`]),
//! the agents it runs ([`host`]), what their home asks and hears of them ([`remote`]), what all
//! above talks to ([`backend`]), and the client of an `OpenHarness` daemon ([`session`]).
//!
//! # Owns
//!
//! - The link: pairing by code, its versions and records ([`link`]); the saved keys ([`roster`]).
//! - The greeting and envelope two nodes speak over a link, its own version ([`node`]).
//! - The client of the `OpenHarness` daemon's local socket, version 1 ([`ws`], [`wire`], [`ops`],
//!   [`session`]), and the `mesh_*` targets in `fuzz_entry`.
//!
//! # Does not own
//!
//! - Vendor CLI flags (`eileen-harness`), processes (`eileen-supervisor`), MCP (`eileen-mcp`).
//!
//! # Invariants
//!
//! - A link gives no message before both ends proved they finished the handshake, and no key to
//!   pin before both people approved; any failed record ends it for good (`link::tests`).
//! - What another release adds to the node messages is passed over or refused (`node::tests`).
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
//! - No randomness is read, and only [`conn`], [`host`], [`serve`], [`remote`] and [`backend`] wait
//!   on a clock. Requests are numbered; other ids, nonces and mask keys are the caller's.
//! - A typed answer cuts every text, drops an id that does not fit and bounds every list
//!   ([`ops::MAX_AGENTS`] and the rest); a request the daemon would refuse for its form is not
//!   built (`ops::tests`, the fuzz target).
//! - A start names no permission mode, and an answer never keys a permission prompt
//!   (`allowPermissions` is false): permissions stay the person's, on that machine.
//! - A line sends no request before `connected`, keeps at most [`session::MAX_OPEN_REQUESTS`] open,
//!   settles a request only by a reply of its id and type, expires each at its deadline, and
//!   fails every open request when it ends (`session::tests`).
//! - The WebSocket takes only the answer to its own upgrade, a 101 with its accept value and no
//!   extension; refuses a masked or reserved frame and a message past [`ws::MAX_MESSAGE_BYTES`]
//!   from its header; and holds at most [`ws::MAX_UNREAD_BYTES`] (`ws::tests`, its fuzz target).
//!
//! # Boundaries
//!
//! - Called by `eileen-runtime` and `eileen-cli` once stage S2 wires them, by amendment.
//! - May depend on `eileen-contracts`, `eileen-rt`, `eileen-stdx`, `eileen-supervisor`,
//!   `eileen-trace` and `eileen-mcp`.
//! - Must not depend on `eileen-core` or `eileen-harness`, nor on a `-win`, `-linux` or `-mac`
//!   crate (check 15).
//! - Wire types: the link's records and the daemon's own JSON frames; only `eileen-contracts`
//!   types leave the crate across a process (rule 10).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-mesh`.
//! - Layers: unit tests; every byte prefix of each fuzz seed (`it::fuzz_corpus`); two computers on
//!   a bad network (`it::{sim, jobs}`); every [`backend::MeshBackend`] passes `tests/conformance`.
//!
//! # Traps
//!
//! - A reply is matched by its `<type>_result` suffix and its id, never the id alone: an answer
//!   to a question goes out, and comes back, under the question's own `requestId`.
//! - A watch tells only names and states. What an agent wrote, its question's words included,
//!   is read with a request, never from a pushed frame.
//! - Upstream adds frame types often. An unknown type is [`wire::Frame::Other`] and an unknown
//!   activity word [`wire::Activity::Unknown`], never an error; only a `_result` type is read
//!   as a reply, and needs a `requestId`.
//!
//! # Logs and tracing
//!
//! - [`serve`]: which computer came, went or was let go, by its id or key, and why. Never a frame or
//!   a label. What can happen without end is written every ten seconds at the most.
//!
//! # Do not change without a decision record
//!
//! - That only this crate knows the daemon's protocol (D91), its version, and the link's (D96).

#![forbid(unsafe_code)]

pub mod agents;
pub mod backend;
pub mod conn;
pub mod elapsed;
pub mod fuzz_entry;
pub mod host;
pub mod link;
pub mod node;
pub mod ops;
pub mod plain;
pub mod redial;
pub mod remote;
pub mod roster;
pub mod serve;
pub mod session;
pub mod wire;
pub mod ws;
