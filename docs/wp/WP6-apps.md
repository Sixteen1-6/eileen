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
  11 more for Word documents. Starting curl through the supervisor and the 10-minute fuzz run are
  still open.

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
  - **Fuzzed** by `media_link` (a link, the title expected and the title shown), which section
    4.7's table does not list yet.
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

## Outcome

Open.
