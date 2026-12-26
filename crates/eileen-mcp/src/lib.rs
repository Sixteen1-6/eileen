//! Eileen's one doorway to MCP (BUILD.md sections 2.1 and 3.3.9): the sidecars' servers and the
//! core's clients over supervised stdio, and the protocol `eileen-shim` speaks to the claude CLI.
//! Built so far: the shim's side, which is the [`bridge`] between the claude CLI and the core's
//! dispatcher with the [`handshake`] it answers on its own, the lines both ends of the
//! dispatcher's pipe read and write ([`dispatch`]), and the [`catalogue`] every connector lists
//! its tools with.
//!
//! # Owns
//!
//! - Everything that knows rmcp: the sidecar servers, the core's clients with deadlines,
//!   heartbeats and restart with backoff, and the shim's side of section 3.3.9.
//! - [`bridge`]: which line goes where between the claude CLI and the dispatcher, and the answer
//!   when the dispatcher cannot give one; [`handshake`]: the answers that need no dispatcher;
//!   [`dispatch`]: the dispatcher pipe's bounded lines; and [`catalogue`]: the specs of a
//!   connector's tools, checked against their contracts, and the backstop on their results.
//! - The `fuzz_entry` functions for `mcp_handshake`, `mcp_client_message`, `mcp_tool_arguments`
//!   and `dispatch_line`.
//!
//! # Does not own
//!
//! - The tools (the sidecars and the core's dispatcher own their handlers), the dispatcher pipe
//!   and caller verification (`eileen-runtime`), or the shim binary (`eileen-shim`).
//!
//! # Invariants
//!
//! - A sidecar that dies mid-call gives its caller a typed error, and its client restarts it
//!   within the backoff bound (WP2 acceptance 2).
//! - The shim answers `server/discover` with method-not-found, so the CLI falls back to
//!   `initialize` at [`handshake::PROTOCOL_VERSION`]
//!   (`handshake::tests::the_discover_probe_gets_method_not_found`,
//!   `handshake::tests::initialize_names_the_server_and_the_protocol_version`), and a boolean,
//!   array or object id with `-32600` and a null id
//!   (`handshake::tests::malformed_ids_get_invalid_request_with_a_null_id`).
//! - Every request gets one reply within its bound, whatever the pipe does, and no call is sent
//!   twice (`bridge::tests::calls_wait_for_the_pipe_in_order_then_give_up`,
//!   `bridge::tests::a_lost_pipe_answers_what_was_sent_and_never_sends_it_again`,
//!   `bridge::tests::a_sent_call_has_its_tool_s_time_and_the_grace_then_is_given_up`,
//!   `it::fuzz_corpus`).
//! - A pipe line longer than its bound is refused before its end arrives, the bound is small
//!   until the caller is checked, and no error quotes a line
//!   (`dispatch::tests::an_unchecked_caller_gets_a_small_bound_and_an_admitted_one_the_full`,
//!   `dispatch::tests::no_error_quotes_the_line`).
//! - A tool is served with its contract schema less `$schema`, `title`, the top level's
//!   `description` and every `x-eileen-*` key, which only Eileen reads, and each toolset's
//!   `tools/list` entries, measured with empty tool descriptions, stay under a ceiling in bytes
//!   (section 2.6;
//!   `bridge::tests::a_tool_is_served_without_what_only_eileen_reads`,
//!   `bridge::tests::each_toolset_is_served_within_its_ceiling`). The contract schema and its
//!   hash are not changed.
//! - [`catalogue::specs`] gives no spec of a tool that does not match its contract, and a result
//!   over its budget becomes an error that names the tool (`catalogue::tests`).
//!
//! # Boundaries
//!
//! - Called by `eileen-runtime`, `eileen-shim`, `eileen-desktop`, `eileen-apps` and `eileen-e2e`.
//! - May depend on `eileen-rt`, `eileen-contracts`, `eileen-stdx` and `eileen-trace`, and on
//!   rmcp, which only this crate, and the binaries through it, may know (section 3.1).
//! - Must not depend on `eileen-core`, on `eileen-runtime`, `eileen-shim` or a sidecar's crate
//!   (they depend on it), nor know vendor CLI flags (section 3.1); nor on a `-win` or `-linux`
//!   crate (check 15).
//! - Wire types: MCP's JSON-RPC; Eileen's own pipe lines are contract types (`tools::ShimLine`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-mcp`.
//! - Layers: unit tests for the bridge, the handshake and every byte prefix of each
//!   `mcp_handshake` seed.
//!   `it::fuzz_corpus` replays the corpora and regressions of `mcp_handshake` and
//!   `dispatch_line` through their fuzz entries on every OS. WP2 adds the client against
//!   stand-in sidecars, the shuttle test of a dropped shim pipe and the other two fuzz targets.
//! - A bug here starts as a session whose `system/init` lists no `eileen` server.
//!
//! # Traps
//!
//! - The claude CLI opens with `server/discover`; answering anything but method-not-found would
//!   commit the shim to a protocol version its library does not speak.
//! - rmcp's `#[tool_handler]` trips `unused_async`: one `#[expect]` per server type with the
//!   reason "rmcp tool handler signature" is pre-approved (section 4b.2).
//!
//! # Logs and tracing
//!
//! - None yet; WP2 logs the `_meta` the CLI sends on its first call and passes
//!   `_meta.traceparent` through.
//!
//! # Do not change without a decision record
//!
//! - The server name `eileen` (Claude sees `mcp__eileen__<tool>`) and the protocol version.

#![forbid(unsafe_code)]

pub mod bridge;
pub mod catalogue;
pub mod dispatch;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod handshake;
