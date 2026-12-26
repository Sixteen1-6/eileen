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
job, with the mute hotkey and tray mute, and latencies recorded. The job is a general job that
writes `hello.txt` into its own folder in the jobs folder, `~/.eileen/jobs` by default and the
`jobs.folder` setting otherwise; that folder alone is its `JobFolder`, so the write is tier 1 and
other jobs' folders there are `Elsewhere` (BUILD.md section 2.15, the owner's answer of
2026-12-23). The same flow runs in CI with a WAV source, the transcript stub and the stub
harness, with `jobs.folder` set to a folder in the scenario's temporary tree, where it checks
`hello.txt`.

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
  `dispatch_line`, `worker_hook_payload`, `http_request`, `scenario_file` and `windows_path` with
  their corpora and regressions, and this file.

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
9. The shuttle tests pass, and the fuzz targets in section 6.4 run clean for 10 minutes
   each, with their corpora replaying on Windows.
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
- `wp2/driver` (#184, merged, the first half of W1 order item 8) supplies the driver loop in
  `eileen_runtime::driver`. #193 records the split in BUILD.md section 6.4. Item 9 waits for
  both halves. `Driver::new` takes the caller's `CoreConfig` and `CorePorts` with a `Setup`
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
  input". This covers the core's half of acceptance 16. `wp2/input-tap` below covers replay.
  `Envelope`'s `seq`, `at` and `mono` docs in `eileen-contracts` now describe the stamps,
  with WP0 reviewing. The `core_io` schema snapshot changes only in those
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
- `wp2/incident-show` implements the incident summary in acceptance 6. `eileen incident show`
  and `eileen incident show last` select the newest capture with both files. An access error
  matters only if it could hide a newer capture. The reader checks the manifest ID and shows
  its trigger when `IncidentTrigger` names it, so a capture the guard assembled without the
  core's ring keeps its trigger. It counts turns, errors, restarts and stalls, shows the last
  12 turns with routes and outcomes (`fast_path`, `replay`, `brain`, `worker`), and counts
  damaged lines, invalid UTF-8 among them, without losing the readable ones. Tests use a real
  ring dump and run the binary on temporary captures with private text. The `incident_bundle`
  fuzz target covers names, manifests and diagnostics, and its corpus replays on every OS. A
  follow-up amendment to BUILD.md sections 4.7 and 6.4 needs to assign `incident_bundle` to
  WP2. Incident assembly, `trace last` and the log ID smoke test remain open.
- `wp2/fuzz-scenario-file` (part of acceptance 9) runs each input through
  `eileen_trace::privacy::check_files` separately as `scenario.toml` and `replay/inputs.jsonl`.
  It checks binary detection, size and personal data against the bytes and the line scanner.
  Each parsed `Scenario` and `RecordLine` must write and read back unchanged. A malformed
  replay line does not prevent checking the next one. The eight seeds include the contract
  example, a HUD setting from the privacy tests and typed input from the recording corpus.
  `eileen-scenarios::it::fuzz_corpus::scenario_file_corpus_replays` passed on macOS with
  the seeds and a regression for TOML NaNs. It also replays repository scenarios and
  their inputs, skipping links and matching `sim.inputs` only against files found inside
  the declaring scenario. The ten-minute Linux fuzz run and Windows replay remain open.
- `wp2/path-probe-trait` (#211, first half of W1 item 5) adds section 3.4's `PathProbe`,
  `FinalPath`, `ShareKind`, `FileHandler` and `FakePathProbe` to `eileen-platform`.
  `wp2/path-classes` can test the classifier with the fake on any OS. Acceptance 10's tests
  over real files also need `WinPathProbe` in `eileen-shell-win` (`wp2/path-probe-win`).
  The classifier and both probes share `path_fully_qualified` for inputs to `full_path`
  and `path_allow_listed` for file opens. The `it::paths` tables cover drive and volume
  roots, pipes, devices and UNC spellings. Both checks reject embedded NULs so Windows
  and the classifier see the same string. The `windows_path` fuzz target calls both checks
  through `eileen_runtime::fuzz_entry`. Its `it::fuzz_corpus` test replays seeds from those
  tables and any regressions on every OS. The `paths::tests` unit tests cover all four file
  operations on links to pipes, shares and paths that expand to devices. A shortcut's stored
  target is still just text. The call record lets a classifier test check that `share` came
  first and no file method received a UNC path. Until #77 lands, `set_file_time` compares
  the simulated duration of each call with its `Deadline` budget. Only a longer duration
  gives `DeadlineExceeded`.
- `wp2/fuzz-mcp-handshake` adds `mcp_handshake` for JSON-RPC lines on the shim's stdin.
  The CLI needs method-not-found on `server/discover` to fall back to `initialize` (section
  3.3.9). The target checks that reply, the other handshake results, request ids and silence
  on notifications and responses. For a boolean, array or object id, the shim returns
  `-32600` with a null id. `eileen-mcp` tests every byte prefix of each seed and
  replays the seeds and regressions. A follow-up amendment to BUILD.md sections 4.7 and 6.4
  needs to assign `mcp_handshake` to WP2. `mcp_client_message` is for replies from sidecars.
- `wp2/supervisor-pipes` (feature, W1 order item 3): `eileen_supervisor::ipc` with
  `PipeServer`, `PipeConn`, `Moment` and `IpcError`, on every OS. On Windows `bind` makes the
  pipe as its first instance over tokio's named pipes, with remote clients rejected and a
  protected DACL whose one ACE allows the current user (built with `Win32_Security`'s own
  calls in `ffi/pipe.rs`), and answers `NameTaken` when the name exists. `accept` waits for a
  client, makes the instance that listens in its place and only then hands the connection
  over; when that instance cannot be made it returns `NextInstance` and keeps the connected
  client, and the next `accept` tries the instance again first, so the runtime can raise its
  incident, wait and call again without losing a client. `PipeConn` reads and writes, and
  gives `client_pid`, `server_pid` and `since`. Off Windows `bind` and `connect` answer
  `Unsupported`, and neither type can hold a value; on Windows, outside a tokio runtime, they
  answer `NoRuntime` where tokio would panic. The tests make real pipes: a helper
  child is the client whose process id the server reads, and a second instance made the
  plain way fills a pipe held to two instances to bring about the failed next instance. The
  incident itself is the runtime's, with the pipes' first users (`wp2/speech-transport`,
  `wp2/dispatcher`); the module logs nothing. No new dependency. The crate doc
  names the module; its invariants, traps and tests are in the module doc, because the crate
  doc is at check 1's 80 lines.
- `wp2/driver-loop` (feature, the second half of W1 order item 8): the bus and the console
  view. `eileen_runtime::bus::bounded` gives the `Bus`, a component that claims `Emit` under
  the name `bus`, and a `BusHandle` to subscribe through. Each `Subscriber` gets every event
  published after it subscribed, in the core's order and in the effect's own envelope.
  Publishing never waits, so a subscriber that reads slowly holds neither the driver nor the
  others; one that fell further behind than the bus keeps gets `BusEvent::Lagged` with the
  number it missed, then the oldest event still kept (simulator invariant 6). The bus
  publishes every effect routed to it and stops when its queue closes, after shutdown,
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
- `wp2/supervisor-callers`, first half (feature, W1 order item 4): the caller checks' facts
  that need no Job Object registry. `ipc::Peer::open(pid, since)` opens a process once with
  query access, refuses one created after `since` (`PeerTooNew`) or one that cannot be opened
  (`PeerGone`), and gives its `pid` and its executable's full path (`image`). `Moment::now` is
  public for the loopback server, and counts in Windows file time on every OS.
  `tcp_client_pid(local, peer)` reads the IPv4 TCP table with owners and returns the process
  whose row has the client's end as local and the server's as remote. `write_user_only` makes
  a new file with the user-only protected DACL beside the target (`CREATE_NEW`, since a DACL
  given to an existing file is ignored), writes and syncs it, and renames it over the target,
  so the target keeps that DACL. The Windows tests open this process and a helper child, name
  the helper as the owner of a loopback connection to this process, and read a token file's
  DACL back; off Windows every call answers `Unsupported`. The second half, the `Jobs`
  registry, `PeerFacts` and the changes to `spawn`, `ChildSpec` and `Child` that WP0 reviews,
  is its own pull request, which keeps each under the size rule.
- `wp2/supervisor-jobs`, the second half of W1 order item 4 (feature, with WP0 reviewing the
  changes to `spawn`, `ChildSpec` and `Child`): `ipc::Jobs`, `JobKey` and `PeerFacts`, and
  `Peer::facts(&jobs)` (`IsProcessInJob` against each job the registry holds). On Windows
  `spawn` makes each child's Job Object itself, kill-on-close, with
  `JOB_OBJECT_LIMIT_BREAKAWAY_OK` when `breakaway_ok` and `JOB_OBJECT_LIMIT_JOB_MEMORY` when
  `job_memory_limit_mb` is set, before the child, so a job that cannot be made starts
  nothing; starts the child with `CREATE_SUSPENDED`, assigns it, enters the registry and only
  then resumes its threads through a ToolHelp32 snapshot. A named thread per child reads the
  job's completion port: `Child::wait` waits for `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO`, and
  `Child::memory_limit_hit` resolves on `JOB_OBJECT_MSG_JOB_MEMORY_LIMIT`. `start_kill`
  terminates the job. A dropped `Child` removes its own entry, stops the reader and closes the
  job's handle. `spawn` refuses a key with no registry. Off Windows a child still enters the
  registry under its key, so the counts follow the children, and the memory limit is not
  applied yet. process-wrap's `job-object` feature is no longer used; dropping it from the
  root manifest's feature list is a separate amendment.
- `wp2/shell-local-time` (feature, W1 order item 6): the zone reader,
  `eileen_shell_win::zone::local_offsets(year)`. It names the system's zone with
  `GetDynamicTimeZoneInformation`, reads `GetTimeZoneInformationForYear` for the year before and the
  two after, since a local year's rules start and end up to a day away from the UTC year, and
  returns the offset in force just before 00:00 UTC on January 1 of `year`, with each change until
  the same instant two years later, as (`WallTime`, minutes east of UTC) pairs in order, one per
  instant and none that changes nothing. The caller passes the year of its clock's wall time, so the
  reader reads no clock. When the zone's dynamic rules are disabled, it uses the one fixed rule
  Windows keeps for every year, as Windows' own documentation of `DynamicDaylightTimeDisabled` says;
  with "Adjust for daylight saving time automatically" off that rule has no change dates, so there
  are no changes, as section 3.3.3 asks. Rules that name no real date, only one of the two, a date
  of one given year (which only an old tool that sets its own rules writes) or an offset over a day
  are a typed `ZoneError`, for the caller's warning and UTC. The pure conversion is tested over the
  rules of New York, London, Sydney, Lord Howe, fixed zones, a bias change at the new year and
  malformed rules; Windows tests check every zone the PC has, for 2007, 2026 and 2027, against
  Windows' own `SystemTimeToTzSpecificLocalTimeEx` every third day and on both sides of each change.
  With daylight time off they check it against `SystemTimeToTzSpecificLocalTime` and the fixed rule,
  because the other call still applies the registry's daylight time to a zone marked disabled. They
  found that a year's rules take over when the clock, still on the year before's offset, reaches
  midnight: Windows' Morocco rules end 2025 on UTC+1 and start 2026 on UTC+0, so Windows reads the
  last hour of 2025 in UTC as UTC+0, and the reader does too. There is no composition root that
  builds a `CoreConfig` yet, so the call from `eileen-cli` and its conversion to `LocalTime` land
  with `wp2/s1-live`.
- `wp2/hook-endpoint`, first part (feature, W1 order item 9): `eileen_runtime::sessions`, the
  session registry. `Sessions::open` mints a session's hook and shim tokens (32 bytes from
  `getrandom` through a `TokenSource`, as 64 lowercase hex digits) and registers them under its
  `ws_` id with the role its spec gives (`brain`, `librarian`, or `worker` with its own `ws_` id;
  `session`, `dev` and a worker naming another id are refused), all or nothing, returning the
  `HookEndpoint` (`v1/hooks/claude/<ws_id>` on the loopback port) and the `ShimEndpoint` (the one
  dispatcher pipe). `close` forgets them. `hook_role` and `shim_token_matches` compare tokens in
  constant time. `hook_caller` and `other_caller` are the pure caller decisions over `PeerFacts`:
  a hook only from inside that session's own job, every other endpoint only from outside every
  Eileen job. `OpenError` mirrors the harness's `EndpointError`, which `eileen-cli` maps in
  `wp2/s1-live`. The HTTP parser and hook bodies, then the server with its routes, follow.
- `wp2/hook-endpoint`, the parser part (feature, W1 order item 9, with the `http_request` and
  `worker_hook_payload` fuzz targets of section 4.7): `eileen_runtime::loopback::http`, an
  HTTP/1.1 head parser that refuses anything outside a narrow grammar (only `GET` and `POST`,
  only `HTTP/1.1`, a plain path with no query or percent sign, CR LF line ends, no folding,
  `Content-Length` as the only framing and `Transfer-Encoding` refused, `Authorization`,
  `X-Eileen-Session`, `Host` and the length each at most once, an 8 KiB head and an 8 MiB
  body), and `loopback::hooks`: the route `/v1/hooks/claude/<ws_id>/<event>` as the registry
  writes it, each event's body into the core's `HookRequest` (checked against the bodies the
  CLI sent in WP3's approval contract test), and the replies, where a `PreToolUse` reply can
  be no decision, `ask` or `deny` and the `PermissionRequest` tripwire only `deny`. The server
  that uses them follows.
- `wp2/hook-endpoint`, the server part (feature, W1 order item 9): `loopback::server::Loopback`,
  the component that claims `Hook` effects. `bind` takes 127.0.0.1 on a port the OS picks, so
  the composition root makes the session registry with that port. One request per connection,
  its head within 2 s and the whole of it within 5 s of the accept; past 64 connections a new
  one is answered 503 at once. Before the body it checks the `Host` against its own address, the hook
  route and `POST`, the `X-Eileen-Session` header against the path, the session's hook token
  (which gives the role) and, through `Callers` (`OsCallers` over `tcp_client_pid`,
  `Peer::open` and `facts`, on the blocking pool), that the caller is inside the session's own
  job. A worker's and the librarian's hooks reach the core; a `PreToolUse` is answered within
  9 s of the accept with the core's decision for that session and request, and is denied when
  none comes, when the input queue is full or when 256 already wait. A brain's `PreToolUse` gets no decision for `mcp__eileen__*` and `deny` otherwise; a
  `PermissionRequest` from any session gets the tripwire's `deny`; both drifts are logged. At
  the end every open connection is aborted, so a waiting hook blocks its call. Still to come:
  the path, git and URL facts of a `PreToolUse` (W1 order item 11, `paths::classify` over each
  tool's arguments); until then the core gets none and denies every worker tool call. With the
  status and control endpoints: `run\bus.json`, whose file needs a contracts type
  (rule 10), and its token. Off Windows every caller check is `Unsupported`, so no hook is
  taken there until WP10.
- `wp2/platform-chord` (refactor, before the mute hotkey of item 12): the key chord grammar moves
  from `eileen-desktop` to `eileen_platform::chord`, unchanged. The desktop server refuses to press
  Eileen's hotkeys, and the shell registers them; with a parser each, a spelling only one of them
  reads could be a hotkey a worker can press. The desktop server reads it there now, and the
  Windows shell will when `wp2/shell-hotkey` registers the mute hotkey; the Linux shell keeps its
  own reader (`trigger_of_chord`), which takes fewer spellings with the same meanings.
- `wp2/dispatcher-callers` (feature, the decision half of W1 order item 10):
  `eileen_runtime::dispatch` with `claim` (a hello on the sessions' pipe: the version, the token,
  then the role its session was registered with), `owner_claim` (the owner's pipe) and
  `shim_caller` (Eileen's own `eileen-shim`, inside its session's job, or for the owner outside
  every job), table-tested for every role against its own job, another session's, a sidecar's,
  an unkeyed job and none (acceptance 4's pure part); and `eileen_mcp::dispatch`, the pipe's
  lines for both ends, held to 1 KiB until the caller is checked, with the `dispatch_line` entry
  and corpus. Still open for item 10: the server on the two pipes, `eileen-shim`'s side with its
  server check, the toolsets per role, the held `approve`, and pinning `tools` and `tools/brain`;
  and the `dev` role, whose token `Sessions::open` gives to no session, so every `dev` hello is
  refused. The server has to close a connection whose session closes after its hello.
- `wp2/speech-transport` (feature, W1 order item 7): `eileen_runtime::speech`, the component
  that claims `Sidecar` and starts and ends `eileen-speech` as the core says, and `Connections`,
  which hands the audio side each verified connection with nothing read past its `Hello`. The
  pipe's listener, its accept loop and the check of a caller's executable move from the
  dispatcher to `eileen_runtime::pipes`, which both servers use. Acceptance 15 holds but for two
  parts: a stand-in that finds another server sends no token, which is the speech process's own
  end and comes with `wp4/s1-speech-pipe`; and the pipe's DACL is tested where the pipe is made,
  in `eileen-supervisor`. Left for item 13: `eileen-cli`'s `SpeechTransport` over `Connections`.
  Left for W2: the other sidecars' clients, and the hang dump before a kill.
- `wp2/slice-resolver` (feature, the first part of W1 order item 13): `bootstrap::SliceResolver`,
  the resolver slice S1 runs with until WP7's. The whole utterance has to be one command, in any
  case and punctuation, said once or over and over in any of its phrases ("No, stop. Stop
  talking!"), with fillers and Eileen's name around them; a "no" after it takes back any command but
  "stop"; anything else, a job cancelled by its name included, is
  the brain's, which hears it when it was said to Eileen. Evidence:
  `bootstrap::tests`. The wiring into `eileen run` comes with the rest of item 13.
- `wp2/dispatcher-server` (feature, the server half of item 10): `dispatch::server`, the
  component on the two pipes that claims `ToolReply`. It admits by the decisions above, welcomes
  each role with its toolsets' tools, sends every call to the core and returns the core's reply,
  over a `Listener` trait so its tests run on in-memory streams on every OS. Still open for item
  10: the rest of the list above but the server and the toolsets, the catalogue of `ToolSpec`s
  it serves, a worker's `desktop` and `apps` toolsets by its job's kind, the incident when a
  pipe cannot make its next instance (section 2.12; today one warning), and the wiring in
  `eileen-cli`, which answers `Origins`.
- `wp2/shim-bridge` (feature, the pure part of the shim's side of item 10): `eileen_mcp::bridge`,
  which decides for every line of the claude CLI and of the dispatcher what goes where. It answers
  the handshake itself, holds requests for up to 10 s while there is no pipe, bounds every sent
  call by its tool's own time, and corrects the tool list once a welcome names other tools.
  `handshake` now answers JSON it cannot read under the request's own id. `eileen-shim` runs it
  with no pipe yet, which lists no tools as before.
- `wp2/shim-pipe` (feature, the rest of the shim for the sessions Eileen starts): `eileen-shim`
  reads `--pipe`, `--role` and `--session` with `EILEEN_SHIM_TOKEN` and `EILEEN_CORE_PID`,
  connects, asks the OS which process serves the pipe, and says hello only to the core's, running
  `eileen` from its own folder. It connects again after 250 ms, doubling to 5 s, and leaves a
  dispatcher that takes nothing for 30 s. `--pipe` is the pipe's bare name, as `PipeConn::connect`
  takes it; a path is refused at the start. Tests run over in-memory streams on every OS, and on
  Windows and Linux the binary runs against a real pipe served once by a program named `eileen` and
  once by another. Still open for item 10: the
  brain's environment on Linux lacks the `XDG_RUNTIME_DIR` its shim finds the socket by (WP10),
  `--role session` and `--notify`, a log file (the shim may not name the data folder, so it logs to
  stderr), the `_meta` of the first call, the catalogue of `ToolSpec`s, the held `approve`, and the
  wiring in `eileen-cli`.
- `wp2/result-budgets` (feature, item 10's pinning): `ToolSpec` gains `budget`, a `ResultBudget`
  of 1 to 20,000 tokens with the one count of a text's tokens that handlers and the backstop
  share, and `tools/brain` the output schema of `jobs_dispatch`. `tools` and `tools/brain` are
  pinned, so a change to either is an amendment from here on, and the provisional line reads
  `<owner> pins this module`. The backstop and the catalogue follow in `wp2/tool-catalogue`.
- `wp2/tool-catalogue` (feature, item 10): `eileen_mcp::catalogue`, with which every connector
  lists its tools. It reads the schemas, the selector, the ops and the toolset from the contracts
  and refuses a declaration that does not match them, and `within_budget` is the backstop on a
  result's text. `eileen_runtime::dispatch::catalogue` lists the two tools the core answers today,
  `jobs_dispatch` and `jobs_control`, and a test drives the real core through every tool of the
  contracts to hold the two together. The dispatcher replaces a result over its tool's budget.
  The description of `jobs_dispatch` says which kinds of job can do their work today, and changes
  with them. Still open: the core asks for nothing by tier yet, since it has no permission gate
  (WP1, W2), so a held `approve` has no ask to match; and no binary builds the dispatcher with
  this list before item 13.
- `wp2/shell-tray` (feature, the first half of W1 order item 12): the tray and its mute item in
  `eileen-shell-win`. Item 12 below names one pull request for the tray and the mute hotkey.
  Together they pass about 500 lines of logic, so `wp2/shell-tray` is the tray and
  `wp2/shell-hotkey` follows it with `register_hotkey` and the Raw Input keyboard watch on the same
  thread; the list below keeps BUILD.md's words. `WinShell::start(on_input)` starts the shell thread
  (`eileen-shell`, through `eileen_stdx::thread::spawn_named`), which owns a message-only window,
  the Raw Input mouse watch and the tray icon. `set_tray` reaches it through a queue of 8 commands
  and a posted wake, and waits 5 s for the answer. The thread draws `TrayState` with tray-icon
  0.26.1: a disc that is red when muted (a placeholder until WP8's artwork), the tooltip, and the
  menu, whose labels and check marks are written in place while the items stay the same, so an open
  menu keeps its items. A click on the item with the id `MUTE_ITEM` (`mute`) is reported through
  `on_input` as section 3.3.3's `UserInput`: `ToggleMute` when Raw Input saw a device's button edge
  on the open menu within 50 ms before the menu command, otherwise `SetMute(true)`, which can never
  unmute; a click on the icon spends the edges before it, so the click that opened the menu cannot
  vouch for a selection injected after it. Edges count only from a click on the icon until a menu
  command, or until the thread, which looks every 100 ms, finds the menu closed, so a command
  another process posts after a click in some other app only mutes. The check keeps the message
  times of a device's last four edges and no button or position (check 25), and any menu command
  spends them. A default `WinShell`, and every call but `set_tray`, still answers `Unavailable`;
  `component` and `ShellConfig` are unchanged, and `wp2/s1-live` wires `on_input` to the input queue
  and the core's mute state to `set_tray`. Where BUILD.md leaves the check open: section 3.3.3
  guards only an unmuting `SetMute` or `ToggleMute`, so a click nothing vouches for is reported as
  `SetMute(true)`, never dropped, and the shell keeps no mute state of its own; section 2.9 gives 50
  ms for the hotkey chords and no figure for a click, so the tray takes the same 50 ms, from a
  device's last button edge (down or up) to the menu command, both in message time; a menu item
  chosen with the keyboard has no button edge, so it can mute, and the mute hotkey is the keyboard's
  way to unmute. Found on the way: `ShellHost` has no way to report a tray click or a hotkey
  (`watch_input`'s sink carries only the dictation key and physical activity), so `WinShell::start`
  takes the sink beside the trait instead of changing it; muda 0.21.2 flips a check item's mark
  itself on every click, so the thread writes the marks back from the last `TrayState`; a new menu
  would destroy one the user has open and lose their click, so a change of the menu's items waits
  for the menu to close while labels, marks, the icon and the tooltip change at once; tray-icon adds
  the icon it last drew when Explorer restarts, so a state the taskbar refused is offered again
  every second, or the tray could show muted while the microphone is on; tray-icon and muda queue
  their events without a bound unless a handler is set, so the thread sets both and drops the icon's
  own events; a menu command can reach the thread before the `WM_INPUT` of its click, so the menu
  handler drains waiting Raw Input first; a command another thread sends rather than posts never
  vouches (`InSendMessageEx`, which also sees `SendNotifyMessage` and `SendMessageCallback`),
  because `GetMessageTime` then gives an earlier message's time; and a process has one Raw Input
  mouse target, so `WinShell::start` refuses a second shell while one runs. global-hotkey 0.9.0
  starts an unnamed thread with `std::thread::spawn` for every `WM_HOTKEY`, which sleeps in 50 ms
  steps until the key is released, and queues its events without a bound unless a handler is set, so
  `wp2/shell-hotkey` either accepts that thread behind a handler or calls `RegisterHotKey` through
  `windows`, which needs section 2.9 amended. Open: Raw Input names no device for a precision
  touchpad
  ([RAWINPUTHEADER](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-rawinputheader)),
  and perhaps none for a touch screen, a pen or a remote session, so such a click can mute from the
  tray but not unmute, until an amendment settles how all three physical checks (the tray, the HUD's
  buttons and the desktop server's "the user's hands always win") read a touchpad; the edge that
  vouches is any device's since the menu opened, not one known to be on the menu, so a process of
  the same user that posts a menu command within 50 ms of the real click that dismisses the menu is
  read as physical; a Raw Input handle of another process is no way around the check (measured in
  `wp2/shell-hotkey`'s entry below); and the 50 ms runs from the input
  to the menu's posted command, so a shell thread held up longer than that (a busy or paging PC)
  turns a real click into a mute, which the manual check below should look for. The shell names no
  trace events yet. Unit tests cover what counts as a physical click; on a real desktop, one posts
  the menu commands as another process could and hears one `SetMute(true)`, and four in
  `tests/it/desktop.rs` start the thread, draw and stop. Not checked by any test: that a real
  click's Raw Input arrives with a device handle and within the 50 ms, which needs a hand on a
  mouse. It is a manual check for `wp2/s1-live`'s run on the owner's PC (click Mute, then click it
  again: the second click must unmute).
- `wp2/shell-hotkey` (feature, the second half of W1 order item 12): the mute hotkey.
  `WinShell::register_hotkey(chord, MUTE_HOTKEY)` reads the chord with `eileen_platform::chord`,
  refuses one that is only modifiers, has none, or would take a typing key from every app, and calls
  `RegisterHotKey` on the shell thread's window, with holding the chord down counted as one press. A
  new chord is registered before the old one is given back, so a chord another app has leaves the
  user the hotkey they had, with a typed refusal. A press is reported through `on_input` as
  `ToggleMute` when Windows says a keyboard caused the hotkey's message
  (`GetCurrentInputMessageSource`) while Raw Input saw a device hold each of the chord's modifiers,
  and otherwise as `SetMute(true)`. The modifiers are judged at the message's own time, so a tap let
  go before the thread reads it still counts, and one counts as held for at most 2 s, because the
  lock screen or a keyboard hook can hide a release. An injected release forgets the press, since
  its sender chooses its time stamp, and when a flood of input is still waiting after 1,024 messages the press only mutes. The Raw Input module compares each key's code with the chord's
  modifiers and drops any other key at once, the chord's own included; what is kept is when a device
  last pressed and released each modifier (check 25), and the keyboard is watched only while a
  hotkey is registered. `RegisterHotKey` is called through `windows` and not through global-hotkey
  0.9.0, for the reasons in the tray's entry above; `amend/mute-hotkey-direct` takes that crate out
  of section 4.1 and gives section 2.9 this check. A mute nobody vouched for, from the tray or the
  hotkey, makes the user's next toggle a mute too, if they made it before that mute was judged or
  within 1 s after, so a program that mutes as they reach for the hotkey cannot turn their own press
  into an unmute.
  - **Measured** on the Windows runners (`wp2/input-replay`, #592, closed once read). Windows puts
    `WM_HOTKEY` at the head of the thread's queue, so the thread reads the waiting Raw Input before
    it judges the press. A registered hotkey's key press reaches nobody else: Raw Input gives the
    modifiers' presses and every release, but never the chord's own key going down, nor its repeats,
    so section 2.9's first check, a device's press of that key within 50 ms, could never pass. The
    message of a chord injected with `SendInput` has the source "keyboard, injected". Another
    process's Raw Input handle cannot be read here, even while that process still holds the message,
    so a message it posts to this window is no edge at all, for the click check too.
  - **Tests** on a real desktop inject a chord no keyboard has, or post its message: it only mutes;
    it toggles when the test counts injected keys as a device's, which shows that Windows' order,
    times and sources let a real press through; and a message posted or sent just after such a press,
    with the modifiers still down, only mutes, since it has no source.
  - **Still open.** Windows counts as hardware what a program with UI access injects; such a program
    is signed and was installed by an administrator, and Raw Input still names no device for the
    modifiers it presses. A program with a keyboard hook that swallows the release of Ctrl and Alt
    and puts nothing in its place leaves them counted as held for up to 2 s, with the keys visibly
    stuck. Some real presses only mute: one after holding the modifiers for more than 2 s, one whose
    modifiers a key remapper injects, and one tapped a key at a time with Sticky Keys on, when the
    modifiers are up again before the key is pressed. For someone who cannot use a mouse that leaves no way to unmute, so
    the settings window needs one before release; a program can switch Sticky Keys on, so the shell
    cannot simply trust it. While a window running as administrator has the focus, Raw Input may not
    reach Eileen, and then the hotkey only mutes. An app that takes the keyboard with
    `RIDEV_NOHOTKEYS` keeps every app's hotkeys from firing. The other hotkeys (report, approve,
    deny, hands off) answer `Unavailable`, and `wp2/s1-live` names the id each has across the shells
    when it wires them. On layouts where AltGr sends Ctrl and Alt, AltGr+M presses the default
    chord, as it does for every app that registers one. Not checked by any test: that a real key
    press has the source "keyboard, hardware", which is part of `wp2/s1-live`'s manual check; if it
    had not, the hotkey would only ever mute.
- W1 order (BUILD.md section 6.4, "W1 order"), each pull request once those it names have merged:
  1. `amend/wp2-ipc-home` (#171, merged).
  2. `amend/wp2-session-wiring` (#178, merged).
  3. `wp2/supervisor-pipes`: `PipeServer` and `PipeConn` with the pipe ends' process ids, and
     the incident when a next instance cannot be made.
  4. `wp2/supervisor-callers` (after 3): `Peer`, `PeerFacts` and the `Jobs` registry with the
     changes to `spawn`, `ChildSpec` and `Child` that WP0 reviews, `tcp_client_pid` and
     `write_user_only`.
  5. `wp2/path-probe-trait` (the trait and fake in `eileen-platform`), then
     `wp2/path-probe-win` (`WinPathProbe` in `eileen-shell-win`).
  6. `wp2/shell-local-time`: the zone reader and its wiring into `CoreConfig.local_time`.
  7. `wp2/speech-transport` (after 3 and 4, since its caller check needs `Peer` and the
     registry): acceptance 15, with the interim kill without a dump. `wp1/speech-life` (#141)
     and WP4's `SpeechTransport` (#140) have merged.
  8. `wp2/driver` (#184, merged) stamps inputs as it hands them to the core, routes effects
     by family and runs the core's timers. `wp2/driver-loop` follows with the bus, explicit
     `Lagged` and the console view of `eileen run --console`.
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
  limit; its key and limit follow `wp2/supervisor-callers` in a WP3 pull request, and the core's
  process id came with `wp3/core-pid`.
- `wp2/input-tap` (feature, W2) completes acceptance 16. `Driver::record_inputs` attaches the
  flight recorder's in-memory lane. The driver puts each stamped `InputRecord` there just before
  stepping the core, including timers and the input of a step that panics. The caller chooses
  how many steps to keep. `InputLane::snapshot` returns them in order with the count evicted
  from the front. Replay from startup requires that count to be zero.
  `Driver::tap_inputs` gives live observers the same records over a bounded broadcast. With one
  input slot, `a_timer_due_before_an_input_is_stepped_first` shows a waiting observer getting
  `Lagged(1)` while the lane keeps both the overdue timer and the queued input.
  Between `MicInUseElsewhere(true)` and `MicInUseElsewhere(false)`, the lane and observers get
  empty partial and final text with the stamps and speech metadata intact (section 2.12).
  The core still receives the words. On paused time, two components' inputs and a fired timer
  round-trip through `eileen-record` with every field matching the steps. Replaying speech
  startup on a fresh core gives the same commands at 0 and 120 s. Checkpoints with RNG state,
  job pins and replacing unaddressed speech before writing to disk remain W2 work.
- `wp2/recording-privacy` (feature, W2, toward acceptance 7): `InputWindow::recording_lines`
  gives the lines a written lane may hold (section 2.12). Partial text is empty, call speech
  stays empty, and a final keeps its words, redacted, only when the run's bus events hold its
  `Heard` with the same turn and words. Otherwise it reads "[not addressed, n words]", unless
  `keep_unaddressed` is set. Off the record, nothing is written. The recorder also follows a
  turn heard during a call until its final, so the last words before the user hangs up, whose
  final comes after `MicInUseElsewhere(false)`, leave no copy in the lane or for observers
  (`a_turn_heard_in_a_call_has_no_words_when_its_final_comes_after`). With the real core
  behind the driver,
  `only_the_addressed_final_reaches_the_bus_and_its_card_is_redacted_on_write` shows a
  greyed turn and both partials leaving no words on the bus, in the trace, inline or in a
  blob, and the addressed card number written as `[redacted:card]`. The core's barge-in
  verdict reads the latest partial, so a replay of a barge-in from a written lane can differ.
  Redacting the lane's other inputs remains with the canary.
- `wp2/memory-sampler` (feature, W2, toward acceptance 12): `eileen_runtime::sampler::MemorySampler`
  is a component that claims no effect family. Every 5 s it reads `SystemMemory` on the blocking
  pool and sends `Input::Memory` with `paging_limit_kb_s` filled in: the setting, or for `auto`
  `samples::auto_paging_limit` over the last 7 days of machine-wide windows and `buildguard.toml`,
  read at the first sample and again each hour, or at the next sample after a read that failed. A
  sampler built with `Reading::Real` appends every sample to `memory-samples.jsonl` and each 30 s
  window's average to `paging-30s.jsonl` through `eileen_buildguard::samples`. One built with
  `Reading::Fake` reads the limit and writes nothing, not even the lock file. The first reading
  starts a 30 s grid and is not written, because its rate covers the moment the source was opened,
  which Linux reads as no paging. Each window is stamped with its grid end rather than the closing
  sample's time, since `append_paging` refuses a window less than 30 s after the newest line and
  ticks drift by a few ms. Shutdown does not wait for a sample in progress. Tests on paused time
  with a temporary machine root: `a_fake_source_reads_the_limit_and_writes_nothing`,
  `real_memory_appends_each_sample_and_one_window_per_30_s` (a build slot held over one sample marks
  its window), `a_second_runtime_beside_the_first_adds_no_duplicate_window`,
  `a_real_runtime_reports_the_machine_wide_limit_and_a_setting_wins`,
  `the_auto_limit_is_computed_again_once_an_hour`,
  `a_failed_limit_read_is_tried_again_at_the_next_sample`,
  `a_failed_sample_sends_nothing_and_the_next_one_goes`,
  `a_stop_during_a_stuck_sample_ends_the_sampler_at_once` and
  `uneven_ticks_never_get_a_window_refused`. WP0's
  `samples::tests::auto_limit_prefers_a_day_of_windows_then_the_baseline_then_the_default` is the
  acceptance's table test. Still open: wiring the sampler into `eileen run` with the shell's
  `SystemMemory` (`wp2/s1-live`), and a run of the binary with `LOCALAPPDATA` itself pointed at a
  temporary folder, which needs a child process because the crate forbids `set_var`. The hourly
  `memory-hours.jsonl` summaries are acceptance 14's.
- `wp2/memory-hours` (feature, W2, toward acceptance 14): the sampler keeps each hour's readings,
  on a grid from its first reading as the windows are, and makes one `HourSummary` of them
  (available memory's 10th, 50th and 90th percentiles, headroom's 10th, paging's 75th, the median
  of `plan_items_mb`, the share of readings with a build slot held, and the count). A sampler built
  with `Reading::Real` appends it to `memory-hours.jsonl` through `Store::append_hour`, whose
  newest-line rule leaves a second runtime's hour unwritten; hours are stamped with their grid end
  for the same reason the windows are. A reading after a gap that skipped an hour's end closes the
  hour being filled at its own end and starts the next one, so an hour is never stamped before a
  reading it holds. An hour keeps at most 1,000 readings. The sampler sends `MachineEvent::Usual`
  at the first reading when the file's last 7 days hold 24 hours of at least 360 readings
  (`samples::usual_of`), and otherwise, when the first minute ends, that minute's highest
  available reading with `hours` 0 and the plan's items at that same reading (the usual free
  memory adds the two). After each hour it reads the file again and sends what it gives, or the
  first minute's figure. A read that fails is tried again at the next sample, and a usual memory
  the input queue refuses goes again with the next sample. `MemorySampler::plan_items_mb` is an
  `Arc<AtomicU32>` that whoever measures the plan's own items keeps current; nothing feeds it yet,
  so the summaries say 0 until the machine profile measures the spare, the pooled sessions and the
  speech models. Tests:
  `sampler::hours::tests::an_hour_of_readings_becomes_one_summary_stamped_with_its_end`,
  `the_first_minute_gives_its_highest_available_reading`,
  `a_reading_after_a_gap_is_not_of_the_first_minute`,
  `ticks_a_moment_early_or_late_close_hours_the_store_accepts` and
  `an_hour_keeps_at_most_1000_readings`;
  `sampler::tests::real_memory_writes_one_summary_per_hour_and_a_second_runtime_adds_none` (with
  23 hours of history, so the runtime's own first hour moves the usual figure from the first
  minute's to the file's), `an_hour_stamped_just_ahead_of_the_clock_counts_at_once`,
  `the_usual_memory_comes_from_the_file_at_start_once_it_has_24_hours`,
  `a_failed_usual_memory_read_is_tried_again_at_the_next_sample` and
  `a_usual_memory_the_queue_refuses_goes_again_with_the_next_sample`; and
  `a_fake_source_reads_the_limit_and_writes_nothing` now runs past an hour and finds no hours file.
  Still open in acceptance 14: `facts.toml`, `plan.toml` on `MachineCmd::WritePlan`,
  `MachineEvent::Facts` on power and endpoint changes, the CPU busy figure, `eileen doctor
  machine`, the bench link and the owner's PC checks. The core ignores `Input::Machine` until WP1
  acceptance 16.
- `wp2/machine-profile` (feature, W2, toward acceptance 14):
  `eileen_runtime::machine::MachineProfile` is a component that claims `EffectFamily::Machine`. It
  reads `MachineProbe` at start and on each change the probe reports, stamps `read_at` and
  `probe_ms` from its own clock, and sends `MachineEvent::Facts`; it sends `MachineEvent::Load` at
  start and every 30 s, with whether a build slot lock is held; and on `MachineCmd::WritePlan` it
  writes the plan. Built with `Probing::Real` it writes `machine/facts.toml` with each reading and
  `machine/plan.toml` with each plan, to a name of the process's own, flushed, then renamed over the
  old file; built with `Probing::Fake` it writes nothing. Changes reported together give one read,
  and a change during a read gives one more. A read that fails (the probe takes a 2 s deadline),
  facts the input queue refuses, and a write that fails are each tried again with the next load, and
  the load goes ahead of pending changes so a probe that keeps reporting them cannot hold it up.
  Work that runs past 5 s logs a warning. `MachineCmd::Bench` is logged as not built yet. The
  sampler's failure logger moved to a crate-private `trouble` module so both components share it.
  Tests on paused tokio time with WP0's fixture probe and a temporary machine root:
  `machine::tests::a_real_probe_writes_the_facts_at_start_and_sends_them_before_the_load`,
  `changes_reported_together_are_read_once_and_sent_at_once`,
  `a_change_during_a_read_gives_one_more_read`,
  `the_load_goes_every_30_s_with_whether_a_build_slot_is_held`,
  `a_plan_is_written_whole_for_a_real_probe_only`,
  `a_read_past_its_deadline_is_tried_again_with_the_next_load` (at start and after a change),
  `a_failed_write_is_tried_again_with_the_next_load`,
  `facts_the_queue_refuses_go_again_with_the_next_load` and
  `the_component_ends_when_its_effects_close_and_stops_watching`. Still open in acceptance 14: the
  audio endpoints and execution providers joined into the facts over the machine link, the
  benchmarks and `bench.jsonl`, `CoreConfig.machine` at start, the CPU busy figure's table test in
  `eileen-shell-win`, `eileen doctor machine`, wiring in `eileen-cli`, and the owner's PC checks.
- `wp2/machine-bench` (feature, W2, toward acceptance 14): the machine profile runs `DiskRead` on
  `MachineCmd::Bench`, a sequential read of up to 64 MB of the installed model file the composition
  root names in `MachineProfile::disk_read_file`, timed on the component's clock, stopping at 10 s
  or at shutdown, and sends it as `MachineEvent::Bench`. Each kind a command names runs once, so a
  command holds the component's queue for at most one read. The conditions are the last load's CPU
  busy figure (dropped when a load fails), the newest power state from the facts or a load, a
  fresh available memory reading from a `SystemMemory` source of the profile's own (each reading
  moves the paging counter the sampler keeps), and Eileen's version. A missing, unreadable or
  empty file, or a read the clock could not time, gives `BenchResult::Failed` with a reason in
  Eileen's own words and never the path; the speech kinds are answered `Failed` until the machine
  link forwards them. Built with `Probing::Real` the profile keeps `machine/bench.jsonl`, one
  `MachineBench` per line, ordered by time, the last 20 of each kind: results wait in a list of at
  most 64, and each attempt takes `machine/bench.lock` without waiting, reads the file again (at
  most 1 MB; a line that does not parse is dropped), adds them and writes it whole, so two
  runtimes keep each other's lines; a busy lock or a failed read or write leaves them for the next
  load. A failure, or a result whose conditions were not all known, is sent but not kept, so it
  never stands in for an earlier good result. Built with `Probing::Fake` it writes nothing. The
  read goes through the OS cache, so a file read moments before reports the cache's speed; an
  uncached read needs a platform call, which waits for a platform trait. `eileen-runtime` now
  depends on `serde_json` outside its tests, and `BENCH_FILE`, `MachineProfile::memory` and
  `MachineProfile::disk_read_file` are new public items. Tests:
  `machine::bench::tests::disk_read_reads_at_most_64_mb_and_reports_mb_per_second`,
  `disk_read_fails_in_its_own_words`, `the_benchmarks_file_keeps_the_last_20_of_each_kind`,
  `results_wait_while_another_runtime_holds_the_file_and_keep_its_lines`,
  `a_result_that_could_not_be_written_goes_with_the_next_attempt` and
  `machine::tests::disk_read_runs_on_request_and_only_a_real_probe_keeps_what_it_could_measure`.
  Still open: forwarding the speech kinds as `SpeechCmd::Bench` and turning `VoiceEvent::Bench` and
  `Providers` into `MachineEvent`s over the machine link, reading the latest result per kind, the
  facts and the plan into `MachineStart`, an uncached read, `eileen doctor machine`, and the
  composition root's wiring in `eileen-cli`.
- `wp2/doctor-machine` (feature, W2, toward acceptance 14): `eileen doctor machine` prints the
  facts (the processor with its maker, core classes and instruction sets, the adapters, memory,
  the data volume, power, the audio endpoints by form and connection, the monitors), the plan
  with its class, summary, usual memory, budget and each row's value, source and reason, the
  staged and paused items, and the newest benchmark of each kind in the order of section 2.16's
  table, from `machine/facts.toml`, `machine/plan.toml` and `machine/bench.jsonl` under the
  machine root, with no connection to Eileen. A missing file gives a sentence saying when Eileen
  writes it; a file that is not a regular file, cannot be read, is past 1 MB, is not text or does
  not parse is named with what is wrong, never quoting it, and a plan in another format says
  which. Strings from the files go through `eileen_contracts::desktop::sanitize`, with line
  breaks made spaces, and stop at 120 characters; the `Personal` names (audio endpoints, the
  largest other program) are left out, since a report is often pasted into a bug report, where
  the HUD's machine panel shows them. `--bench` says it is not built yet, because it runs
  `eileen-speech.exe bench`. `DoctorCheck` is now `Copy`, and `CliError` gains `NoMachineRoot`
  and `DoctorOutput`. Tests:
  `cli::machine::tests::a_machine_root_with_no_files_says_what_is_missing`,
  `the_report_gives_the_facts_the_plan_with_its_reasons_and_the_newest_benchmarks`,
  `damaged_files_are_named_without_quoting_them`, `text_from_every_file_is_cleaned_and_bounded`
  and `numbers_and_times_read_plainly`, with `eileen-cli`'s `it::commands` moving `doctor machine`
  to the built forms. Still open: `--bench`; the report with Eileen running, which needs
  `eileen run` to wire the machine profile (the composition root in `eileen-cli`) and the core to
  send `MachineCmd::WritePlan` with each plan (WP1).
- `wp2/store` (feature, W2, toward acceptance 7): `eileen_runtime::store::Store`, the component
  that claims `EffectFamily::Persist`, opens `eileen.db` in the data directory with WAL,
  `synchronous = NORMAL`, `secure_delete` and a 2 s busy deadline, refuses a file from a newer
  Eileen before writing anything to it, runs the migrations it lacks by `user_version`, each in
  an immediate transaction, sends `StoreEvent::Loaded` with every job and the newest settings
  version, and writes each `Record`: `jobs`, `events` (with the run's session, `seq`, time and
  `TraceCtx` columns), `approvals`, `journal`, `settings_versions` and the one `plan_usage` row,
  each row whole as JSON beside the columns a query or purge selects on, with every string of
  it through the runtime's `Redactor` and its numbers kept, since Eileen's own times pass the
  card rule. `Record::PurgeJobs` removes the jobs' rows from `jobs`, `events`, `approvals` and
  `journal` and every event of the turns in one transaction, checkpoints the WAL with
  `TRUNCATE` and sends `StoreEvent::Purged` with the rows removed; when another connection
  holds the checkpoint back, the report waits and the checkpoint is tried again every second.
  An event that names a job only in its body is found by the purge too. SQLite runs on the
  blocking pool, one batch of up to 256 records at a time in one transaction that takes the
  write lock first, while the component keeps taking effects into a queue of at most 4,096
  records (bus events dropped first past it, never a purge); a batch that does not commit goes
  back whole and is tried again within a second, a record that fails alone is logged once and
  dropped (a purge goes back), a database that does not open stores nothing for the run while
  the effects are still taken, a refused input goes again within a second, at most 8 waiting,
  never dropping `Loaded`, and at shutdown it takes the effects until they close, writes every
  record it holds and closes the database within 4 s (a report still owed then is lost with the
  run). `eileen-runtime` now depends on `rusqlite` (bundled SQLite, which section 3.1 and
  check 24 allow only in this module). Tests:
  `store::db::tests::a_new_database_is_wal_with_secure_delete_and_every_table`,
  `each_record_lands_in_its_table_and_an_upsert_replaces_its_row`,
  `the_jobs_and_the_newest_settings_version_load_after_a_restart`,
  `a_newer_eileens_database_is_left_untouched`, `no_secret_reaches_any_row`,
  `eileen_s_own_times_stay_while_the_text_around_them_is_redacted`,
  `a_purge_removes_the_jobs_and_turns_rows_from_the_file_and_its_wal`,
  `a_purge_whose_checkpoint_a_reader_holds_back_is_reported_once_it_lets_go`, and
  `store::tests::the_store_loads_at_start_then_writes_each_record_and_reports_a_purge`,
  `records_sent_while_sqlite_waits_on_a_lock_are_taken_and_all_land`,
  `shutdown_writes_every_record_still_queued`,
  `a_purge_a_reader_holds_back_is_reported_once_the_reader_lets_go`,
  `records_and_a_purge_another_writer_keeps_out_land_once_it_lets_go`,
  `a_refused_loaded_goes_again_a_second_later`,
  `a_database_that_does_not_open_stores_nothing_and_keeps_taking_effects` and
  `past_their_limits_the_queues_drop_bus_events_and_reports_before_jobs_purges_and_loaded`.
  Still open: retention (30 days of events and approvals, `wp2/store-retention` below), the
  memory samples table, rewriting the log files after a purge when `logging.include_personal`
  is on, a purge report owed across a restart, and the composition root's wiring.
- `wp2/store-retention` (feature, W2, toward acceptance 7): the store keeps events and
  approvals 30 days (section 2.15). `Store.clock` is the wall clock it measures by. Once the
  database has opened and then every hour, `Database::prune` removes events older than 30 days
  by `at` and approvals by `asked`, at most 1,000 of each per transaction, oldest first, and
  only while no record waits, so writes come first; a call that reaches its limit is followed
  by the next as soon as the records allow. Once none is left it empties the WAL with
  `TRUNCATE`, and when a reader holds that back the next prune tries again, so the old rows
  leave the file too, as after a purge. Jobs, the journal, settings versions and plan usage
  are kept. A refused input now waits for the resend's second however often the component
  wakes meanwhile, since the prune wakes it right after the open. The age is by the wall
  clock, so a forward jump of the PC's clock removes what it skips over. Tests:
  `store::db::tests::a_prune_removes_old_events_and_approvals_a_limit_at_a_time_from_the_file_and_its_wal`,
  `old_rows_a_reader_holds_in_the_wal_leave_it_at_the_next_prune_once_it_lets_go`,
  `store::tests::events_and_approvals_past_30_days_go_once_the_store_opens_and_then_every_hour`
  and `past_a_thousand_old_events_the_next_prune_follows_at_once`.
- `wp2/path-classes` (feature, first part, toward acceptance 10): `eileen_runtime::paths::classify`,
  the pure class step of section 2.12 for one path, given the path as Windows reads it and its
  final path, against a `PathScope` of the job's folders, temporary folders, git and common
  directories, snapshot, data folder, toolchains, credentials and browser profiles. The classes
  go in the section's order on the final path; `GitInternals` is a flagged path inside the
  job's folders or any path inside the job's git directories, and a flagged path elsewhere keeps
  its class with `git_component`. `paths::is_dotgit` is git's `core.protectNTFS` rule plus both
  NTFS short names, over every component of both strings, and an ancestor the caller found to
  hold a git directory flags the path too. Every doubtful match errs strict. The classes that
  can give a lower tier than `Elsewhere` (job folders, temporary folders, git directories, the
  snapshot, toolchains) match only a drive path by component ignoring ASCII case, never a
  share, and a path that matches a git directory or the snapshot only broadly is `Unknown` or
  `EileenData`, never the job folder around it. Credentials, browser profiles and the data
  folder match drive or share paths with each component cut at its colon, trailing dots and
  spaces dropped and case folded by Unicode's simple mapping, as NTFS does. A final path with a
  `.` or `..` component or an odd root is `Unknown`, and so is every path while a scope entry
  is not a full drive or share path (`PathScope::problem`), but tier 3 is tried first in both
  cases: a path in a credential, browser-profile or data folder, with its dots applied or up to
  the first of them, keeps that class, and a broken entry in one of those lists gives every
  path its class. The tables are the research note's rows (case, trailing dots and spaces,
  short names, stream suffixes, the junction rows r58, r60, r62 and r63, look-alikes), the
  class order, the doubtful spellings and overlapping folders. The `windows_path` fuzz entry
  now also checks that ASCII case never changes a class, a dot component never gives a class
  below tier 3 other than `Unknown`, a share never takes a drive-only class, and a trailing
  dot, space or stream on the last name never clears `git_component`, leaves tier 3 or gives a
  lower class; five class seeds go with it. Tests:
  `paths::tests::every_spelling_that_reaches_dotgit_is_one_and_lookalikes_are_not`,
  `the_research_rows_take_the_class_the_note_gives_them`,
  `the_classes_go_in_section_2_12s_order_on_the_final_path`,
  `folders_compare_by_whole_component_ignoring_ascii_case_and_prefixes`,
  `a_doubtful_spelling_takes_the_stricter_class`,
  `overlapping_folders_take_the_first_class_in_the_order`,
  `a_git_directory_found_above_the_final_path_counts_as_a_dotgit_component`,
  `a_scope_entry_that_is_not_a_full_path_makes_every_path_unknown_below_tier_3` and
  `fuzz_entry::tests::each_class_seed_takes_the_class_it_was_written_for`. Still open: making
  the two strings through `PathProbe` (variables, the working folder, `full_path`, the
  allow-list, mapping this machine's shares to their drive, `final_path`, hard links with the
  strictest class, the git-directory test), `runs_code` and `opens_web`, the `Notes` class
  after WP7's amendment of D77's shapes, the `PathFact`s of each `PreToolUse`
  request once `wp2/hook-endpoint` lands, and `WinPathProbe`'s tests over real files. By the
  section's order a job folder that holds Eileen's data folder (an in-place job in the user's
  profile) would make that data the job's folder; whether such a job may start is not decided.
- `wp2/path-classes`, the second part (feature): `paths::place` makes the two strings through
  `PathProbe`. A path argument is placed as written and, when it names `%VAR%`, `$env:VAR`,
  `${VAR}`, `$VAR` or starts with `~`, expanded against the worker's environment too, an
  unknown variable giving `Unknown`. A relative path joins the tracked working folder, a rooted
  one takes its drive, and a drive-relative or empty one is `Unknown` unprobed. `full_path`
  runs on all but a `\\?\` or `\??\` path; a UNC path in any spelling goes to `share` and is
  `Elsewhere` for another machine, `Unknown` for another share of this one, and the local path
  for an administrative drive share, never opened as a share. Anything off the allow-list is
  `Unknown` unopened, and so is a spelling `full_path` and the opening tool could read as two
  files: a component ending in a dot or a space (which `full_path` drops and Node keeps), and
  under `\\?\` or `\??\` a slash, an empty component, `.` or `..` (which Node normalises
  before adding the prefix, while Windows takes them as written). `final_path` follows, then the
  git-directory test on the final path's existing part and every folder above it (one that
  holds `HEAD`, `objects` and `refs`; more than 64 components is `Unknown`). An existing file's
  other hard-link names (more than 8 is `Unknown`) and a `.lnk` file's stored target are placed
  too, one level deep, each as its own name, so a call passes only when every name does. Any
  probe error or passed deadline is `Unknown`, and so is every call past 512 for one argument,
  which with each call's deadline bounds the whole placement. A relative or driveless path is
  placed against the tracked working folder, so that folder must be the one the session's tools
  resolve against, and Grep over a folder is placed at the folder only. `place::tool_facts` turns a built-in tool's
  call into its `PathFact`s: `file_path` for Read, Write, Edit and MultiEdit, `notebook_path`
  for NotebookEdit, and `path` for Grep and Glob, the working folder when absent. The
  `windows_path` fuzz entry now also places its bytes over a probe in which every allowed
  path exists, and checks that a path is always placed somewhere and nothing off the
  allow-list is opened; five placement seeds go with it. `WinPathProbe` must answer a
  directory's `link_names` with its one name, or every Grep of a folder is `Unknown`. Tests:
  `paths::place::tests::a_relative_or_rooted_path_is_placed_from_the_working_folder` and the
  sixteen others in that module. Still open: attaching the facts to each worker `PreToolUse` in the
  loopback server, with each session's scope, working folder and environment kept beside its
  tokens; `runs_code`, `opens_web` and the `Notes` class.
- `wp2/path-classes`, the third part (feature): the facts reach the core. `Sessions::open`
  takes the session's `paths::place::Grounds` (its working folder, its environment and its
  job's `PathScope`) and keeps them beside its tokens until `close`; `Sessions::hook_session`
  reads the role and grounds together with the token check, so a session closed and opened
  again cannot change the grounds a request is placed against. `Loopback::new` takes the
  `PathProbe` it places through. A worker's or the librarian's `PreToolUse` for a tool with a
  path argument has its `PathFact`s placed on the blocking pool (`place::tool_facts`, one second
  for each probe call) and sent in place of any the body carried. At most eight placements run
  at once (`Limits::placing`), a call past that is denied as busy, and one not ended by the
  answer's deadline is denied before the core sees it and fails its next probe call, so none
  outlives its request by more than one call. The caller check on the blocking pool now ends
  within the read deadline too. A tool with no path argument, such as Bash, is sent with none
  and is never probed. Tests:
  `loopback::server::tests::a_worker_s_read_reaches_the_core_with_its_path_placed` (its class
  is `JobFolder`), `a_call_whose_paths_are_not_placed_in_time_is_denied_before_the_core`,
  `a_call_past_the_placing_limit_is_denied_unprobed`,
  `a_tool_with_no_path_argument_reaches_the_core_unprobed` and
  `sessions::tests::a_closed_session_s_tokens_open_nothing_and_it_can_open_again`. Still open:
  building each session's `Grounds` from its spec in `eileen-cli` (with `wp2/s1-live`), and
  `WinPathProbe` (W1 order item 5b), without which no Windows build can place a path.
- `wp2/path-probe-win` (feature, W1 order item 5b): `WinPathProbe` in `eileen-shell-win`,
  the first unsafe code there, in its private `ffi` module. Each call that opens a file takes
  the path's full path again and checks the allow-list on it (a `\\?\` or `\??\` path as
  written, so `GetFullPathNameW` never reads `\??\` as driveless), then opens under `\\?\` so
  no component gets Win32's DOS device or trailing-dot rules. A drive letter or volume name
  is entered only when `QueryDosDeviceW` says it names a local disk volume
  (`\Device\HarddiskVolumeN`): it is a name in the user's own device map, which any process
  of the user can point at a share or the pipe file system without privilege, so a mapped
  network drive is refused unopened and a substituted drive is followed like a junction.
  `final_path` walks from the root one component at a time with `FILE_FLAG_OPEN_REPARSE_POINT`, reads each symbolic
  link's or junction's target with `FSCTL_GET_REPARSE_POINT`, refuses a target off the
  allow-list, an absolute target not under `\??\` and any other name-surrogate reparse
  point, and goes on along the target
  (a relative target applied as Windows applies it, `..` leaving a folder); at most 63 links
  and 1,024 opens a walk. Only then does it open the deepest existing part for
  `GetFinalPathNameByHandleW`. `link_names` and `short_path`, whose Win32 calls follow
  links, take only a path the walk finds unchanged, with no link, substituted drive or
  missing part. `link_names` reads `FindFirstFileNameW` names (at most 64)
  when the link count is above one, a folder answering its one name; `share` reads this
  machine's names once and a share's type with `NetShareGetInfo` at level 1, which answers
  for one share what section 3.4's `NetShareEnum` would; a loopback address counts in every
  form Windows reads one (`127.1`, `0x7f.1`, `[::1]`, `0--1.ipv6-literal.net`). Deadlines are
  kept on the probe's clock between opens. `shortcut_target` and `handler` answer
  `Unavailable`, so a `.lnk` path stays `Unknown`, until the shell's COM thread exists.
  Tests over files, folders, hard links and junctions in a scratch folder, Windows only:
  `paths::tests::a_junction_is_walked_to_its_target`,
  `a_junction_to_a_share_or_a_pipe_is_refused_unopened`,
  `a_junction_that_leads_to_itself_is_refused`, `a_file_with_two_names_answers_both`,
  `a_drive_letter_is_entered_only_when_it_names_a_local_volume` and thirteen others. Still
  open: the COM thread with `shortcut_target` and `handler`; acceptance 10's tests in
  `eileen-cli` over the runtime and this probe together; and fuzz targets for the probe's
  parsers of reparse data and host names, which need them moved out of the Windows-only crate
  to run under cargo-fuzz on Linux. Proposed for an amendment of section 2.12: the allow-list
  admits a drive path only when its drive names a local volume, which is what the probe now
  does and what keeps a mapped drive from starting an SMB connection.
- `wp2/run-root` (feature, the first part of W1 order item 13, `wp2/s1-live`): `eileen run`
  starts. `eileen_runtime::cli::run` finds the data folder (the resolver `incident show` used,
  now shared), starts tracing with its files in `<data>\logs`, builds the process's tokio
  runtime, mints the run's `sess_` id and the core's seed from the OS's random generator, and
  runs the `Driver` until Ctrl+C or a component's failure ends it. The composition root now
  supplies more than the components: `eileen_cli::wiring::wire` gets the run's arguments and a
  `Root` (the data folder, the session id and the trace guard's `Redactor`, which the harness
  needs in a later part) and returns the core's configuration, its ports (`SliceResolver`, the
  dictation cleaner, the settings validator and the skill engine) and the components. On Windows
  `CoreConfig.local_time` comes from the zone reader of `wp2/shell-local-time`, with a
  `local_time.unread` warning and UTC when it fails. The first Ctrl+C triggers the run's
  `Shutdown`, so the driver gives the components `Limits::stop_within` and aborts the rest; a
  second drops the run at once. Every step that can fail before the core runs is checked
  first and named in the error (`Eileen could not start: the data folder (...)`), so a run
  that cannot start starts no component; a panic in the core's step is caught, so the runtime
  still stops within 2 s and the last log lines are written. `--audio-source`, `--audio-sink`,
  `--stub-harness`, `--console`, `--test-harness`, `--muted` (the core starts unmuted until a
  run can start from a snapshot) and `--replay-models` (the responder reads no recording yet)
  now say they are not built rather than being ignored (`wp2/run-flags` builds all but
  `--test-harness` and `--replay-models`). If the OS will not deliver Ctrl+C,
  `signal.unheard` says so. Not handled yet: Windows' console close, log off and shut down
  events, which end the process without the driver's stop. Prior
  art read: Vector's `src/app.rs` (commit d34b1fc3b6), which prepares the process, starts its
  topology, waits on the first of a signal or a component's crash, and stops within a deadline,
  a second signal quitting at once. Eileen keeps the phases and the two signals; the deadline
  and the crash watch were already the driver's, so this part only joins the pieces, and the
  composition root gets what the runtime made instead of building beside it. Tests:
  `cli::process::tests::the_first_ctrl_c_asks_the_run_to_stop_and_waits_for_it_to_end`,
  `a_second_ctrl_c_drops_a_run_that_will_not_end`,
  `a_component_that_fails_ends_the_run_with_its_name_and_no_press` and
  `the_session_id_carries_the_wall_clock_and_the_random_bits`, and
  `cli::run::tests::a_flag_whose_part_is_not_built_is_refused_not_ignored`; in `eileen-cli`,
  `it::commands::eileen_run_wires_the_core_and_the_same_components` (now
  `eileen_run_wires_the_core_and_brings_the_servers_their_parts`) and
  `it::process::eileen_run_says_why_it_cannot_start`. Not here, in the next
  parts of item 13: the loopback, dispatcher and speech servers, the `SessionEndpoints`
  implementation over the registry, the harness wired with the `Redactor`, the stub scenario in
  CI and the live run.
- `wp2/run-servers` (feature, the second part of W1 order item 13): `eileen run` makes the
  servers every Claude session reaches before any component starts. `eileen_runtime::cli::servers`
  binds the loopback listener, makes the session registry over its port and this run's
  dispatcher pipe (`eileen-dispatch-<session>`), the loopback server and the dispatcher over
  that one registry, the owner's pipe (`eileen-dispatch-owner`), a fresh owner token and the
  core's tools; callers are checked against the run's `Jobs`, which `Root` now carries with the
  process's clock. `wire` runs inside the process's runtime, since a pipe needs one, and may
  fail: a port or pipe that cannot be made, or a second Eileen holding the owner's pipe, ends
  the run at its start with the part named and no component started. Where the OS has no pipes
  for Eileen (macOS today), the run logs `dispatcher.unserved` and serves the hooks without a
  dispatcher, as section 3.3.8 says. The shim the dispatcher admits is `eileen-shim` beside the
  process's own image as the OS names it (`Peer::image`), the spelling the caller check reads.
  The runtime also gives the composition root `NoProbe` and `NoOrigins` for what is not wired
  yet: `eileen-cli` passes `WinPathProbe` on Windows and `NoProbe` elsewhere (so every path a
  worker names is unknown and never allowed, until WP10), and `NoOrigins` everywhere, so every
  call from a session Eileen started is refused until the harness reports what it sent. Prior
  art read: Vector's topology (`src/topology/running.rs`, `start_init_validated`, commit
  d34b1fc3b6), which builds every piece, listeners bound, and runs the health checks before
  any task starts. Eileen does the same and makes the one registry both servers share in the
  same place, so neither can hold a registry the other does not see. Tests:
  `cli::run::servers::tests::os::the_servers_share_one_registry_and_a_second_owner_pipe_is_refused`
  (Windows and Linux, in a copy of the test binary with a runtime folder of its own),
  `an_os_with_no_pipes_serves_the_hooks_and_no_dispatcher` (elsewhere),
  `the_shim_is_the_executable_beside_eileen`, and in `eileen-cli`
  `it::commands::eileen_run_wires_the_core_and_brings_the_servers_their_parts`. Not here: the
  `SessionEndpoints` over the registry and the harness, the harness entering its sessions in
  the run's `Jobs` (which must come before the owner's token file, since the owner's pipe
  admits a caller outside every job), the origins the harness reports, the owner's token file
  for `--role session`, and the speech pipe.
- `wp2/run-wide-folders` (feature, a part of W1 order item 13): the run-wide lists of section
  2.12's `PathScope`, which the harness's `SessionGrounds` leaves to `eileen-cli`.
  `eileen_runtime::paths::wide::RunWide::read` takes the process's environment as a function and
  lists, as Windows lays them out, the credential stores (the profile's `.ssh`, `.gnupg`,
  `.aws`, `.azure`, `.kube`, `.docker`, `.git-credentials`, `.config\git\credentials`,
  `.netrc` and `_netrc`, `.npmrc`, `.pypirc`, `.vault-token`, `.terraform.d`, `.terraformrc`,
  `.config\gh`, `gcloud` and `op`, cargo's credentials, the Claude and Codex CLIs' credential
  files; roaming `GitHub CLI`, `gcloud`, `gnupg`, `terraform.d`, `terraform.rc` and the DPAPI,
  Credential Manager and certificate folders; local `Credentials`, `Vault` and
  `.IdentityService`), the browser profiles (every Chrome and Edge channel, Chromium, all of
  `BraveSoftware`, Vivaldi, Firefox's roaming and local folders and the Store package's, Opera),
  and the toolchains (cargo's `registry` and `git`, rustup's `toolchains`, npm's global
  `node_modules`, uv's cache). `HOME`, when it names another folder than `USERPROFILE`, gets
  the profile's list too. A tool's own variable (`GH_CONFIG_DIR`, `GNUPGHOME`,
  `AWS_SHARED_CREDENTIALS_FILE`, `AWS_CONFIG_FILE`, `AZURE_CONFIG_DIR`, `DOCKER_CONFIG`,
  `CLOUDSDK_CONFIG`, `GOOGLE_APPLICATION_CREDENTIALS`, `TF_CLI_CONFIG_FILE`, `CARGO_HOME`,
  `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `XDG_CONFIG_HOME` and the list `KUBECONFIG`) adds its
  credential folder or files beside the defaults, and moves a toolchain (`CARGO_HOME`,
  `RUSTUP_HOME`, `NPM_CONFIG_PREFIX`, `UV_CACHE_DIR`) to where it points. A variable that is
  unset where a list needs it, or not a full path, gives no entry and is named in `unread` for
  the caller to log, since one entry that is not a full path would make every path `Unknown`
  or tier 3; a toolchain variable that is set but unusable lists nothing, not the default, and
  a toolchain folder that is a root or holds a profile folder or a tier 3 entry is left out
  and named, since it would lower every file under it. `finals` adds each folder's final path
  through the `PathProbe` beside the written one for the tier 3 lists and in its place for the
  toolchains, comparing by the broad rule so a `\\?\` answer is not listed twice, and counts
  in `unresolved` each folder it could not read or whose final path it could not take;
  `into_scope` puts the lists in a session's scope. Prior art read: nono's built-in policy
  (`crates/nono-cli/data/policy.json`, commit 2568fb93bb), whose `deny_credentials` and browser
  groups list these kinds of folders for macOS and Linux only, each by one spelling under the
  home folder; Codex's Windows sandbox (`windows-sandbox-rs/src/deny_read_resolver.rs`, commit
  bbbd405283) has no built-in list and reads only the user's own globs; Terraform's
  `config_windows.go` and GitHub CLI's go-gh `config.go` for where those tools read on
  Windows. Eileen takes nono's credential list, adds Windows's own stores and the vendor CLIs'
  credential files, lists a moved folder in both places, refuses a toolchain too wide to
  lower, and matches each folder by its final path as well as its spelling, so a junction to
  another drive does not hide a key folder. Tests: `paths::wide::tests` (seven, through
  `classify`). Not here: the call at start in `eileen-cli` and its log of `unread` and
  `unresolved`, the Arc browser (an MSIX package whose folder name carries a publisher hash),
  and Linux's names (WP10).
- `wp2/run-endpoints` (feature, a part of W1 order item 13): `eileen run` starts the harness
  over the servers' session registry instead of the idle stand-in. `eileen-cli`'s
  `wiring::endpoints::Endpoints` implements the harness's `SessionEndpoints` over
  `eileen_runtime::sessions::Sessions`: a session registers with the grounds the harness built
  (its folder, its environment with names in ASCII upper case, its job folders, temporary
  folders, git directories and snapshot) and the run's (Eileen's data folder and the run-wide
  lists), and each refusal of the registry is the harness's own. `wiring::harness` makes Eileen's
  data folder one string for both sides, a full path and on Windows its final path
  (`RunWide::data_folder`, which counts a folder it cannot read), so a session's own folders,
  which the harness builds from it, never read as Eileen's data; it reads the run-wide lists once
  at start on Windows and logs `paths.partial` when it could not use a variable or read a
  folder. It builds the `HarnessConfig` from that folder, `eileen-shim` beside `eileen`
  (`eileen_runtime::cli::shim_path`, the same path the dispatcher admits), the `claude`
  executable `locate_claude` finds from the process's `PATH`, `%APPDATA%` and profile, and the
  process's environment; a shim or CLI that cannot be found is left empty, which the harness
  refuses at a session's start, and `harness.unset` names it. No brain yet. `wire` now makes
  the servers first, since the harness registers in their registry; `wiring::core` and
  `wiring::components` take the models component. Tests:
  `wiring::endpoints::tests::a_session_registers_with_its_own_grounds_and_the_runs_folders`,
  `the_registrys_refusals_are_the_harnesss_and_a_closed_session_opens_again`,
  `a_failed_random_generator_is_the_harnesss_random_refusal`,
  `paths::wide::tests::the_data_folder_is_its_final_path_or_as_written_and_counted`, and in
  `eileen-cli` `it::commands::eileen_run_wires_every_component` and
  `the_harness_is_configured_from_the_run_and_the_environment`. Not here: the brain's models
  resolved at start (`models::resolve`, then `BrainSetup`), the harness entering its sessions
  in the run's `Jobs` before any owner's token file exists (until then the dispatcher refuses a
  session's shim, which is in no job of the run), the registry `PATH` and the toolchain folders
  of `HostEnv`, the origins the harness reports, and one time limit over all the start's
  final-path reads (each has its own).
- `wp2/jobs-debug` (fix, after `wp2/supervisor-callers`): the registry of jobs prints as
  `Jobs { .. }`, none of its entries and without taking its lock. The harness's config and
  each session's files are about to hold the run's registry (`wp3/session-jobs`), so a
  derived `Debug` would have printed every other session's id and its job's handle wherever
  either was printed; a `Child`, which holds its entry, printed them too. `ChildSpec` already
  printed only whether it held one. Test:
  `eileen-supervisor::tests::jobs::the_registry_prints_none_of_its_entries`.
- `wp2/run-brain` (feature, a part of W1 order item 13, after `wp2/run-endpoints`,
  `wp3/model-list` and `wp3/session-jobs`): `eileen run` gives the harness the run's registry
  of jobs and its brain and model names from the same `routing` the core runs with.
  `wiring::core_config` makes the core's configuration before the harness, `wiring::models`
  and `harness::component` take its `routing`, and `wiring::core` takes the configuration.
  `harness::brain` builds the `BrainSetup` (`routing.brain` for the primary and its spare,
  `routing.fallback_brain` for the fallback only when its route or model differs, as section
  2.3 keeps one), `HarnessConfig.models` is `routing.models`, `claude_version` is the located
  CLI's (so resolved ids are kept per version in `run/models.json` when the install layout
  records one, and for the run only otherwise), and `HarnessConfig.jobs` is `Root::jobs`, so
  each session's process enters the registry the hook server and the dispatcher check callers
  against. The harness resolves a name when the first session naming it starts, so `eileen
  run` never waits on the CLI. The core and the harness cannot disagree on the brain: the core
  names no model (`BrainCmd::Start` carries a slot only) and ignores the model `Ready` reports.
  With the CLI present the primary brain now starts with the run. Where the OS serves no
  dispatcher (macOS), its shim answers the CLI with no tools, so the brain is ready with none.
  With no CLI, or a name that never resolves, each start fails with `worker.fault` and the core
  restarts it after its backoff (1 s doubling to 60 s); with the CLI present that starts the
  CLI for its model list about once a minute. Tests:
  `it::commands::the_harness_is_configured_from_the_run_and_the_environment` (a routing of its
  own) and `it::commands::the_brain_is_the_routings_and_a_fallback_only_when_it_differs`
  (model and route). Not here: a pause before the harness asks the CLI again after a failed
  resolution, one shared "the fallback differs" check in `eileen-contracts` for the core's
  later stall rule, settings loaded from the config file (the defaults until then), and the
  origins the harness reports.
- `wp2/run-origins` (feature, a part of W1 order item 13, after `wp2/run-brain` and
  `wp3/session-doing`): `wiring::server_parts` makes one `eileen_harness::Doing` with the
  dispatcher's `Origins` over it, and `wiring::wire` gives that record to the harness, which
  writes it. So an addressed brain turn's `jobs_dispatch` and `jobs_control` reach the core with
  the turn and its authority, where every session's call was refused before. A worker's calls
  are still refused: this build serves no worker's tool yet. `NoOrigins` stays for the runtime's
  own tests. A call an interrupted turn made just before its `result` is refused by its own id where
  the CLI sends one (`wp3/late-calls`). Left, before the first live run: the record of what the
  real CLI does there (WP3 acceptance 3), and a late call with its id in the stub scenario,
  since no test covers the one line of `eileen-cli` that hands the id on. The path from a CLI's call to the core will be covered by the stub scenario
  in CI. Test:
  `it::commands::the_harness_is_configured_from_the_run_and_the_environment`.
- `wp2/run-speech` (feature, a part of W1 order item 13, after `wp2/speech-transport` and
  `wp2/run-brain`): `eileen run` starts `eileen-speech` and gives the audio component its
  connections. `eileen_runtime::cli::speech` makes the run's speech pipe
  (`eileen-speech-<session>`) before any component starts, with the sidecar component and the
  `eileen-speech` beside `eileen` as both the program started and the one image admitted.
  `eileen-cli`'s `wiring::speech` implements `SpeechTransport` over `Connections`: a wait ends at
  its deadline, or with `Shutdown` once the sidecar component has ended; one dropped before its
  end has taken no connection; `close` drops the connection and nothing else.
  - **What does not stop a run.** Where the OS has no pipes (macOS), the run logs
    `speech.unserved` once and has no speech. A missing `eileen-speech` is reported to the core
    as `Exited` at each start, which the core tries again at most 60 s apart, so one installed
    later is found; the log warns once until a start works. A pipe that cannot be made for any
    other reason, a taken name included, ends the run at its start (section 6.4, "fails closed").
  - **Secrets.** `speech::Setup` takes the run's redactor, and each process's token is
    registered with it for as long as the process lives, as `Root::redactor` asks.
  - **Read.** Wyoming Satellite (`wyoming_satellite/satellite.py`, commit 7a3ba2bc23) and its
    client (`wyoming/client.py`, commit 25b6a6286a), Home Assistant's Wyoming satellite
    (`homeassistant/components/wyoming/assist_satellite.py`, commit 5532f00772) and Pipecat's
    local transport (`src/pipecat/transports/local/audio.py`, commit f5ebf3e39d, which opens
    the devices in its own process, so it has no helper to follow). Ideas only; no code was copied.
  - **Taken.** The audio loop outlives its helper and takes the next connection by itself, and
    a connection is closed explicitly at the end: Home Assistant's comment says one left to the
    garbage collector kept satellites from connecting again.
  - **Better here.** Those loops connect with no deadline unless one is set, each decides its own
    retry after a fixed sleep, and Wyoming Satellite logs an exception at every failed retry.
    Here each wait has a deadline, only the core restarts the process, with a backoff, and a
    failure that repeats is said once.
  - **Tests.** `wiring::speech::tests` in `eileen-cli` (five, over the runtime's own component);
    in `eileen-runtime`, `speech::tests::starting::a_missing_executable_stops_nothing_and_is_said_once`,
    `speech::tests::starting::a_process_s_token_is_a_secret_of_the_log_for_as_long_as_it_lives`,
    `cli::run::speech::tests::an_os_with_no_pipes_runs_without_speech_and_says_so_once` (off
    Windows and Linux), and the taken pipe name in `cli::run::servers::tests::os` (Windows and
    Linux).
  - **Not here.** Capture and playback: `AudioConfig` still has no microphone or speakers, since
    no endpoint source or sink exists yet (WP4). The models: `eileen-speech` without `--stub`
    says it is not built and exits, so until WP4's speech series lands the core starts it again
    at most once a minute. A flag of `eileen run` that gives the speech process its transcript
    stub, for `wp2/s1-live`, whose scenario is also the first test of a real connection through
    `cli::run::speech::speech` itself: `speech::tests::os` proves the same path with a `Setup` of
    its own, so a launch given another `Jobs` or pipe name here would pass today's tests. The
    machine link's channels (section 6.6).
- `wp2/shell-win-component` (feature, a part of W1 order item 13, after `wp2/shell-hotkey`):
  `eileen run` on Windows starts the tray and the mute hotkey, so a spoken mute can be undone by
  hand. `eileen_shell_win::component` is the real component, with the same `ShellConfig` and no
  change in `eileen-cli`.
  - **Where the rules live.** In `eileen_platform::shell_component`, over any `ShellHost`, so every
    OS compiles and tests them; `eileen-shell-win` brings the host (`WinShell`), the thread and the
    log. `eileen-platform` may use `eileen-stdx` only for its fakes and knows neither tracing nor
    tokio (section 3.1), so the caller hands it `spawn_named` and the function that logs, and it
    waits with a condition variable. It is a new module in a WP0 crate, as `chord` was.
  - **What it does.** One thread (`eileen-shell-run`) opens the shell, makes its blocking calls and
    drops it. Presses and clicks go from the shell's own thread straight to the core's input queue,
    `ToggleMute` when a device made them and `SetMute(true)` when nothing vouches for them. A
    device's press toggles only when the core last said it was muted, and before that, or at "not
    muted", it is `SetMute(true)`: another mute, a spoken one say, can reach the core first, and the
    driver holds the snapshot that tells of it for up to 100 ms, so a toggle meant to mute could
    open the microphone. A quick second press, made before the core answers the first, mutes too:
    once the core takes a toggle, no press toggles until a snapshot changes the mute, or a keep
    (30 s) passes without one, and a drawing after that has shown the mute for 1 s, since a mute
    from elsewhere (a program, the HUD, the CLI) can come between, held and merged with the
    answer, and a second toggle would undo it unseen. A snapshot that leaves the mute as it was
    answers nothing: a toggle always changes the core's mute, so it is one made before the core
    read the press (the core sends one for every change of jobs, speech or hints) or one merged
    with another mute. The keep draws the tray anyway, so the host vouches for what it shows; it
    rests on the core reading its queue well within 30 s. The lasting fix is an answer that names
    the press it answers, a contract amendment. One the
    full queue refuses is offered again every 20 ms, and judged again when it is: if
    the mute changed while it waited it goes on as `SetMute(true)`. Several that wait become one
    mute. The component claims `Notify` and `Hud`: the tray draws the mute of each snapshot that
    changes it, also of a core that starts again, and until the first one says "Eileen is starting".
    The tooltip names the chord only while it is registered.
  - **A press just after another mute.** A press goes on as a toggle only at a mute the tray has
    shown for 1 s (`REACTION`); before that, and while the tray cannot show it, every press only
    mutes, as `doubt.rs` already had it after a mute nothing vouched for. The user may say "Eileen,
    mute" and reach for the hotkey as well, and their press, arriving just after the muted
    snapshot, would open the microphone. Each change of the mute is numbered, a drawing carries
    the number of the mute it was made for, and the second starts only when the shell answers that
    it drew that very mute. A drawing that was refused, that passed its 5 s deadline because
    Explorer hung, or that answers after the core unmuted, or unmuted and muted again, starts none,
    though the icon was red throughout; a press that waited in Windows' queue while the shell
    thread drew is still in time, however long the drawing took, and the next drawing that works
    starts it, at the latest at the next keep (below). A press tells nothing of what the user saw,
    not even a press of their own: the earlier rounds let one count, and each time another order
    of snapshots, drawings and presses turned a press meant to mute into an unmute, the last with
    a press made just before a spoken mute the tray never showed. So the rule is now one fact,
    and `tests::orders` plays every order of up to 6 steps, from nothing and from a mute the user
    knows, with a queue that fills up and empties, a mute from elsewhere whose snapshot is held
    and a snapshot made before the core read a press among them (about 2.2 million scripts, no
    clock), against it, judging a press that waited when
    the core takes it. Beside the desk it plays the core's own mute: a toggle the core takes while
    it is muted must undo the very mute the user saw. The fifth round's check found
    that hole: a press held by a full queue while the core unmuted and muted again went on as a
    toggle. A `SetMute(true)` from the shell, a posted message nothing vouched for, is no
    press either; `doubt.rs` judges the same by the press's own message time, and both stay.
    **What it costs:** someone who says "mute" and within that second presses on purpose to unmute
    stays muted. They hear nothing, the icon stays red, and a press a moment later unmutes. While
    the icon cannot be drawn, the hotkey only mutes: a refused drawing, or a shell found gone,
    forgets the mute the tray showed, even one the user knew, so a drawing that works and 1 s more
    come first, and the tray is asked for again every 30 s; the log then reports the hotkey as `Way::MutesOnly` ("it mutes, and unmutes once
    the tray shows the mute"), not as ready. One press more is the smaller mistake: the other is a microphone that is on while
    they believe it is off.
  - **Kept alive.** A hotkey or a tray that is refused stops neither the other nor the run. Every
    30 s a refused hotkey is asked for again, so a chord another app gives back returns by itself,
    and the tray is drawn again. News does not put this off: the stamp of the core's effects says
    when 30 s have passed since the first of them after the last keep, so a core that sends a toast
    every 20 s still gets one within 90 s. The component reads no clock of its own. A chord that is
    registered is not asked for again, not even after sleep or a restart of Explorer: Microsoft's
    page names no end to a registration but `UnregisterHotKey`, and neither PowerToys nor EarTrumpet
    does it. Not checked on a PC that slept.
  - **A shell that ends during the run.** Any program of the same user can post the note that ends
    the shell thread's loop, and the hotkey and the icon go with it. `WinShell` then answers `GONE`,
    since its command queue went too, at the latest when the tray is drawn again at the next keep.
    The component logs both ways as missing, drops the shell and starts another at once, so both
    are back within one keep: 30 s with nothing else going on, about 90 s at most when the core
    keeps sending news. A shell opened at the last keep or since that answers `GONE` is not started
    again until the next keep, whether it ended at its first drawing or after it, so one that keeps
    ending costs one start every 30 s and no more, however often the mute changes.
  - **An icon that was lost.** tray-icon 0.26.1 ignores a refused `NIM_ADD`, at first and on
    `TaskbarCreated`, so `set_tray` used to answer `Ok` with no icon on the taskbar, and after a
    refused add every later change failed. `set_tray` now writes the tooltip each time, which fails
    without an icon, and then makes the icon again. The timer of every second only waits for the
    taskbar, because tray-icon prints a line for each missing icon it removes.
  - **When it cannot start** (no window, no Raw Input, more than 5 s on a PC still busy with the
    sign-in), the log has one `shell.unserved` for each new reason, and again for an old one after a
    start that worked, the run goes on, and the shell
    is tried again every 30 s. Only a component thread that does not start is not tried again.
    `shell.mutes` says at start, and after each change, which of the hotkey and the tray work.
  - **At shutdown** the shell is dropped and the thread joined before the component ends. The thread
    begins no other call once told to stop. With a hung Explorer the call already under way waits up
    to 5 s and then the drop up to 5 s more, while the driver gives a component 5 s: it logs the
    component as aborted, and the icon can stay until Explorer notices that its process is gone.
  - **Missing contracts**, for amendments:
    - Quit. Section 2.9's menu has it, but `UserInput` has no such variant, `ComponentCtx` lets a
      component wait for the shutdown and not ask for it, and `Root` does not hand its `Shutdown` to
      the wiring. Until one does, the menu has no Quit item. Proposed: `UserInput::Quit`, answered
      by an effect the driver carries out as Ctrl+C.
    - Which mutes exist. No `Input` says it, so the core cannot refuse, or warn about, a spoken
      mute that nothing here could undo; only the log knows. Proposed: an `Input` with `Mutes`'
      two facts, sent where the component logs `shell.mutes`.
    - The mute beside a HUD. A family has one claimant, so once WP8's client claims `Hud` the tray
      needs another way to the mute, as WP10's record (point 34) also asks. That point's last
      sentence, "Until then Windows' tray says nothing of the mute", is no longer so: the tray
      follows the mute while nothing else claims `Hud`. The record is WP10's merged file, so the
      sentence changes there, by amendment.
  - **Repeated on Linux.** `eileen-shell-linux`'s component has the same rules in its own words: the
    claim, the tray's state, the refused press. It can move onto `shell_component` once that takes a
    shell whose item only mutes and whose refused hotkey is not asked for again, since GNOME would
    show its dialog each time; it is WP10's merged file, so it stays as it is here.
  - **Tests.** `shell_component::tests` in `eileen-platform` (36), and
    `driver::tests::real_core::shell` in `eileen-runtime`, where, through the driver and the real
    core, a mute from elsewhere shows in the tray, a physical press turns the microphone on once
    the tray has shown the mute, and a program's press never does. On Windows' desktop, in
    CI, `component::tests::the_component_runs_the_shell_and_leaves_nothing_of_it` and
    `tray::tests::a_shell_whose_thread_ended_says_so_and_another_can_start`.
  - **Not verified.** CI's Windows lane compiles and lints the crate and runs its desktop tests.
    What no run has shown: a real click and key press, Explorer restarting or hanging, and sleep and
    wake. No test in the repository shows that an icon Explorer refused comes back (`tray.rs`; it
    did over stand-ins for tray-icon and the `ffi` module, which are not in the repository), nor
    reads what the component logs. The manual check of
    `wp2/shell-tray` and `wp2/shell-hotkey` stands: with a real mouse and keyboard, mute by voice,
    then unmute from the tray and with Ctrl+Alt+M; end Explorer and start it again.
- `wp2/run-flags` (feature, a part of W1 order item 13, after `wp2/run-origins` and
  `wp2/run-speech`): `eileen run` takes the flags a conversation with no sound card, no models and
  no account needs, which it refused before. `eileen-cli`'s `wiring::routes` reads them all before
  a port or a pipe is made: `--audio-source wav:<file>` and `--audio-sink capture:<file>` are the
  two ends of the audio component (`WavSource`, `CaptureSink`), `--stub-speech <file>` gives the
  speech process its transcripts, and `--stub-harness <script>` starts `eileen-stub-harness` in
  place of `claude`. `--console` adds the bus and prints its events with `Console::follow`, and
  `--muted` resumes the core from a snapshot that holds only the mute. `--replay-models` and
  `--test-harness` still say they are not built.
  - **The transcript stub's flag.** BUILD.md sections 3.5 and 4.7 (amended by #730) name it, what
    its file holds and what each stub needs before a run accepts it.
  - **Never by accident.** Only the command line opens a route. A stub needs a data folder named
    for the run, and `eileen run` refuses one a run without `--data-dir` would use, by whatever
    path, before it writes there, so no scripted conversation lands among the user's. With
    `EILEEN_DATA_DIR` set for tests in one terminal, Eileen's default folder is refused as well:
    the folder each of the variables gives counts, not only the one in use. A folder that only
    another terminal's variable names cannot be known. Scripted words need a recording, since
    beside a live microphone any noise would speak the next line; and the stub of `claude` stands
    only in a build folder. The speech stub is part of `eileen-speech`, so an installed Eileen
    takes `--stub-speech` too, beside the real `claude` as well, as section 4.7 allows. Each route
    in use is one `test.route` warning.
  - **Checked at the start.** A recording must hold sound, at a rate the audio component converts
    (16, 44.1 or 48 kHz): with any other the run would stay up and hear nothing. A stub's file is
    read once and held to what the stub itself takes. A capture goes only into a folder that is
    there, where nothing is yet, so it never replaces an earlier capture, a file of the run's own
    or anything else. The cost: the same command run twice needs another name for its capture, or
    the old file gone.
  - **Made last.** Reading the flags writes nothing. The capture, and the copies of the stubs'
    files that each start of a stub plays, are made once the port, the pipes and the speech parts
    are. The run then holds the owner's pipe, so a second one that is refused, for a flag or
    because the first holds that pipe, changes nothing the first plays and leaves only its log. The
    copies keep one name for every run, since the model probe finds its own in a folder the harness
    fixes. Two runs that no pipe keeps apart (on macOS until #733, or on Linux with two runtime
    folders) need a data folder each, as section 4.7 asks of every run with a stub.
  - **Nothing weaker.** The speech stub is the same `eileen-speech` behind the same pipe, token
    and caller checks. `eileen-harness` does not know the stub exists: it gets another executable,
    and the endpoints given to it put the script in each session's scratch folder, where the stub
    looks for one, since a brain's environment is an allowlist that drops the stub's variable.
    The stub has no version, so no model id it answers with is kept for a later run.
  - **Read** (ideas only; no code was copied): Pipecat (commit f5ebf3e39d:
    `src/pipecat/evals/suite.py` and `transport.py`, `src/pipecat/runner/run.py`), LiveKit Agents
    (commit 8be63d8b8f: `tests/fake_session.py`, `fake_stt.py` and `fake_io.py`), Home Assistant
    (commit e9d82199c0: `homeassistant/components/assist_pipeline/run.py` and its tests'
    `conftest.py`) and Zed (commit 424843ec7f: `crates/language_model/src/registry.rs`,
    `crates/zed_env_vars` and `crates/zed/src/visual_test_runner.rs`).
  - **Taken.** Pipecat's evaluations start the real bot as a process, check each run's files
    before they start that run's bot, and stop it within a bound; Zed's fake model is not in the
    shipped program, and its visual tests never touch the user's data.
  - **Better here.** Pipecat's development server takes an evaluation on the route it always has,
    open to any connection unless it is told to ask for a token or an origin, and Zed's variable
    for a run without saved data works in released builds: here a route opens only for the run
    whose command line names it. LiveKit's and Home Assistant's fakes replace the speech parts
    inside the test's own process: here the recording passes the real audio component, pipe and
    speech process. Home Assistant's recording queue has no bound, and its writer ends itself
    after 5 s without audio, whatever comes later: here the capture has a maximum and goes on in
    silence until the run ends. A write that fails, as on a full disk, is not reported yet (below).
  - **Tests.** `wiring::routes::tests` (nine), `wiring::routes::stub::tests` (four),
    `wiring::speech::tests::a_recording_reaches_the_speech_process_and_its_voice_the_capture`,
    `it::commands::a_stub_needs_a_data_folder_of_its_own_and_scripted_words_a_recording`,
    `it::process::a_flag_with_a_missing_file_ends_the_run_at_its_start`,
    `it::process::a_stub_is_refused_in_the_data_folder_of_a_normal_run`,
    `it::run::a_run_started_muted_first_tells_the_microphone_to_stop` and
    `it::run::e2e::a_run_refused_for_a_pipe_makes_no_capture_and_no_copy` in `eileen-cli`;
    `cli::run::view::tests` (three), `cli::run::tests`,
    `cli::incident::tests::the_data_override_takes_precedence_over_the_default_state_directory` and
    `cli::run::speech::tests::the_speech_process_is_given_a_stub_only_when_the_run_names_one` in
    `eileen-runtime`.
  - **The conversation** (`it::run::e2e` in `eileen-cli`, which every pull request runs on Windows
    and Linux; a commit of its own). The real `eileen` starts with these flags, an emptied
    environment and a folder of its own, and hears a recording of two sounds. Its console prints
    "Eileen, what time is it?", the time, "Eileen, when is my next meeting?" and the first answer
    of the brain's script, so the time took no turn of the brain's. Then the signal of Ctrl+C
    ends it, the capture is a whole WAV with a voice in it, and the log names each route. Each
    line is waited for with a deadline, never for a length of time, where LiveKit's sessions wait
    out a fixed delay. A speech process that is started again hears its script from the first
    line, so a machine that stood still for seconds can give a turn the wrong words: the failure
    shows every line so far and how often `eileen-speech` was started. A second test, on every
    Unix, starts a muted run with the scripted `claude` and stops it.
  - **macOS.** The conversation's test asks whether this OS can say who a pipe's caller is. Where
    Eileen has no pipes at all it checks that a run with scripted words refuses to start, and
    where it has them but cannot name a caller yet it says so; the day it can, the conversation
    runs there with no change. The pipes of #733 are in a folder no variable moves, so there, as
    on Windows, a second Eileen, another worktree's test included, holds the owner's pipe and the
    run is refused: the test then says that.
  - **Not here.** A clean stop on Windows: Ctrl+C goes to a whole console there, so the test kills
    the run and does not read its capture. A way for another process to end a run (the tray's
    Quit, or a command) closes that. The shim, and what follows a guard's `ask` or `deny`: the
    stub harness plays neither yet (WP3's list), so acceptance 1's tool calls and approvals wait
    for it. A worker's job and an interruption: the same flags carry them, each with a recording
    and a script of its own. The room's echo: `RoomMixer` has no flag. Two lines of other packages,
    each for a pull request there: `CaptureSink`'s `Drop` in `eileen-audio` throws away the error of
    a capture that failed part way, where a warning would say so (WP4); and the doc of
    `eileen-shell-linux`'s `component.rs` still says that `eileen run` refuses `--muted` (WP10).
- `wp2/console-says` (feature, slice S1's first live talk): the console says what Eileen is doing
  and why not, since until the HUD is built it is the only screen she has. A person who says
  something and gets nothing can now tell the cases apart: she is starting, speech loads, she
  listens, she is muted, the words did not name her, the brain is still starting, or a part
  stopped, with the reason. An answer is printed on as many rows as it needs, each part once.
  - **Two sources, no contract change.** The bus as before, and beside it what the core sends
    anyway: its state for the HUD (`Effect::Hud`), the only place that says whether she loads,
    listens or is muted, that holds the words that were not for her, and that carries an answer
    she shows instead of saying; and the speech commands, since `Speaking` holds only an answer's
    first clauses. The driver gives a family to one component, and the Windows and Linux shells
    are to take the HUD's state for the tray, so the view does not claim it beside them: `cli::run::view::tee`
    wraps the part that does, copies what it is told and passes every effect on. Only where no
    part takes the HUD's state does the view take it. The copy goes over a `watch`, whose sender
    never waits for a terminal. The bus and its lag notice are as they were.
  - **Words that did not name her** stay off the bus (invariant 6). The console says how many
    there were and that her name was missing, never the words: the HUD forgets them after 30 s,
    but a terminal keeps what it is sent and can be a file (section 2.12). In a call the core
    sends nothing, so the console says nothing. The core did not grey such words yet, only those
    the brain ignored: it does now, and it puts `BrainReady` and a `UserError` for a brain that
    stopped on the bus (`docs/wp/WP1-core.md`).
  - **Each part once.** The console prints a clause as `says` when the speech process is sent it,
    not when it plays, since only the core knows that. A clause that makes no sound goes to the
    HUD instead (speech down or silent, `speak_done`, `speech_lost`, a mute's unheard rest put in
    front of the line by `Hud::lead`). The console then prints no `shows` for words it already
    printed as said, only how many of the words above were not said aloud; and a line that grew
    in front by such words gives only its new start. Until `SpeakingStopped` comes such words
    are the end of the last utterance from a word on (`speak_done`, `speech_lost`). After it
    they are whole words of it in their order (a mute's rest, or clauses in the middle that
    came back with no sound, `split_silent`), and no more of them than it says were not heard,
    counted from the start of the word a mute cut, as `split_heard` does. Any other line is
    printed whole, so a later answer shown while muted is never taken for words she said
    because they occur in her last reply (tests
    `a_later_screen_answer_made_of_words_she_said_is_told_whole`,
    `a_word_cut_by_a_mute_and_a_silent_clause_are_not_told_twice` and
    `a_new_answer_that_ends_with_the_last_is_told_whole`). Left: outside a call the core does not
    clear the line between turns, so a new answer that starts with the words of the line before
    it still prints only its new end; telling the two apart needs the line's owner in the HUD's
    state, a contract change.
  - **The brain.** A question for the brain gets one line when it is not ready: still starting at
    the run's start, or starting again after the core said it stopped (`BrainStopped`, since
    `wp3/brain-exit-reasons`; before, the one error whose fix is `eileen doctor claude`), until
    `BrainReady`. The second promises the answer or why there is none, since a start that fails
    again ends the question with the reason.
  - **Not her name, or not for her.** Greyed words of a turn the bus had routed (an unsure turn
    sent to the brain) are told as words she took as not meant for her, not as words without her
    name. Words the HUD cut are counted as `N+`.
  - **Rows.** An answer and an error are wrapped at 80 columns. A later row starts with a gutter
    that only the view writes, so the rule that no text can start a row like one of the view's
    lines still holds; `heard` and the jobs stay one line, cut.
  - **Prior art**, read in its source (the console's module doc says what came from where): Codex
    CLI at `e22a98b1`, Aider at `5dc9490b`, the Wyoming satellite at `7a3ba2bc` and Pipecat at
    `f5ebf3e3`. Taken: a line for each event with a repeated one left out, only the new part of a
    growing answer, and a line each time she listens again. Better here: speech with no wake word,
    which Pipecat and the satellite drop in silence, is told; and what Codex strips from a text,
    or lets through (reordering characters, a warning's text), is shown as an escape.
  - **Tests.** `console::tests::screen` (fifteen) and
    `cli::run::view::tests::a_part_that_shows_and_says_keeps_its_effects_and_the_console_tells_them_too`
    in `eileen-runtime`; `it::run::e2e` in `eileen-cli` reads the new lines around the talk.
  - **Amendments it asked for**, both in `amend/console` (#979). Section 3.5's row now says that
    `--console` prints what she is doing or why she does not answer, and an answer and an error
    whole. And `BrainEvent::Exited` carries a `reason`, since with an exit code alone the core
    could not say why the brain stopped (no `claude`, signed out, not ready in time):
    `wp3/brain-exit-reasons` fills it, and the error the console prints names it.
  - **Not here.** A microphone that gives no sound (no device, no permission) is in no state the
    core has, so "listening" is as much as the console knows. A run on an OS with no speech process
    says that speech loads, and after two minutes that it starts again. The console does not say
    when a reply was cut short. A screen answer is printed as far as the HUD's state holds it:
    its line is cut at 4 KiB and marked (`hud.rs`), a panel at 500 rows of the console; the rest
    would need a source that is not cut, which the core does not send.
- `wp2/first-step`: the core takes its first step as soon as a run starts. The driver waited for
  an input before it stepped the core, while the core starts the speech process, and turns capture
  off for `--muted`, on its first step, whatever the input. So the models, which take 10 to 20 s to
  load, began loading only when the brain reported `Ready` or something else sent an input, and a
  muted run could capture until then. The new `driver::start` closes that.
  - **The input.** `Timer(TimerId(0))`, which stands for the run's start until an amendment names
    it (see the decision below). The contracts have no input for "the run has started" and
    `Core::step` is the core's one way in (section 3.3.3). The core numbers its own timers from 1
    and does nothing for one it does not know, and timers are the one family the driver makes
    itself. An empty `Store` `Loaded`, a reading or a key press would each say something untrue. It
    is `seq` 1 and recorded, so a strict replay takes the same first step (section 3.3.16).
  - **The order.** The core steps before any component starts, and what it asks for is in their
    queues before the first of them runs, so the audio component's queue starts with a resumed
    mute (the core interrupts unfinished jobs first, whose effects go to other queues). Nothing
    empties a queue yet, so each has room for all of the first step's effects, and never less
    than `Limits::effects`, for the whole run.
  - **Once.** A driver is used up by its run. A speech process that exits is told to restart by a
    core that has taken its first step; a new core has a new driver. A run asked to stop before it
    starts takes no step and starts nothing.
  - **The microphone** (`eileen-audio`, WP4's file). The audio component opened it before it looked
    at its first effect, so it now takes a mute that already waits first: a run that starts muted
    does not open it until the user unmutes. This closes the gap WP1's file names under invariant
    9 (a resumed core's microphone captured until an input came).
  - **The simulator** is unchanged but for three comments. It steps the core itself, with the first
    input a test or a seed gives, and the first step is the same whatever that input is; another
    one ahead of it would move every seed for nothing.
  - **Read** (ideas only; no code was copied): iced (commit 1778a675d3: `winit/src/lib.rs`), Bevy
    (commit addd6a4822: `crates/bevy_app/src/main_schedule.rs`), Home Assistant (commit
    c26a7bc568: `homeassistant/core.py`) and controller-runtime (commit 2d47743cb3:
    `pkg/internal/controller/controller.go`).
  - **Taken.** iced runs what its program's boot asks for before it takes the first event; Bevy
    runs its startup schedules once, ahead of the first update; controller-runtime makes its queue
    before what fills it, and starts once.
  - **Better here.** Those first steps are code beside the loop, which no recording holds: here it
    is an input like any other. What it asks for waits for the parts before they start, where Home
    Assistant announces its start once its parts are up.
  - **Tests.** `driver::tests::starting` (eight) in `eileen-runtime`,
    `it::run::a_run_started_muted_first_tells_the_microphone_to_stop` in `eileen-cli`, whose
    stand-in no longer wakes the core, and
    `it::speech_pipe::a_mute_waiting_at_the_start_keeps_the_microphone_closed_until_it_is_lifted`
    in `eileen-audio`. Tests that count steps count one more.
  - **Not here.** An input that says "the run has started", which needs an amendment (decision
    below). A scenario replayer synthesizes its timers and never takes them from a recording, so it
    has to give its fresh core this first step itself.

- `wp2/real-sound` (feature, a part of W1 order item 13, ahead of `wp2/s1-live`): a normal
  `eileen run` hears the default microphone and speaks through the default speakers.
  `eileen-cli`'s `wiring::sound` gives the audio component its ends after the routes' files are
  made, so a run refused for a flag, a port or a pipe has none.
  - **Each OS in one function.** `sound::devices` gives Windows' `eileen_audio::microphone()` and
    `speakers()`, Linux's speakers alone (#853's choice: its microphone is one line more once WP10
    wants it), and nothing on macOS, where the Mac's devices join in that OS's function and its
    `MADE` beside it (what the test expects) once `eileen_audio::device` has them and the crate's
    root exports them on macOS too. #853's statement in `Routes::make` moved there, unchanged
    in effect.
  - **What a flag means.** Any flag for tests keeps the real microphone closed: a test never
    listens to the room, and the log says it hears nothing (`test.route` with `silent`). Only
    `--audio-sink` takes the real speakers away, as on Linux since #853: `--audio-source` alone
    is a recording answered aloud, and a stub run with neither flag speaks aloud and hears
    nothing. Listening is what a test must never do by accident; being heard is what WP10's lane
    for a heard run needs.
  - **No test opens a device by accident.** Every command line `eileen-cli`'s integration tests
    start or run goes through `it::support::no_real_device`, which fails a run with no flag for
    tests or without `--audio-sink`; the runs that are refused at their start give a capture
    that is never made. Found and checked: `it::process` (the refusals, `wired_run` of the two
    Linux signal tests, the data-folder test), `it::commands` (`--test-harness` and
    `--replay-models`), `it::run::e2e` (all pass both ends, and the new capture-alone run), and
    `it::run`'s two muted runs, which build their own components. Outside the crate:
    `eileen-speech`'s `it::process::setup_and_eileen_run_take_the_same_data_folder` (Linux),
    which now passes a capture as well. `eileen-shell-linux`'s runs
    have their own wiring with no audio component or pass both flags. The e2e runs also fail if
    the log names any `device`.
  - **Mute.** A run started with `--muted` wraps the real microphone so the audio component's
    first start, the one the core's first step takes back, opens nothing; only an unmute opens it.
  - **What a person is told.** A missing, refused, lost or returned device is a `sound.device`
    warning in plain words, once per change, read from the stream's health the audio component
    already asks for; no device name, since one can hold a person's. What was told last is kept
    across a mute, so an unmute with the microphone still missing says nothing again, whether it
    was missing from the start or lost before the mute; its return is then told as "again". A stream
    counts as stalled after 2 s, but the device thread gives a first buffer 5 s (a Bluetooth
    headset changes profile), so a device with no buffer yet is told as missing only after those
    5 s, on the run's clock; the 5 s is a copy of `eileen-audio`'s private constant, which that
    crate could export. A device that never worked and then does is told it works now, not again. A run lacking an end says so
    once (`sound.unserved`: `no_devices`, `no_microphone`, `no_speakers` or `no_speech`).
    Missing and refused look the same to the audio component, and nothing carries either to
    the HUD: a later part needs a contract event for a device's state (and for missing versus
    refused, an `AudioError` kind from `eileen-audio`).
  - **Headphones.** The first line of a run with both real devices asks for headphones: the
    loopback and the echo canceller are not wired yet, so on open speakers Eileen would hear her
    own answer as the user's, or be stopped by it.
  - **The data folder.** The speech process is given `EILEEN_DATA_DIR`, the run's folder as a
    full path, with `--data-dir` or without it. `eileen-speech setup` run by hand now finds the
    folder a run without `--data-dir` uses on macOS too (it read `LOCALAPPDATA` there).
  - **Read.** Handy (`src-tauri/src/managers/audio.rs`, commit da0efb5e43), Zed
    (`crates/audio/src/audio_pipeline.rs`, commit 424843ec7f), LiveKit's Rust SDK
    (`livekit/tests/platform_audio_test.rs`, commit 3e9c6ef265) and OBS Studio
    (`plugins/win-wasapi/win-wasapi.cpp`, commit 8057a2e642). Ideas only; no code was copied.
  - **Taken.** The OS's default device, followed when it changes and retried when it goes (OBS's
    default-device tracking, which `eileen-audio`'s device thread already does); a missing device
    is a state the person is shown, not only a log line (Handy's unavailable microphone).
  - **Better here.** Zed falls back to the default with a warning for the log, and Handy names the
    device to the UI; here the words say what to do and name no device. LiveKit keeps its device
    tests behind a cargo feature, which an all-features build turns on; here no feature or
    variable can open a device in a test, and a test's command line that could is a failing test.
  - **Tests.** `wiring::sound::tests` (ten), `it::support::only_a_run_with_a_capture_may_start_here`,
    `it::run::a_run_started_muted_opens_the_real_microphone_only_once_it_is_unmuted`,
    `it::run::e2e::a_capture_alone_hears_nobody`,
    `it::process::setup_by_hand_and_a_run_find_the_same_data_folder`; in `eileen-runtime`,
    `speech::tests::starting::the_speech_process_is_given_the_data_folder_of_its_run` and
    `cli::run::speech::tests::the_speech_process_is_told_the_run_s_data_folder_by_its_full_path`;
    in `eileen-speech`, `setup::tests::the_data_folder_follows_section_2_15_on_each_os`.
  - **Not verified.** The Windows lines (`sound::devices` under `cfg(windows)`) were read, not
    compiled, and no run here has heard a real microphone. A normal run on Windows lights the
    microphone indicator while `eileen-speech` without `--stub` is not built yet.
  - **Amendment wanted.** BUILD.md section 3.5's row for `eileen run` could say what one sound
    flag alone means, as above.

- `wp2/mac-run-sound` (feature, the Mac's half of `wp2/real-sound`): a normal `eileen run` on a
  Mac with Apple silicon hears the default microphone and speaks through the default speakers,
  through `eileen-audio`'s Core Audio devices (#885). `sound::devices` gives them on
  `cfg(all(target_os = "macos", target_arch = "aarch64"))`, as on Windows and Linux, with `MADE`
  `(true, true)` beside it; an Intel Mac falls to "any other system" and has none. The flags,
  mute, headphones line and missing, lost and returned words are `wp2/real-sound`'s, unchanged.
  - **A refused microphone is told, not waited on.** `wiring::sound`'s stream now reads
    `StreamHealth::refused` before anything else and tells it at the first look, a `sound.device`
    warning with `state` `refused`, instead of five seconds later as a missing microphone. The
    words say why (not asked yet, refused, or a rule the person cannot change, such as an
    employer's) and where to allow it, and, where the person can allow it, that she starts within
    seconds, with no restart (the device thread reads the state before each open); under a rule,
    only if whoever set it allows it. A second look at the same refusal, a mute and an unmute with
    it still refused, say nothing again; when it is allowed, "Eileen hears now". On a Mac the
    person is sent to System Settings > Privacy & Security > Microphone, under the app the run was
    started from, such as its terminal, since macOS holds that app responsible, not Eileen. A
    microphone allowed after a long refusal gets the 5 s for its first buffer from the moment it
    is allowed, so it is not told as missing while the device thread opens it.
  - **Asked once, by a person at a terminal.** `docs/MACOS.md` section 3 asks when the user
    turns listening on, and a person who types `eileen run` at a terminal, not muted, does. So
    `sound::of`, before the audio component opens anything, asks macOS
    (`eileen_audio_mac::ask_for_microphone`, through the new `Devices::asking` seam, a `sound::Asks`
    on a Mac and none elsewhere) when the pure rule `sound::asks(foreground, muted, access)` says
    so: the run's stdin and stdout are a terminal (`sound::foreground`), it is not `--muted`, and
    macOS never asked (`Refusal::NotAsked`). One `sound.device` line with `state` `asking` says
    what is asked and why first. A yes opens the microphone within seconds with no restart (the
    device thread reads the state before each open); a no is told as refused, as before. While
    the question is up, the refused words say to answer it. A background start, a muted run, a
    test run and a microphone already allowed or refused never ask; macOS lists an app under the
    Microphone switch only once that app has asked, so such a run's words say how to be asked:
    start it in a terminal, without `--muted`, and answer the question. `eileen doctor` and
    workers do not reach this code.
  - **Stopping and muting a Mac run.** Ctrl+C ends it (the runtime's stop signals; a second one
    quits at once), and `--muted` starts it with the microphone closed. While it runs, "Eileen,
    mute" (the core's fast path) mutes once the speech process hears; nothing on a Mac unmutes
    yet, so an unmute is a new run. The console prints only: section 3.5 and this file plan no
    console key, so none is added; the mute key and the menu-bar item are WP13's (acceptance 3).
  - **Read** (ideas only; no code was copied): Handy (`src/components/onboarding/usePermissions.ts`
    and `src-tauri/src/notices.rs`, commit cbde284ecd) and screenpipe
    (`crates/screenpipe-core/src/permissions.rs`, commit 35d8627cb8); how the devices open is in
    `eileen-audio`'s `device/coreaudio.rs`.
  - **Taken.** Handy keeps "permission denied", "no microphone" and "silent" as three notices;
    screenpipe's command line tells the person to allow the terminal it runs in, under that pane.
  - **Better here.** screenpipe treats a microphone never asked like a refused one, and asks the
    person to grant what macOS does not yet list; the words here tell the two apart. Handy asks
    again by opening the settings, which a run here must not do by itself.
  - **Tests.** In `wiring::sound::tests`:
    `a_refused_microphone_is_told_at_once_with_why_and_where_to_allow_it_and_never_as_missing`,
    `a_person_on_a_mac_is_sent_to_the_microphone_switch_of_the_app_that_started_the_run` (macOS),
    `a_microphone_allowed_after_a_long_refusal_is_not_told_as_missing_while_it_opens`,
    `this_system_s_devices_are_made_and_none_opened` (now `(true, true)` on a Mac, with a way to
    ask there alone),
    `the_microphone_is_asked_for_only_in_the_foreground_unmuted_and_never_asked_before` (every
    case of the rule),
    `a_run_started_at_a_terminal_asks_once_before_the_microphone_opens_and_says_why`,
    `a_microphone_refused_at_the_question_is_told_as_refused`,
    `a_background_or_muted_run_or_a_microphone_already_decided_is_never_asked`,
    `a_microphone_never_asked_for_in_a_run_that_did_not_ask_says_how_to_be_asked`, all over a fake
    that asks nothing real, and
    `owner_pc::a_normal_run_on_a_mac_opens_its_default_devices_or_says_why_not`, skipped by
    default: silence on the speakers, the microphone's samples only counted.
  - **Not verified.** The owner test was not run here, and no run here has heard the Mac's
    microphone. Whether "Eileen, mute" reaches the core on a Mac depends on its speech process.
  - **Left.** A `UserError` for a refused or missing microphone, which needs a contract kind
    (an amendment: a `UserErrorKind` for the microphone, with an `OpenUri` fix to the pane) and an
    event from the audio component to the core, after which the HUD's Fix button (#1077) can
    open the pane; asking at the first unmute of a run started muted, which needs an unmute on a
    Mac first; the menu-bar item, which is WP13's. Not verified: the real question has not been
    brought up here, as no test may.

- `wp2/saved-formats` (feature, decision D102, toward acceptance 7): every row of `eileen.db`
  says its format. Migration 2 adds a `format` column to the six tables, where a row from before
  it is format 1, and a `meta` table whose `compatible` says the oldest schema version whose
  Eileen may still open the file. `store::db::formats` holds one `Format` per table: the steps
  between formats, each up and down, and the format this build writes. An older row goes up to
  today's shape when read; a release that adds a format saves its rows a step down, so the release
  before still reads them. A job row this build cannot read stays in the file and is counted in
  the log; no upsert replaces a row of a newer format (`StoreError::NewerRow`), except the one
  `plan_usage` row; a purge and the 30-day limit still remove it. A file from a newer Eileen opens when its `compatible`
  allows it, and is refused with nothing written when it does not or does not say. Read first:
  Chromium's `sql/meta_table.h` (a version and the oldest compatible one, taken), Codex's
  `state/src/migrations.rs` (an older program opens any newer file) and Kubernetes' deprecation
  policy (read a format one release before writing it, taken). Better here: a file says itself
  whether an older Eileen may open it, and a sample of every format stays in
  `store/db/samples/` and is read by each build. Tests:
  `store::db::formats::tests::{every_format_has_a_sample_and_this_build_reads_it,
  a_row_keeps_every_field_of_its_format_so_an_older_eileen_still_reads_it,
  an_older_row_takes_each_step_it_lacks_in_order,
  a_row_is_saved_in_the_format_before_so_that_release_reads_it,
  a_row_that_cannot_be_read_says_whether_a_newer_eileen_wrote_it}` and
  `store::db::tests::{a_file_from_before_formats_keeps_its_jobs,
  a_newer_eileens_file_opens_when_it_says_this_one_may_use_it,
  a_newer_eileens_file_that_needs_a_newer_eileen_is_refused,
  a_newer_eileens_row_is_never_written_over,
  each_migration_says_which_eileen_may_still_open_the_file, every_row_says_its_format}`. Still
  open: the user is not told of the jobs passed over, since the core does not take
  `StoreEvent::Loaded` yet (WP1); only `jobs` rows are read back today, so the other five
  tables' formats are read by the tests alone; the other files of section 2.15 get their number
  when they are first written.
- `wp2/press-answer` (feature, after `wp2/shell-win-component` and the contracts amendment
  `amend/press-answer`, #965): the core's mute answer names the press, and the Windows shell
  trusts it, the lasting fix that entry asks for. `eileen-core` numbers every change of its mute
  (`mute::MuteEpoch`, unique within one life of the core and kept in the snapshot's counters as
  `mute_epoch`; a number stuck at its top never unmutes) and takes `UserInput::MutePress { press,
  seen }` as a compare and set (`mute::press_leaves`): a press unmutes only the mute whose number
  it names, and every other press mutes. Every HUD state carries `MuteMark { epoch, answers }`,
  `answers` being the last press taken whether or not it changed the mute, so a press that moved
  nothing still gets a snapshot. `eileen_platform::shell_component` turns a device's press (the
  host's `ToggleMute`) into a `MutePress` numbered above the last `answers` it read, carrying the
  mute and number the tray has shown for `REACTION`, or nothing. Gone from the shell: its own mute
  numbering (a drawing now carries the core's mute and number), the rule that no press toggles
  after a taken toggle until a snapshot changes the mute or the 30 s keep passes, and "a snapshot
  that leaves the mute as it was answers nothing". A second quick press carries the same old
  number, so the core mutes it. Kept: `REACTION`, a refused drawing forgets what was shown, a
  waiting press offered again every `OFFER_AGAIN` (now as it was made: the core judges it), and
  presses that wait together become one `SetMute(true)`. A snapshot whose number or answer goes
  back is a core that started again, which may give an old number to another mute, so the user
  knows its mute only once the tray has shown it for `REACTION` again (a tray that already shows
  that very mute is not drawn again, so the restart costs one `REACTION`), and a press waiting
  from the last life becomes `SetMute(true)`. Either half of that check catches a restart the
  other misses: the number alone when no press was ever answered, the answer alone when the new
  life's mute has the same number. The orders test keeps its every-order walk
  to depth 6, with a model of the core's compare, and no longer assumes the core reads its queue
  within a keep. `eileen-sim`'s invariant 9 counts the mute's changes from the core's
  announcements (and takes the number from a snapshot a core resumes), and a `MutePress` that did
  not see the mute the core holds may not turn capture on, and owes it off like any mute; the
  exhaustive search, which makes no press, hashes its states without the number, so its reach is
  unchanged. Not built here: the simulator's random inputs make no `MutePress` yet (adding one
  changes every seed's inputs, so it waits for a run that regenerates the regression files), and
  `ToggleMute` stays for the Linux shell (WP10), which moves in its own pull request. Not verified
  on this Mac: the Windows hosts (`eileen-shell-win`) compile and run only on CI's Windows job;
  their code is unchanged, since a host still reports a device's press as `ToggleMute` and the
  component makes it a `MutePress`. Prior art: the Language Server Protocol's request ids
  (`microsoft/vscode-languageserver-node`, `jsonrpc/src/common/connection.ts`, 8c3cad4a14,
  `handleResponse`), Redux Toolkit's `requestId` and `condition`
  (`packages/toolkit/src/createAsyncThunk.ts`, e688790c50), and Home Assistant's `Context`
  (`homeassistant/core.py`, 825424ff94), which keeps the old context when a set changes nothing,
  the blind spot `answers` closes. Done better: the safety rests on the core's compare in the step
  that reads the press, not on the answer arriving or on when the core reads its queue. Tests:
  `eileen-core` `mute::tests::{a_press_unmutes_only_the_mute_it_saw,
  a_press_that_saw_no_mute_mutes, a_number_at_its_top_is_stuck_and_never_unmutes}`,
  `tests::every_change_of_the_mute_is_numbered_and_kept_in_the_snapshot` and
  `tests::mute::{a_press_unmutes_only_the_mute_whose_number_it_names,
  a_press_that_saw_nothing_or_the_microphone_on_mutes,
  a_press_that_changes_nothing_is_still_answered_by_a_snapshot}`; `eileen-platform`
  `shell_component::tests::orders::{no_order_of_mutes_drawings_pauses_and_presses_lets_a_press_meant_to_mute_unmute,
  a_press_answered_with_the_mute_as_it_was_leaves_the_next_press_free}` and
  `shell_component::tests::presses::{a_press_is_numbered_above_every_press_the_core_answered,
  a_core_that_starts_again_forgets_what_the_tray_showed,
  a_core_that_starts_again_with_the_same_mute_costs_a_reaction_and_no_drawing,
  a_press_that_waits_while_the_core_starts_again_names_no_mute_of_the_old_life}`; `eileen-sim`
  `invariants::tests::audio::{invariant_9_holds_when_a_press_unmutes_the_very_mute_it_saw,
  invariant_9_fails_when_a_press_that_saw_another_mute_turns_capture_on,
  invariant_9_fails_when_a_stale_press_leaves_capture_on}` and
  `world::mute_press::{a_press_unmutes_only_the_mute_it_saw_and_the_watch_agrees,
  the_watch_takes_the_mute_number_from_the_snapshot_a_core_resumes}`.

- `amend/session-shim` (amendment, toward acceptance 4): the `session` role of `eileen-shim`, and
  the file by which a session the user started finds the Eileen that is running (BUILD.md section
  3.3.9). The file is `eileen_contracts::tools::SessionFile`, format 1: the owner pipe's name, the
  process id of the Eileen that serves it, and the token. `eileen-shim --role session --file
  <path>` reads it at each try to connect and checks the pipe's server as in every other role. With
  no Eileen it answers `initialize` and `tools/list` at once, and a call after 10 s with the words
  that Eileen is not running. A run given `ServerParts::session_file` writes the file for the user
  alone once both dispatcher pipes exist, and removes it before the owner pipe's name is free, if
  it is still its own. A path is refused where what another run of Eileen started would pass for
  the user's own: on Linux, and on Windows for a run whose owner's pipe has not the one name
  `OWNER_PIPE`, since only that name keeps a second run from starting beside it there. Shim and
  run read the file through `eileen_supervisor::ipc::read_at_most`, which nothing that takes the
  file's place can hold. `eileen run` gives no path, since it serves no tool of the `session`
  toolset; a Mesh node (WP12) is to be the first that does.
  - **Read.** Bazel's client (`src/main/cpp/blaze.cc`) and server (`CommandServer.java`,
    `ShutdownHooks.java`, `PidFileWatcher.java`), commit 20e2e12, and Tailscale's client
    (`safesocket/safesocket_darwin.go`, commit 71dd0c8). Ideas only; no code was copied.
  - **Taken.** An address and a secret in files that only the user can open, written once the
    server listens and read again at each connect.
  - **Better here.** Both clients send the secret to whoever listens at the address; here the OS
    is asked first whether that is the process the file names, running `eileen` from the shim's
    own folder. Bazel's server halts when another server has written over its files, so as not to
    delete them; here the file is read before it is removed, and another run's stays.
  - **What it does not protect.** Any program of the user can write the file, run the shim, or run
    `eileen` itself. The module docs of `session_file` in `eileen-shim` and in `cli::run::servers`
    list each case.
  - **Tests.** In `eileen-shim`, those of `session_file`, `pipe` and `options`, and
    `it::core::{a_session_the_user_started_finds_eileen_each_time_it_starts,
    a_session_file_that_names_another_process_gets_it_no_token,
    the_shim_tells_a_server_that_is_not_the_core_nothing,
    the_log_stays_calm_with_no_eileen_and_never_has_the_file_s_token}`; here
    `cli::run::servers::tests::session_file`; in `eileen-supervisor`, `tests::ipc::read` and, for
    the bound, `ipc::read::tests`, which counts what is taken; in `eileen-mcp`,
    `bridge::tests::with_no_eileen_running_a_list_waits_for_nothing_and_a_call_is_told_so`; in
    `eileen-contracts`, the file's own in `tools::tests` and `it::wire`.
  - **That a worker's shim is refused** is the dispatcher's rule, so `eileen-shim`'s
    `it::core::the_os_says_that_the_same_shim_stands_in_a_job_when_eileen_started_it` shows only
    what the OS says of such a shim. The refusal is shown on every OS from those facts, by
    `dispatch::tests::every_role_is_admitted_only_from_its_own_place`, and with real processes at
    the real pipes on macOS by
    `cli::run::servers::tests::callers::each_server_takes_a_caller_only_from_its_own_place`,
    whose owner's caller now has the pipe and the token from the file, and on Linux by
    `it::run_callers::each_server_takes_a_caller_by_its_place_in_jobs_by_proven_parents` of
    `eileen-shell-linux`. No test does that on Windows.
  - **Undone to check.** On a Mac a line of this change was undone or altered 56 times, one at a
    time, and a test notices 53 of them. That `make` asks for the rule can show only on Windows
    and Linux, and that the rule asks the supervisor only on Linux, both in
    `a_run_beside_another_is_refused_a_file_and_told_why`. No test holds the bound that the shim
    and the end of a run each give to `read_at_most`: `SessionFile::read` refuses a longer file
    with the same answer, so only one that fills the computer's memory would show it. None holds
    `O_NOCTTY` either, which would take a terminal that belongs to no one.
  - **Not verified.** The fuzz target `session_file` replayed its corpus; the fuzzer did not run.
    That only the user can open the file is looked at here on macOS alone, and on Windows by the
    tests of `ipc::write_user_only`.
  - **Still open.** On Linux a path is refused until what outlived an earlier run can be told from
    the user's own processes (`ipc::refuses_what_other_runs_started`). On Windows the run that has
    the file does not keep one with another owner's pipe from starting beside it, so every run
    that starts agents must take `OWNER_PIPE` there. The shim's `--notify` mode, which will need
    the loopback endpoint's port beside what the file holds, and `session` tools in `eileen run`.
- `amend/mesh-command` (amendment, for the command `eileen mesh` of WP12): two things the command
  needs of these crates. `eileen_supervisor::run_in_place` gives a command's place to another
  program, for `eileen mesh mcp`, which is the shim under another name. And the shim tells a
  session of the user's in two lines when to use Mesh's tools
  (`eileen_mcp::handshake::USER_SESSION`, BUILD.md section 3.3.9), since Claude Code and Codex load
  a server's tools only when their model looks for them.
  - **Read.** For the first, Cargo's `exec_replace` (`crates/cargo-util/src/process_builder.rs`,
    commit [75508e4](https://github.com/rust-lang/cargo/blob/75508e4/crates/cargo-util/src/process_builder.rs))
    and rustup's `run_command_for_dir` (`src/command.rs`, commit
    [8a58171](https://github.com/rust-lang/rustup/blob/8a58171/src/command.rs)). For the second,
    the instructions of Context7's server (`packages/mcp/src/lib/server-instructions.ts`, commit
    [6bbb0fa](https://github.com/upstash/context7/blob/6bbb0fa/packages/mcp/src/lib/server-instructions.ts)),
    and what Codex shows of any server's (`codex-rs/core/src/context/world_state/tools.rs`, commit
    [44a0abc](https://github.com/openai/codex/blob/44a0abc/codex-rs/core/src/context/world_state/tools.rs)).
    Ideas only; no code was copied.
  - **Taken.** On Unix the program takes over the process, so that whoever started the command
    sees its id, its signals and its end; Windows cannot do that, so there the command waits. Of
    the instructions, the first line alone says when to use the tools, within the 250 characters
    that Codex shows.
  - **Better here.** Context7's text is there to make a model call more often, and tells it so in
    capitals; this one says once what the tools are for, since a person who names another computer
    is reason enough. Cargo and rustup ignore Ctrl+C on Windows while they wait, for programs that
    a person runs in a terminal; an MCP server has no terminal and ends when its input closes, so
    the command keeps the usual meaning of Ctrl+C.
  - **Tests.** In `eileen-supervisor`,
    `tests::a_program_run_in_place_is_the_process_to_whoever_started_that` and
    `tests::a_program_that_cannot_run_in_place_says_so`; in `eileen-mcp`,
    `bridge::tests::only_a_session_the_user_started_is_told_when_to_look_for_the_tools`; in
    `eileen-shim`, the two tests of `initialize` in `it::core` and `it::process`.
  - **Not verified.** On Windows only CI runs it. No real Claude Code or Codex session has read
    the two lines yet.
- `amend/node-process` (amendment, for `eileen mesh serve` of WP12): two things that every process
  with servers and agents needs, which the review of the Mesh node found. `cli::Process` lets
  itself have 1,024 files open as it starts (`eileen_supervisor::files`), since macOS gives a
  program 256: the servers may hold 224 connections by their own limits, a child takes three pipes,
  and a Mesh node may have 128 strangers at its port. And a second Eileen says that Eileen runs
  already (`CliError::AlreadyRuns`); the log names the pipe.
  - **Read.** Go (`src/syscall/rlimit.go` and `exec_libc2.go`, commit
    [d202d3e](https://github.com/golang/go/tree/d202d3e015894fd6c6157e661238197cd142d12c)) and
    Node.js (`src/node.cc`, commit
    [da77de9](https://github.com/nodejs/node/tree/da77de94bdbc8a194cd7099b174af6d15cab2691)).
    Ideas only; no code was copied.
  - **Taken.** A program raises its own limit as it starts, and goes on where the system refuses.
  - **Better here.** Both go as far up as the system lets them, and Go gives each child the old
    limit back, since a program that waits with `select` cannot use a descriptor above 1023. Here
    the limit stops at what `select` takes, so there is nothing to give back.
  - **Tests.** `files::tests` in `eileen-supervisor`; here
    `cli::process::tests::a_process_lets_itself_have_enough_files_open`,
    `cli::run::servers::tests::os::the_servers_share_one_registry_and_a_second_owner_pipe_is_refused`
    and, in `cli::run::servers::tests::session_file`,
    `a_run_that_cannot_have_the_owner_s_pipe_leaves_the_file_of_the_one_that_has_it`.
- `amend/ecoqos` (amendment, for rule 6 of section 2.1): Windows may run a process without a window
  on slow cores at low clocks, which made one run of the voice more than ten times slower. The
  supervisor's `qos::opt_out_of_ecoqos` had no caller. Now `spawn` opts out what it starts as a
  sidecar, while that is still suspended, and `spawn_detached` the guard. `cli::Process` (the core,
  and the Mesh node once its command is built) and the shim, which others start, do it for
  themselves. Where Windows says no, `qos.refused` is logged.
  - **Read.** Chromium (`base/process/process_win.cc` and `base/win/win_util.cc`, commit
    [137509a](https://github.com/chromium/chromium/tree/137509ac5cd1bc3d0750958b80453d18792cecfd))
    and llama.cpp (`ggml/src/ggml-cpu/ggml-cpu.c`, commit
    [237d044](https://github.com/ggml-org/llama.cpp/tree/237d04487aef89b40e1b564bda5843308ac71b48)).
    Ideas only; no code was copied.
  - **Taken.** Chromium's browser process sets this for the processes it starts, from outside, and
    asks Windows for a process' state with the same call that a test uses here
    (`qos::is_opted_out`), which works from Windows 11 22H2 on. llama.cpp goes on when it is
    refused.
  - **Better here.** Chromium only ever slows a process down this way or leaves it to Windows; here
    what Eileen keeps running is never left to Windows. llama.cpp opts out each thread it starts,
    while Eileen's voice and ONNX Runtime start threads of their own, so here it is the whole
    process. And one place does it for every sidecar, before its first instruction, so a new one
    cannot forget it.
  - **Left to Windows.** The agent sessions and the tools that Eileen starts: the core and the
    voice go before them, and nobody has measured yet what it costs them.
  - **Tests.** `qos::tests` and `tests` in `eileen-supervisor`; here
    `cli::process::tests::a_process_is_not_slowed_down_while_it_works`; the core, the shim and the
    speech process are asked about in the process tests of their crates. For a refusal the test in
    `qos::tests` gives a handle that may only ask about a process.
- `amend/served-tool-schemas` (amendment, for section 2.6's tool list target, #257): section 2.6's
  target is measured as the bytes of the compact JSON of the `tools/list` entries a worker is
  served, per toolset, since tokens differ by vendor and nothing here counts them. The shim now
  serves a copy of each contract schema without `$schema`, `title`, the top level's `description`
  and every `x-eileen-*` key (`bridge::served`). The contract schema, its snapshot and its hash
  are unchanged; the catalogue's selector, the dispatcher's checks, the privacy walk and the share
  serializer read the contracts' copy, never the served one. Nested `$defs`, `$ref` and field
  descriptions stay.
  - **Read.** rmcp's `handler/server/common.rs` (`validate_and_strip`) and the TypeScript SDK's
    `validators/dialects.ts`, in modelcontextprotocol's `rust-sdk` and `typescript-sdk` on `main`.
    Ideas only; no code was copied.
  - **Taken.** rmcp drops the top-level `title` and `description` of a generated schema as noise
    to the model; the TypeScript SDK takes a schema without `$schema` as 2020-12, the dialect
    schemars writes, so leaving it out changes nothing for a client.
  - **Better here.** rmcp keeps `$schema` and every extension key; here those go too, and a
    `default`, `const`, `enum` or `examples` value keeps its keys, since it is a value and not a
    schema.
  - **Sizes**, in bytes with empty descriptions (the connectors that write them are crates
    `eileen-mcp` cannot depend on), before and after: brain 25,127 to 17,347; act 24,523 to
    19,969; worker 8,299 to 4,274; desktop 34,963 to 26,145; apps 26,128 to 21,053; learn 14,465
    to 11,689; session 5,036 to 1,576; mesh 9,405 to 5,334; dev 6,506 to 2,580. Brain, act,
    desktop and apps stay over about 15 KB under `FIXME(#257)` until WP5's tool-specs work
    shortens the contract descriptions.
  - **Tests.** `bridge::tests::a_tool_is_served_without_what_only_eileen_reads` and
    `bridge::tests::each_toolset_is_served_within_its_ceiling`, whose ceilings sit just above
    today's sizes, rounded up to the next 100 bytes.
- `amend/shell-facts` (amendment, toward acceptance 10, for the rule of `amend/tool-tiers`): a
  worker's `Bash` call reaches the core with a `PathFact` for every path its line names and a
  `GitFact` for every repository its git commands may use. The core's parser (`eileen_core::shell`)
  says what has to be looked up. `paths::shell` follows it on the disk, `paths::trail` one name
  after the other, `paths::repository` finds the repository the way git does and without running
  git, and `paths::repository::starts` says whether git would start hooks or other programs there. A
  path that not every shell would find in the same place is `Unknown`, and a repository that git
  might not use, or that keeps its files, objects or branches outside the job's folders, has no
  fact: the person is asked about both. Git uses none that belongs to another user, no bare one that
  it merely finds and none above another disk's edge, and then `git diff a b` compares any two
  files, so the core has each of its words looked up. A submodule of the job's repository is the
  job's own, with the hooks and programs that it names itself. On Linux a name that nothing has is
  no short name of Windows' any more, for the file tools too. The loopback endpoint does this for
  `Bash` where it places the paths of the file tools, on the same pool and within the same deadline;
  a call past the pool's share now waits for its turn. The facts only wait for now: until the core
  judges lines by them (its slice W2), it refuses every `Bash` call.
  - **Read.** git
    ([dec13ab](https://github.com/git/git/tree/dec13ab65fd1479d0d70a320aeac692fd289dcf2): `setup.c`,
    `config.c`, `submodule.c`, `run-command.c`, `convert.c`, `diff-no-index.c`, `compat/mingw.c`),
    gitoxide
    ([4ef6b6f](https://github.com/GitoxideLabs/gitoxide/tree/4ef6b6f18fa2210e5474b60625531c6784b1557a):
    `gix-discover`, `gix-config`, `gix/src/config/tree`), Codex
    ([f8cc658](https://github.com/openai/codex/tree/f8cc658d4616a071489aa0d2d67a04b57cb20412):
    `git-utils/src/trust.rs` and `worktree.rs`, `shell-command/src/parse_command.rs`,
    `tui/src/get_git_diff.rs`), Microsoft's git
    ([4bb6096](https://github.com/microsoft/git/tree/4bb60960027d9e21d2a2770d48332de4cf0e7ca4):
    `config.c`, `git.c`, `odb.c`, `virtualfilesystem.c`), Gemini CLI
    ([6506765](https://github.com/google-gemini/gemini-cli/tree/65067659da4db7a7f354379b7aa118b3cf2b749a):
    `commandSafety.ts`, `fsUtils.ts`, `paths.ts`), the runtime of Git Bash
    ([a8ad84a](https://github.com/git-for-windows/msys2-runtime/tree/a8ad84a61eae60ca6d792fab917b3ca946e39bed):
    `mount.cc`, `path.cc`, `strfuncs.cc`, `uinfo.cc`, `msys2_path_conv.cc`), git-lfs
    ([70ab27b](https://github.com/git-lfs/git-lfs/tree/70ab27b7190ed1ff46675cee08bcac90390f5072):
    `config/git_fetcher.go`, `lfs/attribute.go`, `git/config.go`, `tq/custom.go`) and nbstripout
    ([17552c9](https://github.com/kynan/nbstripout/tree/17552c9193044aa2f41b36718c2d37a1de7c7911)).
    Ideas only; no code was copied.
  - **Taken.** From git what a git directory is, where it looks for one, whose it has to be, and
    where in its settings a name may stand. From Codex that a `.git` which leads nowhere is a
    boundary and not a reason to go on upward. From gitoxide its list of the settings that name a
    program, to compare with.
  - **Better here.** Codex and Gemini CLI read `..` by the text alone; here a path goes up only
    where the text and the disk agree. Neither asks what git starts by itself in an agent's command
    (Codex does for the one diff that it shows itself). Here the hooks and the programs that the
    settings name are found before the command runs, in submodules too, and by name alone: a place
    that only might be a setting counts as one, so no spelling that git takes escapes. Neither
    knows that Git Bash opens `data.exe`, or a link `data.lnk`, for a `data` that nothing has, nor
    that git may find a repository and not use it, which a line can bring about by itself with
    `mkdir objects refs` and `> HEAD`.
  - **Tried** with git 2.54 and git-lfs 3.8 in scratch repositories: which settings start a program
    while git reads or writes files (`editor`, without a terminal too, `gc.recentObjectsHook` in a
    commit, an alias `credential-<name>` and what git-lfs fetches with in a checkout are easy to
    miss), that `git status` runs the filters of a submodule, that the environment's
    `core.fsmonitor=false` holds there too, that `extensions.refStorage`, new in 2.54, shows the
    branches of another repository, and that `git diff a keys` prints the file behind a link `keys`
    once git uses no repository.
  - **Tests.** By the same rows in Windows' form and in Linux's, over a disk that is made up in the
    test: `paths::shell::tests`, `paths::trail::tests` and `paths::repository::tests`.
    `paths::shell::tests::judged` puts the facts through the core's own rule. Over real folders and
    links: `paths::shell::tests::folders`, whose `a_submodule_that_git_made_is_the_job_s` lets git
    make one and whose `what_git_compares_without_a_repository_has_been_looked_up` lets it use none,
    and
    `paths::repository::tests::real_git::every_setting_that_git_reads_stands_where_one_is_looked_for`,
    which writes 2,268 spellings of a setting and asks the real git which of them it reads. Through
    the endpoint's own server: `loopback::server::tests::lines`. Whose a file is:
    `tests::ipc::owner` in `eileen-supervisor`. What git's index says is in conflict:
    `paths::repository::tests::conflicts`, and against the real git in
    `real_git::git_and_the_index_that_is_read_here_name_the_same_files_in_conflict`. And the fuzz
    target `shell_facts` with 23 seeds.
  - **Undone to check.** 295 rules of this code, one at a time: the tests notice 294. The other is
    whether `objects` in a git directory is a link that leads somewhere else, which a second check
    answers the same way.
  - **Not verified.** Real links and the comparison with git's own reading run on Linux and macOS
    only; on Windows the disk is made up in the tests, and `WinPathProbe`'s tests make the
    junctions. What Git Bash does is from its code, not tried on Windows, and so is Microsoft's git.
    No test has the rights of an administrator in use, with which Windows gives what they own to the
    user. Nobody has run the fuzz target for its ten minutes yet.
  - **Still open.** `PathScope::git_dirs` is empty (`eileen-harness`' `session.rs`, copied in
    `eileen-cli`'s `wiring/endpoints.rs`), so no repository is the job's own yet: until the harness
    fills it, a git command is asked about where its repository does not lie in the folder that it
    runs in, and everywhere once the job has read something from outside. Whoever fills it adds the
    folder that `core.hooksPath` names. macOS has no `PathProbe`. In Windows' form a `:` in a word
    (`HEAD:src/a`) has two readings, a stream of a file and a character of Git Bash's, and both have
    a fact; a word that Git Bash may change on the way (`a/b:/c`) is `Unknown`, and so is one with a
    character outside ASCII, until the probe can ask Windows what the code page makes of it. So is a
    name that ends in dots, also for git, where `main...` is a range of commits, as in `git diff
    main... -- src`. Git Bash's own mounts are `Unknown` until its mount table is read. One session
    can take every place of the pool; none has a share of its own. What a repository's own files say
    comes through `GitFiles`, a second way to the disk beside the `PathProbe` of D86; it opens only
    what the probe has settled. Those reads have no deadline of their own. The call that waits for
    them has one, but a file server that stops answering in between keeps one of the pool's threads
    until it answers.
- `amend/settings-paths` (amendment, toward acceptance 10, on top of `amend/shell-facts`): a worker
  no longer writes a file unasked from which a program starts by itself later. Until now it could
  write `.codex/config.toml`, `.mcp.json`, `.vscode/tasks.json` or `.husky/pre-commit` in the job's
  folder, and the next agent, editor or commit there would have started what the file names, in a
  session of the user's own that Eileen does not see. Such a path has a class of its own now,
  `PathClass::ProgramSettings`: to read it is tier 0, to write it is tier 2 and by hand, for the
  file tools and in a shell line. The names stand in `paths::program_settings`, 98 of them, each
  with the program that reads it.
  - **Read.** What others protect: the claude CLI (its [protected
    paths](https://code.claude.com/docs/en/permission-modes), on 2026-12-25), VS Code
    ([f5b2b95](https://github.com/microsoft/vscode/tree/f5b2b95fc582): `chatSettings.ts`), Codex
    ([f8cc658](https://github.com/openai/codex/tree/f8cc658d4616a071489aa0d2d67a04b57cb20412):
    `protocol/src/permissions.rs`), Zed
    ([51241d4](https://github.com/zed-industries/zed/tree/51241d4560e9): `tool_permissions.rs`), Roo
    Code
    ([b867ec9](https://github.com/RooCodeInc/Roo-Code/tree/b867ec9145750d0ae1ff7f02d35406e9bf2a0b16):
    `RooProtectedController.ts`) and Gemini CLI
    ([6506765](https://github.com/google-gemini/gemini-cli/tree/65067659da4db7a7f354379b7aa118b3cf2b749a):
    `sandboxManager.ts`). And for each name the code or the documentation of the program that reads
    it, among them opencode, goose, Crush, Cline, Continue, OpenHands, Aider, pi, mise, direnv,
    nix-direnv, husky, lefthook, pre-commit, prek, hk, CaptainHook, Vim, coc.nvim, Sublime Text's
    LSP package, Neovim, Helix, Obsidian and Sapling. Ideas only; no code was copied.
  - **Taken.** From the claude CLI the list that this one began with. From VS Code that the settings
    of every other agent count too. From Zed that a path counts as it is written and by where it
    leads, in any case of its letters.
  - **Better here.** None of them says why a name is on its list. Here each has the program that
    reads it for its reason, and one test holds the list and its examples together. A name counts
    only when something starts with no question about what has changed. So some of the claude CLI's
    went, which only matter once somebody runs a tool (`.npmrc`, `.cargo`, the wrappers of Gradle
    and Maven) and would have cost a question for many a harmless edit; and the settings of other
    agents, of mise and prek and a shell's other start files came in. A name counts from the job's
    own folder on, so a job whose folder lies below `~/.codex/worktrees` is not asked about every
    file of its own.
  - **Tests.** Each name with a path that it finds and one that it does not:
    `paths::program_settings::tests`. The class in both forms, through links and in a shell line:
    `paths::tests::a_name_from_which_programs_start_sets_a_path_in_the_job_s_folders_apart`,
    `paths::shell::tests::judged::settings_that_start_programs_are_asked_about_before_they_are_written`
    and, over real folders,
    `paths::shell::tests::folders::settings_that_start_programs_are_found_by_every_name_that_opens_them`.
    What the core makes of it: `tiers::tests` in `eileen-core`. The fuzz target `windows_path` has
    five more seeds.
  - **Undone to check.** 28 rules, one at a time: 21 of the matching and of the class's place in the
    order, and 7 of what the core makes of it. The tests notice all of them.
  - **Not verified.** None of these programs was started. What each reads, and whether it asks, is
    from its code or its documentation, at the commit or on the day named in
    `paths::program_settings` or above.
  - **Still open.** A list is no proof, and the module says what it cannot see. Outside the job's
    folders the start file of a shell (`~/.zshrc`) is `Elsewhere`: there any yes will do, a spoken
    one too, which is less than the same name takes in the job's folder. A flag beside the class, as
    `git_component` is one, would close that. Until the core asks about a worker's calls (its slice
    W2), `worker_policy` refuses to write such a file.
- `amend/guard-door` (amendment, for Codex on another computer, stage S3 of WP12): the part of the
  loopback server that asks the core about a worker's call and waits for its decision is a module of
  its own, `door`, with two functions: `Door::decide`, which a server calls, and `Door::answer`,
  which takes the core's word. Codex will be stopped before each call by a tool of Eileen's own
  server, which the dispatcher answers, and its calls have to pass the same door as Claude's, with
  the same facts, bounds and denials. Whoever builds the core's permission gate stands behind these
  two functions for both. Nothing changes for Claude.
  - **Read.** opencode's one service for the permissions of all its tools (`permission.ts`, commit
    [16cf4be](https://github.com/sst/opencode/blob/16cf4bee32b7d609fbd7e6116464d10e2fff60dc/packages/core/src/permission.ts)),
    the approvals of Codex (`state/turn.rs` and `session/mod.rs`, commit
    [1c48bf8](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/core/src/state/turn.rs))
    and vibe-kanban's one service for the agents of several vendors (`approvals.rs`, commit
    [09576b3](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6589abe3ee11d090fc1abd506bc39272/crates/services/src/services/approvals.rs)).
    Ideas only; no code was copied.
  - **Taken.** One place that every vendor's calls pass, as in vibe-kanban. From opencode, that
    closing it refuses all that waits and all that comes later. From Codex, that a call leaves the
    list when whoever asked goes away. The loopback server never drops a request before its
    deadline; the dispatcher drops all that a connection still waits for once that ends, and such
    a call may not keep its place.
  - **Better here.** None of the three limits how many calls wait. opencode and Codex wait without a
    deadline, and vibe-kanban starts a task for each one. Here one deadline covers the facts and the
    decision, and ends with a denial in words. Codex lists a call under the vendor's id, so a second
    one with that id takes the place of the first; here the door numbers them, and an answer that
    names another session is not delivered.
  - **Tests.** `loopback::server::tests` and its `lines` are unchanged, down to the last byte: they
    judge the door through the hook endpoint, as they judged the code before it moved. New are
    those of `door::tests`: that the core hears of a call as it was told, that a denial tells a door
    with no room from a decision that did not come, that the disk has a second for each question,
    that a call that nobody waits for any more leaves nothing behind, neither its place nor its
    look-up, and that a door that closes leaves nobody waiting, neither for a decision nor for a turn
    to be looked up.
- `amend/guard-tool` (amendment, for Codex on another computer, stage S3 of WP12): the dispatcher
  answers one tool itself, `guard`, with which Eileen's hook in a Codex asks before each of its calls
  (section 3.3.8, D110). The call goes to the door as one of Claude's does. Where the core wants a
  person's yes, the dispatcher sends `approve` in Codex's place, holds the hook until the reply, and
  lets the call run only if that allows the very input that was judged. Nothing serves `guard` yet:
  the Mesh node will, once it can start a Codex.
  - **Read.** HumanLayer's daemon, which holds a Claude's calls until a person decides
    (`claude-sessions/workflows/approvals.ts`, commit
    [4537129](https://github.com/humanlayer/humanlayer/blob/4537129dc271ad7544b63b9768af1a04ea33000c/apps/riptide-daemon/src/effects/services/claude-sessions/workflows/approvals.ts)),
    and how the ACP adapter for Claude reads the answer of a client (`permissions/response.ts`, commit
    [05afa93](https://github.com/zed-industries/claude-code-acp/blob/05afa93df5a006b5033231cef59b18e7f893ab86/src/permissions/response.ts)).
    How Codex calls a hook's tool and what it takes for a denial was read in its code (commit
    [1c48bf8](https://github.com/openai/codex/tree/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs)),
    and D110 has the result. Ideas only; no code was copied.
  - **Taken.** From HumanLayer, that whatever goes wrong while a call waits is a no with words, and
    that the yes carries the input that was asked about. From the adapter, that an answer is read once
    and anything that was not offered is refused.
  - **Better here.** HumanLayer waits without an end and holds any number of calls; here a call waits
    for as long as a home may take, and a connection holds at most 32. HumanLayer runs what the yes
    carries. Codex runs what the model wrote whatever the yes says, so a yes to any other input is
    none. A folder that is not the session's own is written into the input before anybody judges it:
    Codex tells a hook of it only beside the input, and a yes to a command would otherwise hold in
    every folder. And the registry notes each call that was let through, so that the harness can end
    a session that starts one which nobody was asked about.
  - **Words for the model** (`amend/hook-words`) go with the answer that lets a call run. A denial
    has a reason alone, so there they stand behind it.
  - **An id counts once.** A second call with the id of one that ran needs a yes of its own. In the
    bypass mode (section 2.20) Codex may ask more than once about a call that the mode let through;
    what the record says then comes with the mode.
  - **For whoever stands behind it.** The core gets `Input::Hook` with `PreToolUse` and, after its
    `ask`, `Input::ToolCall` with `approve`, just as from a claude CLI. An `approve` that is open when
    its turn is interrupted has to be answered with a no. The guard hears of no interrupt, and the
    hook would wait until the time for a yes is over. Neither input names the vendor. The
    core knows each session's route, and the rule for a call depends on it: Codex's tools have names
    of their own, and the input of a call in another folder has the field `workdir`, which Claude's
    shell tools do not know.
  - **Known limits.** An answer goes back when the call of `guard` is over, and the shim says nothing
    of one that Codex gave up. So a cancelled hook keeps its place on the connection, and its
    question stays open, until somebody answers it or the time for a yes is over (12 hours at
    most). Codex's calls and Claude's share the door's places for looking paths up. And the hook
    hears nothing of a shell that the model named for one command; what Codex says of the command
    once it has started does (section 3.3.8).
  - **Tests.** `dispatch::server::tests::guard` has the hook's end of the pipe with the real door; the
    record is tested in `sessions::tests`, the shim's part in `eileen-mcp`'s `bridge::tests`. Two
    rules that no test noticed before have one now: the door closes with the loopback server
    (`loopback::server::tests::door`), and a call that the core has no room for gives its place back
    (`dispatch::server::tests::calls`).
  - **Still open.** A list is no proof, and the module says what it cannot see. Until the core asks
    about a worker's calls (its slice W2), `worker_policy` refuses to write such a file.
- `amend/settings-outside` (amendment, toward acceptance 10, on top of `amend/settings-paths`): the
  same kind of file outside the job's folders takes a yes by hand too. `~/.zshrc`, VS Code's
  `tasks.json` for every project and a cron table were `Elsewhere` like a letter in the user's
  documents, so a spoken yes was enough to write what the next shell runs. Such a path keeps its class
  and has a flag now, `PathFact.program_settings`; a call that only reads it is what it was. The names
  stand in `paths::program_settings`, a second list beside the first.
  - **Read.** VS Code ([f5b2b95](https://github.com/microsoft/vscode/tree/f5b2b95fc582):
    `extensions/copilot/src/extension/tools/node/editFileToolUtils.tsx`), Falco's rules
    ([e7b066b](https://github.com/falcosecurity/rules/tree/e7b066bfbc8d)) and BlockBlock
    ([9d53e22](https://github.com/objective-see/BlockBlock/tree/9d53e2230633): `watchList.plist`). For
    where a program keeps such settings, the documentation of VS Code
    ([98fd20e](https://github.com/microsoft/vscode-docs/tree/98fd20ed40df)), Windows Terminal
    ([886e4d1](https://github.com/MicrosoftDocs/terminal/tree/886e4d1083ad)), Neovim
    ([bbb9088](https://github.com/neovim/neovim/tree/bbb90883dd79)) and systemd
    ([2f7372e](https://github.com/systemd/systemd/tree/2f7372ec33f4)). Ideas only; no code was
    copied.
  - **Taken.** From VS Code that whole folders count where a list of programs would never end:
    whatever is hidden in the user's home, `AppData` and `Library`. From Falco all of `/etc` ("Write
    below etc"). From BlockBlock what starts by itself on a Mac.
  - **Better here.** VS Code takes all of `Library` and of `AppData\Local`, where the documents of
    iCloud Drive and temporary files lie as well; here only the folders for settings count. Falco and
    BlockBlock tell of a write that has happened, and here the question comes before it. A hidden
    folder above the job's own does not count, so a link out of a worktree in `~/.local/share` is what
    it leads to. A path with `..` in it counts as it stands and with them applied: from a job in
    `~/.config/sway`, `../nvim/init.lua` is Neovim's file, wherever `~/.config/nvim` leads.
  - **Along the way.** A path on another machine's share is classed by its name. It was `Elsewhere`
    whatever it was called, so with the user's home on a share a file in its `.ssh` was asked about
    and not refused, and `\\wsl$\Ubuntu\home\u\.bashrc` would have had no flag. The share's own name
    counts for the flag (`\\nas\etc`). And `worker_policy` reads the flag, so a write whose facts do
    not say no longer passes.
  - **Tests.** Each name with a path that it finds and one that it does not, and which part of a path
    counts: `paths::program_settings::tests`. The flag in both forms and through links:
    `paths::tests::a_name_from_which_programs_start_flags_a_path_elsewhere` and
    `paths::tests::linux::where_the_job_s_folder_stands_flags_nothing_that_a_link_in_it_leads_to`. In
    a shell line, with the core's rule:
    `paths::shell::tests::judged::settings_that_start_programs_are_asked_about_before_they_are_written`.
    A share: `paths::place::tests::another_machine_s_share_is_classed_by_its_name`. What the core
    makes of the flag: `tiers::tests` and `worker_policy::tests` in `eileen-core`. The fuzz target `windows_path` holds the flag
    true, with two more seeds.
  - **Undone to check.** 15 rules, one at a time: 10 of the matching and of the flag, 3 of what comes of
    a path, one of the core's rule and one of the contract. The tests notice all of them.
  - **Not verified.** None of these programs was started. Where each keeps its settings is from its
    documentation or from the lists above.
  - **Still open.** A command that arranges such a start itself (`crontab`, `systemctl --user
    enable`, `launchctl`, `schtasks`) is one that the rule does not know: alone it takes any yes. A
    program that is written to where the user's shell finds it (`~/bin`) takes any yes too.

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
- Redacting a stored row's JSON text as one line would turn Eileen's own times into `0`: a
  `MonoTime` passes the card rule about one time in ten after two days of uptime, and a
  `WallTime` in microseconds will from 2033. The store redacts each string of the row instead,
  as the trace ring dump redacts only its records' `fields`.
- `Cargo.lock` holds three `getrandom` versions. 0.3.4 arrives only as a build dependency of
  `zip` 2.6.1 on Windows, while 0.4.3 is already in every binary through `ulid`'s `rand`, so
  the token pin is 0.4.3.
- The six provisional modules WP2 owned each carried the doc line "Provisional: WP2 pins this
  module in its first pull request", whose wording `eileen-contracts`' `it::modules` test
  checks. Section 3.3 pins each with its first producer, so `wp2/result-budgets` reworded the
  line, the test, the `modules.toml` header and the crate doc to `<owner> pins this module`,
  with WP0 reviewing, and each later pinning pull request removes its module's line.
- The brain's settings file carries a blocking `PreToolUse` hook with no matcher, so every
  `mcp__eileen__*` call the brain makes reaches the endpoint, while `Core::hook` on `main` denies
  a session with no live job. Forwarding the brain's hooks to the core would have denied its
  `jobs_dispatch`, so the endpoint answers them by role.
- #142's test fixtures name the dispatcher pipe `eileen-dispatch-ws_...`. That is fixture data:
  the harness writes whatever pipe the endpoints give, and the plan keeps one pipe per runtime.
- Once #77 adds the other fakes' `ManualClock`, `FakePathProbe` should advance it too.
- The allow-list is a rule about a path's form, and a DOS device name has a drive path's form:
  `C:\x\NUL` passes `path_allow_listed` until `full_path` turns it into `\\.\NUL`. Section 2.12
  has the rule checked on `full_path`'s answer and again inside each call that opens a file,
  so `WinPathProbe` has to take the full path again inside each such call before it applies
  the rule. The fake checks the configured `full_path` answer without recording an extra
  call. The rule also refuses `..` under `\\.\`, where Windows still applies it and the
  drive is an ordinary component, so `\\.\C:\..\pipe\x` names a pipe.
- Two things section 2.12's allow-list does not settle, both for `wp2/path-probe-win` and
  proposed for section 7's open risks: a drive letter mapped to a share (`net use`, `subst`
  onto a UNC path) has a drive path's form, so opening it reaches the server; and
  `GetFullPathNameW` may read `\??\C:\x` as rooted with no drive, which would read the core's
  current drive, although section 3.4 lists `\??\` among the paths `full_path` takes.
- Section 3.4 does not say whether `PathProbe::handler`'s `extension` carries its dot.
  `AssocQueryStringW` takes `.txt`; the trait's doc leaves it open and the fake matches what a
  test set, so `wp2/path-probe-win` settles it with the classifier's first use.
- A named pipe's instance limit is set by its first instance, and tokio's default is no
  limit, which is what `PipeServer::bind` keeps. So "a worker filling the instance limit"
  (section 2.12) cannot happen by count on a core pipe: a next instance fails only when the
  OS itself refuses one. The test holds a pipe to two instances through a test-only
  constructor to reach that path.
- A client can connect to a listening instance before the server calls `accept`; the OS
  then reports the connection at once. `since()` on the server's end is read when `accept`
  sees the connection, not when the client connected, so a server that stops calling
  `accept` for a while stamps late. The process id is the one the OS recorded at the
  connect either way.
- A client that closes before `accept` runs is handed over as a connection that reads
  nothing, on every Windows version: mio 1.2, under tokio's `connect`, takes `ERROR_NO_DATA`
  from `ConnectNamedPipe` for success. So no process of the user can make `accept` fail at
  will, and `accept` returns whatever error its connect does report. The connection's
  `client_pid` may name a process that has exited, and its `since()` is read after the
  client left, but it carries no bytes either way.
- Every instance is made with remote clients rejected, and no test shows it: only a client
  that reaches the pipe through the SMB server (`\\localhost\pipe\...`) would, so such a test
  would depend on that service running wherever the tests run.

## Decisions

- D86: pipes and caller checks live in `eileen-supervisor`'s `ipc` module, path probes behind
  the `PathProbe` platform trait; every pipe client checks the server; `spawn` makes each child's
  Job Object itself; Linux forms are WP10's, and until then `ipc` answers `Unsupported` on
  Linux.
- `wp2/path-probe-trait`, where section 3.4 leaves the fake's shape open, each the narrowest
  reading:
  - A path with no answer set is an ordinary file that exists (its own full and final path,
    one name, no short name, no shortcut target); a host and share with none are
    `NotThisMachine`, and an extension with none has no handler. A classifier row then sets
    only what makes it differ. For a link the test sets `FinalPath.existing`. The fake
    checks both the link and that destination against the allow-list, including each one's
    configured full path, before any file operation.
    A shortcut returns its stored target without opening it.
  - Paths match as written, since case is what `full_path` and `final_path` report and the
    classifier folds; hosts, shares and extensions match without ASCII case.
  - A refusal by form comes before the deadline, since it is decided before anything is
    opened; `share` and `handler` open no file of the user's but take the deadline, as the
    trait has it.
  - The allow-list takes backslashes in the root, and a volume only as `\\?\Volume{GUID}\` with a
    whole GUID, section 2.12's list as written: `C:/x`, `\\.\Volume{...}\` and a drive or
    volume with no root (`\\.\C:` is the raw volume) are refused. `path_fully_qualified` needs
    both a host and a share for UNC paths. Only a backslash separates components under the
    exact `\\?\` and `\??\` prefixes. Ordinary paths and `\\.\` take either separator.
- `wp2/machine-profile`: section 6.4 lists `Usual` among what `eileen_runtime::machine` sends,
  but the sampler sends it (`wp2/memory-hours`), since it is the one that closes each hour and
  appends its summary; "at start and after each hourly summary" then needs no message between
  the two components.
- `wp2/supervisor-pipes`, where section 3.1 leaves the shape open, each the narrowest reading:
  - `since()` returns `ipc::Moment`, an opaque, ordered moment whose `as_filetime` gives
    100 ns steps since 1601, the unit of a process's creation time. Section 3.1 names the
    clock (`GetSystemTimePreciseAsFileTime`) but no type; `Peer::open(pid, since)` takes it in
    `wp2/supervisor-callers`, which also makes `Moment::now` public for the loopback server.
  - `bind` and `connect` are plain functions that must run inside a tokio runtime (outside
    one they answer `NoRuntime`; in one without I/O tokio panics, as with `spawn`), and
    `accept` takes `&mut self` and is cancel safe. `connect` never waits: `NoServer` and
    `Busy` are errors, and the client owns the retry and its deadline (the shim and the speech
    process already connect again after a refused server).
  - "Returns the error" for a next instance that cannot be made: the connected client stays
    inside the server, at most one, and is handed over by the `accept` that makes the
    instance. Handing it over without a listening instance would break "before it hands a
    connection over"; dropping it would lose a client to another process's instances.
  - The DACL's one ACE grants `FILE_GENERIC_READ | FILE_GENERIC_WRITE`, not all access: it is
    what a client's open and the server's next instance need.
  - A pipe name is at most 128 bytes of ASCII letters, digits, `-` and `_`, else `BadName`,
    so no caller can pass a separator, a device path or a dot, which Windows resolves or
    drops before the pipe file system sees the path. Eileen's names (a fixed
    word and a `sess_` id, or `owner`) fit.
  - `grants_only_user` is test-only here, reading a pipe handle's DACL back in the
    supervisor's own tests. Its public form, for a pipe or a file (acceptance 15), arrives
    with `write_user_only` in `wp2/supervisor-callers`, which item 4 names.
  - No trace event: the module returns `IpcError` and the runtime logs and raises the
    incident, so `eileen-trace` gains no name here.
- The zone reader (`wp2/shell-local-time`), after reading how two libraries read a Windows zone:
  - **Read.** chrono's
    ([windows.rs](https://github.com/chronotope/chrono/blob/e7742ad343abc486d11655b2b8e1a6520e6e82ec/src/offset/local/windows.rs),
    MIT or Apache-2.0) and jiff's
    ([windows/mod.rs](https://github.com/BurntSushi/jiff/blob/86884adbdca23736c980aaf517ee9b7225ee2a74/crates/jiff/src/tz/system/windows/mod.rs),
    Unlicense or MIT). Ideas only; no code was copied.
  - **Taken.** From chrono: ask Windows for each year's rules, and check the result against
    Windows' own conversion.
  - **Better here.** chrono picks the rules by the UTC year, which its own comment calls
    "technically wrong", so it can be an hour off around the new year where a zone's rules
    change; this reader gives each local year its own rules. chrono checks the PC's one zone, this
    one every zone Windows has. jiff maps the zone's name to a table built into the program, which
    ages between releases; Windows' own rules arrive with its updates.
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
  - The bus ends when its effect queue closes, not at the shutdown trigger. The driver
    triggers shutdown and then drops its senders, so the queue closes once the driver has
    stopped routing. Stopping at the trigger would lose an effect whose send was still in
    progress on another thread, since tokio's queue looks empty while a send has claimed its
    slot but not written it (`bus::tests::an_effect_sent_after_the_bus_saw_shutdown_still_goes_out`).
    The driver's abort deadline bounds the wait. `bounded` keeps at most 65,536 events,
    since tokio's broadcast channel panics on a capacity above half the address space.
  - A publish that nobody is subscribed to is dropped, and the bus goes on.
  - A subscriber never keeps the bus running: the handle holds a weak reference, and a
    subscriber made after the bus stopped is at its end from the start.
  - The bus writes no log line of its own. Who lagged, and by how much, is known only to that
    subscriber; a `bus.lagged` name in `eileen_trace::names` is a question for the pull
    request that adds the first long-lived subscriber (the hook endpoint).
- The speech transport (`wp2/speech-transport`), after reading how three projects start a child
  process and make sure that it is the one that connects:
  - **Read.** HashiCorp's go-plugin
    ([client](https://github.com/hashicorp/go-plugin/blob/415e29b9562b51ba63782ecbd719927b022c43eb/client.go),
    MPL-2.0), Chromium's
    [child process launcher](https://github.com/chromium/chromium/blob/e459545efce9706a3dd70423df050e6b733a7619/content/browser/child_process_launcher_helper_win.cc)
    (BSD-3-Clause) and termflow's elevated host
    ([pipe server](https://github.com/PMTLabs/termflow-core/blob/12e00bd021f90db7c626eb796e3c56a0a4a2c3ff/src-tauri/src/elevated_host/pipe_server.rs),
    no licence seen). Ideas only; no code was copied.
  - **Taken.** From go-plugin: at the end the connection closes first, the child gets 2 s to leave
    by itself, and only then is it killed. From termflow: a wrong caller is turned away and the
    real one is still waited for.
  - **Better here.** go-plugin's cookie is the same for every start and proves nothing, and
    termflow serves one caller at a time, so a silent one keeps the real one out. Here callers
    are heard side by side, a silent one is closed after 5 s, and one gets in only with the token
    of the process that was started last, from that process's job, running Eileen's own
    `eileen-speech`.
  - **What a program of the same user can still do.** Get in the way, not in: it can fill the 8
    silent places until the real process is turned out before its `Hello`, or, with the token,
    which it can read from that process's environment, hold the 4 checks. It could as well kill
    `eileen-speech`. The core then restarts the process with its usual backoff, and the log tells
    each kind of refusal once a minute.
  - **A token for each process.** BUILD.md section 6.4 says one token a session. A fresh one at
    each start is stricter and costs nothing: a process the core has given up on can no longer
    come back as its successor.
  - **Not taken: Chromium's inherited handle.** A child given its end of the pipe has no name
    anyone can take and needs no token. It is the better design for a child that is always
    started by its parent, but section 3.3.7 names the pipe, the `Hello` frame is pinned, and the
    supervisor hands down no handles. Worth an amendment if the pipe is ever reworked.
  - **What the core hears.** `Ready` is sent as the audio side takes a process's first
    connection, under the lock it takes it with, so no `Heartbeat` can come before it; `Exited`
    under the same lock, so neither is ever about a process that was replaced. Both are kept and
    sent again when the core's queue is full, since a lost `Exited` would leave Eileen deaf.
  - **Limits.** A first choice, not measured: 8 silent callers, 4 checks at once, 5 s for a hello
    and for the check.
- The slice's resolver (`wp2/slice-resolver`), after reading how two assistants match the words that
  stop them:
  - **Read.** Open Voice OS's stop service
    ([stop.voc](https://github.com/OpenVoiceOS/ovos-core/blob/5ea542f4e2834a57f4dbf1447e770b81cb1952ee/ovos_core/intent_services/locale/en-us/stop.voc),
    Apache-2.0) and Home Assistant's sentences
    ([HassNevermind and HassGetCurrentTime](https://github.com/home-assistant/intents/tree/021f612481de20dba704c16645dca4e1cfb240ed/sentences/en),
    CC-BY-4.0). Ideas only; no list was copied.
  - **The same.** A short list of whole sentences, matched with no model; "never mind" is one of
    them, as in Home Assistant.
  - **Better here.** A command here is obeyed without Eileen's name (section 2.8, rule 4), so a
    phrase is matched whole and never by likeness: "stop the render at noon" and "mute the music"
    are not commands, and reach the brain when they name Eileen. What people say around "stop" when
    they mean it ("um, stop", "no, stop it, stop!") still counts, because an unnamed "stop" that is
    not understood leaves Eileen talking.
  - **Which words.** Section 2.4 gives mute, unmute, stop, cancel, "go on" and "continue".
    "Silence" is the owner's own word for it (decision D97), and the rest are the ways people say
    the same six things. Two are left out because people say them to each other: "cancel it",
    which could end a job an hour old, and "keep going", which needs no command, since Eileen
    resumes by herself after a pause nobody meant for her. "Cancel the render" stays the brain's,
    which has `jobs_control` and can tell a job from an appointment.
- The dispatcher's server (`wp2/dispatcher-server`), after reading how four projects build the
  same part:
  - **Read.** OpenAI's Codex app server
    ([transport](https://github.com/openai/codex/blob/9a02cfab4a2dfc574174b9b4ceff7aa2e6943575/codex-rs/app-server-transport/src/transport/mod.rs),
    [gate](https://github.com/openai/codex/blob/1bff94edb6800974c3eed77e4716ba66804ed619/codex-rs/app-server/src/connection_rpc_gate.rs),
    Apache-2.0), SPIFFE's SPIRE
    ([peer tracker](https://github.com/spiffe/spire/blob/1e73d3d71d2787825db54a246372963022937e9d/pkg/common/peertracker/tracker_windows.go),
    Apache-2.0) and Qwen's computer-use driver
    ([server](https://github.com/QwenLM/qwen-code/blob/a791e47a5433db93018c218b7e254221ccd10afb/packages/cua-driver/rust/crates/cua-driver/src/serve.rs)).
    Ideas only; no code was copied.
  - **Taken.** From Codex: bounded queues, an "overloaded, try again" answer to the one call that
    found no room instead of a reader that waits, a connection that stops reading is dropped, and
    admission that ends when what it rested on does. From SPIRE: the calling process is opened
    and its facts read before anything is served to it.
  - **Better here.** Those servers trust any process of the same user, or ask who a caller is and
    stop there. Eileen's holds each connection to one session: the token names it, the process
    must be Eileen's own shim inside that session's job, the role decides the tools, and closing
    the session closes the connection. A tool outside the role, a call from an idle session and a
    changing tool in a turn nobody asked for are refused here, before the core sees them. Qwen's
    driver gives up after 120 failed accepts; this one listens for as long as Eileen runs.
  - **The origin of a call.** `jobs_dispatch` needs the live turn, and a shim cannot be trusted to
    say it, so `Origins` asks the composition root. The core checks that the turn is the live one,
    which does not catch a call left over from an interrupted, ambient turn once the next,
    addressed turn is sent. So `Origins` answers `None` from an interrupt until the session has
    reported that turn's end, and whoever implements it tests exactly that.
  - **Limits.** `Limits::default` is a first choice, not measured: 5 s for a hello and for the
    check, 30 s to write a line, 16 silent connections and 64 with a good token on each pipe, 4 a
    session and 32 calls.
  - **No reply is lost for want of room.** A call holds one of its connection's 32 places until its
    reply is written, and refusals wait in the reader, so the reply queue is never full and one
    shim's reading never reaches the core.
  - **What a program without a token can do.** Open pipes and stay silent, where it takes only the
    places of other silent connections, or be refused, which the log tells once a minute for each
    kind with the number left out.
  - **Worth doing later, from SPIRE.** `GetProcessId` on the opened handle should equal the pipe's
    client id, since `OpenProcess` rounds an id down to a multiple of four. Only a remote client
    can claim such an id, and the pipes reject remote clients, so this is a second lock.
- The shim's bridge (`wp2/shim-bridge`), after reading how two projects keep a stdio MCP server up
  while what it forwards to comes and goes:
  - **Read.** Punt Labs' mcp-proxy
    ([reconnect](https://github.com/punt-labs/mcp-proxy/blob/b9d7e9350372721653fe80b1f70130d82d7f90ee/internal/reconnect/reconnect.go),
    [held](https://github.com/punt-labs/mcp-proxy/blob/b9d7e9350372721653fe80b1f70130d82d7f90ee/internal/reconnect/held.go),
    MIT) and Tidewave's
    [mcp_proxy_rust](https://github.com/tidewave-ai/mcp_proxy_rust/tree/e5c51af0980ab0e3185fa1c911348de82d93e6b6)
    (no licence file seen, so ideas only). No code was copied.
  - **Taken.** From mcp-proxy: requests wait in order for a bounded time while there is no
    connection, then get an error the model can read, and the waits between connects grow.
  - **Better here.** In both, a request already sent when the connection drops is never answered,
    so the model waits until its CLI gives up. This bridge answers it at once, says that it may
    have run, and never sends it again, so no effect happens twice. A dispatcher that keeps the
    connection and goes quiet is bounded too. The handshake is answered here, so a session starts
    at once with no core, and needs no replay. A tool list given without a pipe is put right by
    `notifications/tools/list_changed`.
  - **No rmcp in the shim.** BUILD.md section 2.1 calls the shim an rmcp server. rmcp owns its
    transport, its tasks and the request ids, and the rules above are about exactly those. The
    bridge is a state machine with no I/O and no clock, so its tests and the `mcp_handshake` fuzz
    entry reach every order of events. rmcp stays for the sidecars' servers and the core's clients.
    An amendment to section 2.1's line follows.
  - **Limits.** A first choice, not measured: 10 s for a list or a call to wait, 64 waiting, 32 sent
    (what the dispatcher takes from one connection), and 30 s past the time a tool declares.
- The shim's check of the pipe's server (`wp2/shim-pipe`), after reading how three projects check it:
  - **Read.** Tailscale's
    ([pipe_windows.go](https://github.com/tailscale/tailscale/blob/b4e3a5299c6f1716fbe2a5bd3c43f90fe53d97ce/safesocket/pipe_windows.go),
    BSD-3-Clause), mcpproxy-go's stdio bridge
    ([peer_windows.go](https://github.com/smart-mcp-proxy/mcpproxy-go/blob/d2269b9f9fdd8ff3b932d3c3dd4329004384336b/internal/stdiobridge/peer_windows.go),
    MIT) and Cisco's DefenseClaw
    ([client_windows.go](https://github.com/cisco-ai-defense/defenseclaw/blob/a64bfdb9319a41173da3da34e4e2f9c8ea6a2267/internal/managed/peerbroker/client_windows.go),
    Apache-2.0). Ideas only; no code was copied.
  - **Taken.** From DefenseClaw: compare the server's process id with one learned another way, look
    at that process too, and do both before the first byte. Every failure refuses.
  - **Better here.** The first two ask whether the server runs as the same user. Eileen's workers
    run as that user too, so a worker could serve the pipe and collect another session's token.
    This shim takes only the core's own process id, given by the core when it starts the session,
    and only while that process runs `eileen` from the shim's folder. A check the OS never ends
    holds one thread, however often the shim tries again.
- A tool's result budget (`wp2/result-budgets`), after reading how three projects keep a tool
  result from flooding the model:
  - **Read.** Codex's
    [output-truncation](https://github.com/openai/codex/blob/b2dc2010bb93944f34e71fba130861423eb08ebd/codex-rs/utils/output-truncation/src/lib.rs)
    (Apache-2.0), FastMCP's
    [response limiter](https://github.com/PrefectHQ/fastmcp/blob/c1226f866c93288b7df4188db106719e0c350468/fastmcp_slim/fastmcp/server/middleware/response_limiting.py)
    (Apache-2.0) and GitHub's MCP server's
    [tool inventory](https://github.com/github/github-mcp-server/blob/eb47a99ddb866ca2b8a162920e6bda9521f33ebb/pkg/inventory/server_tool.go)
    (MIT). No code was copied.
  - **What they do.** Codex and FastMCP apply one limit to every tool and cut the text to fit,
    Codex out of the middle and FastMCP at the end, with a line saying so. GitHub's server keeps
    each tool's definition beside its handler and has no limit.
  - **Better here.** The limit is part of each tool's own declaration, so a short answer to the
    brain and a window's tree are not held to the same number, and the model is never given half
    a JSON document. The handler, which knows what matters, leaves things out and says what; a
    result still over the limit is a bug and becomes an error that names the tool.
  - **The count.** Codex takes four bytes for a token, which prose allows and JSON full of ids
    does not. This one counts two ASCII characters to a token and one for every other character,
    so it is never much under, and N tokens are at most 2 N characters. One number then holds both
    of Claude Code's limits. The price is that 1,500 tokens of plain prose is nearer 750, to be
    tuned from traces like the starting values.
- The catalogue of tools (`wp2/tool-catalogue`), from the same reading as the result budget's:
  - **Taken from GitHub's server.** A tool's definition is data, kept apart from the code that
    serves it, so one walk can check them all.
  - **Better here.** GitHub's definitions repeat the schema by hand or infer it from the handler's
    type at start, and nothing says whether a listed tool works. Here a declaration holds only
    what the contracts do not (the description, the tiers, the time and the budget); the rest is
    read from the argument struct, and a test asks the real core for every tool there is, so one
    that is listed and not built, or built and not listed, fails.
  - **Where it lives.** `eileen-core` may not depend on `eileen-mcp`, so the core's own tools are
    declared in the runtime, beside the server that offers them. `eileen-desktop` and
    `eileen-apps` declare theirs beside their handlers.
- The tray's physical-click check (`wp2/shell-tray`), after reading how two projects tell a
  device's input from an injected one:
  - **Read.** Threadlines'
    ([inputMonitor.h](https://github.com/Threadlines/threadlines/blob/3511143331a9b8f07183777032b3c6dd6f2e466b/apps/desktop/native/windows/computer-use/inputMonitor.h),
    MIT) and NoMercy's
    ([AntiInputInjection.cpp](https://github.com/NoMercy-ac/NoMercy/blob/601ab74cb3db9b42f295cbfb709a9a359806bc01/source/Core/EngineR3/Anti/AntiInputInjection.cpp),
    MIT). Ideas only; no code was copied.
  - **The same.** Both take Raw Input's device handle as the sign of a device, as section 2.9 does.
  - **Better here.** A click must be vouched for in the 50 ms before its own command, on the open
    menu, once, and not for a message another thread sent; neither project ties a command to the
    click that caused it. What nothing vouches for still mutes, so a mistake only ever closes the
    microphone.
  - **Better there.** Threadlines does not decide on an input that names no device: it asks a
    low-level hook, whose flags say whether the input was injected, since a precision touchpad
    names none either. That is the base of the amendment named above.
- The mute hotkey (`wp2/shell-hotkey`), after reading how other projects register one and tell a
  device's press from a program's:
  - **Read.** azul's
    ([windows.rs](https://github.com/fschutt/azul/blob/7b9f1869b5a6f538c5c1d75d7b1b815052a8d142/dll/src/desktop/global_hotkey/windows.rs),
    MIT), espanso's
    ([native.cpp](https://github.com/espanso/espanso/blob/67c06647ed818779f23c2e68c2a91db2b9acf9a4/espanso-detect/src/win32/native.cpp),
    GPL-3.0), row-bot's
    ([voice_hotkey.py](https://github.com/siddsachar/row-bot/blob/0e7fd357/src/row_bot/voice_hotkey.py),
    Apache-2.0), NoMercy's
    ([Watchdog.cpp](https://github.com/NoMercy-ac/NoMercy/blob/601ab74cb3db9b42f295cbfb709a9a359806bc01/source/Core/EngineR3/SelfProtection/Watchdog.cpp),
    MIT) and Microsoft's own sample
    ([InputSource.cpp](https://github.com/microsoft/Windows-classic-samples/blob/434f6002bdf9cf9829406c3ff2b33387982d6168/Samples/IdentifyInputSource/cpp/InputSource.cpp)).
    Ideas only; no code was copied.
  - **The same.** azul and espanso call `RegisterHotKey` on a window of their own thread. From azul:
    holding the chord is one press, and a chord another app has is told apart from any other
    failure. From Microsoft's sample and NoMercy: Windows can be asked what caused the message being
    handled.
  - **Better here.** azul acts on a press whoever made it, espanso only passes on whether a key had a
    device, and row-bot polls the key's state, which a program sets as well as a hand does. The
    sample and NoMercy ask only about typed keys and clicks; that a hotkey's message has a source
    too is measured here, and nobody found documents it. Here the press must be a keyboard's, key
    and modifiers, so a program that holds Ctrl and Alt by injection cannot wait for the user to
    type an M. Any other press still mutes.
- Keeping the tray true and the hotkey alive (`wp2/shell-win-component`), after reading how four
  projects do it:
  - **Read.** Handy's
    ([tray.rs](https://github.com/cjpais/Handy/blob/da0efb5e43273ce8bd5901362079726b9843d62d/src-tauri/src/tray.rs),
    MIT), PowerToys'
    ([tray_icon.cpp](https://github.com/microsoft/PowerToys/blob/6cd203570ef41754ef5f34e799ced0bd14e78771/src/runner/tray_icon.cpp)
    and
    [centralized_hotkeys.cpp](https://github.com/microsoft/PowerToys/blob/6cd203570ef41754ef5f34e799ced0bd14e78771/src/runner/centralized_hotkeys.cpp),
    MIT), EarTrumpet's
    ([ShellNotifyIcon.cs](https://github.com/File-New-Project/EarTrumpet/blob/3e76d9128c4d6279edcbcc421396dd8cd0097d85/EarTrumpet/UI/Helpers/ShellNotifyIcon.cs)
    and
    [HotkeyManager.cs](https://github.com/File-New-Project/EarTrumpet/blob/3e76d9128c4d6279edcbcc421396dd8cd0097d85/EarTrumpet/Interop/Helpers/HotkeyManager.cs))
    and Espanso's
    ([native.cpp](https://github.com/espanso/espanso/blob/67c06647ed818779f23c2e68c2a91db2b9acf9a4/espanso-ui/src/win32/native.cpp),
    GPL-3.0). Ideas only; no code was copied.
  - **Taken.** From Handy: one wanted state, one place that draws it, and a drawing that counts only
    once the call worked. From EarTrumpet: a change the taskbar refuses means the icon is gone, so
    it is added again.
  - **Better here.** When Windows refuses to add the icon after Explorer's restart, Espanso never
    knows, EarTrumpet looks once more after 5 s, and PowerToys waits for a window message that
    happens to come. PowerToys logs a refused hotkey and EarTrumpet ignores one, and neither asks
    for it again. Here either is asked for again every 30 s once refused, the log says which way to
    mute is missing, and the tooltip does not promise a chord that is not there.
- The console view (`wp2/driver-loop`), by the narrowest reading of section 3.5's "what is
  heard, what Eileen says and the jobs, one line each":
  - It lives in `eileen_runtime::console`, beside `run`, which the runtime implements;
    `eileen-cli` keeps the flag and the wiring, and gains no dependency. Its writes block,
    and a terminal can stall for as long as it likes, so `wp2/s1-live` runs `follow` on a
    thread of its own, never on a runtime worker.
  - `Heard`, `Speaking` and the ten `Job*` events give a line, and so does a lag notice,
    since a view that drops lines without saying so would break invariant 6 at the last
    step. Since `wp2/console-says` so do `UserError`, `SidecarRestarted` and `BrainReady`, and
    what is new in the core's state for the HUD. Approvals, `SpeakingStopped` and the rest give
    none; the match names every event, so a new one fails to build until someone decides.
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
    the store keeps the whole text. An answer or an error goes on in further rows instead, each
    behind a gutter of the view's own.
- `wp2/first-step`: the first input of every run is `Timer(TimerId(0))`, a number the core never
  gives a timer of its own (`driver::tests::starting` holds it to that). `TimerId`'s comment says "a
  timer the core set", so this stretches it. Proposed as an amendment: an `Input` variant for the
  start of a run in section 3.3.3, or a sentence there that keeps number 0 for it, and in section
  3.3.16 that a scenario's fresh core gets the same first step. Until then `TimerId(0)` stands for
  the run's start, a reader of a recording must not take that first timer for one the core set,
  and the driver's constant is the one place that names it.
- `wp2/mac-unmute`: `eileen run --console` on a Mac had no way to unmute: "Eileen, mute" held
  until a restart, since voice never unmutes and the menu bar and mute hotkey are WP13's. Now a
  press of `m` in the run's own terminal is a mute press (`cli::run::view::keys`, `tty`). It goes
  to the core as `UserInput::MutePress`, numbered above the last press answered, naming the mute
  the console has printed for `REACTION` (1 s), or nothing, so the core's compare and set decides
  unchanged, and the muted line says "press m here". Only a read of one byte, `m` or `M`, counts;
  only stdin that is the run's controlling terminal with its process group in the foreground,
  and only while stdout is a terminal too. The terminal is in cbreak mode (no echo, no line
  editing, `ISIG` kept, so Ctrl+C still stops the run) until the view ends, and gets its modes
  back on every way out, a panic's unwinding included; SIGKILL and SIGQUIT leave it for
  `stty sane`. Windows and Linux are unchanged: their shells' hotkeys unmute there.
  - Prior art read: LiveKit Agents' console (`livekit/agents` at `a1e3c415`,
    `livekit-agents/livekit/agents/cli/readchar.py`, `cli/_legacy.py`): cbreak with `ISIG`,
    Ctrl+T toggles text and audio, keys listed on screen, modes restored in a `finally`. The
    OpenAI Agents SDK's streamed voice example (`openai/openai-agents-python` at `e5a888ce`,
    `examples/voice/streamed/main.py`): K starts and stops recording, said on the status line.
    Codex's TUI (`openai/codex` at `f8cc658d`, `codex-rs/tui/src/tui.rs`): refuses unless stdin
    and stdout are terminals, restores from a panic hook. Taken: cbreak with `ISIG`, a letter
    that says what it does, the line that names it, both ends checked, restore on every exit.
    Better: LiveKit sets the mode around every key with `TCSAFLUSH`, dropping keys typed between;
    here it is set once, a paste or an escape sequence is no press, a background run reads
    nothing, and the key only proposes: the core decides against the mute the person saw, by its
    number, as for the Windows hotkey.
  - Not a device check: whatever can type into that terminal can press `m`, and on macOS
    Eileen's children share the run's session and so its controlling terminal (they get a
    process group of their own, not a session), so a worker could likely inject a key there with
    `TIOCSTI` (read from the terminal driver's rules, not tried). BUILD.md section 2.9 says an unmute counts only from a device, so this waits on
    an amendment; the pull request names the text, and a supervisor change (a new session for
    each child on macOS) that closes the injection.
- `wp2/clean-stop`: a run that was told to stop could log that a component "returned before
  shutdown", or end with an error when one failed while it stopped. A shutdown wakes those who wait
  for it one after the other, and `Run::drive` looks at the stop before it looks at ended
  components, so one on another thread could end between the two looks. Now the end of a component
  asks once more whether the run was told to stop (`driver::ends::after_end`), as Mesh's hub does
  since pull request 1434, where the race was found. Tests: `driver::ends::tests::*`.
- `wp2/show-unnamed`: `eileen run --console --show-unnamed` prints the words that were not for
  Eileen, in place of how many there were ("heard  without her name: ..."). The console leaves them
  out otherwise, since most of them are the room's. The first live runs dropped requests that had
  begun with the name, and only the words tell why. They go to a terminal and nowhere else: with
  stdout sent to a file the flag changes nothing. The HUD shows the same words greyed (section 2.8,
  rule 6), but a run with `--no-hud` has none.
  Tests: `eileen-runtime::console::tests::screen::words_that_were_not_for_her_are_told_whole_once_the_user_asked_for_them`.
- `wp2/name-line`: `eileen run --console` told the user to say the name each time Eileen listened,
  which is wrong once the judge of speech without the name is ready (BUILD.md section 2.8, decision
  D113). Its line for the microphone now goes by `Indicators.name_needed`: "just talk to her" when
  the name is not needed in quiet, and otherwise that it is, with the reason on a second row when a
  model is missing, did not load, has no room or is too slow, or while the brain waits for the yes to
  paid credits. While nothing is known of a judge the line is the old one, so before a model is
  adopted nothing changes for a user who has not set `conversation.unnamed`. Words that were greyed
  where the name is not needed are "left alone", not "without her name, so she does not answer":
  the judge said no, or it was not quiet, and the state does not say which.
  - Prior art is that of the view (`eileen_runtime::console`). The satellite read there says that it
    waits for the wake word, never why, since it has no other way to be spoken to.
  - The HUD does not draw `name_needed` yet (WP8).
  - Tests: `eileen-runtime::console::tests::screen::the_microphone_s_line_says_whether_the_name_is_needed_and_why`
    and `words_left_alone_where_the_name_is_not_needed_are_not_said_to_lack_it`.

## Outcome

Open.
