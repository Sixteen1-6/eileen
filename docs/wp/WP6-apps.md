# WP6: App adapters

The living plan for work package 6 of [BUILD.md](../BUILD.md) section 6.8: the app adapters and
the correction-route spike. The agent doing the work keeps it current.

## Goal

Step 0, in wave W1, is the correction-route spike on the owner's PC. With the owner's agreement,
Resolve is launched with one dedicated test project, under the exclusive build slot, and no Rust
is compiled. Through the Lua bridge it tests importing a generated Fusion `.setting`, a DRX that
carries a window, undo per route, render progress, exporting stills across a clip, and whether
`ApplyGradeFromDRX` replaces existing nodes. The results and the chosen route are recorded here,
with an amendment to section 3.3.9 if `ResolveOp` needs to change.

The rest, in wave W4:

- `eileen-apps`, neutral and tested on Linux: the tool handlers and `ToolSpec`s, `routes_lookup`
  with the fuzzed `registry_reply` parser, the installer for approved MCP servers, render
  discovery, the ResolveMCP client path, timecode math, the bridge protocol, media history and
  SMTC position, face picking and tracking, the Fusion generator and recent-work ranking.
- `eileen-apps-win`: `AppHost` for Word, Excel, Explorer, Photoshop and the Resolve gate, one SMTC
  manager, launches through `eileen_supervisor::user_launch`, late-bound `IDispatch` on per-target
  STA threads, and the recent-work index.
- The Resolve bridge in `adapters/resolve/`, YuNet through `ort`, and
  `eileen-apps doctor resolve`.

## Branch, dependencies and files

- Branch: `wp6/<topic>`.
- Depends on: WP0 phase A, WP1 and WP2; step 0 depends on nothing.
- Wave: step 0 in W1, the rest in W4. Desktop: yes.
- Owns: `crates/eileen-apps` (including `models.toml`), `crates/eileen-apps-win`,
  `adapters/resolve/`, `scenarios/apps/`, the fuzz targets `resolve_reply` and `registry_reply`
  with their corpora and regressions, and this file.

## Done when

The acceptance list of BUILD.md section 6.8, items 1 to 8, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. On the dedicated test project: `goto` across frame rates, still export, the chosen route's edit
   and undo, latencies and render progress; later, the same through ResolveMCP.
2. With Resolve closed no call stalls: the gate answers in under 50 ms, and after a launch `hello`
   is polled until ready.
3. YuNet finds, picks, crops and tracks faces in committed synthetic images, and sharpness rises
   after a known sharpen filter.
4. SMTC pause, play and seek are confirmed by events, YouTube play-at and seek work on the owner's
   PC, and `reuse_playing` opens no second tab or window.
5. Word selection and Excel's active cell read from test documents, `apps_open_path` opens a
   fixture, and `apps_open_uri` refuses a scheme outside the allowlist.
6. The fuzz target `resolve_reply` runs clean for 10 minutes (`long.yml`).
7. `scenarios/apps/` covers the listed cases, and B1's deterministic phases run end to end with a
   stub worker.
8. `routes_lookup` parses registry replies as `Untrusted` entries with their namespaces,
   `registry_reply` fuzzes clean, and the installer refuses scripts, OCI and remote-only entries.

Every pull request also meets the rules section 6.1 sets for every package.

## Progress

- 2026-12-13: the registry half of `routes_lookup` (acceptance 8, in part). `eileen_apps::routes`
  builds the query URL from an app-index key alone, parses the registry's v0.1 reply into
  `RoutesLookupOutput` with each malformed entry dropped on its own, and derives each entry's
  namespace and publisher from its verified server name. `app-vendors.toml` lists the makers of
  Resolve, Premiere, Photoshop, Word, Excel and Explorer; `from_app_vendor` comes from it alone.
  The `registry_reply` fuzz entry checks those invariants, and its seed corpus replays in
  `it::fuzz_corpus`. Running the query through the supervisor, the day's cache and the 10-minute
  fuzz run are still open.
- 2026-12-13: the open rules (acceptance 5, in part). `eileen_apps::open` gives
  `apps_open_path` its per-call tier: tier 3 for Eileen's data, credentials and browser
  profiles; tier 2, HUD only, for anything that runs code by the runtime's fact or by extension,
  for a shell, interpreter or script as `with_app`, and for a path without a usable fact; tier 1
  otherwise. `apps_open_uri` opens `ms-settings:`, `mailto:` without attachments and approved app
  protocols, and refuses the web, files, `ms-msdt:` and the other never-allowed schemes even when
  approved. Opening a fixture file on the owner's PC is still open.
