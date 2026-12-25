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
  `adapters/resolve/`, `scenarios/apps/`, the fuzz targets `resolve_reply`, `resolve_settings`,
  `registry_reply`, `npm_lock`, `pypi_install`, `tool_list` and `media_link` with their corpora and
  regressions, and this file.

## Done when

The acceptance list of BUILD.md section 6.8, items 1 to 8, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. On the dedicated test project: `goto` across frame rates, still export, the chosen route's edit
   and undo, latencies and render progress; later, the same through ResolveMCP.
2. With Resolve closed no call stalls: the gate answers in under 50 ms, and after a launch `hello`
   is polled until ready.
3. YuNet finds, picks, crops and tracks faces in committed synthetic images, and sharpness rises
   after a known sharpen filter and not after another change.
4. SMTC pause, play and seek are confirmed by events, YouTube play-at and seek work on the owner's
   PC, and `reuse_playing` opens no second tab or window.
5. Word selection and Excel's active cell read from test documents, `apps_open_path` opens a
   fixture, and `apps_open_uri` refuses a scheme outside the allowlist.
6. The fuzz targets `resolve_reply`, `resolve_settings` and `media_link` run clean for 10 minutes
   (`long.yml`).
7. `scenarios/apps/` covers the listed cases, and B1's deterministic phases run end to end with a
   stub worker.
8. `routes_lookup` parses registry replies as `Untrusted` entries with their namespaces,
   `registry_reply`, `npm_lock`, `pypi_install` and `tool_list` fuzz clean, and the installer
   refuses servers that do not start without their install scripts, OCI and remote-only entries.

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
  render.
- 2026-12-24: the media history (acceptance 4, in part). `eileen_apps::media` keeps every URL
  Eileen opens and every session title, newest first and at most 200. The URL opened last gets
  its title when the browser that opened it starts to show the expected one, and is not offered
  before; every link to one YouTube video is one entry. Titles match when they differ only in how
  they are written and in what a YouTube page adds to them, which is what `reuse_playing` uses;
  `wait_for_media_title` also takes a title that goes on from one a results page cut short.
  `Timeline::position_at` gives a session's position now from its last report, and `url_at` opens
  a known YouTube link at another start. SMTC itself, keeping the history between runs and the
  owner's-PC checks are still open.
- 2026-12-24: the registry lookup, all but starting curl (acceptance 8, in part).
  `routes::search` reads the pages of one search, keeps the entries that name the app and puts
  the best first; `routes::query` builds the command for a page, for the curl of Windows, macOS
  and Linux, and turns its exit code into a failure the worker can read; `routes::cache` keeps
  each app's lookup for a day, at most 64 apps. `app-vendors.toml` now also says what descriptions
  call each app. Tried against the real registry with the very command it builds: of 60 servers
  for `resolve` the 6 for DaVinci Resolve come first, and of 212 for `word` Microsoft's own, then
  11 more for Word documents. Starting curl through the supervisor is still open.
- 2026-12-24: the npm lockfile (acceptance 8, in part). An npm install now takes two steps. The
  plan's command only works out the tree and writes `package-lock.json`, without the user's npm
  settings, without git and with every address but npmjs.org closed. `install::lock` takes that
  lockfile only when every package npm will download comes from its own address on npmjs.org with a
  SHA-512 checksum. From what it checked it writes a lockfile of its own, which `npm ci` then
  installs from, and gives its digest, the `node` command that starts the server and the packages
  whose install scripts will not run. Of 199 real servers it accepts 197, and the other two name no
  script to start.
- 2026-12-24: reaching Resolve (acceptance 2, in part). Every `apps_resolve` call goes through
  `resolve::ResolveGate` before the bridge. With Resolve closed it ends at once. While one that
  runs has not answered, the gate asks it with `hello` again and again for up to a minute, and the
  user hears after 3 s what the call waits for; then it ends with a sentence that says what to do.
  `resolve::settings` reads from Resolve's own file whether External scripting is set to Local,
  and where it was never switched on one silent `hello` ends the call. `resolve::project` then
  asks which project and which timeline, each once. Wiring it to the process check and the bridge,
  and measuring it on the owner's PC, are still open.
- 2026-12-24: the bridge's line protocol (acceptance 1 and 6, in part). `resolve::bridge` keeps the
  requests and gives them to the script one at a time, and says when one has ended, whether Resolve
  may have done it, and when the script is stuck. `resolve::bridge::methods` holds the first five
  methods: `hello` and those that find the project and the timeline. A property test starts, stops
  and jams the bridge at random, `resolve_reply` now fuzzes how its lines and results are read, and
  `it::resolve` plays whole requests through the gate, the lines and the question which project,
  with a made-up Resolve at the other end. The script, starting it through the supervisor and the
  tool handlers are still open.
- 2026-12-24: the bridge's methods that read and edit a timeline (acceptance 1 and 6, in part), 15
  of them, in `timeline` and `clip` under `resolve::bridge::methods`. Each request about a clip
  gives the clip's id, and a grade the colour version that it is for. A change counts only when the
  result shows it, and where Resolve can show nothing the result is empty. `it::resolve` also
  undoes a grade on its own clip after the playhead has moved on, and grades again without touching
  the version that the user had.
- 2026-12-24: the bridge's three methods about renders, and `RenderWatch` on their answers
  (acceptance 1, 6 and 7, in part). `render_start` renders nothing onto a file that is there until
  it is sent again with `overwrite`. How a render ended is read from its numbers and from the job
  that Resolve is at, never from Resolve's word for it, and it is called done only when Resolve
  shows that. Each render that is followed has an end, also when the user stops it, clears the list
  or closes Resolve, and a fall of its percent is told too, since a job that is rendered again
  starts over. A property test plays all of that in a random order against a made-up Resolve that
  can be slow, fall silent or hang, and `it::resolve` follows one render that was asked for and one
  that the user started. Wiring the watch to the sidecar and the scenarios are still open.
- 2026-12-25: every part that an npm server needs (acceptance 8, in part). npm goes on without an
  optional package that it cannot have, and a server's whole program can be one, so an install
  could end well and leave a server that does not start. `install::platform` now has the question
  which platform the user's Node.js runs on, and reads its answer. `install::lock` goes from the
  server to each package that it needs there. One that npm lost refuses the server, and the
  lockfile for `npm ci` calls none optional.
- 2026-12-25: the steps of an npm install (acceptance 8, in part). `install::run` takes an approved
  server from its plan to its setting. Each step says what to run and for how long, which file to
  read or what to write, and is told how that went. The setting comes only once npm's own record of
  the folder holds every package of the checked lockfile, and starts the script that the server's
  own `package.json` names. `install::said` reads npm's errors by the code that npm gives, never by
  its texts, and `install::failure` has a sentence for each. The steps were played with real files
  through six versions of npm, 7 to 12. The runner that does what they say and installs from PyPI
  are still open.
- 2026-12-25: the names of a server's tools (acceptance 8, in part). The last step of an install
  starts the server and asks it for its tools, as a session of the claude CLI does:
  `install::tools` has Eileen's side of that talk, once in the older protocols of MCP and once in
  the newest. What a server names in either counts, and one that names none is not installed.
  `McpToolsCache` is what `cache\mcp-tools.json` holds, per app and server, and `McpToolName` is
  what MCP allows as a name. When that file was lost, `install::run::ask` asks the servers again.
  Thirteen servers from npmjs.org were asked in this way, and 92 made-up ones, most with one
  mistake each, by Eileen and by a session of the claude CLI. The linter that reads the file is
  WP7's.
- 2026-12-25: installing from PyPI (acceptance 8, in part). `install::run` now takes such a server
  from its plan to its setting too, all of it with uv: which Pythons there are, which packages the
  server needs, an environment of its own for them, and which program starts it. `install::uv`
  reads what uv says. Eileen checks the list of packages before any of them is installed, and where
  one is not made for the newest Python, the next older one is tried. The steps were played with
  eight versions of uv, 0.6 to 0.14, and with real servers. The runner is still open.
- 2026-12-25: a time on a Resolve timeline (acceptance 1, in part). `resolve::timecode` gives the
  frame, the timecode and the seconds of a place, from any one of them, at every frame rate that
  Resolve has, with drop-frame timecode or without, also across midnight. "Go to 15:30" ends on the
  frame that shows 15:30, on a timeline with a leader too, and "1:15:30" on the one that shows
  1:15:30. `it::resolve` plays it against the made-up Resolve, from a page that has no playhead.
  The tool handler that uses it is still open.
- 2026-12-25: how sharp a face is (acceptance 3, in part). `eileen_apps::image` measures it on the
  brightness of a still's pixels, as section 2.7 says. In its tests a sharpen filter raises the
  number by more than 15 percent, also when half the contrast went with it or the light changed.
  Other changes, such as more contrast, light from one side, more grain or sharper grain alone,
  raise it by less. Reading the still from its file, YuNet on the committed synthetic image and the
  tool handler are still open.
- 2026-12-25: the 10-minute fuzz runs, with `cargo xtask fuzz`: `registry_reply` over 7,807,237
  inputs, `media_link` over 9,578,561, `npm_lock` over 2,647,908, `resolve_settings` over
  20,192,403, `resolve_reply` over 4,931,230, `tool_list` over 131,023 and `pypi_install` over
  7,982,852, no failure. The run of `tool_list` before that one stopped at a line with a raw tab in
  a field's name, which JSON does not allow and `serde_json` passes where a name is read as bytes.
  Now each line is checked as a whole first, and the line is in `fuzz/regressions/tool_list/`.

## Surprises

- The registry's 2025-12-11 schema moved an entry's status out of `server.json` into the
  registry's `_meta` block (`io.modelcontextprotocol.registry/official`), next to `isLatest` and
  the dates. Section 2.5 calls that block bookkeeping and acceptance 8 says no field comes from
  it; the parser reads `status` alone from it, since there is nowhere else to read it, and falls
  back to `server.json`'s `status` for older entries.
- The registry no longer gives entries an id of their own: an entry is its server name and
  version (`/v0.1/servers/<name>/versions/<version>`).

