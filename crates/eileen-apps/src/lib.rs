//! Eileen's app adapters (BUILD.md section 2.7): the neutral MCP server behind the `apps_*`
//! tools, with the Resolve bridge and its MCP route, media and the URL builder for video pages,
//! Office, Explorer, recent work, face picking and sharpness on images, and `routes_lookup`, run
//! as the `eileen-apps` sidecar. A lib and a binary. WP6 is building it. So far there are the
//! neutral parts in [`routes`], [`open`], [`faces`], [`image`], [`recent`], [`install`],
//! [`render`], [`media`] and [`resolve`]; the tool handlers and the binary do not exist yet.
//!
//! # Owns
//!
//! - The tool handlers and their `ToolSpec`s with per-op tiers (`apps_open_path`'s per-call tier
//!   and `apps_open_uri`'s allowlist in [`open`]), `observes` rules and `preview_before`;
//!   waiting for Resolve and asking which project ([`resolve`]), the bridge line protocol
//!   ([`resolve::bridge`]), where a time is on a timeline ([`resolve::timecode`]) and the render
//!   events ([`render`]); the media history, a session's position and video links ([`media`]);
//!   recent work ([`recent`]); face picking, crops and tracking ([`faces`]); sharpness ([`image`]).
//! - `routes_lookup` ([`routes`]: the registry query page by page, the reply parser, which entries
//!   are about the app, the day's cache, verified namespaces and `app-vendors.toml`, the only
//!   source of `from_app_vendor`) and the installer for approved MCP servers ([`install`]: from
//!   the plan to the setting and the names of the server's tools, with a sentence for each way it
//!   can fail); `models.toml` for the face model and `eileen-apps setup` and `doctor` ([`cli`]).
//! - The `resolve_reply`, `resolve_settings`, `registry_reply`, `media_link`, `npm_lock`,
//!   `pypi_install` and `tool_list` fuzz targets' entries (`fuzz_entry`).
//!
//! # Does not own
//!
//! - The Windows implementations of `AppHost`, `Apps`, `MediaSessions` and `RecentSources`
//!   (`eileen-apps-win`), the Lua bridge itself (`adapters/resolve/`), or MCP (`eileen-mcp`),
//!   but for the talk with a server that was just installed ([`install::tools`]).
//!
//! # Invariants
//!
//! - Bridge replies are parsed as JSON, never compared as strings (the fuzzed `resolve_reply`
//!   parser; WP6 acceptance 6). A request is sent at most once and names the clip it changes, and
//!   that counts only once Resolve shows it, where Resolve can (see [`resolve::bridge::methods`]).
//! - A second on a timeline is its timecode's, never a clock's (see [`resolve::timecode`]).
//! - "Official" is never said of a route: the publisher's verified namespace is shown, and
//!   `from_app_vendor` comes only from `app-vendors.toml` (WP6 acceptance 8; see [`routes`]).
//! - Code, shells and unclassified paths open at tier 2 on the HUD only, protected paths at
//!   tier 3, and never-allowed URI schemes stay refused even when approved (see [`open`]).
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
//! - Wire types: the `apps` toolset's and `cache\mcp-tools.json` (`eileen-contracts::tools::apps`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-apps`.
//! - Layers: neutral unit tests on Linux (timecode, URLs, ranking, how sharp a face is, namespaces
//!   and registry replies), the fuzz targets with their seed corpora replayed by `it::fuzz_corpus`,
//!   and desktop tests with Resolve on the owner's PC.
//! - A bug here starts as a playhead one frame off, or a render reported done that was not.
//!
//! # Traps
//!
//! - The registry query runs the OS's own curl by full path, with `--disable` first so no
//!   `.curlrc` applies, against one fixed host, 256 KB a page and 10 s for a whole lookup.
//! - The registry's 2025-12-11 schema keeps an entry's status only in its `_meta` block, and its
//!   search matches any part of a server's name, sorted by name: the first page is mostly about
//!   something else (see [`routes`]).
//! - A publisher can write parts of the lockfile npm writes, and npm reads more into one than
//!   JSON says, so `npm ci` gets only a lockfile that Eileen wrote. It calls no package optional,
//!   since npm goes on without one of those and says nothing (see [`install::lock`]).
//!
//! # Logs and tracing
//!
//! - None yet. WP6's span is `apps.call` (`eileen_trace::names`), its remote parent the call's.
//!
//! # Do not change without a decision record
//!
//! - The bridge's line protocol and the installer's refusal rules.
//! - The registry id format, `<server name>@<version>`, which route proposals and the
//!   `mcp.servers` setting store.

#![forbid(unsafe_code)]

pub mod cli;
pub mod faces;
#[doc(hidden)]
pub mod fuzz_entry;
pub mod image;
pub mod install;
pub mod media;
pub mod open;
pub mod recent;
pub mod render;
pub mod resolve;
pub mod routes;
