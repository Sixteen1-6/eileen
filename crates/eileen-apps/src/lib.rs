//! Eileen's app adapters (BUILD.md section 2.7): the neutral MCP server behind the `apps_*`
//! tools, with the Resolve bridge and its MCP route, media and the URL builder for video pages,
//! Office, Explorer, recent work, face picking and sharpness on images, and `routes_lookup`, run
//! as the `eileen-apps` sidecar. A lib and a binary. WP6 is building it: the registry half of
//! `routes_lookup` ([`routes`]) exists; the binary still says it is not built yet.
//!
//! # Owns
//!
//! - The tool handlers and their `ToolSpec`s with per-op tiers, `observes` rules and
//!   `preview_before`; the bridge line protocol, drop-frame-aware timecode math and the render
//!   events; the media history; recent-work ranking.
//! - `routes_lookup` ([`routes`]: the registry query, the reply parser, verified namespaces and
//!   `app-vendors.toml`, the only source of `from_app_vendor`) and the installer for approved
//!   MCP servers; `models.toml` for the face model and `eileen-apps setup` and `doctor`
//!   ([`cli`]).
//! - The `resolve_reply` and `registry_reply` fuzz targets' entries (`fuzz_entry`).
//!
//! # Does not own
//!
//! - The Windows implementations of `AppHost`, `Apps`, `MediaSessions` and `RecentSources`
//!   (`eileen-apps-win`), the Lua bridge itself (`adapters/resolve/`), or MCP (`eileen-mcp`).
//!
//! # Invariants
//!
//! - Bridge replies are parsed as JSON, never compared as strings (the fuzzed `resolve_reply`
//!   parser; WP6 acceptance 6).
//! - "Official" is never said of a route; the publisher's verified namespace is shown instead
//!   (WP6 acceptance 8 tests it). `from_app_vendor` holds only for a domain namespace that
//!   `app-vendors.toml` lists for the app, or one under it; never for `io.github.<user>`, and
//!   never from anything in the registry's `_meta` block, of which only `status` is read.
//! - A registry reply over 256 KB is refused before parsing; one malformed entry drops alone,
//!   and a lookup keeps at most 30 entries with each text field cut to 300 characters.
//! - `ort` appears only under the Windows target table (section 4.1, check 15).
//!
//! # Boundaries
//!
//! - Started by `eileen-runtime` through the supervisor; called over MCP.
//! - May depend on `eileen-mcp`, `eileen-platform`, `eileen-supervisor`, `eileen-rt`,
//!   `eileen-contracts`, `eileen-stdx` and `eileen-trace`; `eileen-apps-win` and `ort` under the
//!   Windows target table, `eileen-apps-linux` under the Linux one.
//! - Must not depend on `eileen-core`, `eileen-runtime`, another sidecar's crate or rmcp (only
//!   through `eileen-mcp`), nor know vendor CLI flags (section 3.1); nor on any other `-win` or
//!   `-linux` crate, or on `ort` outside the Windows target table (check 15).
//! - Wire types: the `apps` toolset's arguments and results (`eileen-contracts::tools::apps`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-apps`.
//! - Layers: neutral unit tests on Linux (timecode, URLs, ranking, the Laplacian on decoded
//!   images, namespaces and registry replies), the two fuzz targets with their seed corpora
//!   replayed by `it::fuzz_corpus`, and desktop tests with Resolve on the owner's PC.
//! - A bug here starts as a playhead one frame off, or a render reported done that was not.
//!
//! # Traps
//!
//! - The registry query runs `curl.exe` through the supervisor against one fixed host, with a
//!   10 s deadline and a 256 KB cap. It asks for `version=latest`, so the parser never reads
//!   the bookkeeping block's `isLatest`.
//! - Since the registry's 2025-12-11 schema an entry's status lives only in `_meta`
//!   (`io.modelcontextprotocol.registry/official`); older entries carry it in `server.json`.
//! - The registry's search matches any server name containing the term: a lookup for
//!   `resolve` also lists servers that have nothing to do with the app.
//!
//! # Logs and tracing
//!
//! - None yet. WP6's span is `apps.call` from `eileen_trace::names`, taking its remote parent
//!   from the call.
//!
//! # Do not change without a decision record
//!
//! - The bridge's line protocol and the installer's refusal rules.
//! - The registry id format, `<server name>@<version>`, which route proposals and the
//!   `mcp.servers` setting store.

#![forbid(unsafe_code)]

pub mod cli;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod routes;