- Resolve Studio 21.1's own MCP server seems to have no tool per operation. A plugin built on it,
  [dsh-plugin-resolve 0.1.3](https://www.npmjs.com/package/@xtremestuff/dsh-plugin-resolve/v/0.1.3),
  lists eight: the status, what is new, three to read the scripting docs, launching Resolve, and
  running a script, with system access or without. [Another
  one](https://www.npmjs.com/package/@neuralnomads/opencode-resolve/v/0.2.0) says that the 21.1
  manual (page 4318) lists none. If that holds on the owner's PC, serving an `apps_resolve` op
  through it (section 2.7) means running a script of Eileen's own there, as the bridge does.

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
- The media history and a session's position (`wp6/media-history`), after reading how a browser
  publishes a position, how two players' clients read one, and how two projects compare titles
  and read links:
  - **Read.** Chromium's
    [media position](https://chromium.googlesource.com/chromium/src/+/9e48a72755def0eba2068bfd5e674adda22d1856/services/media_session/public/cpp/media_position.cc)
    and [when it reports one again](https://chromium.googlesource.com/chromium/src/+/a695bcd0fe72c1649927743bde05b1ffa8e0bb7b/media/blink/webmediaplayer_impl.cc)
    (`MediaPositionNeedsUpdate`, BSD-3-Clause), the crates
    [mpris 2.1.0](https://docs.rs/crate/mpris/2.1.0/source/src/progress.rs) (Apache-2.0) and
    [media-remote 0.5.2](https://docs.rs/crate/media-remote/0.5.2/source/src/high_level/now_playing_perl.rs)
    (MIT), web-scrobbler's
    [metadata-filter 3.3.0](https://www.npmjs.com/package/@web-scrobbler/metadata-filter/v/3.3.0)
    (MIT) and [yt-dlp 2026.12.12](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/yt_dlp/extractor/youtube/_video.py)
    (`_VALID_URL`, Unlicense). Ideas only; no code was copied.
  - **Taken.** From Chromium, the formula: the reported position plus the rate times the time
    since, kept within the length. Chromium reports again when the rate or the length changes, or
    when a reader using that formula would be more than 100 ms off, so a reader has to use the
    same one, a rate of 0 included. From metadata-filter, curly quotes compare as plain ones and
    zero-width characters are left out. From yt-dlp, the links that name a video, and the two
    words as long as a video id that stand where one would (`videoseries`, `live_stream`).
  - **Better here.** media-remote adds the time since the report without the rate and past the
    end, and mpris goes past the end too. metadata-filter also strips brackets, "live" and
    whatever follows a bar, which makes two videos one; here only the writing and what a YouTube
    page adds may differ: its suffix, and the count of unread notifications in front, which only
    one side may drop, since "(1) Intro" and "(2) Intro" may be two parts of a series.
  - **A URL and its title.** A session names a title and an app, never a URL, so the two are
    paired by what starts to show after the URL was opened. A wrong pair opens the wrong thing
    another day, and a missed one costs a worker's search, so a doubt makes no pair. The title
    given with `apps_open_url` was written by a model, perhaps from a page, so it names nothing by
    itself: the app that opened the URL has to start to show it, whole, within 2 minutes. No pair
    is made when that title was on show already, when anything else was opened since (a link that
    did not play is often followed by the results page), when the URL is a YouTube page that lists
    videos, or when the title was cut short, because other videos begin the same way. The same
    title in two apps is two entries, since a song and a video often share one.
  - **A YouTube start is not kept.** The link in the history has none, so a video opened at 1:10
    once does not start there again unasked. A start of 0 is written into the link that opens,
    because YouTube otherwise may resume where the viewer stopped.
  - **What a full history drops.** First the oldest URL no session has shown, then the oldest entry
    without a URL: a day of songs would otherwise push out every link that "play that" can open.
  - **Limits.** Two uploads with one title cannot be told apart by it, nor can a page's count
    from a number the video's own title starts with. A link that turns out to be another video
    takes the expected title when the user starts the right one by hand, in the same browser and
    within the 2 minutes. An accented letter written as two characters does not match the same
    letter written as one. The 2 minutes and the 15 characters are first choices, not measured,
    and YouTube's starts and the date SMTC gives a session that never reported a position are not
    checked on the owner's PC yet.
  - **Next.** A video a worker opens by clicking on a results page has a title and no URL here. The
    browser's address bar, which WP5 is to read, names both without a model, but the URL rule
    (section 2.12) trusts the history's links more than visited ones, so that needs a decision.
  - **Fuzzed** by `media_link` (a link, the title expected and the title shown).
- The registry lookup (`wp6/registry-lookup`), after asking the real registry for 40 app names,
  reading how three clients search one and how Homebrew runs curl:
  - **Measured** on 2026-12-24. The registry matches the search term anywhere in a server's whole
    name, wants 3 characters or more, sorts by name and gives 30 entries, or up to 100 when asked.
    Its first 30 for `resolve` held 2 of the 6 servers for DaVinci Resolve, and its first 30 for
    `word` none of the 5 that say Microsoft Word: the rest were about resolvers, keywords and
    passwords. One page of 100 is enough for most apps, but `chat` has 487 servers, `edge` 530 and
    `mail` 842. A page of 100 took up to 130 KB and, from a data centre, 0.1 s.
  - **Read.** The registry's [API](https://registry.modelcontextprotocol.io/openapi.yaml) and its
    [advice to aggregators](https://modelcontextprotocol.io/registry/registry-aggregators), the
    registry clients of [ToolHive](https://pkg.go.dev/github.com/stacklok/toolhive/pkg/registry@v0.21.0)
    (Apache-2.0) and [Docker's MCP gateway](https://pkg.go.dev/github.com/docker/mcp-gateway/pkg/registryapi)
    (MIT), [mcpm 2.15.0](https://pypi.org/project/mcpm/2.15.0/) (`utils/repository.py`, MIT),
    Homebrew's [`curl_args`](https://docs.brew.sh/rubydoc/Utils/Curl.html) (BSD-2-Clause) and
    this repository's `eileen_speech::setup`. Ideas only; no code was copied.
  - **Taken.** From ToolHive, reading on page by page, 100 entries at a time. From Homebrew,
    `--disable` as the first argument, `--globoff`, `--show-error` and `--fail`, and its finding
    that `--retry` makes [curl 8.14 end an HTTP error with code
    0](https://github.com/curl/curl/issues/17554): Eileen passes no `--retry`. From
    `eileen_speech::setup`, the OS's curl by its full path and an environment of eleven named
    variables, so that no token of the user's reaches curl.
  - **Better here.** Those clients give what matches, in the order it came. Eileen keeps an entry
    only when its title, its description or its own name names the app, the maker's too, since
    Microsoft's server for passwords is not about Word. The maker's come first, then those whose
    text names the app, and among those the ones it could install. mcpm waits without a deadline
    and shows an old copy, or an empty list, when a download fails, and ToolHive an old copy.
    Eileen has 10 s for all pages together, says why a query failed, and does not keep a lookup
    that was cut short. It uses none older than a day, because a server found to be malware is
    deleted from the registry.
  - **The order is not a vouch.** Anyone can write "DaVinci Resolve" in a title. Only
    `from_app_vendor` says who the maker is, nothing can push in front of the maker's servers,
    and one publisher gets at most 5 of the 30 places, so nobody can fill the list alone.
  - **Names of apps.** `resolve` and `word` are everyday words, so `app-vendors.toml` says what a
    description calls these apps: "DaVinci Resolve", and "Microsoft Word" or "Word (.docx)". The
    maker's own text may use the key alone. An app that is not in the file goes by its key's words.
  - **The day** is the calendar's, since the monotonic clock stands still while a Mac or a Linux
    laptop sleeps. After a clock was set back, a lookup's age is unknown, and it is not used.
  - **Limits.** Ten pages are 1,000 servers. `code`, `github` and `git` have more, `github` because
    every GitHub user's namespace has it, so the right server may be missed. A key of one or two
    characters finds nothing. An entry of more than 256 KB would make its page unreadable, and a
    lookup that meets one ends there; the largest of the 1,450 read had 10 KB. Servers that fit
    equally well keep the registry's order, by name, because the registry counts no installs or
    stars. The app index's own names, once this crate has them, would tell more than the key of an
    app that is not in the file.
- The npm lockfile (`wp6/npm-lockfile`), after resolving 200 real servers with the plan's command,
  and reading a lockfile linter, npm's own installer from npm 10 to 12 and the changes npm 12 made:
  - **Measured** on 2026-12-24 with npm 10.9.9 on 200 npm servers taken at random from the MCP
    registry. One is for another OS; the other 199 resolved in 1.8 s as a median. Their trees hold
    17,139 packages, 96 as a median and 656 at most, 156 of them bundled in another. Every other
    package had one SHA-512 checksum and the exact address the check expects, two aliases included.
    The largest lockfile had 368 KB.
  - **Read.** [lockfile-lint-api 5.10.2](https://www.npmjs.com/package/lockfile-lint-api/v/5.10.2)
    (Apache-2.0), npm's [arborist 10.0.5](https://www.npmjs.com/package/@npmcli/arborist/v/10.0.5),
    [libnpmexec 11.0.6](https://www.npmjs.com/package/libnpmexec/v/11.0.6) and
    [pacote 19.0.2](https://www.npmjs.com/package/pacote/v/19.0.2), 21.5.2 and 22.0.1, which npm
    10, 11 and 12 fetch with (ISC), LavaMoat's
    [allow-scripts 5.1.1](https://www.npmjs.com/package/@lavamoat/allow-scripts/v/5.1.1) (MIT), and
    what GitHub wrote on npm 12 in
    [June](https://github.blog/changelog/2026-06-09-upcoming-breaking-changes-for-npm-v12/) and
    [July](https://github.blog/changelog/2026-07-08-npm-install-time-security-and-gat-bypass2fa-deprecation).
    Ideas only; no code was copied.
  - **Taken.** From lockfile-lint, what to ask of a lockfile: the registry's host over https, the
    package's own name in the address and a full SHA-512 checksum. From arborist, that a package is
    what its address says and not what its entry claims. From libnpmexec, which script `npx` starts:
    the only one, also under several names, or else the one named after the package.
  - **Better here: the whole address.** lockfile-lint skips an entry without an address, does not
    compare names outside the public registries or for an alias, and takes an address it cannot
    read as right. Here all of it is compared with the one npmjs.org has for the name and version,
    so there is no part of it to read wrong, and whatever does not match refuses the server.
  - **Better here: npm reaches npmjs.org and nothing else.** `--ignore-scripts` does not stop npm
    10 from running a package's code. It fetches a dependency on GitHub at a full commit as a
    tarball, without git, and runs its `prepare` script while it only works out the tree, before
    there is a lockfile to check. A made-up server did so here with npm 10.9.9. npm 11 no longer
    does, but npm 10 is what Node 22 comes with. npm opens no connection through a proxy of a kind
    it does not know, and uses none for a host in `noproxy`, so it is given
    `--https-proxy=closed://only-npmjs.org` and `--noproxy=registry.npmjs.org`. npm 10, 11 and 12
    all read those the same way. With them a package cannot make npm ask the user's own network for
    anything either. git does not read them, so npm gets a git that does not exist, and a shell
    that does not.
  - **Better here: npm installs from a lockfile Eileen writes.** A check of npm's own lockfile
    holds only if npm reads it as the check did, and npm reads more into it. One with `<<<<<<<`,
    `=======` and `>>>>>>>` anywhere counts as a file with merge conflicts and loses those lines.
    npm 10 and 11 fetch what the shrinkwrap of a package with `hasShrinkwrap` lists, which the
    lockfile need not show. A dependency asked for by a URL replaces a package whose own entry is
    right. Behind them stands one rule: npm takes an entry for the package's whole manifest, so
    each field of one counts, and each version of npm adds some. So `npm ci` gets a new lockfile
    with only the six fields Eileen knows and has checked: a package's name, version, address and
    checksum, its commands, and the packages in its own folder at their exact versions, which stand
    in for whatever it asked for itself.
  - **The checksum is not enough.** npm takes whatever its cache holds under a checksum before it
    asks for the address. A made-up server whose dependency's shrinkwrap gave zod the checksum of
    another tarball got that one as its zod, from npm 10 and 11. With `--prefer-online` npm asks
    npmjs.org for each package again, and fails when the two do not match.
  - **Tried** offline with npm 10.9.9 and 11.21.3, against 18 made-up servers: dependencies on
    GitHub with and without a commit, on a git server, on a tarball elsewhere, on a web service of
    the user's own computer and on a folder; one that brings npm settings of its own; every install
    script there is; another tarball's checksum; and a name that Windows could take for another
    folder's. No script ran, npm asked no address but the registry's for anything, and it installed
    nothing that was not checked.
  - **Compared** on 2026-12-24 by installing servers twice, from npm's own lockfile and from
    Eileen's: 220 of them with npm 10.9.9, 197 of the random ones and 23 well-known ones, and 113
    of those with npm 11.21.3 as well. All of them install from Eileen's. With npm 10 three do not
    from npm's own: two ship a shrinkwrap that lists packages for other platforms, and for the
    third npm says its own two files disagree. The files on disk are the same for 213 servers with
    npm 10 and 103 with npm 11, and differ for the rest in three things. The commands of a bundled
    package get no link in `.bin`. The development tools in the shrinkwrap of two servers are left
    out. And some small optional packages stayed that npm drops, which are left out since (see the
    next decision).
  - **Untrusted, although npm writes it.** The lockfile repeats what the packages say of
    themselves, and npm 11 and older copy a package's own `npm-shrinkwrap.json` into it, so a
    publisher can put any address, checksum or name there. npm 12 no longer does. Eileen uses the
    npm the user has.
  - **Left out** of the new lockfile are the packages bundled in another's tarball, which that one's
    checksum covers, and those that nothing asks for, such as the development tools a server's own
    shrinkwrap lists.
  - **Install scripts refuse nothing here.** 14 of the 197 accepted servers hold a package that npm
    marks as having some and that is not optional. By reading those scripts, 11 of the 14 work
    without them, one of them short of a single tool: the package already holds what the script
    would fetch or build, or the script only prints or checks something. The other three would not
    work: one downloads its program, and two fetch or build SQLite. npm 12 skips such scripts with
    a warning, and [pnpm](https://pnpm.io/settings/build) ends with an error until someone has
    reviewed them. Refusing at the lockfile would turn away the 11 that work, so `check_lock` names
    those packages, and a server that does not start without them is refused after its install,
    with the sentence section 2.5 asks for.
  - **A refusal says how many packages, not which.** A package can be named
    `urgent.your-pc-is-infected`, and Eileen would say it aloud.
  - **A name must mean one folder.** npm's rules for new names are too strict for a tree, where
    `JSONStream` and `-` still sit. But a name with a `~` could be another folder's short name on
    Windows, a dot at the end is dropped there, and two names that differ only in case are one
    folder on Windows and macOS. A server with one of those is refused; none of the 199 has any.
  - **`--allow-remote=none` is no way to close the network.** It refuses every package in npm 11.14
    and, in later ones, a server that bundles others, such as Snyk's. npm 12 has it by itself, and
    needs `--allow-remote=all` to take those servers.
  - **No npm settings of the user's.** `save=false` in them stops npm from writing the lockfile,
    and they often hold the user's npm token, so npm is given settings paths that do not exist.
  - **Limits.** On a computer that reaches the internet only through a proxy an npm install fails,
    since npm takes one proxy for all addresses. A small proxy of Eileen's own, which passes on
    only what goes to npmjs.org, would lift that, and could close the network for uv as well. npm 6
    writes no lockfile the check can read, and the user hears that their npm is too old. A server
    with several scripts, none of them named after the package, is refused, as `npx` refuses it.
    Whether npmjs.org or the publisher's account was broken into cannot be seen in a lockfile.
  - **Fuzzed** by `npm_lock`. Its entry reads the written lockfile again without the check's own
    helpers.
- Every part that an npm server needs (`wp6/npm-parts`), after trying how nine versions of npm go
  on without an optional package, and reading how Yarn and pnpm decide which ones a computer gets:
  - **The gap.** npm goes on without an optional package that it cannot have, whatever the reason,
    and only its verbose log says so. But a server's own program is often one: there is a package
    with it for each OS and processor, and the server names them all as optional. Of the 223 real
    servers tried here 28 have optional packages, and 5 have their whole program in one, such as
    Microsoft's for Azure and for Fabric. Without it three of these end as soon as they start.
    Microsoft's two run `npm install` for it then themselves, with the user's npm settings, with
    install scripts, and with nobody to check what comes.
  - **Measured** on 2026-12-25 with npm 7.24.2, 8.19.4, 9.9.4, 10.9.9, 11.3.0, 11.6.2, 11.14.1,
    11.21.3 and 12.2.3 and made-up servers. The optional package was gone, had no such version, or
    npmjs.org answered with an error or not at all; or that was so for something it needs. All nine
    end with code 0. npm 7 to 10 write no word of the optional package into the lockfile. 11.3 to
    11.14.1 write an entry for the lost one that says only `"optional": true`. 11.21.3 and 12.2.3
    leave out the lost one alone, so an optional package that needs it looks whole. `npm ci` is as
    quiet about one whose file is gone or has the wrong checksum.
  - **Read.** npm's installer in those nine versions (`@npmcli/arborist`, ISC), its
    [npm-install-checks 9.0.0](https://www.npmjs.com/package/npm-install-checks/v/9.0.0)
    (BSD-2-Clause) and its [semver 7.8.6](https://www.npmjs.com/package/semver/v/7.8.6) (ISC),
    [Yarn's core 4.9.3](https://www.npmjs.com/package/@yarnpkg/core/v/4.9.3) (BSD-2-Clause), and
    pnpm's [graph builder
    1101.1.12](https://www.npmjs.com/package/@pnpm/deps.graph-builder/v/1101.1.12) and [platform
    check 1100.2.8](https://www.npmjs.com/package/@pnpm/config.package-is-installable/v/1100.2.8)
    (MIT). Ideas only; no code was copied.
  - **Taken.** From Yarn, that only what a package says of its platforms decides whether it is left
    out, and that one for this platform which cannot be had ends the install. From
    npm-install-checks, how npm reads `os`, `cpu` and `libc`, and how it learns the C library from
    Node.js without waiting for the network. From arborist, which package answers a request: the
    first one of that name where Node.js looks, if its version is one that was asked for. From
    pnpm, that a package's name can say what it is for.
  - **Better here: a server gets all its parts, or is not installed.** npm and pnpm install it
    without them and say nothing. Eileen starts at the server and goes on to each package that is
    asked for, where Node.js will look for it: its dependencies, the peers that it must have, and
    the optional ones for this platform. One that is not there got lost, and the user hears that it
    may work later. The lockfile for `npm ci` calls none optional, so npm installs them all or
    fails, and `NpmInstall::is_there` reads in npm's own record whether each is there.
  - **Another version is not the one.** When npm loses an optional package, Node.js can still find
    another version of it, which is there for some other package. So an optional package is held
    against the versions that were asked for, and so is what only an optional one asks for. Without
    any other package npm fails, so another version of one is npm's own choice and will do. That is
    how it settles a peer on which two packages do not agree. `install::range` reads npm's ranges
    for that, in about 100 lines without a new dependency. Held against npm's own semver, it says
    the same for the 2,116 ranges that real packages use, except that it takes more versions from
    before a release. In 580,000 pairs of made-up ranges and versions it refuses none that npm
    takes.
  - **The platform is that of the user's Node.js.** It is not always the computer's: Windows for
    ARM runs a Node.js for x64 too, and that needs the packages for x64. npm, Yarn and pnpm run on
    Node.js and know. Eileen asks it, in one short command. A package that says no platform is for
    all of them, as it is for npm. Only of one that is not there does the name count: npm 7 to 10
    write no word of an optional package that they did not get, and `@esbuild/aix-ppc64` is no loss
    on Windows. The name has to say both an OS and a processor, as real ones do, since one word can
    mean something else: `@azure/arm-resources` is for every computer.
  - **`engines` refuse nothing.** npm also passes over an optional package whose `engines` leave
    out the user's Node.js. The programs of Microsoft's two servers ask for Node.js 22 there, and
    need none at all. So Eileen installs them, and the server works.
  - **Better here: only what is needed.** npm 10 also installs what nothing on this computer asks
    for, such as `@img/sharp-wasm32`, which `sharp` has for FreeBSD and for browsers.
  - **Tried** on 2026-12-25 with the lockfiles that npm 10.9.9 and 11.21.3 wrote for the 223
    servers. For Windows, a Mac, and Linux with either C library, 220 are accepted, and the other 3
    name no script to start. Their packages make 75,863 requests, and each gets a version that it
    asks for but one: the list that Salesforce's server brings of its own has an older `nock` than
    one of its packages asks for. The 28 servers with optional packages were then installed from
    npm's own lockfile and from Eileen's, with both versions. All 56 installs from Eileen's worked,
    and every package was there. In 50 pairs the packages are the same. In four npm 10 has up to
    three more, which nothing asks for. With Salesforce's server npm 10 fails on its own lockfile,
    and npm 11 also installs its development tools.
  - **Limits.** With npm 7 to 11.15 the list that a dependency brings of its own
    (`npm-shrinkwrap.json`) can replace what the lockfile says of any other package, the server
    among them: what it asks for, and which script starts it. Checksums and addresses hold all the
    same, and a needed package that such a list marks as needed by nobody refuses the server. The
    script comes from the server's own `package.json` (see `wp6/npm-install`), but what a package
    asks for is taken from npm. Of 3,581 real packages only Snyk's says something else of that in
    its own file, which leaves two packages out. npm 10 and older write no `libc` into a lockfile,
    and nor does 11.6, so with them a server on Linux gets the packages for both C libraries, as it
    does from npm. A package that an optional one needs is installed with it, also when it is for
    other platforms. A server is refused although it would work when an optional package was
    withdrawn whose name does not say what it is for, or is there only in a version that
    `acceptDependencies` allows, or when the list that the server brings of its own leaves out a
    peer or has the optional packages of one platform only, or when a package that is bundled in
    another's tarball has an optional one that was left out there. Whether a server has a program
    for this platform at all shows only when it starts.
- Installing from npm step by step (`wp6/npm-install`), after reading how four programs install
  tools and MCP servers, and trying what npm 7, 8, 9, 10, 11 and 12 do when something goes wrong:
  - **Read.** [mise 2026.12.17](https://crates.io/crates/mise/2026.12.17) and [pipx
    1.22.0](https://pypi.org/project/pipx/1.22.0/), which install tools (MIT), [ToolHive
    0.82.0](https://pkg.go.dev/github.com/stacklok/toolhive@v0.82.0) (Apache-2.0) and [mcpm
    2.15.0](https://pypi.org/project/mcpm/2.15.0/) (MIT), which install MCP servers, npm 12.2.3's
    own list of errors (Artistic-2.0), and what the [MCP SDK for Python
    2.4.1](https://pypi.org/project/mcp/2.4.1/) starts a server with (MIT). Ideas only; no code was
    copied.
  - **Taken.** From mise and pipx, that an install counts for nothing until its last step: both
    mark a folder as unfinished before they begin. From the SDK, that a program gets only the
    variables that Eileen names. npm, uv and Node.js take settings from variables, and
    `NODE_OPTIONS` can name a file for Node.js to run first. Eileen names the SDK's own, the other
    names of the folder for temporary files, and the certificates that a company had the user add.
  - **Better here: npm's exit code is not enough.** On a full disk `npm ci` says that it added all
    packages and ends with code 0, in each of the six versions, while files are cut off or empty.
    It only warns, once per file, and never writes `node_modules/.package-lock.json`, the record
    that it otherwise writes last. mise goes by the exit code, and ToolHive too, which also turns
    npm's warnings off. Here an install counts only once that record lists every package of the
    lockfile Eileen wrote, with the same version, address and checksum.
  - **Better here: installed once, and checked.** mcpm keeps `npx -y <package>` as the server's
    command, so each start may fetch something new.
  - **Better here: the server's own file says how it starts.** What npmjs.org says of a package,
    its publisher sends apart from the package's files. Since September 2023 [npm refuses to
    publish
    one](https://github.blog/changelog/2023-09-27-block-npm-package-publishes-when-names-and-versions-dont-match-between-manifest-and-tarball-package-json/)
    whose name or version differs, and nothing else is compared. `npx` starts what npmjs.org says,
    and with npm 11.15 and older a dependency's own list can say something else again. So Eileen
    takes the script from the server's own `package.json`, which the checksum covers, once it is
    there. It chooses among several as `npx` does, and reads names and paths as npm does, which
    cleans them up only in its own list. By that rule both say the same for all 393 real packages
    with a command that were tried here, and for 194 of 196 servers sampled from the registry of
    MCP servers. The other two have no command.
  - **Better here: a reason that the user can act on, and that no publisher can choose.** npm
    begins an error with its code, on a line of its own, and names on the next one the call to the
    OS that failed, or the file. Eileen reads these two lines and says one fixed sentence for them:
    no network, a certificate that npm does not trust, a full disk, a package that is gone, one
    that comes from elsewhere, and so on. A line further down can be a publisher's from its first
    word: npm 7 to 12 print a dependency's version with the line breaks that are in it, and put
    `npm error` before each piece. With the names of files tar does the same to its warnings. So
    nothing else that npm says is taken for a reason. A warning that a file was left out ends the
    install as incomplete, and the sentence for that names the disk only as a guess.
  - **A firewall is told from a file.** Both give the code `EACCES`. The second line tells them
    apart: Node.js 20 and later try every address of npmjs.org and then name no call at all, while
    an error about a file names the call or the file.
  - **What npm writes is read as it comes.** Only what decides is kept, so no amount of it pushes
    the code out, and all of it goes to the log. npm 10.5 and older write `npm ERR!` where later
    ones write `npm error`.
  - **No step can be told twice or out of turn.** Each step carries what comes after it and is used
    up by the answer, so a mistake of that kind in the runner does not compile.
  - **A new folder for each install,** never the one of a setting. A server that runs from it keeps
    its files while a new version is installed, and a broken install takes nothing with it. The
    setting is written last, so a folder that no setting names is left over from an install that
    was broken off, and Eileen removes it when it starts, unless it could not read the settings
    then. That needs no mark in the folder.
  - **Tried** on 2026-12-25 against a made-up registry, with a small program in the runner's place
    and npm 7.24.2, 8.19.4, 9.9.4, 10.9.9, 11.21.3 and 12.2.3: 59 servers and troubles with each,
    354 installs in all. Nine kinds of servers were installed, each with its script in its place.
    Every other install ended early with the reason that fits. Three servers tried to put a reason
    into npm's mouth, by a dependency's version or by the name of a file. Two of them ended as they
    would have without it, and the third as incomplete. Where npm gives no code, Eileen can only
    say that the reason is in the log: npm 7 gives none for a package from git or from another
    address, and none of the six does for an address with a line break in it.
  - **Limits.** An entry of the registry can be withdrawn between its lookup and the user's yes;
    asking for it once more right before the install would show that. mise holds back every version
    that is less than a day old, in case it was published by someone who broke in, and npm can be
    told to. Here the server's own version is the one that the user approved, and what it needs is
    the newest that fits. When npmjs.org does not answer at all, npm waits for minutes, and the
    user hears only that npm took too long: a shorter wait of npm's own would also end the
    downloads of someone whose connection is slow. A server whose `package.json` gives its commands
    as a list, or only names a folder of them, is refused, though `npx` could start it. None of the
    packages above does that.
- Asking a server for its tools (`wp6/tool-names`), after reading how seven programs do it, letting
  the claude CLI ask 92 made-up servers, and asking 13 real ones:
  - **Read.** The MCP SDKs: [TypeScript, client
    2.6.0](https://www.npmjs.com/package/@modelcontextprotocol/client/v/2.6.0) (Apache-2.0) and
    [1.32.3](https://www.npmjs.com/package/@modelcontextprotocol/sdk/v/1.32.3) (MIT), [Python
    2.4.1](https://pypi.org/project/mcp/2.4.1/) (MIT) and [rmcp
    3.17.0](https://crates.io/crates/rmcp/3.17.0) (Apache-2.0). VS Code's client, as [packed for
    Monaco](https://www.npmjs.com/package/@codingame/monaco-vscode-mcp-service-override/v/41.0.0)
    (MIT). [Snyk Agent Scan 0.7.5](https://pypi.org/project/snyk-agent-scan/0.7.5/) (Apache-2.0),
    which starts each server on a computer to see what its tools say. [mcpm
    2.15.0](https://pypi.org/project/mcpm/2.15.0/) (MIT). And WP3's recording of the claude CLI
    with a server (`docs/research/fixtures/wp3-approval/`). Ideas only; no code was copied.
  - **Taken.** From the TypeScript client, which the claude CLI is built on by the ids in that
    recording, how a talk begins in each of the two protocols. From VS Code, that only a server
    that says it has tools is asked for them. From all of them, that a line that is no message is
    passed over: servers log to stdout.
  - **Better here: asked as a session asks.** A server can answer each client in its own way, and
    the list is only of use if it is the one that a session gets. MCP's reference server
    "everything" lists 20 tools in the older protocols, 23 in the newest, and 16 to a client that
    says it can neither name folders nor ask the user. The reference server for files, when it was
    told of no folder, ends if the client cannot name one. So Eileen writes what the claude CLI
    writes, with the same abilities and the same ids: the first is 0, and a server that takes 0 for
    none answers most clients, but never that one. A test holds all of it against the recording.
    Snyk's scan asks in the older protocol, says that it can do nothing, and reads the first page.
  - **Better here: in both ways.** A session begins in the newest protocol, and goes on in the
    older ones when that is refused, or when there was no answer for about 2.5 s. So on a busy
    computer the same server can give it the other list, which none of the seven says. Here a
    server is started twice and asked in both ways, and what it names in either counts: 25 tools
    for "everything". The older way comes first, with more time, since the first start on a
    computer is the slowest.
  - **Better here: heard as a session hears.** What the claude CLI makes of a server that breaks a
    rule is written down nowhere, and it is not what its SDK does. So a session of the real CLI
    (2.1.358) was started with 92 made-up servers, most with one mistake each, and a stand-in for
    the model, in a box without a network. A tool without a schema for its input is left out and
    the others stay, where the SDK and rmcp refuse the list. A list that fails on a later page has
    no tools at all. It ends after 20 pages, or at a cursor that was sent before. `install::tools`
    does the same, and for 74 of the 92 it names the tools that the session had. The other 18 are
    under "Limits". So the talk is not `eileen-mcp`'s: rmcp, which that crate wraps, also reads a
    line of any length.
  - **Better here: only what counts is read.** A server written in JavaScript that cuts a long
    description short can leave one half of an emoji. JSON can say that and a text in Rust cannot,
    so serde_json refuses the line, and with it a server that works in every session. It does the
    same with a number that is too large and with 128 levels of nesting. A line of 8 MiB can also
    take a hundred times that in memory. `install::tools::message` knows which fields count, by
    where they stand, and passes over all others without keeping them or looking at what they say.
  - **Better here: names, and nothing else.** MCP allows 1 to 128 ASCII letters, digits,
    underscores, hyphens and dots. The SDKs only warn of another name, and VS Code and the claude
    CLI change the letters. Here the names are data that a skill may use without the user's yes
    (section 2.10), and a stranger wrote them. One that MCP does not allow is left out, and the
    file does not read with one in it. What is left can still say something (`delete_everything`),
    so the linter may only take it whole, and only where a tool is named. A session shows the dots
    as underscores, so a name out of a session is compared in that spelling.
  - **Better here: a server that does not work is not installed.** mcpm reports a server as
    installed once its command is written down. Here one that ends, says nothing or has no tools
    gets no setting, and the user hears what it may need: its app, a setting that Eileen cannot
    give it yet, or an install script. What it wrote is in the log. The server is started with the
    variables of a worker's session, not with the few that npm gets, because a session gives its
    servers all that it has: behind a proxy one may need that variable to ask for its tools. And a
    `$` in what starts a server is refused, in its folder or in the path of its script, since
    `eileen-harness` starts no session with one.
  - **Kept by the server's registry id,** which ends in its version, since another server for the
    same app can have the same version. The names go into the file before the setting names the
    server, so the file never lacks one that is in use. When Eileen starts, `tidy` drops the names
    of servers that no setting names, as the folders of such installs go. It also says whose names
    are not there, since a cache can be deleted at any time, and `install::run::ask` asks those
    servers again.
  - **Fuzzed** by `tool_list`. Its entry plays both talks with the lines it is given, and checks
    the names, the ids and what is written back against a reading of its own.
  - **Tried** on 2026-12-25 with servers by the MCP project, Microsoft, Google, Notion, MongoDB,
    Upstash, Sentry, Stripe and Supabase, installed with npm 10.9.9, 11.21.3 and 12.2.3 and started
    in a box without a network. Nine of the 13 named their tools within a second of each start, 1
    to 38 of them. Notion's, Playwright's and Chrome DevTools' know only the older protocols.
    Sentry's, Stripe's and Supabase's ended at once because they need a key, and Azure's because it
    needs to be told what to do (`server start`).
  - **Limits.** Those four cannot be installed until an entry's required arguments and variables
    reach the plan, for which `RegistryPackage` has no fields. A server can ask the network which
    tools it has, or tell a session later that they changed: a name that is not in the file is then
    refused in a skill, and its calls still need the user's yes. It can also go by the name of who
    asks, which is `eileen` here and `claude-code` in a session. A server that keeps its data in
    its own folder, as the reference server for memory does, loses it with the next version.

    The 18 made-up servers that came out otherwise: three had names that MCP does not allow, which
    a session shows with underscores. Six had a wrong value in something that can be left out, such
    as `null` for the server's instructions or a number for a tool's title: a session refuses the
    server for it, or the tool, and Eileen takes it. One had a number that is too large, for which
    a session refuses the list. One had tools in the older protocols only, but answered in the
    newest. One failed when it was first asked, and a session asks up to four times. One had no
    tools at first and told of one later. Two had half of an emoji in a name or a cursor, which
    Eileen cannot say. And Eileen reads no more than 1,000 names and 8 MiB, which three of them
    went over.
- Installing from PyPI step by step (`wp6/pypi-install`), after reading how five programs install
  tools and servers written in Python, looking at every PyPI package that the registry of MCP
  servers names, and trying eight versions of uv:
  - **Read.** [uv 0.14.0](https://pypi.org/project/uv/0.14.0/) (MIT or Apache-2.0), whose `uvx`
    half of the entries ask for, [pipx 1.22.0](https://pypi.org/project/pipx/1.22.0/) (MIT), [shiv
    1.0.8](https://pypi.org/project/shiv/1.0.8/) (BSD-2-Clause), [mcpm
    2.15.0](https://pypi.org/project/mcpm/2.15.0/) (MIT) and [ToolHive
    0.82.0](https://pkg.go.dev/github.com/stacklok/toolhive@v0.82.0) (Apache-2.0). Ideas only; no
    code was copied.
  - **Taken.** From uv and pipx, that each server gets an environment of its own, a folder with its
    packages and the programs that they come with. A plain folder of packages, as shiv makes one
    and `uv pip install --target` too, does not do: Python reads no `.pth` file in there, and on
    Windows the MCP SDK for Python needs one.
  - **Better here: the list comes first.** `uv pip compile` writes down every package that the
    server needs, with its version and the checksums of its files. Eileen reads that list before
    any of them is installed. It has to have the approved version, and nothing but names, versions
    and checksums: such a file can also name another index, an address or a folder. Then `uv pip
    install --require-hashes` installs from it and nothing else, and refuses a list that lacks a
    package. The setting has the digest of the list. The five programs take the newest parts that
    fit at that moment, and show no list. mcpm even keeps `uvx <package>` as the server's command,
    so each start may fetch something new.
  - **Better here: nothing is built.** A package that comes only as source code runs its own code
    when it is built, so uv is told to take none. Of 300 entries drawn at random, uv works out 293
    without one. Six need a part that is there only as source code, and one needs a newer Python.
  - **Better here: another Python is tried.** `uvx` looks for another one only when a package says
    that it is not for the first. uv's own source calls the rest a gap: a package can also lack
    files for a Python that is still new, or for a 32-bit one. Eileen goes from the newest Python
    on the computer to the oldest until one does, and when none does, says what was wrong with the
    newest.
  - **Better here: more servers start.** `uvx` and ToolHive start only the program that is named
    just like the package. That does for 246 of the 300. Eileen also finds the program of 16 that
    write that name in another way (such as `time_mcp` for time-mcp), of 17 that have a single one
    with another name, and of 9 that have several, of which one ends in `-mcp` or `-mcp-server`.
    Four have several and none of them stands out, and eight have none.
  - **uv has no codes for what went wrong,** as npm does, and its exit code says little: a
    certificate that it does not trust ended it with 1 in version 0.10 and with 2 in 0.14, and 1 is
    also what it gives when a version does not exist. But each cause has a line of its own, which
    begins with words of uv's or of the parts that it is made of, the same ones from 0.6 to 0.14.
    The last cause that Eileen knows decides, and when there is none, the last error that has the
    OS's number for a file that could not be written. Should a publisher's text get to the start of
    such a line, the user hears another reason, or no older Python is tried.
  - **The user's own settings do not count.** A `uv.toml` can name another index and hold a token
    for it, so uv is told to read none, and gets only the variables that npm gets. It may not
    download a Python either. Files are copied out of uv's cache, not linked to it, since a file
    that both share changes for the server when it changes in the cache.
  - **Fuzzed** by `pypi_install`: each of uv's answers is read out of whatever stands there, and
    compared with a reading of its own.
  - **Tried** by playing the steps with real uv and PyPI. The MCP project's time server was
    installed with each of the eight versions, and with 0.14 fourteen more from their own makers:
    AWS, ClickHouse, Couchbase, ElevenLabs, Microsoft, MotherDuck, Neo4j, PagerDuty, Qdrant, Redis,
    Semgrep and the MCP project. All were started, in a box without a network. Eight of the 15
    named their tools within 3 s, 1 to 53 of them. Of the other seven, three need a key or an
    address, two an argument, one a model that it downloads first, and one does not work with the
    newest version of a part. 80 of the sample, chosen for their odd cases, were installed and not
    started. 66 were installed, one of them with Python 3.12, since a part of it has no file for
    3.13. Eleven have no program that stands out, two need a part that has to be built, and one
    needs Python 3.14.
  - Each of the eight versions was also made to fail: with a version and a package that do not
    exist, one that comes only as source code, no network, silence, a certificate that nobody
    trusts, answers of 403, 404, 429 and 503, a wrong checksum and a full disk. Eileen gives the
    same reason for each in all of them, though a 403 or 404 looks like a package that does not
    exist.
  - **Limits.** A computer without uv or without Python gets a sentence and no server. The server
    keeps the Python that it was installed with, and does not start once that is gone. uv goes only
    by the lowest Python that a package allows, not by the highest. `RegistryPackage` has no fields
    yet for what an entry says of starting its server. About one in five entries on PyPI has
    arguments that are always there, nearly as many have a variable that must be set, and one in 27
    names an extra of its package, such as `x[mcp]`, without which a part is missing. On 2026-12-25
    the registry had 24,074 packages on npm, of which 32 percent had one of the first two, and
    7,179 on PyPI, of which 37 percent did. To say which files a package has, uv starts the
    environment's Python if its notes on that one are gone or out of date. A package can bring that
    about, with a program named `python` up to version 0.10 and with a `pyvenv.cfg` of its own in
    0.14, so code of the packages can run there already, as it does at each start of the server,
    which comes next.
- Reaching Resolve (`wp6/resolve-gate`), after reading how six projects connect to it:
  - **Read.** [davinci-resolve-mcp 11.12.0](https://www.npmjs.com/package/davinci-resolve-mcp/v/11.12.0)
    (`resolve_acquire.py`, `resolve_runtime.py`, `project_switch.py`, and `api_truth.py`, its notes
    of what Resolve was measured to do), [davinci-resolve-ai-bridge-mcp
    1.15.1](https://www.npmjs.com/package/davinci-resolve-ai-bridge-mcp/v/1.15.1), the two plugins
    named under Surprises, [pydavinci 0.2.3](https://pypi.org/project/pydavinci/0.2.3/) (all MIT)
    and [pybmd 2026.7.0](https://pypi.org/project/pybmd/2026.7.0/) (LGPL-3.0-or-later). Ideas only;
    no code was copied.
  - **Silence has five causes.** A script that asks for Resolve gets nothing, and no reason, while
    Resolve starts, while External scripting is off, when Resolve's listener is stuck, which only a
    new start cures, and always in the free edition. While a window waits for the user, calls give
    nothing either. So a silent answer is never taken for one of them alone.
  - **Taken** from davinci-resolve-mcp: neither a failed connection nor a failed process check
    means that Resolve is closed, so neither starts a second one; the minute after a launch; and
    `System.Scripting.Mode` in Resolve's `config.dat`, where `1` is Local and a fresh file has no
    such line, to tell "switch it on" from "close it and open it again".
  - **Better here.** That server waits only for a Resolve it launched itself, and tells the user of
    one they have just opened to change a setting; pydavinci and pybmd do not wait at all. Here how
    long Resolve has been open tells the cases apart, which none of the six looks at. One opened
    within the last three minutes may still be starting, however slow the computer: each call
    waits for its minute, and nobody is told to close it. One open for longer gets one whole
    minute, in case a window in it waits for the user, and later calls ask it once each. The advice
    to close Resolve always names that window first. An answer counts only for the process that
    was asked, and outweighs whatever the settings file says; a process that has only taken over
    the id of the last one is told apart by its age.
  - **What counts as silence** is a `hello` that was sent after the call came, and that the Resolve
    running now gave nothing to. One that the bridge did not answer in time does not count: its
    first answer took up to [9 s on a busy computer](../research/2026-10-app-hooks.md), and a
    `hello` has 5 s.
  - **Each call has its own time.** Its minute and its 3 s count from its own first step. So
    neither a call lost five minutes ago nor one that was cancelled ends it early or has a sentence
    said before Resolve was asked. A `hello` that nobody reports is given up after 10 s. Calls that
    wait together share each `hello` and each spoken line. The poll for a running render, which
    nobody waits for, is a quiet call: the first `hello` ends it, nothing is said for it, and it
    takes neither the line nor the minute of a call that the user made.
  - **"Resolve is starting"** (section 2.3) is said only of a Resolve opened within the last three
    minutes. Of one open for longer, or one that has answered before, the user hears that a window
    in it may be waiting. Where one silent `hello` is about to end the call with a sentence of its
    own, which can take 4 s, that line comes only after 5 s, so that the two do not come a second
    apart.
  - **Which project.** Resolve keeps an empty project open behind its Project Manager, so Eileen
    asks when the open project has no timeline, and not only when none is open. A question holds
    at most three names and `ask_user`'s 140 characters. With more to choose from it says how many
    there are, and any of them can be the answer. A name longer than 40 characters loses its
    middle, as macOS' Finder cuts one, because versions differ at the end. A request asks for each
    once whatever comes of it: a project that did not open ends it with a sentence instead of the
    same question.
  - **For the bridge.** A call that got nothing back is not sent again by itself, because Resolve
    may have done what it asked. Loading a project drops unsaved work in the open one without a
    word, and Resolve cannot say whether there is any. So `load_project` has to save first and go
    on only when Resolve answers True, and leave a never-saved project alone unless it is empty,
    since no script can save that one. Nor can Resolve say which projects are recent: 21.1's
    `GetProjectLastModifiedTime` was seen to give nothing for saved ones.
  - **Fuzzed** by `resolve_settings`.
  - **Limits.** What `config.dat` holds was measured on macOS only, by davinci-resolve-mcp. On
    Windows and Linux the path is the documented one, and no file there reads as unknown. What a
    file without the line means was not measured there. So it ends a call early only when Resolve
    has been open for three minutes, and the sentence names a waiting window first and the setting
    second. `AppHost::running` cannot say yet how long that is: `AppProcess` gets it with the
    wiring of the gate (section 3.4). Without it the first call waits for its whole minute, and the
    next ones ask once each. The three minutes are a first choice. The free edition stays out:
    external scripting [needs
    Studio](https://digitalproduction.com/2026/09/08/resolve-21-1-adds-mcp-and-finally-gets-presets/),
    and the two servers read here reach the free one through a script that the user starts from
    Resolve's own menu.
- The Resolve bridge's line protocol (`wp6/resolve-bridge-protocol`), after reading how five programs
  talk to a script beside Resolve, and how the Language Server Protocol's types tie a result to its
  request:
  - **Read.** [davinci-resolve-mcp 11.12.0](https://www.npmjs.com/package/davinci-resolve-mcp/v/11.12.0)
    (`resolve_bridge.py`, `resolve_lua_bridge.lua`, `verified_write.py`, `project_switch.py` and
    `api_truth.py`), [davinci-resolve-ai-bridge-mcp
    1.15.1](https://www.npmjs.com/package/davinci-resolve-ai-bridge-mcp/v/1.15.1) (`rpc.lua`),
    [resolve-mcp 0.1.0](https://www.npmjs.com/package/resolve-mcp/v/0.1.0) (all MIT),
    [@prestyj/editor 0.8.69](https://www.npmjs.com/package/@prestyj/editor/v/0.8.69) (AGPL-3.0),
    [@motionharness/bridge-davinci
    0.4.1](https://www.npmjs.com/package/@motionharness/bridge-davinci/v/0.4.1) (GPL-3.0) and
    [lsp-types 0.97.0](https://docs.rs/crate/lsp-types/0.97.0/source/src/request.rs) (MIT). Ideas
    only; no code was copied.
  - **Taken.** From davinci-resolve-mcp: a request runs at most once, and not at all when its time
    was up before its turn, and a change counts once Resolve shows it. From @prestyj/editor, a first
    line that says the script is up. From lsp-types, a type for each request that names the type of
    its result.
  - **Better here: Eileen knows whether an ended request may have run.** resolve-mcp and
    @prestyj/editor write every request at once and count its time from then. One that ends behind
    a slow one still waits in the script's input and runs later, after its caller was told that it
    failed, and both throw that late answer away. Here one request is on its way at a time and the
    others wait in Eileen, which costs nothing, since the script does them one by one anyway. A
    request that ends while it waits was never sent, so nothing happened. One that ends on its way
    may still be carried out: it is not sent again, and its late answer is passed on for the
    journal, which has to undo it.
  - **The first line**, `{"ready":1}`, comes before the script asks for Resolve, and gives the
    version of the protocol. So the 5 s of a `hello` do not include a start, which took up to 9 s.
  - **A bridge is stuck** when it gives no first line in 20 s, or no answer for 30 s after a
    request's time was up. It is stopped then. What waits goes to the next one, and what was on its
    way is not sent again.
  - **The script passes on what Resolve says** and works nothing out, so that what can go wrong is
    here, where it is tested. Resolve's own no is the exception: when a change gets False or nil
    from Resolve, the script answers with the error `refused`, and never with a result. That error
    says that nothing has changed. So the script first takes back what it did before the no, such
    as a composition that was imported and then could not be renamed, and answers `other` when it
    cannot. A list may come as `{}`, which is how Lua writes an empty one.
  - **For the script**, from what davinci-resolve-mcp's users measured:
    - It flushes each line, writes a request's id back as a number, and NaN and infinity as null.
    - A change of timeline during a render can hang the render, and closing the project hangs all
      later ones, so `set_timeline` and `load_project` answer `rendering`.
    - `load_project` saves the open project first and answers `unsaved` when Resolve does not. The
      project behind the Project Manager was never saved, and `SaveProject` cannot save it, or does
      not even return. So one without a timeline, clip or bin is left as it is.
    - A list can lag behind a change. When one does not show, the script looks again after 0.1 s and
      0.4 s.
    - One empty answer of `GetCurrentProject` can be a failed read. So the script asks twice, and
      then for the database: without one it answers `no_answer`, and not `no_project`.
  - **Limits.** The times are first choices, but for the start and `hello`. Nothing here has met a
    real `fuscript` yet.
- What the requests about a timeline ask, and what their results have to show
  (`wp6/resolve-bridge-methods`), after reading how the most complete of the servers for Resolve
  does each of them:
  - **Read.** [davinci-resolve-mcp
    11.12.0](https://www.npmjs.com/package/davinci-resolve-mcp/v/11.12.0) (`verified_write.py`,
    `frame_math.py`, `page_lock.py`, how `server.py` applies a grade, `drx-generator.js`, and
    `api_truth.py`, its list of what Resolve was measured to do), [pydavinci
    0.2.3](https://pypi.org/project/pydavinci/0.2.3/) (`timelineitem.py`; both MIT) and [pybmd
    2026.7.0](https://pypi.org/project/pybmd/2026.7.0/) (`timeline.py`; LGPL-3.0). Ideas only; no
    code was copied.
  - **Taken.** A clip goes by its `GetUniqueId`. A timeline with drop-frame timecode may say so in
    its rate ("29.97 DF"), in a setting or in its start timecode, and the setting means nothing at
    a rate such as 24. The labels of a clip's nodes are read before and after a grade. What Resolve
    cannot show is not called confirmed.
  - **Better here: an edit names its clip.** "The clip under the playhead" is another clip once the
    user has moved on. By the time an edit is undone an hour later it surely is, and loading
    "Version 1" would then change the wrong one. In davinci-resolve-mcp the id is a choice, and a
    request without one goes to a place in a track, which shifts when a transition is added.
    pydavinci has no id at all. Here every request about a clip has to give the id that
    `current_item` read.
  - **Better here: a grade names its version.** `ApplyGradeFromDRX` takes the place of the whole
    grade of whichever version is current. Once the user has gone back to their own, by hand or
    with an undo, the next grade would replace that, with no way back. So a grade goes only to a
    version that Eileen added for it, and the script refuses when another one is current.
  - **Better here: a grade has a name that shows.** Resolve says yes without saying where a grade
    went. One user of 21.1.1 found it in the graph of the clip's colour group, where no version
    takes it back. davinci-resolve-mcp compares how many nodes there are, their labels and their
    LUTs, which shows nothing when the new grade has the same nodes as the old one. Here the node
    carries the version's name as its label, and the clip has to show that label, which it did not
    have before.
  - **Better here: a name that was there before proves nothing.** davinci-resolve-mcp counts a
    clip's compositions after an import, and grades on when the version it was to add is there and
    current already. Going back would then undo nothing. Here the replies to `add_version`,
    `import_fusion_comp` and `apply_drx` say what was there before, and the new name must not be in
    it.
  - **Resolve's yes is all there is** for `load_fusion_comp`: no call shows which composition is in
    use. Its result is empty, and `false` in its place is no success. What a grade or a composition
    does to the picture shows in a still only, and whoever asked for the still looks whether its
    file is there.
  - **No `export_stills`.** One `export_still` after another does the same, "stop" ends it between
    two of them, and each has its own 10 s. The tool puts the playhead back afterwards.
  - **Which composition is in use** Resolve can say only when there is just one. So the recipe for
    a sharper face looks for the new name in `/names`, and not in `/current`. The undo of an import
    knows which one to go back to only when there was a single one before. Whether there is has to
    be known before the call, for its tier. So the job reads `fusion_comps` first, and without
    that, or with several, the user is asked.
  - **In the contract.** All eight ops about a clip take its id, `ApplyDrx` names the version too,
    and `ExportStill` can name the time. Between the question "This face, on the right?" and the
    edit the user may have moved the playhead, and the edit still goes to the clip that they said
    yes to. The page and the playhead of `timeline_info` may be missing: Resolve 21 has a page that
    Eileen does not know, and the Media and Fusion pages give no playhead. What `projects_recent`
    gives says which of the user's projects is open. When none is, loading one can lose nothing, so
    it needs no question.
  - **For the undo.** That of a grade first asks for `versions`. When another version than Eileen's
    is current by then, the user has moved on, and loading the one before would undo that instead.
    That of an import deletes Eileen's composition, and loads the one before it only when no other
    is left, since the user may have added one that they use now. The version of a grade that was
    undone stays on the clip, so a second try adds `eileen-<job>-2`.
  - **For the script**, from what davinci-resolve-mcp's users measured:
    - It looks for a clip in the current timeline first and then in the project's others, since the
      user may have opened another by the time an edit is undone. For an edit there it opens the
      clip's timeline and then goes back, or answers `rendering`. From 21.2.2 on,
      `GetItemsByUniqueIds` finds a clip in one call. Before, the script goes through the tracks.
    - `AddVersion` and `ApplyGradeFromDRX` do nothing on the Edit page and answer False, so it
      opens the Color page and then goes back.
    - A change of page while Resolve plays hung every later call. So it reads the playhead twice,
      0.2 s apart, and answers `playing` when it moves.
    - `ExportCurrentFrameAsStill` gives False on the Fairlight and Deliver pages. The playhead is
      read before and after a still.
    - `add_version` and `import_fusion_comp` answer `refused` when the clip has that name already,
      and `add_version` also when the current version is a remote one, since going back to it by
      name would load a local one.
    - `apply_drx` answers `refused` for a clip in a colour group, until it is measured where a
      grade goes then.
  - **Limits.** A grade takes the place of the clip's own, so a clip that has one would come out
    sharper and without its look. Resolve cannot say whether a node has a grade in it. So this
    route is for a clip that the user says has none, and a composition, which leaves the grade
    alone, comes first. Whether a clip's id survives closing the project is to be measured on the
    owner's PC.
- Following a render to its end (`wp6/resolve-renders`), after reading how six programs for Resolve
  do it:
  - **Read.** [davinci-resolve-mcp
    11.12.0](https://www.npmjs.com/package/davinci-resolve-mcp/v/11.12.0) (`render_start.py`,
    `render_progress.py`, `render_check.py` and `api-limitations.md`, its list of what was
    measured), [davinci-resolve-ai-bridge-mcp
    1.15.1](https://www.npmjs.com/package/davinci-resolve-ai-bridge-mcp/v/1.15.1)
    (`operations.py`), [resolve-mcp 0.1.0](https://www.npmjs.com/package/resolve-mcp/v/0.1.0)
    (`resolve_bridge.py`) and [pydavinci 0.2.3](https://pypi.org/project/pydavinci/0.2.3/)
    (`project.py`; all four MIT), [pybmd 2026.7.0](https://pypi.org/project/pybmd/2026.7.0/)
    (`settings.py`; LGPL-3.0) and [@prestyj/editor
    0.8.69](https://www.npmjs.com/package/@prestyj/editor/v/0.8.69) (`bridge-source.js`; AGPL-3.0).
    Ideas only; no code was copied.
  - **Taken.** `JobStatus` is in the language of Resolve's windows ("Concluso"), so a render's
    state goes by its numbers. A job has a time left while Resolve renders it, and a time taken
    once it is done. What Resolve renders is read before the numbers: the other way round, a render
    that ends in between looks like one that was stopped. A file name that is a path is refused.
  - **Better here: a render that nobody asked for is followed too.** All six wait to be asked about
    a job. Here each answer also says which job Resolve is at, so a render that the user started in
    Resolve's own window is found, and in a queue the next one is found with the end of the last or
    soon after.
  - **Better here: following one keeps nothing else waiting.** resolve-mcp and @prestyj/editor wait
    in a loop, inside the call that started the render, until Resolve renders nothing. Nobody else
    gets through to Resolve meanwhile, and a render that hangs keeps the call for good. Here each
    look is a short request of its own, and only one is on its way at a time.
  - **Better here: "done" is said only when Resolve shows it.** davinci-resolve-mcp calls a job
    done at 100 percent. But at 100 percent Resolve can still be closing the file, and a render
    that is stopped then may stay at 100. What tells the two apart is the time that a finished job
    took, so a render is done once Resolve has left it and shows that time. Only of a Resolve that
    has not shown any time yet are 100 percent enough. However long the file takes to close, the
    render goes on until then. With "Network Optimization" on, Resolve [puts the index at the
    file's start](https://forum.blackmagicdesign.com/viewtopic.php?p=990745), which can mean that
    it writes a long file a second time.
  - **Better here: a moment is not taken for an end.** davinci-resolve-mcp calls a job below 100
    percent `not_rendering` as soon as nothing renders, which is so for a moment between two jobs
    of a queue. Here it has to show at two looks in a row, 2 s apart, that a render was stopped or
    that its job has gone from the list.
  - **Better here: nothing stays "running" for good.** After a project was closed during a render,
    Resolve went on saying that it renders, as davinci-resolve-mcp's users measured on Studio
    19.1.3.7. Here every render that is followed ends when Resolve closes, and one that shows no
    sign of life for 10 minutes ends too: Resolve has to show that it is at it, or another percent.
    The clock can run on while the computer sleeps, so the time between two looks counts as a
    minute at most, and a night's sleep ends no render.
  - **Better here: no render replaces a file unasked.** Resolve does so without a word.
    davinci-resolve-mcp notes which file was there before, to tell the two apart afterwards. Here
    `render_start` answers `exists` and renders nothing, until it is sent again with `overwrite`.
  - **For the contract.** `RenderDone` can say that a render was done or that it was not, and the
    core calls the second failed. One that the user stopped did not fail, and what became of one
    whose job is gone nobody knows, so `AppEvent` needs an end for these. Until it has one, the
    watch says of each that it was not done. The core remembers a render's job once it has ended
    and does not open another for it. So it does not follow a job that the user has rendered again,
    nor one that shows a sign of life after it was given up.
  - **For the script**, from what davinci-resolve-mcp's users measured:
    - `render_start` answers `rendering` when a render runs. It loads the preset, sets the name and
      queues the job, and then reads the job's entry in the list, which is the only place that says
      the folder and the file. It takes the job off again and answers `exists` when the file is
      there, unless it may be replaced, and `refused` when the entry does not have the name or
      renders single clips.
    - It starts that job by its id, because `StartRendering` without one renders the whole queue.
      What that says is no proof, so it looks until Resolve is at the job or done with it.
      Otherwise it takes the job off again and answers `refused`.
    - Queueing a job opens the Deliver page, and nothing goes back on its own. Whether a change of
      page harms a render that runs was never measured, so it stays there until that is.
    - `render_status` first looks at the job that it is asked about. While that has a time left,
      Resolve is at it, and there is no need to go through the list. A job that is not in the list
      is `no_job`, since its status is only empty.
    - The watch looks every 2 s while the user works on another page. `IsRenderingInProgress` and
      `GetRenderJobList` were seen to leave the page alone, while `GetCurrentRenderMode` opens the
      Deliver page. `GetRenderJobStatus` still has to be measured before the watch is switched on.
      So do the times: whether every finished job shows the time that it took and no stopped one
      does, whether a stopped one loses the time that it had left, and whether a job that is
      rendered again loses its first round's time and error. If one keeps the time that it took,
      it is called done while its file is still being closed; if it keeps the time that it had
      left, the next render seems to have been stopped until its own time shows.
    - `SetRenderSettings` stays in the project, so the user's own Deliver settings change. Saving
      them as a preset first and loading that afterwards may bring them back; this too is to be
      measured.
  - **Limits.** Resolve can hang behind one of its windows while it still shows the time that a
    render has left, or while it closes the file. Both count as a sign of life, so the render stays
    at its percent until Resolve closes. davinci-resolve-mcp tells by the file, which grows about
    every second in a healthy render while the percentage may stand for 11 s. Nobody checks the
    finished file either, whose name the answers hold. Both need the file system, which the sidecar
    has. In a Resolve that never shows a time, a render ends as not done when its percentage stands
    for 10 minutes, and one that is stopped at 100 percent counts as done; no such version is
    known. A Quick Export may not be in the list of jobs, and is not followed then.

- What a time on a Resolve timeline means (section 2.7), settled before a tool takes one:
  - **Read.** [davinci-resolve-mcp
    11.12.0](https://www.npmjs.com/package/davinci-resolve-mcp/v/11.12.0) (`server.py`,
    `api_truth.py`, its change log; MIT), and why [tapes for television started at
    00:58:30:00](https://larryjordan.com/articles/why-did-timecode-use-to-start-at-1000000-and-should-it-today/).
    Ideas only.
  - **Taken.** A timecode that the timeline has is that place, and one before its first is a time
    from the start. Where a number of frames can be meant in two ways, davinci-resolve-mcp names
    both and refuses it.
  - **Better here: "15:30" is a time.** davinci-resolve-mcp takes no seconds for the playhead, so
    the model has to write the timecode. Seconds that it takes elsewhere it turns into frames as a
    clock would, and after fifteen and a half minutes at 23.976 that is 22 frames off. Here every
    time in seconds is the timecode's, since the user reads times off Resolve's window.
  - **Better here: a leader does not count.** Tapes had bars, a slate and a countdown before the
    programme, which began at 01:00:00:00. Film work still has one: a cut that davinci-resolve-mcp
    was tried with starts at 00:59:50:00, and a second reel at 01:59:52:00. It counts from the
    first frame, so its own example `00:00:21:03` ends at 01:00:11:03 on the first of them. Here it
    ends at 01:00:21:03, which is what the window shows. Ten minutes is a choice, longer than any
    leader that was read about.
  - **Better here: "1:15:30" on a long timeline.** On two hours that start at one hour it can be
    01:15:30:00 or 02:15:30:00. Someone who looks at Resolve means the first, and someone who
    watched the finished film the second. Going there changes nothing, so Eileen goes to the one in
    the window and names the other, and does not stop to ask. Only a time that is said as the
    window shows it is read this way (`as_shown`). "An hour in" counts from the start, and what one
    op gives and another takes has to lead back to the same frame.
  - **Limits.** On a timeline that starts at no whole hour the window shows another time than the
    one that was said: after a start at 14:23:17:00, "15:30" is 14:38:47:00. One that starts in the
    ten minutes before an hour, but not with a leader, counts from that hour too. Eileen names the
    timecode where a time ended. A replayed recipe does not name the second place, but it shows the
    face and asks before it changes anything.
- Where a time is on a timeline (`wp6/resolve-timecode`), by the rule above and after reading how
  eight programs count timecode:
  - **Read.** [davinci-resolve-mcp
    11.12.0](https://www.npmjs.com/package/davinci-resolve-mcp/v/11.12.0) (`frame_math.py`,
    `server.py`), [davinci-resolve-ai-bridge-mcp
    1.15.1](https://www.npmjs.com/package/davinci-resolve-ai-bridge-mcp/v/1.15.1)
    (`operations.py`), [resolve-mcp 0.1.0](https://www.npmjs.com/package/resolve-mcp/v/0.1.0)
    (`resolve_bridge.py`; all three MIT) and [@motionharness/bridge-davinci
    0.4.1](https://www.npmjs.com/package/@motionharness/bridge-davinci/v/0.4.1) (GPL-3.0). Of the
    libraries for timecode, [OpenTimelineIO
    0.18.1](https://pypi.org/project/OpenTimelineIO/0.18.1/) (`rationalTime.cpp`; Apache-2.0),
    [timecode 1.5.1](https://pypi.org/project/timecode/1.5.1/), [vtc
    0.1.14](https://crates.io/crates/vtc/0.1.14) and [video-timecode
    0.6.1](https://crates.io/crates/video-timecode/0.6.1) (all three MIT). Ideas only; no code was
    copied.
  - **Taken.** Frames count from the timeline's own first one, whatever it is. Drop-frame timecode
    shows in the rate, in a `;` or in a setting.
  - **Better here: every frame has its number.** resolve-mcp cuts 23.976 down to 23 frames in a
    second and 29.97 to 29, so its timecodes are wrong there from the first second on.
    @motionharness/bridge-davinci knows drop-frame timecode at 29.97 only. The library timecode
    gives 27,900 frames for 930 s of it, where 27,872 is right. vtc multiplies before it divides,
    and gives half of an hour's frames a number that is one too high, the first of them after 30 s.
    video-timecode does not count the first minute after each tenth, which moves a tenth of an
    hour's frames by two. OpenTimelineIO is right, but ends at 60 frames a second. Here a test
    counts through a whole day at 29.97 as a counter with four wheels does, and through more than
    an hour at 59.94 and 119.88.
  - **Better here: a number that is left out is no error.** At 29.97, 01:01:00;00 and ;01 name no
    frame. davinci-resolve-mcp and davinci-resolve-ai-bridge-mcp refuse them, and OpenTimelineIO
    ends two frames before the minute's first. But a user who says "go to one minute" means that
    minute, so here it is its first frame.
  - **Better here: the first frame can say which kind it is.** The others go by the rate, the `;`
    or the setting, and which of them holds depends on the version of Resolve. The setting can also
    be the project's, which this timeline does not follow. A `;` settles it here. After that comes
    the first frame. At 29.97 a count of 107,892 for 01:00:00:00 fits drop-frame timecode only, and
    a start such as 00:01:00:00 is one that it leaves out. When neither is so, the `DF` of the rate
    says yes, and so does the setting, but that one only at 29.97, 59.94 and 119.88. A count of
    108,000 says nothing: nobody has measured how Resolve counts the first frame of a timeline with
    drop-frame timecode.
  - **For the script**, from what davinci-resolve-mcp's users measured: after a change of page
    `SetCurrentTimecode` said yes without moving the playhead. So the script reads the playhead
    back up to 8 times, 0.1 s apart, and compares the digits only, since Resolve writes a `;` where
    a `:` was asked for. If the playhead has not moved by then, it is set once more. `end_frame` in
    `timeline_info` is Resolve's `GetEndFrame`, which is one past the last frame.
  - **Limits.** To be measured are how Resolve counts the first frame of a timeline with drop-frame
    timecode, how its timecode goes on after midnight, and how it writes the frame at rates above
    100. Until then it is taken to start again at 00:00:00:00, and a timecode has as many digits as
    the timeline's first one, and the same mark before the frame. A timeline longer than a day is
    known for its first day only, since later timecodes would name two frames.
- What counts as a sharper face (section 2.7), settled before the op that measures it, after
  reading how eight programs look for blur and one for grain:
  - **Read.** [sharp-frames 0.4.0](https://pypi.org/project/sharp-frames/0.4.0/)
    (`focus_scoring.py`), [Katna 0.9.2](https://pypi.org/project/katna/0.9.2/)
    (`image_selector.py`), [stellarsort_core
    0.1.0](https://crates.io/crates/stellarsort_core/0.1.0) (`image_analysis.rs`; all three MIT),
    [facecore 0.3.5](https://crates.io/crates/facecore/0.3.5) (`engine.rs`; MIT or Apache-2.0),
    [oximedia-quality 0.2.1](https://crates.io/crates/oximedia-quality/0.2.1)
    (`sharpness_score.rs`, `blur_detector.rs`) and [oximedia-analysis
    0.2.1](https://crates.io/crates/oximedia-analysis/0.2.1) (`facial_analysis.rs`; both
    Apache-2.0). These six take the variance of the Laplacian. [scikit-image
    0.26.0](https://pypi.org/project/scikit-image/0.26.0/) (`_blur_effect.py`; BSD-3-Clause) and
    [FFmpeg 8.0](https://ffmpeg.org/doxygen/8.0/vf__blurdetect_8c_source.html) (`vf_blurdetect.c`;
    LGPL) go other ways. For the grain, [av1-grain 0.5.0](https://crates.io/crates/av1-grain/0.5.0)
    (`estimate.rs`; BSD-2-Clause). Ideas only; no code was copied.
  - **Taken.** The variance of the Laplacian. facecore and oximedia-analysis measure the face and
    not the whole picture. sharp-frames and facecore first bring every picture to one size, and
    sharp-frames and stellarsort_core smooth it, against grain. scikit-image compares a picture
    with a blurrier copy of itself, so its contrast drops out. That is the idea behind comparing a
    face's fine detail with its coarse detail. av1-grain tells how much grain a frame has by the
    second differences along its rows of those down its columns, after
    [Immerkær](https://doi.org/10.1006/cviu.1996.0060).
  - **Better here: contrast and light do not count.** The six tell a blurry picture from a sharp
    one. Eileen asks whether an edit made a face sharper, and a grade changes contrast and light
    too. In none of the six does the contrast drop out of that variance: with a tenth more of it,
    the variance is a fifth higher. Here it is divided by the same variance for cells of a tenth of
    the face. The variance of the brightness was tried first. Contrast drops out with it too, but
    not light: when the light that came from one side was taken away, 90 of 100 pictures counted as
    sharper, and when it was added to a sharpened one, 78 of 100 did not.
  - **Better here: most grain does not count.** On a soft face most of the finest detail is grain,
    and a filter that is too fine for the blur sharpens nothing else. Here the face is averaged
    down to cells, and what grain still adds, as far as it differs from cell to cell, is worked out
    from the face itself and taken off. Left in, it made 67 of 100 pictures count as sharper that
    only got more of it, and without it 13 do. av1-grain leaves out the edges when it looks for
    grain, by a fixed threshold. With one, the number would go by contrast again, so here the edges
    stay in. To take the plainest parts of the face for its grain was tried too, and was no better.
  - **Better here: one mark for every size.** The shorter side of a face has 4 times the square
    root of its pixels in small cells. With 32 for every face, 99 of 100 sharpened faces below 64
    pixels count as sharper, but only 83 of 100 that are 200 pixels wide or more. With 64, 10 of
    100 other changes count on faces between those sizes and not 5, and 11 of 100 small faces have
    no number. With the square root, 97 of 100 sharpened faces count at either size. A sum over
    several sizes of cells was tried as well. It was hardly better, and lost some of the sharpened
    big faces.
  - **Better here: only the middle of the face.** Behind a soft face the background is often sharp,
    so the corners of its box must not count. And an edit inside a mask can make an edge where the
    mask ends. With the whole oval in the box, 29 of 100 other changes inside a mask with a hard
    edge counted as sharper, and with the middle of it 2 of 100 do.
  - **Better here: no detail is no number.** facecore, sharp-frames and oximedia-quality give a
    black frame a 0. As a baseline that would let every later number pass, so here it is an error.
    So is an even gradient, or a face so faint that the rounding to whole tones decides. By that
    rounding alone 67 of 100 even gradients had a number, and 41 of 100 one above 1, while 95 of
    100 blurry faces are below 0.5. So the fine and the coarse detail each have to be above 1, the
    square of one tone. After the edit such an error means that the edit has taken the detail away,
    and it is taken back. A face of fewer than 32 pixels is an error too: on those of 20 to 27 only
    67 of 100 sharpened ones counted as sharper. A small cell is half as wide as a coarse one
    there, so sharpening raises the detail of both.
  - **Tried** on 1,566 pictures from 36 to 900 pixels wide, 933 of them drawn faces and the others
    parts of ten photographs without people that come with scikit-image. Each was blurred, as by a
    lens out of focus, a moving camera or a filter, by a pixel or more and up to 3 percent of its
    width. Most got grain, some of it softer or compressed as in footage. Then each was sharpened
    in 19 ways and changed in 41 others, or in 42 where the grain is finer than the blur. 29 faces
    were so soft that they had no number to begin with. Of 100 others, so many rise by 15 percent:

    | | Edits | The usual measure | Here |
    |---|---|---|---|
    | Sharpened by the blur's own radius or more | 7,685 | 93 | 98 |
    | Sharpened by half of it | 1,537 | 100 | 81 |
    | Sharpened, with other light or contrast | 6,148 | 100 | 98 |
    | Sharpened inside an oval mask | 13,833 | 100 | 98 |
    | Other contrast, brightness or curve | 10,759 | 47 | 1 |
    | The same inside an oval mask | 21,518 | 43 | 1 |
    | So much more exposure that it clips | 3,074 | 97 | 10 |
    | Light from one side, a vignette, softer light | 7,685 | 4 | 2 |
    | Only the grain sharpened | 643 | 99 | 3 |
    | More grain that differs from pixel to pixel | 3,074 | 100 | 13 |
    | More grain that is softer, compressed or coarse | 4,611 | 61 | 36 |
    | Smoothed | 7,685 | 1 | 2 |
    | Compressed again, moved half a pixel, or 3 percent bigger | 4,611 | 11 | 9 |

    The mark of 15 percent stays, since it fits: 95 of 100 that were sharpened rise by 22 percent
    or more. A second trial, on 1,522 such pictures, had the other programs' measures as well. At
    the mark that 95 of 100 sharpened pictures reach, 3 of 100 others do too with the number here.
    With the usual measure they are 18, with facecore's 19, stellarsort_core's 31, sharp-frames'
    40, and scikit-image's 33 to 37, by how its value is made into a gain. oximedia-quality has a
    second measure, which divides by the contrast around each pixel, and there they are 16. With
    FFmpeg's filter they are 73. That one was run itself, in version 6.1, and the others were
    written again from their code.
  - **What follows for the edit.** Its mask has to be at least as large as the face's box. When it
    gave 20 percent more light inside a smaller one with a hard edge, of 60 or 75 percent of the
    box, the number rose by 15 percent in 42 to 75 of 100 pictures, depending on the size and the
    blur of the face, and with one as large as the box in at most 1. And the sharpening needs a
    size that goes with the face. A filter of 3 by 3 pixels passes the check on 5 to 7 of 100 faces
    of 200 pixels or more, since it sharpens hardly more than their grain. Fusion's [Sharpen
    node](https://jayaretv.com/fusion/sharpen-node/) has an amount but no size, so the edit takes
    its [unsharp mask](https://jayaretv.com/fusion/unsharp-mask-node/), which has both. With a blur
    of 3 percent of the box's width, one passes on 95 to 100 of 100 pictures when it adds all that
    the blur would take away, and on 89 to 100 with half of that. With 30 percent it does on only
    67 of 100 faces below 64 pixels (2,678 pictures), so half is what `subtle` means. What size and
    gain stand for in Fusion is still to be measured on the owner's PC.
  - **Limits.** Grain that is soft itself looks like detail, and so do the edges of what clips.
    When an edit takes such grain away as well, that can hide its sharpening, which then counts on
    about 90 of 100 pictures, and after a strong blur on about 40. A blur of less than a third of a
    small cell, which is 1.7 pixels on a face of 400, can be too slight for the number to rise by
    15 percent when it is taken away. A close-up can be too soft for a number: of 121 faces of 480
    pixels or more with a blur of 1.5 to 3 percent of the width, 23 had none, and of 317 of 220 to
    430 pixels with a blur of 3 to 8 percent, 63. After such a strong blur the number also tells
    less, as 1,436 more pictures showed. A filter that made the face without its grain at most 3
    percent steeper counted on 56 of 100 faces below 200 pixels, and smoothing on 17 of 100 bigger
    ones. Everything with detail counts, also an error message across the frame. None of the
    pictures was a real face, so benchmark B1 is the first check on one, and there the owner has to
    agree as well. An op that takes both stills could compare them pixel by pixel and see more, but
    the contract has none.

## Outcome

Open.
