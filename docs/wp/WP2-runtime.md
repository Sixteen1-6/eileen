# WP2: Runtime, binaries, shell and the first slice

The living plan for work package 2 of [BUILD.md](../BUILD.md) section 6.4: the runtime around the
core, the binaries, the Windows shell and slice S1. The agent doing the work keeps it current.

## Goal

The runtime and the binaries around the core: the driver loop, the SQLite store, the bus, the
memory sampler, the loopback HTTP server, path, git and URL classification into `PathFact`s,
`GitFact`s and `UrlFact`s, the dispatcher pipe and `eileen-shim`, the sidecar MCP clients, the
flight recorder, `eileen-crash` and `eileen-guard`, the Windows shell (tray, hotkeys, Raw Input,
`SystemMemory`, `MachineIdentity`, `SecretStore`), `eileen-cli` as the composition root, the
install id and the machine hash, the `session` and `dev` toolsets, `eileen-scenarios`,
`TESTING.md` and `docs/DEBUGGING.md`. The machine profile's runtime part waits for WP0's
`wp0/machine-contracts`.

It also brings up slice S1, the gate for wave W3. `wp2/s1-live` adds
`eileen_runtime::bootstrap::SliceResolver`, a minimal pure resolver that WP7 phase A replaces,
and runs the slice live on the owner's PC once `wp3/worker-brain`, `wp4/s1-audio` and
`wp4/s1-speech` have merged: one fast-path command, one barge-in, one brain answer and one Claude
job, with the mute hotkey and tray mute, and latencies recorded. The same flow runs in CI with a
WAV source, the transcript stub and the stub harness.

## Branch, dependencies and files

- Branch: `wp2/<topic>`; the slice is `wp2/s1-live`.
- Depends on: WP0 phase A and WP1's first pull request, the minimal core. `wp2/s1-live` also waits
  for `wp3/worker-brain`, `wp4/s1-audio` and `wp4/s1-speech`, not for all of WP3 and WP4.
- Wave: W1 from WP1's minimal core, the rest in W2.
- Desktop: no for the automated tests, whose few tray and hotkey tests take the desktop lock.
  Slice S1 runs on the owner's PC and holds `desktop.lock` for the run
  (`cargo xtask desktop-lock --hold`).
- Owns: `crates/eileen-runtime`, `crates/eileen-mcp`, `crates/eileen-cli`, `crates/eileen-shim`,
  `crates/eileen-crash`, `crates/eileen-guard`, `crates/eileen-shell-win`,
  `crates/eileen-scenarios`, the `ipc` module of `crates/eileen-supervisor` with decision D86's
  changes to its `spawn`, `ChildSpec` and `Child` (WP0 reviews them), and the `PathProbe` trait
  with its fake in `crates/eileen-platform` (decision D86), `TESTING.md`, `docs/DEBUGGING.md`,
  `scenarios/runtime/`, the fuzz targets `mcp_client_message`, `mcp_tool_arguments`,
  `dispatch_line`, `worker_hook_payload`, `http_request` and `scenario_file` with their corpora
  and regressions, and this file.

## Done when

The acceptance list of BUILD.md section 6.4, items 1 to 16, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. Slice S1 passes live on the owner's PC, with latencies and the `desktop.lock` hold recorded,
   and its stub variant passes in CI.
2. A killed stand-in sidecar gives the caller a typed error, an incident with its hang dump and a
   restart within the backoff bound, while the core keeps capturing.
3. The `PreToolUse` endpoint never answers `allow`; a held `approve` call allows only after a
   `UserInput` approval; the `PermissionRequest` tripwire answers `deny`.
4. Caller verification: token files inside a worker's Job Object open only that session's hooks,
   the session role works only from outside every Eileen job, and a pipe instance a worker adds
   receives no token from any shim.
5. The idle footprint of the thin release `eileen.exe`, measured with `cargo xtask measure-idle`,
   is under 60 MB working set and within section 4.5's CPU table.
6. `eileen trace last` stitches one turn across processes by its `turn_` ID, and
   `eileen incident show last` summarises a captured incident.
7. The redaction canary covers every sink this package writes, greyed partial transcripts never
   leave the core, and `Record::PurgeJobs` leaves no trace of the purged jobs.
8. `eileen scenario save`, `share` and `submit --dry-run` give a body that passes `pr-meta` and a
   redacted folder that passes `scenarios check` and still replays, both with the machine hash.
9. The shuttle tests pass, and the six fuzz targets run clean for 10 minutes each, with their
   corpora replaying on Windows.
10. Path classification: table tests over real files and links in a temporary folder give the
    classes, flags, `GitFact`s and `UrlFact`s of section 2.12.