- 2026-12-13: face geometry (acceptance 3, in part). `eileen_apps::faces` picks a face by
  position (left and right as the image shows them), grows the confirmation crop by a margin
  inside the frame, and tracks the confirmed face across the stills of one `export_stills` call:
  the detection overlapping the last box most continues the track, else the nearest one of
  similar size within one box side, and a face missing from more than two stills in a row ends
  it with `lost_at`. The frames between stills are interpolated in integer arithmetic. YuNet on
  the committed synthetic image, the crop file and the sharpness check are still open.
- 2026-12-13: recent-work ranking. `eileen_apps::recent` ranks candidates from the index and
  the media history by name match against the request's content words, then by use (recency
  halving every three days and the ledger's focus time). A telling name that matches no word is
  dropped; a name that says nothing (`IMG_4412.psd`) stays a candidate on its use alone and is
  never confident, nor is a best match within 0.15 of the next, so the HUD shows a contact sheet.
  Thumbnails and the index's sources are still open.
- 2026-12-13: install plans for approved MCP servers (acceptance 8, in part).
  `eileen_apps::install` picks an active entry's npm package, else its PyPI package, checks the
  name (no leading `-`, no URL or path forms) and one exact version (semantic for npm, PEP 440
  for PyPI), and builds the command: `npm install --ignore-scripts` from npmjs.org, or
  `uv pip install --only-binary :all:` from pypi.org, into the app's folder. Remote-only
  entries, OCI images and other registries are refused with a sentence. Running the install,
  the digest, the check for packages that need their scripts and the generated config are
  still open.
- 2026-12-13: the render watch (acceptance 7, in part). `eileen_apps::render::RenderWatch`
  asks `is_rendering` every 5 s while the bridge is up and at once when a turn mentions a
  render, and `render_status` every 2 s while one runs. A render found in Resolve's own window
  is announced once with `RenderStarted`; one started through `render_start` is tracked without
  it. Progress is announced only when it rises, and `RenderDone` once, `ok` only for a complete
  render. Wiring it to the bridge and the scenarios are still open.

## Surprises

- The registry's 2025-12-11 schema moved an entry's status out of `server.json` into the
  registry's `_meta` block (`io.modelcontextprotocol.registry/official`), next to `isLatest` and
  the dates. Section 2.5 calls that block bookkeeping and acceptance 8 says no field comes from
  it; the parser reads `status` alone from it, since there is nowhere else to read it, and falls
  back to `server.json`'s `status` for older entries.
- The registry no longer gives entries an id of their own: an entry is its server name and
  version (`/v0.1/servers/<name>/versions/<version>`).

## Decisions

- A registry id is `<server name>@<version>`, with the version limited to ASCII letters, digits,
  `.`, `+` and `-` (at most 64 characters). An entry whose name or version breaks that is dropped.
- The query asks for `version=latest`, so the parser never needs `isLatest`.
- `apps_open_path` repeats the runtime's `runs_code` with its own extension list (section 2.7's,
  plus the Windows package and launcher types and, since `wp10/open-linux-code-files`, Linux's in
  `open/linux.rs`), and treats a script named as `with_app` like an interpreter. The strictest of
  the path's facts decides. Some URI schemes (`http`, `file`, `ms-msdt`, `search-ms` and others)
  can never be approved through `permissions.uri_schemes`, and `mailto:` links with an attachment
  are refused.
- PyPI installs take wheels only (`--only-binary :all:`), since building a source distribution
  runs the package's own code; this is the PyPI form of npm's `--ignore-scripts`. Both installs
  name the public registry the MCP registry checks packages against.
- A track stops at the last still where the face was found once it is missing from more than
  two stills in a row, and says where (`lost_at`), rather than guessing across the gap.
- A domain namespace under a listed one (`com.adobe.photoshop` under `com.adobe`) counts as the
  maker's, because the registry verifies a domain namespace through that domain. A GitHub
  namespace never counts, and `io.github.` names with more than one label after it are dropped.

## Outcome

Open.