11. `eileen scenario bless` and `stale` behave as specified, and `eileen scenario check` agrees
    with check 18 on expiry.
12. The machine-wide memory files: only a runtime reading real memory writes them, with no
    duplicate windows, and the `auto` paging limit passes its table test.
13. Machine identity: the install id and `fleet\machine.toml` lifecycle, and no raw MachineGuid or
    install id in any other file Eileen writes.
14. The machine profile's runtime: the facts, hourly and plan files, change events within 1 s,
    `eileen doctor machine`, the machine link carrying a benchmark to a test audio side and back,
    and the probe's readings on the owner's PC.
15. The speech transport, with stand-in speech processes: only the spawned process with the
    right token is handed over and reported `Ready` once, a squatter on the name makes the
    transport fail closed, nothing restarts until the core says so, and the pipe's DACL grants
    only the current user.
16. The input queue stamps each input's `seq`, `at` and `mono` (section 3.3.15): two components
    sending at once get strictly increasing `seq`, recorded and replayed in that order, and a
    non-zero `seq` from a component trips a `never!`.

Every pull request also meets the rules section 6.1 sets for every package.

## Progress

- `amend/wp2-ipc-home` (#171, amendment, decision D86): settles where the Win32 calls of the pipes,
  caller checks and path classification live, since `eileen-runtime` forbids unsafe code, stays
  neutral and may not depend on a `-win` crate. `eileen-supervisor` gains an `ipc` module that
  WP2 builds, with types on every OS (`PipeServer` and `PipeConn` with both ends' process ids,
  `Peer`, which opens the other end once and refuses a process created after the connection,
  `PeerFacts`, a `Jobs` registry the runtime owns, the owner of a loopback connection, user-only
  token files); the runtime decides each role with a pure function over `PeerFacts`. Every
  client of a core pipe, the shim in every role included, checks that the server is the core
  before it sends anything. `spawn` makes each child's Job Object itself, so `ChildSpec` gains
  `jobs`, `job_key`, `breakaway_ok` and `job_memory_limit_mb` and `Child` gains
  `memory_limit_hit`, a cross-package change WP0 reviews; WP3's driver sets each session's key,
  its memory limit and the core's process id (section 6.5). `eileen-platform` gains `PathProbe`
  with a fake, implemented in `eileen-shell-win`, which opens only drive and volume paths and
  asks `share` about a UNC path before opening anything. `CoreConfig.local_time` comes from
  `eileen-shell-win`'s zone reader through the composition root; `getrandom` 0.4.3 mints the
  tokens; the `windows` union gains `Win32_System_Time`, `Win32_NetworkManagement_NetManagement`,
  `Win32_System_SystemServices` and `Win32_System_Ioctl`. BUILD.md sections 2.1, 2.12, 3.1,
  3.3.3, 3.3.7, 3.3.9, 3.4, 4.1, 6.2, 6.4, 6.5 and 7 and the root `Cargo.toml` say so;
  `Cargo.lock` does not change.
- `amend/wp2-session-wiring` (amendment, docs only): reconciles BUILD.md with what WP3's #142
  and WP1's #130 merged and suggested. Each session's hooks post to
  `<HookEndpoint.path>/<event in kebab case>` with the path `v1/hooks/claude/<session>`, the
  layout `eileen_harness::session` writes, so the endpoint knows the session from the path
  (sections 2.5 and 6.4). The shim takes `--pipe`, `--role` and, for a worker, `--session`, with
  its token in `EILEEN_SHIM_TOKEN` and the core's process id in `EILEEN_CORE_PID` (section 2.5).
  For every Claude session it starts, a worker or a brain instance, the harness takes the
  endpoints through `eileen_harness::SessionEndpoints::open` with the role `shim_role` gives
  (`librarian` for a librarian job), and calls `close` after every end of that process;
  `eileen-cli` implements the trait over the new session registry, `eileen_runtime::sessions`,
  and the driver loop routes the core's `WorkerCmd::Start` unchanged (section 3.3.8). The trait
  is WP2's proposal, which WP3's `wp3/worker-brain` confirms or changes (section 6.5). Every
  session shares the runtime's one dispatcher pipe, made at start, as sections 2.12 and 3.3.9
  had it. The endpoint answers a brain-role session's hooks itself, since the core knows no
  brain instance's `ws_` id. WP2 pins `tools` and `tools/brain` in W1 and its other four
  provisional modules with their W2 producers (section 3.3). The machine link's test moved from
  acceptance 15 to 14, so `wp2/speech-transport` does not wait for `wp0/machine-contracts`; until
  `eileen-guard` lands, `HangDumpThenKill` kills the speech process without a dump, with a
  warning. Section 6.4 lists the W1 order below.
- `wp2/driver` (feature, the first half of W1 order item 8): the driver loop in
  `eileen_runtime::driver`. Item 8 below names one pull request, `wp2/driver-loop`, for the
  loop, the bus and the console view; neither half needs the other's code, so `wp2/driver` is
  the loop (the input queue with its stamps, routing by family, the core's timers, components
  and shutdown) and `wp2/driver-loop` follows it with the bus with explicit `Lagged` behind the
  `Emit` family and `eileen run --console`'s view. Item 9's "after 8" means after both.
  #193 amends BUILD.md section 6.4 to say so, and the list below keeps BUILD.md's words until
  it merges. `Driver::new` takes the caller's `CoreConfig` and `CorePorts` with a `Setup`
  (data directory, core session, clock, the core's RNG and snapshot, and `Limits`), and
  `Driver::run` owns the core in the task that awaits it. Components send through one bounded
  `eileen_rt` channel and get `Backpressure` when it is full. A component sends `seq` and times
  as zero (a non-zero `seq` fails a `never!` in the sink), and the queue's receiving end in the
  driver stamps `seq`, wall and monotonic time from the clock as it hands the input to the
  core, and steps the core with that time. A fired timer takes its stamp the same way, so
  `seq` is the order the core sees and the core's time never runs backwards along it, which is
  what the simulator does and what strict replay needs; stamping in the sink instead would
  give a queued input a lower `seq` and an earlier time than a timer stepped before it. #193
  also has section 3.3.15 say "as it hands the input to the core" for its "as it takes the
  input". Acceptance 16 holds for what the core sees; its input-tap half waits for
  the flight recorder (W2). `Envelope`'s `seq`, `at` and `mono` docs in `eileen-contracts` now
  say so, with WP0 reviewing; the `core_io` schema snapshot changes only in those
  descriptions. Each effect goes to the one component that claims its family, through that
  component's own bounded queue, unchanged but for `Hud`, which section 3.3.3 has the driver
  hold to 10 a second: one snapshot every 100 ms at most, the newest replacing one still
  waiting. A family claimed twice, or `Timer` claimed by a component, refuses to start before
  anything runs. Families nobody serves (in W1 `Persist`, `Learn`, `Settings`, `Incident`,
  `Notify`, `ToolForward`, `Hud`, `Hook`, `ToolReply` and, until `wp2/driver-loop`, `Emit`) are
  dropped with one `effect.unserved` line per family per run. `SetTimer` and `CancelTimer`
  stay in the driver: a timer fires on tokio's clock and is stepped at once as `Input::Timer`,
  never through the input queue, and an input taken before tokio wakes a timer due strictly
  earlier steps after it, so no input is stepped past a pending timer's `at`, as in the
  simulator. Components start through `eileen_rt::task::spawn` with `ComponentCtx` (inputs,
  effects, data directory, session, `Shutdown`); an error or a panic ends the run with the
  component's name, also while the driver waits on a full component queue, and the error's
  words stay out of `RunError`'s message as `Personal`. Shutdown closes every queue and aborts
  a component that has not ended within `Limits::stop_within`; a run that ends by a panic in
  the core's step or by its caller dropping it still triggers the shutdown and aborts every
  component's task. `eileen_trace::names` gains the span `core.step` (DEBUG, one per input)
  and the events `effect.unserved` and `component.ended`. Unit tests on paused tokio time, one
  with the real core (its speech load deadline fires through the driver at 120 s).
  `eileen run` still says it is not built: `wp2/s1-live` wires the composition root.
- `wp2/driver-loop` (feature, the second half of W1 order item 8): the bus and the console
  view. `eileen_runtime::bus::bounded` gives the `Bus`, a component that claims `Emit` under
  the name `bus`, and a `BusHandle` to subscribe through. Each `Subscriber` gets every event
  published after it subscribed, in the core's order and in the effect's own envelope.
  Publishing never waits, so a subscriber that reads slowly holds neither the driver nor the
  others; one that fell further behind than the bus keeps gets `BusEvent::Lagged` with the
  number it missed, then the oldest event still kept (simulator invariant 6). The bus
  publishes what is already queued for it, then stops at shutdown or when its queue closes,
  and each subscriber gets what was kept for it, then `None`. `eileen_runtime::console` is
  the view `eileen run --console` prints: one line for `Heard`, for `Speaking`, for each
  `Job*` event (the job by the name its `JobAccepted` gave it, by its id otherwise) and for a
  lag notice, nothing for the rest. Every text it prints is escaped and cut, since a
  transcript, a narration or a summary can hold terminal control sequences. Unit tests on
  paused tokio time, one through the driver with a subscriber that never reads, and an insta
  snapshot of the lines. `eileen run` still says it is not built: `wp2/s1-live` gives the
  console its subscriber and the terminal's output, and wires `Bus` beside the other
  components. The decisions it took are under Decisions; acceptance 9's shuttle test of the
  fan-out and acceptance 7's canary over a subscriber are still open.
- W1 order (BUILD.md section 6.4, "W1 order"), each pull request once those it names have merged:
  1. `amend/wp2-ipc-home` (#171, merged).
  2. `amend/wp2-session-wiring` (this amendment).
  3. `wp2/supervisor-pipes`: `PipeServer` and `PipeConn` with the pipe ends' process ids, and
     the incident when a next instance cannot be made.
  4. `wp2/supervisor-callers` (after 3): `Peer`, `PeerFacts` and the `Jobs` registry with the
     changes to `spawn`, `ChildSpec` and `Child` that WP0 reviews, `tcp_client_pid` and
     `write_user_only`.
  5. `wp2/path-probe-trait`: the trait and `FakePathProbe` in `eileen-platform`, then
     `WinPathProbe` in `eileen-shell-win`. If #77 is still held, it builds on `main`'s
     `Deadline` and says so.
  6. `wp2/shell-local-time`: the zone reader and its wiring into `CoreConfig.local_time`.
  7. `wp2/speech-transport` (after 3 and 4, since its caller check needs `Peer` and the
     registry): acceptance 15, with the interim kill without a dump. `wp1/speech-life` (#141)
     and WP4's `SpeechTransport` (#140) have merged.
  8. `wp2/driver-loop`: the driver loop, effects routed by family, the bus with explicit
     `Lagged`, and `eileen run --console`'s view.
  9. `wp2/hook-endpoint` (after 4 and 8): the session registry with `open` and `close`, and the
     loopback server with the session hooks routed by role (a brain-role session's answered by
     the endpoint), the guard, the tripwire, the client mapping and job check, and `bus.json`.
     It implements no trait, since `SessionEndpoints` arrives with `wp3/worker-brain`.
  10. `wp2/dispatcher` (after 9): the one dispatcher pipe, the pure caller decision and
      `eileen-shim`, pinning `tools` and `tools/brain` and rewording the provisional doc line
      and its test for every owner, with WP0 reviewing.
  11. `wp2/path-classes` (after 5 and 9): the `PathFact`s of each `PreToolUse` request, which
      slice S1's job needs; the `GitFact` and `UrlFact` rows follow in W2.
  12. `wp2/shell-tray`: the tray's mute item with the physical-click check, and the mute hotkey.
  13. `wp2/s1-live` (after 6 to 12, `wp3/worker-brain`, `wp4/s1-audio` and `wp4/s1-speech`),
      with the `SessionEndpoints` implementation in `eileen-cli`.

  WP3's #159 (`ClaudeWorker`, merged) spawns sessions with no job key and refuses a memory
  limit; its key, limit and the core's process id follow `wp2/supervisor-callers` in a WP3 pull
  request.

## Surprises

- process-wrap 10.0.1 keeps the handle of the Job Object it makes private (`JobObjectChild`
  exposes none), so `IsProcessInJob`, section 2.1's breakaway limit and WP3's job memory limit
  cannot reach it; the supervisor makes each child's Job Object itself under D86, keeping the
  same limits.
- The first-instance flag protects a pipe's name only until the core starts. A DACL that lets
  the core add instances grants `FILE_CREATE_PIPE_INSTANCE` (4, inside `FILE_GENERIC_WRITE`),
  which the user cannot be denied, so any process of the user can add an instance later and
  catch new clients; every client now checks the server first.
- WP3's generated MCP config holds no token: it names `${EILEEN_SHIM_TOKEN}`, and the tokens
  travel in the session's environment, so the token files are only `bus.json` and
  `session.json`.
- `Cargo.lock` holds three `getrandom` versions. 0.3.4 arrives only as a build dependency of
  `zip` 2.6.1 on Windows, while 0.4.3 is already in every binary through `ulid`'s `rand`, so
  the token pin is 0.4.3.
- The six provisional modules WP2 owns each carry the doc line "Provisional: WP2 pins this
  module in its first pull request", whose wording `eileen-contracts`' `it::modules` test
  checks. Section 3.3 now pins each with its first producer, so `wp2/dispatcher` rewords the
  line, the test, the `modules.toml` header and the crate doc to `<owner> pins this module`,
  with WP0 reviewing, and each later pinning pull request removes its module's line.
- The brain's settings file carries a blocking `PreToolUse` hook with no matcher, so every
  `mcp__eileen__*` call the brain makes reaches the endpoint, while `Core::hook` on `main` denies
  a session with no live job. Forwarding the brain's hooks to the core would have denied its
  `jobs_dispatch`, so the endpoint answers them by role.
- #142's test fixtures name the dispatcher pipe `eileen-dispatch-ws_...`. That is fixture data:
  the harness writes whatever pipe the endpoints give, and the plan keeps one pipe per runtime.
- `FakePathProbe` should keep simulated time as #77 gives the other fakes; #77 is open and held
  for the owner, so `wp2/path-probe-trait` builds on `main`'s `Deadline` if #77 has not merged
  by then, and says so.

## Decisions

- D86: pipes and caller checks live in `eileen-supervisor`'s `ipc` module, path probes behind
  the `PathProbe` platform trait; every pipe client checks the server; `spawn` makes each child's
  Job Object itself; Linux forms are WP10's, and until then `ipc` answers `Unsupported` on
  Linux.
- The bus (`wp2/driver-loop`), where BUILD.md leaves the shape open:
  - It is tokio's broadcast channel through `eileen_rt::channel::broadcast`, which WP0 built
    for it. `bus::CAPACITY` is 1,024 events, the input queue's number, since the plan names
    none; tokio keeps the next power of two.
  - `Lagged` is made at the subscriber's end and never published, so it reaches only the
    subscriber that lagged. It has no place of its own in the core's order, so its envelope
    carries the `seq` and times of the event that follows it, where that subscriber's view
    resumes, and an empty `TraceCtx`.
  - The count of missed events is kept in the subscriber until it has been given, so a `recv`
    dropped while it waits loses none, and the event after a notice is held with it, so a
    second overrun cannot take it. tokio gives the event after a lag at once unless the task
    has run out of its cooperative budget, so the test that drops a `recv` between the two
    spends the budget down to one operation first. tokio always gives the oldest event it
    kept after a lag, so a count is never left at the end without one; a soft assertion
    says so rather than a notice with no event to be stamped as.
  - At shutdown the bus takes what is still queued for it before it stops, polling its
    queue outside tokio's cooperative budget so that a poll finding nothing means the queue
    is empty. Looking at the queue before shutdown is not enough on a multi-thread runtime:
    the driver can queue an effect and trigger shutdown between the two polls.
  - A publish that nobody is subscribed to is dropped, and the bus goes on.
  - A subscriber never keeps the bus running: the handle holds a weak reference, and a
    subscriber made after the bus stopped is at its end from the start.
  - The bus writes no log line of its own. Who lagged, and by how much, is known only to that
    subscriber; a `bus.lagged` name in `eileen_trace::names` is a question for the pull
    request that adds the first long-lived subscriber (the hook endpoint).
- The console view (`wp2/driver-loop`), by the narrowest reading of section 3.5's "what is
  heard, what Eileen says and the jobs, one line each":
  - It lives in `eileen_runtime::console`, beside `run`, which the runtime implements;
    `eileen-cli` keeps the flag and the wiring, and gains no dependency. Its writes block,
    and a terminal can stall for as long as it likes, so `wp2/s1-live` runs `follow` on a
    thread of its own, never on a runtime worker.
  - `Heard`, `Speaking` and the ten `Job*` events give a line, and so does a lag notice,
    since a view that drops lines without saying so would break invariant 6 at the last
    step. Approvals, `SpeakingStopped`, `UserError` and the rest give none; the match names
    every event, so a new one fails to build until someone decides.
  - No time on a line: an envelope's `at` is UTC and the view has no local offset until
    `wp2/shell-local-time`.
  - Control characters, the bidirectional controls and the line and paragraph separators
    are written as escapes, and the view keeps at most 256 unfinished jobs' names, the oldest
    going first. Joiners and other invisible characters that scripts and emoji need pass, and
    a backslash is not doubled.
  - A line is cut at 80 columns (`console::MAX_COLUMNS`), each character outside ASCII
    counted as two, since the crate has no width table and a wide character takes two. An
    escape alone cannot stop a forged line: a text padded with spaces or wide characters
    past the terminal's width makes the terminal wrap it, and the next row then starts with
    whatever the text chose, such as `heard  ` or `says   `. A line no wider than the
    terminal is never wrapped, so on one of 80 columns or more every row starts with the
    view's own label. The cost is that a long summary or narration shows only its start;
    the store keeps the whole text.

## Outcome

Open.
