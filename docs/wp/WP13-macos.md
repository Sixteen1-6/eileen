# WP13: macOS

The living plan for work package 13 of [BUILD.md section 6.14](../BUILD.md#614-wp13-macos).
[MACOS.md](../MACOS.md) describes the port and the checks for each phase.

## Goal

Ship Eileen v0.1 on Apple Silicon alongside Windows 11. Implement the
[platform traits](../BUILD.md#34-platform-traits) in five macOS crates. Run slice S1
on the owner's Mac. Finish desktop control, app integration and the HUD, then
distribute a signed and notarized app.

## Branch, dependencies and files

- Use `wp13/<topic>` per pull request. After
  [WP12 acceptance 4](../BUILD.md#613-wp12-mesh-agents-on-every-computer), WP13 runs
  beside the Windows waves. No other package waits for WP13.
- WP0 phase A supplies the platform traits. Phase B supplies `MachineProbe` and the
  machine contracts in `wp0/machine-contracts`. Wiring each backend depends on the
  package that uses it (WP2 for runtime, WP4 for voice, WP5 for desktop, WP6 for apps
  and WP8 for the HUD).
- WP13 owns `crates/eileen-shell-mac`, `crates/eileen-audio-mac`, `crates/eileen-desktop-mac`,
  `crates/eileen-apps-mac`, `crates/eileen-hud-mac`, `scenarios/macos/`, `docs/MACOS.md`
  and this file. Changes to CI, the supervisor, the build guard, neutral crates and
  contracts need separate amendments.
- Hold `desktop.lock` for every desktop test on the owner's Mac: `cargo xtask test` does so for the
  `desktop` test group and, with `--owner`, for its whole run, and `cargo xtask desktop-lock --hold`
  for anything else, including the signed permission probes before A2. Touch only windows and devices
  the test created or the owner agreed to.

## Done when

Record evidence here for each acceptance item in BUILD.md section 6.14.

1. Before the A0 CI amendment, land a separate WP0 amendment for
   [`eileen-buildguard` on macOS](../MACOS.md#6-testing-on-macos). Record the
   memory and process test results, then the green pull request run over the
   neutral and `-mac` crates on GitHub's macOS arm64 runners.
2. Every backend passes its trait's conformance suite on the owner's Mac.
3. [Slice S1](../MACOS.md#6-testing-on-macos) passes there with the real microphone
   and speakers. Both the mute key and the menu-bar item stop capture and turn off the
   system microphone indicator. Record latencies for one fast-path command, one
   barge-in, one brain answer and one Claude job.
4. Withhold Microphone, Accessibility and Screen Recording in turn. Eileen names
   the disabled feature and the reason. Everything else keeps working. Repeat for
   Input Monitoring, Automation, Pasteboard and system audio as those features arrive.

## Progress

On 2026-12-12 the owner asked for work on every package, including macOS. At the
owner's request we wrote [the port plan](../MACOS.md) and this file on
`wp13/macos-plan` ahead of WP12 acceptance 4.

The owner then asked for work on every package at once, so the parts that CI can
check go ahead of that acceptance; runs on the owner's Mac still wait for it. Before
those runs, check `docs/wp/WP12-mesh.md` for the home network pairing time and the
times to start each agent and receive its first output.

On 2026-12-12 the build guard's macOS port landed as #226, with all 62 of its tests
passing on the owner's Mac. On 2026-12-13 the A0 CI amendment added `logic-macos`
to `ci.yml` on the `macos-15` arm64 image. It checks the neutral crates and every
`-mac` crate, and `all-green` waits for it. Its pull request's own run is the lane's first.

The lane's first run found 22 tests that fail only on macOS, in four places. The same
pull request fixes three: the workflow tests ran GNU `timeout`, the harness's locate
fixtures expected `/var` where macOS resolves `/private/var`, and the supervisor kept a
reaped child's id on macOS (process-wrap reaps the group leader behind tokio's back, so
tokio would later signal the freed id). The fourth, a false barge-in onset over the music
bed on arm64, is #316; its test asserts the onset on aarch64 until a fix lands.

The lane passed on its fourth run, in the merge queue too, and #304 merged on
2026-12-13: A0's acceptance 1 holds. A cold run takes about 12 minutes, most of it the
build. Record results against the
[phase table](../MACOS.md#7-phases-and-acceptance) as each phase lands.

Issue #254 found that Mach's `pageins` also counts file reads, so the guard refused every
build slot on the owner's Mac while other work ran. The guard now counts swap-ins alone.

A1 started on 2026-12-13 with `eileen-shell-mac`: `SystemMemory` by the guard's macOS
formula and `MachineIdentity` from the platform UUID through `gethostuuid`, both through
libSystem alone. The crate is Apple silicon only, since the layouts it reads are arm64's.
`MachineProbe` follows: the processor's performance levels as efficiency classes, the
OS build, memory, the data volume and the CPU load, again through libSystem. The GPU,
power, displays, Low Power Mode and disk media are named in `degraded` until a framework
is linked.
`SystemMemory` also names the largest process outside Eileen's own tree, read through
`libproc`, so admission can name what crowds a job out.

On 2026-12-21 `wp13/local-time` gave the core the Mac's own time, so that "what time is it" is
no longer answered in UTC. `eileen_shell_mac::zone::local_offsets` has the shape of the Windows
reader: the offset as the year starts and each change until the end of the next. It asks
libSystem's `localtime_r` for one instant a day and halves the time around each change down to
its second. A zone that cannot be read gives UTC and a `local_time.unread` warning.

- **Measured** on 27.2.1 (26B8132) with tzdata 2026f: for each of the 599 zone names and each
  year from 1970 to 2035 it gave exactly the changes the zone's own file holds. The 800 or so
  calls take 0.2 ms, after 0.2 to 0.5 ms for the process's first. From 2038 Apple's libc, `date`
  included, gives Nuuk, its old name Godthab and Scoresbysund no daylight time, because it
  cannot read the negative hour in their rule.
- **`TZ`.** The reader follows it, which the Windows and Linux ones do not. libSystem has no call
  that reads past it, `CFTimeZone` would link the crate's first framework, and reading
  `/etc/localtime` takes a `TZif` parser. `eileen-shell-linux` has one, with its fuzz target.
  Its `zone/tzif.rs` and `zone/rule.rs` hold nothing of Linux, so WP10 and WP13 should share
  them from a neutral crate. This reader then becomes the file's, with no `TZ` and no silent UTC.
- **A silent UTC.** libSystem answers UTC when it cannot read the zone, and does not say so. The
  reader therefore first opens the file libSystem will take: the one `TZ` names, or without `TZ`
  `/etc/localtime`. A misspelt `TZ` is an error. Still read as UTC with no warning: a damaged
  file, and a `TZ` with a digit that is neither a zone's name nor a rule.
- **Deadline.** The process's first `localtime_r` registers with `notifyd` through a call with no
  timeout, so the reader runs on a thread of its own and the start gives it up after 2 s.
- **Linux.** WP10's #457 wires `eileen-shell-linux`'s reader into the same `local_time()` of
  `eileen-cli`. Whichever lands second should keep one arm for the three readers, whose results
  have one shape, and leave UTC to an OS with none, in `tests/it/commands.rs` too.
- **Travel.** The zone is read once at start, as on Windows, so a laptop that lands in another
  zone speaks the old one until Eileen restarts. That is too little for a program that runs for
  weeks. The fix is one for every OS: the shell hears that the zone changed (macOS posts
  `com.apple.system.timezone` through `notify(3)`), reads it again and sends the core a new
  `LocalTime`, a new input that needs an amendment to BUILD.md section 3.3.3.
- **Read,** for ideas and no code: Apple's Libc
  ([localtime.c](https://github.com/apple-oss-distributions/Libc/blob/71bbe350ab79eef58113991d817ccc6165061a64/stdtime/FreeBSD/localtime.c)),
  CoreFoundation
  ([CFTimeZone.c](https://github.com/swiftlang/swift-corelibs-foundation/blob/a8b50edda6d730571f491f5889bace2c6d4fece4/Sources/CoreFoundation/CFTimeZone.c)),
  time
  ([unix.rs](https://github.com/time-rs/time/blob/3ce1048391093bfd058b06140357856a9a9e06e1/time/src/sys/local_offset_at/unix.rs)),
  chrono
  ([unix.rs](https://github.com/chronotope/chrono/blob/e7742ad343abc486d11655b2b8e1a6520e6e82ec/src/offset/local/unix.rs)),
  jiff
  ([unix.rs](https://github.com/BurntSushi/jiff/blob/ad59ac8f49aa07108a11b9e2e20bfe9e7562308a/crates/jiff/src/tz/system/unix.rs))
  and Go
  ([zoneinfo_unix.go](https://github.com/golang/go/blob/0066243b4935ff7770fb5f9d519495a2cebe15ef/src/time/zoneinfo_unix.go)).
  All six follow `TZ`.
- **Taken.** time's `localtime_r` and `tm_gmtoff`, which it too counts as safe beside other
  threads on macOS. Apple's libc locks the zone. It copies `TZ` under the environment's lock only
  from Libc 1725 (macOS 26); macOS 15 reads it with no lock
  ([localtime.c](https://github.com/apple-oss-distributions/Libc/blob/63976b830a836a22649b806fe62e8614fe3e5555/stdtime/FreeBSD/localtime.c)),
  which is safe here because nothing in Eileen changes the environment (`clippy.toml`).
- **Better here.** time asks for one instant and must ask again at the next. This finds two
  years' changes to the second, so the core asks no OS for them. Libc, chrono and Go fall back
  to UTC without a word when `/etc/localtime` cannot be opened; here that is an error.

A2 started on 2026-12-21 with the real microphone and speakers. The new `eileen-audio-mac`
opens the default device each way through an AUHAL unit, hears of a new default, a lost
device and a new rate from Core Audio's own listeners, and reads the microphone's access
state. `eileen-audio`'s device layer (WP4 part 10) runs on it unchanged but for what macOS
needs and every OS can test: a refused microphone stays closed and is named in the log and
in the stream's health, one that gives exact zeros for 5 s is told from a quiet room, and a
microphone at 24 kHz, a Bluetooth headset's rate, has a conversion of its own, offered on
macOS alone, as BUILD.md sections 2.8 and 6.6 list the rate since #873.

After review (2026-12-23): a panic in a callback is caught at the edge of the frameworks' C,
where it would have ended the whole core, and that stream gives no more buffers, so the device
thread opens another after about a second of silence (1 to 1.5 s). A captured buffer is stamped
less the device's own latency, safety offset and stream latency as well, read at the open: some
127 ms on an iPhone used as the microphone, which the first stamps left out.

`cargo xtask lint-repo` holds the frameworks where #873 put them: under check 10, a `#[link]`
(however spaced, inner or outer, under any depth of `cfg_attr`) passes only in the `ffi` module
of a `-mac` crate directly under `crates/`, and only for CoreAudio, AudioToolbox or AVFoundation
as frameworks, for LocalAuthentication in `eileen-shell-mac` alone (since #1165), for
ApplicationServices, AppKit, CoreFoundation and CoreGraphics in `eileen-desktop-mac` alone
(decision D112), or for `objc`, its keys in any order and spacing; anything else is reported
(`lint_repo::code::tests::a_native_link_outside_a_mac_crates_ffi_module_or_list_fails`), and
`eileen-audio-mac`'s four links pass (`the_mac_audio_crates_own_links_pass`). A build script
that prints `rustc-link-lib`, `rustc-link-arg` or `rustc-flags`, and a `.cargo/config` whose
`rustflags` pass `-l` or a `link-arg`, are reported too
(`a_build_script_or_cargo_config_that_links_fails`). Not seen: a `link` a macro pastes into an
attribute, and a workflow's `RUSTFLAGS`.

What was read, with commits, is in the module doc of
[`device/coreaudio.rs`](../../crates/eileen-audio/src/device/coreaudio.rs): cpal 0.18.2's
Core Audio host, coreaudio-rs 0.14.2 under it, Chromium `087107eee2d3`, OBS Studio
`8057a2e642bd`, WebRTC in `LiveKit`'s tree `02b23792db1a` and Zed `424843ec7fd8`. Taken:
AUHAL, capture at the device's own rate, listeners on Core Audio's own thread, a state read
that never asks. Better here: no lock or allocation on the audio thread, no pointer in a
listener's hands, no device setting changed, and a refusal or a run of zeros that is named.

Measured on the reference Mac (macOS 27.2.1), playing exact silence on its own speakers:
the owner tests found 48 000 frames a second, within 7 percent over half a second, and
nothing allocated by `eileen-audio`'s code on the real audio thread. A C program making the
same calls found 512 frames a buffer, an open in 5 to 8 ms, a first buffer some 20 ms after
the start, a stop in 2 to 12 ms and no callback after it.

Left for A2: the wiring into `eileen run`, with the moment that asks for the microphone; the
process tap as the echo reference; `AudioEndpoints`; the global mute, the menu-bar item and
the mute key; a microphone at 8 kHz (an older hands-free headset), 32, 88.2 or 96 kHz, all
refused and logged today. Not verified: everything
that needs an open microphone, a headset, or a default device that changes. The owner tests in
`device::coreaudio::owner_pc` say how to run what a person has to watch.

The build guard's crash cleanup tests run on the macOS lane too: killing `cargo xtask`
mid-build or a guarded cargo leaves no stand-in rustc running, and both run 10 nice levels
down. They wait on a socket each stand-in listens on, a short path in the temporary folder.

### Pipes and caller checks (`wp13/supervisor-ipc`)

`eileen_supervisor::ipc` got its macOS side in `src/ipc/macos.rs` and `src/ffi/macos.rs`, in two
steps. The first is the sockets and the process at the other end:

- **Where.** `eileen/` in the user's own cache folder, which `confstr` names, mode 0700, checked
  for owner, mode and access control list on an open descriptor at every bind and connect, never
  repaired. The access list matters: macOS reads it before the mode, so a folder of mode 0700
  can still let anyone in. The one variable that moves the folder, `DIRHELPER_USER_DIR_SUFFIX`,
  is refused, since two servers in two folders would both hold one name.
- **The 104 bytes.** An address names the checked folder by device and inode
  (`/.vol/<device>/<inode>/<name>`), about 25 bytes before the name. It also means that a
  folder swapped after its check is not the one used.
- **One server.** An `flock` on `<name>.lock` for the server's life, as on Linux. A socket left by
  a crash is replaced only under that lock and only when a connect to it is refused.
- **Who is there.** The socket's audit token names the process and the version of its id, which
  the kernel changes at every fork and exec. The version travels with the connection's moment, so
  a caller that has ended, or runs another program, by the time it is checked is refused. The
  kernel finds the process by its id at the accept, so one that took over the id of a caller that
  was gone by then passes, as on Linux. Its image is the path the kernel names, and only while the
  file at that path is the one mapped. That tells an update, a removal or a mistake, not a hostile
  process of the same user: it can map the real file itself, or load its code into the real
  program. The check to add for that is the peer's code signature by its audit token, once builds
  are signed with the hardened runtime and library validation.
- **A child inherits no half-made socket.** macOS marks a socket to close on exec only once it
  exists, so a child that started in between kept a copy of another caller's connection for its
  whole life: 42 and 49 of 4000 children did, with two processes connecting without a pause.
  Starts and sockets now take turns, one for the whole process (`ipc/macos/apart.rs`), and then none did. A
  start waits for an accept's one poll. An accept that finds a child starting waits as it does for
  a client, holding no thread, and goes before the next start if it polls within 5 ms. The loopback listener takes its turn
  through `ipc::accept_uninherited`. A socket another crate opens, such as an HTTP client's, does
  not. Starts take turns with each other as well, because Rust's `Command` makes a child's own pipes
  in the same two steps. Go has this lock (`syscall.ForkLock`, 0066243b) but accepts without it on
  macOS. Chromium (8ea731f8) and libuv (a60e2b55) have the kernel do it
  (`POSIX_SPAWN_CLOEXEC_DEFAULT`), which is better once Rust's `Command` can ask for it.
- **Left open: a start that hangs.** `posix_spawn` took under 1 ms at most, but a program or a
  working folder on a file system that has stopped answering can hold it for as long as that does,
  and nothing here can end it. Until it returns no accept goes through, on any pipe or on the
  loopback, and their clients wait in the backlog. Every other start, bind and connect holds its
  thread for 2 s in all and then fails: one deadline, however often other starts take the turn
  first. At most four calls wait or start at once, and one more fails at once. Each such wait, and
  the start itself, first hands its tokio worker's other tasks to a thread of the blocking pool
  (`block_in_place`); while the pool is full that hand-off waits, and so would the worker. The core
  has 16 there and the four take at most a quarter, so the runtime keeps every worker, its timers
  and its accept loops, and an accept's own deadline or stop still counts. Other users that fill
  the pool themselves are outside this. Go does the same
  with a processor stuck in a system call (`handoffp`); libuv and tokio's own `Command::spawn`
  block the thread that asked. The tests hold the turn in place of such a start; no real one was
  brought about. `POSIX_SPAWN_CLOEXEC_DEFAULT` needs no turns, so it would close this too.
- **Rules no test fails without**, each found by taking it out: the check of the caller's user ids,
  the second read of the pin in `Peer::open`, the size of a kernel record, the owner of the sockets'
  folder, the clock read before the peer, and the turn at the loopback listener's accept. A test of
  one needs a process of another user, another kernel or a moment that cannot be held still.
- **Token files** are written whole with mode 0600 and an emptied access list, since a new file
  takes the entries its folder marks as inherited.

The second step is which job a caller is in (`ipc/macos/lineage.rs`) and whose a loopback
connection is (`ipc/macos/tcp.rs`):

- **A job is a child and what descends from it.** The kernel numbers each process once and never
  again, and each process keeps its parent's number and the version its parent's id had at the
  fork. A link counts only when both match a living process, so an id taken over by another
  process never passes for the parent. A caller whose chain reaches a registered child is in that
  child's job.
- **Outside must be shown too.** A caller is outside when it, or a process its chain reaches, is
  older than the core, or when it is in another coalition than the core: launchd starts each app
  in its own, and only launchd and programs Apple entitles can start one in another. It must be
  outside every other run of Eileen in the same way ("What another run started" below).
  Everything else is unknown, and refused in every row of the
  [caller table](../MACOS.md#6-testing-on-macos).
- **Measured** on 27.2.1 (26B8132, arm64) over 1203 processes: 1196 chains reached launchd whole,
  the longest of 8 links, and the 7 broken ones were crash reporters that orphan themselves. A
  child changed its session, its process group and its responsible process at will, so none of
  those can name a job. The audit session is the whole login's, and a coalition of its own takes
  Apple's entitlement.
- **What a descendant can still do.** Alone it can only become unknown, by orphaning itself, while
  its core lives and after. It can ask a program outside the job to start something for it:
  launchd (`launchctl`, `open`), a terminal, a `tmux` or `ssh` server already running. What that
  starts is outside. Job Objects have the same limit with the Task Scheduler and WMI. And it can
  take away the mark its run left, a file of the user's own; a file it adds there can refuse every
  caller from outside until the next boot, but lets none in.
- **What it costs.** A background process is refused, where Windows accepts it, when its parent has
  exited, as a `tmux` server's has, or lives but has run another program since, as after
  `foo & exec bar`. So is all that starts under it, such as every shell and every Claude Code inside
  that `tmux`. This holds for one that started in the same coalition after this core, or after
  another whose mark is still there, earlier or later than this one. One that started while a core
  ran keeps that core's mark there itself, so it is refused however often Eileen restarts. The
  coalition is a terminal's for an Eileen started from one, and an Eileen that is an app of its own
  shares its coalition with nothing else. Before macOS 15.4 the kernel does not record the parent's
  version, so there only a registered child itself is in its job and a session's shim is refused.
- **Left by a crash.** A server that is killed leaves its socket and lock file, both empty. The
  next server of that name replaces them, but a session's name never comes back, so they add up
  in the cache folder. A sweep at the start of a run, taking each name's lock first, is still to
  be written.
- **Loopback.** macOS names no owner for an address, so the sockets of every process of the
  user's are read, 2 ms over 877 processes. Two holders of one connection name nobody. Only open
  descriptors are counted: a client that hands its connection on by a Mach file port or in an
  unread message is still named, and could relay the bytes as well.
- **More rules no test fails without**, found the same way: the IPv4 flag of a socket's record, the
  addresses beside the ports in the loopback match, and the kill of a child that could not be
  entered in its job.
- **What another run started** is refused (`ipc/macos/runs.rs`). A crash leaves processes behind
  that are older than the next core, and a second Eileen, as a Mesh node beside `eileen run`, starts
  some that no registry of the first holds. So each run says which process it is before its first
  child, with an empty file made by `ipc::adopt_orphans`:
  `eileen/runs.d/<boot>.<form>.<process id>.<number>.<coalition>`. A check reads the names and walks
  the caller's parents once, and the caller is outside only if that chain shows it outside this run
  and outside each of those. Saving the leaders of a run's jobs would not help, since an orphan's
  chain is broken already, and asking for a whole chain to launchd would refuse everything under a
  `tmux` server older than the core.
  - **Refused with no sure answer.** A mark that cannot be read, a folder that is not the user's
    alone, more than 256 files, and no mark of this run's own among them. The marks are read before
    the parents: the other way round, a run could be passed in the walk, end, and have its mark taken
    away before the marks are read. And the caller must still live after them: a mark goes with the
    last process its run left, which may have been the caller.
  - **Which marks go.** Those of another boot. That of a run that has ended, once nothing it started
    lives: when the processes shown to be in its coalition and outside it are as many as the kernel
    counts there after them. A list of processes alone can miss one, since macOS cuts it to the
    number of processes counted before it. And that of a run that has ended while an earlier one of
    the same coalition stays, since whoever is outside the earlier one is outside this one too. One
    run at a time takes marks away, under a lock that a run that starts does not wait for: two at
    once could each drop a mark that the other relied on.
  - **At the end.** `ipc::end_run` lets the process start no more children, and takes its mark away
    if nothing it started lives. Without it every run that ends in order would leave a mark, and
    refuse the background processes that the user starts later from the same terminal. It tries for
    up to half a second, since another run can be at the marks, and since the kernel counts a
    process until it is torn down, some time after its number can no longer be read: while some of
    the coalition end at every moment, nothing can be shown. If they do all that time, the mark
    stays until the next run starts, and for longer if a background process of the user's has
    started in the same coalition meanwhile. Behind a child whose start hangs it first waits for
    its turn, as every start does, for up to 2 s.
  - **Measured** on 27.2.1 (26B8132, arm64), in a debug build: 0.07 ms for a whole check with one or
    two marks and 0.24 ms with 250; 1.9 ms for a first look at a coalition of 235 among 1320
    processes and half a millisecond for each later one, up to 32. With nothing left that showed
    600 times of 600, and as often while one process after another started in the coalition, 750 a
    second; with six such streams at once, 82 times of 600. Of 24 runs that ended amid the tests of
    two crates, each took its mark away, the slowest after 284 ms. The kernel's count was never below
    the processes that lived after it, in 121,000 readings, 40,000 of them amid 6,000 forks and
    execs a second. A folder that four threads change all the time never left out a file that
    stayed, in 110,000 readings.
  - **Tried with a real crash**, by hand: `eileen run`, with the scripted stand-in for `claude`
    and no sound device, was killed. A later process that began a run through this library refused
    what the session had left behind and what that started since, and let in the shell and a process
    started after the crashed run. A later `eileen run` kept the mark and took away its own as it
    stopped, and the mark went once all that was left had ended. Not tried: a survivor that calls the
    owner's pipe, whose token nothing writes yet, and a real session of a vendor's CLI. The tests use
    a helper in place of each run.
  - **On other systems.** `ipc::refuses_what_other_runs_started` says yes on Windows too, whose Job
    Objects end with their run. It tells two runs at once apart by nothing but the one name of the
    owner's pipe. On Linux it says no: what outlives a run is the user's service manager's child.
- **The watchdog of [MACOS.md section 5](../MACOS.md#5-processes-ipc-and-security-on-macos)** is
  not built, and nothing here stands in its way. It kills by process group, whose id the core
  knows from the same spawn that enters the registry. The numbers can also tell it that an id
  still is the child it was given, and find a descendant that left the group while its parents
  live. An orphan that left the group stays the open case of invariant 8.

The test `each_server_takes_a_caller_only_from_its_own_place` runs the caller table over the real
dispatcher sockets and the hook endpoint, with real processes in each place. A property test
(`ipc/macos/drawn.rs`) draws processes that fork, run other programs, exit and come back under the
same ids, and runs that begin, crash and end, also between two answers of the kernel: no process that
a run started is ever outside to any run, and one whose whole chain meets no run always is.

Prior art, all read in code: Tailscale's `safesocket` (3b4da244) and `peercred` (35a0c7bd),
Watchman's listener (3549ded8), Chromium's named channel and process requirement (af0fe44f) and its
process singleton (b184f317), VS Code's `ipc.net.ts` (7c72ad73), Zed (424843ec), GitHub's Actions
runner (cf65f3ec), Santa's process tree (5d9cfbfb) and XNU itself (xnu-12377.121.6, ac9718fb).
Taken: the audit token in place of the process id alone (Chromium, Santa), the connect that tells
a stale socket (Tailscale), the chain of parents (Santa), a mark that is a name (Chromium). Better
here: a link is proven by numbers that are never reused and by the version the parent had at the
fork, where Santa's first scan trusts the parent id and so reads an orphan as launchd's child;
the lock closes the race Tailscale's own comment admits, the token's version is kept with the
connection rather than read when the check runs, the folder is checked and then used by its
inode, and nothing is unlinked unchecked as Watchman and Chromium do.

### Each child in a session of its own (`wp1/mac-child-session`)

On Linux every supervised child calls `setsid` before exec; on macOS children stayed in the run's
session, with its controlling terminal. A child could then put keys into the terminal that a run
with `--console` reads (`TIOCSTI` on `/dev/tty`), and a console key there is to unmute. Now
`eileen_supervisor::spawn` starts each child on macOS in a session of its own: `ffi::own_session`
adds a `setsid` between fork and exec, one call that is async-signal-safe, and the child leads its
own process group as before. std calls `setpgid` before a `pre_exec` closure, so the
`ProcessGroup::leader` wrapper gives way to a small `OwnSession` wrapper whose child wrapper is
`ProcessGroup`'s, which kills and reaps by the group whose id is the child's.

Tests (`tests::macos`): `a_child_leads_a_session_of_its_own_with_no_terminal` failed before the
change (the helper's session was the test's) and passes after; `killing_a_child_ends_its_whole_group`
and `dropping_a_child_ends_its_whole_group` fail when the wrapper hands the plain child back, which
kills only the leader. The caller checks and the job registry place a process by its kernel
numbers and living parents, never by session or group, so they are unchanged.

Read: process-wrap 10.0.1's `ProcessSession` (`src/tokio/process_session.rs`) and `ProcessGroup`,
and std's Unix spawn at Rust 1.99.0 (`library/std/src/sys/process/unix/unix.rs`, daa8d75b), whose
order (`setpgid`, then the unstable `setsid`, then the closures) rules out combining the group
wrapper with a `setsid`. Taken: `ProcessSession`'s design, one session and its group per child.
Better here: the `setsid` sits in this crate's `ffi` with its safety argument, as Linux's does, and
the tests check the terminal itself, not only the ids. Left: std's `CommandExt::setsid`
(`process_setsid`, unstable) would let the spawn use `posix_spawn` with `POSIX_SPAWN_SETSID`
again instead of fork and exec; take it once it is stable.

### The HUD's texts (`claude/project-thread-4aet1j`)

`eileen-hud-mac` starts with the engine that the layout asks how much room a text takes
(`eileen_platform::hud::TextMeasure`), on Core Text with the system's own font. It shapes each
paragraph once and takes its lines from Core Text's typesetter. The lines it counted are the very
lines it hands out to be drawn, each with its place in the text's box; a text that does not fit ends
in an ellipsis, a caption shows its last lines, and a page of a long text the lines from its first
one on, each as it is in the whole
(`the_pages_of_a_text_show_each_of_its_lines_once_and_as_it_is_in_the_whole`).

- **Read.** Zed's gpui 0.2.2
  ([line_layout.rs](https://docs.rs/crate/gpui/0.2.2/source/src/text_system/line_layout.rs),
  [line_wrapper.rs](https://docs.rs/crate/gpui/0.2.2/source/src/text_system/line_wrapper.rs),
  Apache-2.0) and the Core Graphics backend of piet 0.7.0
  ([text.rs](https://github.com/linebender/piet/blob/v0.7.0/piet-coregraphics/src/text.rs),
  [ct_helpers.rs](https://github.com/linebender/piet/blob/v0.7.0/piet-coregraphics/src/ct_helpers.rs),
  Apache-2.0 or MIT). Ideas only; no code was copied.
- **The same.** From gpui, a text stays laid out for as long as each frame, or the one before it,
  asks for it. From piet, one layout answers both the measuring and the drawing.
- **Better here.**
  - gpui finds where a line ends by adding up the widths of single letters, which is wrong for
    letters that join or move closer, and it may break a Thai word anywhere. The typesetter knows
    each script's rules and measures the shaped line.
  - piet takes a text's direction from its first letter that has one. A name in Hebrew at the start
    of an approval would then move the rest of the question to its other side, so here a text reads
    from left to right as a whole, and the words in it as their script does.
  - The width a text says it takes is tried again. The space between two letters depends on both, so
    a line can need a little more room before it is cut from the next one than after, and a button
    as wide as its text would then wrap it (`a_text_fits_in_the_room_the_engine_says_it_takes`,
    over 14 texts, Hebrew, Arabic, Japanese, Thai and emoji among them).
  - A text that Core Text calls too much work to lay out has no answer. It shows as an ellipsis, and
    the layout offers no click that agrees to it.

### The HUD's pictures (`claude/project-thread-4aet1j`)

`eileen-hud-mac` draws each layer of a frame into a picture of its window: the shapes with Core
Graphics, the texts in the lines that they were measured in, and for icons the system's own symbols
in the item's colour. `eileen-hud`'s tests draw with it whatever the strip can click on, each thing
the microphone does, every indicator, an outline with its label, all of it at once, also in the
colours for more contrast, and each page of a long question and of a long reply, at one and at two
pixels a point (`every_sample_can_be_drawn`).

- **Read.** The Core Graphics backend of piet 0.7.0
  ([lib.rs](https://github.com/linebender/piet/blob/v0.7.0/piet-coregraphics/src/lib.rs), Apache-2.0
  or MIT) and what Alacritty draws its letters with, crossfont 0.9.0
  ([darwin/mod.rs](https://github.com/alacritty/crossfont/blob/v0.9.0/src/darwin/mod.rs),
  Apache-2.0). Ideas only; no code was copied.
- **The same.** A letter is drawn by the main processor into a picture in memory, as in crossfont,
  and what a clip or a text changed about the context is set back after it, as in piet.
- **Better here.**
  - A layer with something in it that cannot be drawn is refused whole, because a click may agree
    only to what shows; a live thumbnail alone may be missing, since no click agrees to anything by
    it. A picture that the system has no memory for is refused as a fault, not as something that
    cannot be drawn, because the next try may get it. piet leaves out an image with nothing in it
    without a word, and its `finish` says that all went well whatever happened.
  - piet draws a line along the middle of a rectangle's edge, so half of it lies outside. Here all
    of it lies inside, and a button never shows where a click on it would miss
    (`a_stroke_stays_inside_its_rectangle_and_leaves_the_middle`).
  - crossfont lets macOS thicken the letters, as it does by default, over a background that it
    paints first. The HUD's windows let what is behind them through, for which that is not made, so
    here it is off, and a letter is as strong as the part of the pixel that it covers.
  - Core Graphics ends the process when it is asked for round corners larger than the rectangle.
    Here they are the largest that fit
    (`corners_are_round_and_never_more_than_the_rectangle_has_room_for`).
### Which programs use the microphone

`eileen-audio-mac` reads which processes capture or play at this moment, by process id and bundle
identifier, and `eileen doctor audio` prints it on a Mac beside the microphone's permission.
`eileen_audio::elsewhere` looks at it four times a second in a run with the real microphone and
tells the core when another program starts or stops using a microphone (`MicInUseElsewhere`: section
2.8 keeps Eileen silent then, and has her answer only to her name) or starts or stops playing
(`OtherAudio`, which the core does not use yet).

Core Audio keeps an object for each process that uses audio since macOS 14.2
(`kAudioHardwarePropertyProcessObjectList`), with whether it runs input and output. Read for it:
side-huddle 0.2.1, a meeting recorder, whose macOS part polls the same list, and an article by the
author of another on the listeners for it, which fire in bursts and have to be told apart from one's
own process. Taken from both: the process list and not "the device runs somewhere", which is always
true while Eileen keeps the microphone open herself. Different here: one plain read that says who,
with an error when the list cannot be read, so that not known never passes for nobody. The caller
leaves out Eileen's own processes, since the core and the desktop process both read it.

**What counts as another program.** macOS' own listeners are on the list too. Read for it:
donethat-electron's #18 (merged 2026-11-03), a time tracker that recorded two hours by mistake:
`corespeechd`, which listens for "Hey Siri", captures while the speakers play, and after a crash it
came back with no bundle identifier, so a rule on identifiers alone let it through. Sapphire's issue
176: `historicalaudiod` captures all the time and has no identifier either. Taken from the first: a
program without an identifier is told by the folder of its file, and Safari's `com.apple.WebKit.GPU`
counts, since web pages capture through it. Different here: the file decides for every process, and
not only for those without an identifier; it comes from the kernel (`proc_pidpath`) and not from
`ps`; Apple's own apps, such as Music and Voice Memos, count as apps; and so does `avconferenced`,
which carries FaceTime's and Phone's calls (others keep it on their lists of call apps, such as
stenoai). A command line tool that captures counts, as in both.

**What counts as a microphone.** Sound tools, such as equalizers, capture all the time what the
computer plays, from a device that they make themselves. That would keep Eileen silent for good, so
a process counts only when one of the devices it captures from is not a virtual one, or is put
together from others of which one is a microphone. macOS can name a device that the process plays on
instead of its microphone (seen with FaceTime after a change of microphone,
developer.apple.com/forums/thread/748257), so a device that the process also plays on counts.

**When it counts.** Side-huddle and Mac Note Taker take each change as it comes. Here a microphone
counts at the first look, since what is said in a call must not reach a model: the core allows for
512 ms (`TAKE_GUARD`), and four looks a second stay below it. Playing counts after a second and a
half, so that a short alert is no film; both are over after as long without them, so that a call that
moves to a headset stays one. A look asks `coreaudiod` and may hang, so one is out at a time, off the
async threads. After five seconds of misses something counts as playing, and the terminal says that
a call cannot be told.

**Not verified yet:** the list on the owner's Mac with nothing on, in a call and with dictation on;
what four looks a second cost there; and the rule for sound tools, with one of them. A program that
keeps a microphone open for good, as some dictation apps may, keeps Eileen silent; the terminal says
so once, and that `eileen doctor audio` names it. An app that keeps a silent stream open counts as
playing. What an iPhone plays through the Mac (AirPlay) and what VoiceOver says do not count, since
macOS' own services play them.

The bundle identifier comes as a `CFString`. Section 4.1 lets this crate link no Core Foundation, so
it is read as the `NSString` that it is too, through the Objective-C runtime the crate links already.

### The HUD's windows (`claude/project-thread-4aet1j`)

`MacHudSurface` makes the HUD's process an app without an icon in the Dock and shows a frame in two
panels (`NSPanel`) that have neither a frame nor a shadow: the overlay, which lets every click
through, and above it the strip, which takes them. Both stand on every space, above every app's
windows, the Dock and the menu bar, and leave the keyboard and the front to the user's app. A panel
holds a finished picture, and gets a new one only when its layer changed, so nothing is drawn while
the HUD stands still. The tests of the program (below) show the windows: they need the first thread
of a process, which a test does not have.

- **Read.** Handy 0.10.3, whose overlay shows while the user dictates
  ([overlay.rs](https://github.com/cjpais/Handy/blob/v0.10.3/src-tauri/src/overlay.rs), MIT); the
  popups of Zed's gpui 0.2.2
  ([window.rs](https://docs.rs/crate/gpui/0.2.2/source/src/platform/mac/window.rs), Apache-2.0);
  and what Electron says of keeping a window out of captures
  ([browser-window.md](https://github.com/electron/electron/blob/main/docs/api/browser-window.md),
  MIT). Ideas only; no code was copied.
- **The same.** From Handy and gpui, panels of the kind that can be clicked while another app stays
  in front (`nonactivatingPanel`), on every space and beside an app in full-screen mode.
- **Better here.**
  - Handy's overlay is one window, which takes every click on it. Here what only informs lets the
    click through to the app below, and only the strip with the buttons keeps its own.
  - gpui puts a popup above the menus that the user opens (`NSPopUpMenuWindowLevel`). Here both
    panels are above the menu bar and below an open menu.
  - Neither keeps its window out of screenshots and screen shares. Here `sharingType` is `none`.
    Electron sets the same and warns that an app which captures with ScreenCaptureKit shows such a
    window all the same. On GitHub's Macs none did (macOS 15.8, 26.7 and 27.0, on 2026-12-25):
    `screencapture`, a screenshot by ScreenCaptureKit and a live stream by it left both panels out,
    and showed them when they were shared. The apps that the owner calls with are still to be tried
    ([MACOS.md](../MACOS.md#9-risks-to-verify-on-the-owners-mac)).
  - The pictures of both panels change in one transaction, which is on its way to the screen before
    the call returns. So a button does not stand beside the text of the state before it, and the HUD
    knows from when on the user could see what a click agrees to. Apple says that of what the panels
    show, and not of where they are and how strong they show.
  - Handy and gpui show a panel of an app that the user opened. The HUD starts behind the user's
    work, and a process that may come to the front does so when its first window shows: with the
    policy `accessory`, which hides the icon in the Dock too, in 29 of 30 starts on GitHub's Macs,
    ten each with macOS 15, 26 and 27. With `prohibited` it did in none of 30, and its panels show
    and take clicks all the same. The library behind Handy's panel sets that policy for the moment in
    which it makes one
    ([builder.rs](https://github.com/ahkohd/tauri-nspanel/blob/v2.1/src/builder.rs), MIT or
    Apache-2.0), and Firefox gave it to its helper processes
    ([bug 1812567](https://bugzilla.mozilla.org/show_bug.cgi?id=1812567)). Here it stays for good, so
    the HUD cannot come to the front later either.

### The HUD's clicks and wakes (`claude/project-thread-4aet1j`)

`MacHudSurface` waits for the next event as `HudSurface` has it: a press of the main button on the
strip, a change to the display, a call of the waker from another thread, or the end of the time. A
wait costs nothing until one of them comes. Every click says `physical: false` until the click of a
real hand has been seen to carry the marks that tell it from a program's (below).

- **Read.** GLFW 3.4
  ([cocoa_window.m](https://github.com/glfw/glfw/blob/3.4/src/cocoa_window.m), zlib) and SDL 3.2.0
  ([SDL_cocoaevents.m](https://github.com/libsdl-org/SDL/blob/release-3.2.0/src/video/cocoa/SDL_cocoaevents.m),
  zlib). Ideas only; no code was copied.
- **The same.** The app waits in `nextEventMatchingMask` until a date, and another thread ends that
  with an event of the program's own, which it posts before all others. Each entry has an
  autorelease pool of its own, because no loop of `AppKit`'s runs that would empty one.
- **Better here.**
  - GLFW posts an event for every call. Here one is on its way at a time, however often the core's
    lines wake the HUD before it looks.
  - Both hand every event on to `AppKit`. Here a press of the main button goes no further than the
    HUD, so it can make no window the one with the keyboard.
  - A click is where and when the button went down, and not where the pointer is by the time the HUD
    looks. Both take the place inside the window, which counts from a corner of the window as it was
    then: after a strip that grew or shrank since, the click would answer another button. Here it is
    the place on the display, whatever the strip did since (`every_pixel_of_a_window_comes_back`).
  - Both wait until a date. A wait here goes by the time since the Mac started, which nobody sets
    back.
  - The system tells of a change to the displays many times a second while it makes room for an HDR
    picture. Chromium waits a twelfth of a second between two of those
    ([screen_mac.mm](https://github.com/chromium/chromium/blob/140.0.7339.80/ui/display/mac/screen_mac.mm),
    BSD-3-Clause). Here the frame is drawn again only when the first display has another size, place
    or scale. Nobody can drag the panels, and the system leaves such windows where they are.
  - A program that the user lets control the computer can move them all the same, as it can those of
    every app, and on GitHub's Macs both stayed where one had put them (macOS 15.8, 26.7 and 27.0,
    2026-12-25). `AppKit` tells the program whose window moved, so the HUD puts both back at once, and
    all that they show counts as new then, since a click finds its button by the place where the strip
    belongs. Chromium's dialogs wait again after such a move too
    ([windows_stationarity_monitor_mac.mm](https://github.com/chromium/chromium/blob/140.0.7339.80/ui/views/windows_stationarity_monitor_mac.mm),
    BSD-3-Clause), and stay where they were moved.
- **Left.** A program can lay a window over the strip that lets clicks through, and a click then
  agrees to something that the user does not see. Android drops a touch that went through the window
  of another app, unless that one is faint
  ([tapjacking](https://developer.android.com/privacy-and-security/risks/tapjacking)). On a Mac no
  click counts as the user's yet. The first that does has to settle this too, and a tool that dims
  the whole screen must not take every answer from the user.

### The HUD's program on a Mac (`claude/project-thread-4aet1j`)

`eileen-hud` runs on a Mac. It reads the core's state lines from standard input, shows them in the
two panels and writes the clicks that count to standard output, until the core closes its pipe. What
goes wrong it says on standard error, which the supervisor takes into the core's log. The runtime
does not start it yet.

Its tests start it as the core would and look at it as any other program can: the window server's
list says where each window is, how strong it shows and that nobody shares it; a script clicks; a
screenshot is taken; the display gets another size; a small program moves the windows
(`it_goes_back_when_a_program_moves_it`); and an app of the tests' own is in front of the HUD or
behind it. GitHub's Macs have a screen and let a program do all that, so CI's Mac lane runs the
tests.

- **Read.** Electron 38's tests
  ([screen-helpers.ts](https://github.com/electron/electron/blob/v38.0.0/spec/lib/screen-helpers.ts),
  [api-browser-window-spec.ts](https://github.com/electron/electron/blob/v38.0.0/spec/api-browser-window-spec.ts),
  MIT) and those of Chromium 140's windows
  ([native_widget_mac_unittest.mm](https://github.com/chromium/chromium/blob/140.0.7339.80/ui/views/widget/native_widget_mac_unittest.mm),
  [ui_controls_mac.mm](https://github.com/chromium/chromium/blob/140.0.7339.80/ui/base/test/ui_controls_mac.mm),
  BSD-3-Clause). Ideas only; no code was copied.
- **The same.** As in Electron, a test on one of CI's Macs takes a picture of the real screen and
  looks for a colour that nothing else there has.
- **Better here.**
  - Of its switch that keeps a window out of screenshots, Electron only tests that it reads back as
    it was set. Here a screenshot has to show what is behind the HUD, and only that, in every pixel
    of its place (`a_screenshot_shows_what_is_behind_it`).
  - Electron and Chromium ask the program itself whether its window shows. Here the window server
    says so, and what a program only believes to show fails the test.
  - Chromium's tests put a click into the program's own queue, for the window that the program finds
    under the pointer. Here a click takes the way that a mouse's takes, through the window server
    (`a_program_s_click_is_not_the_user_s`). And the window server says who gets a click at a place:
    on the overlay the app behind it, on the strip the HUD
    (`a_click_goes_through_the_overlay_and_not_through_the_strip`).

### When the HUD hides on a Mac (`claude/project-thread-4aet1j`)

`MacHudSurface` tells the HUD when an app has the first display for itself, and until it no longer
has, the HUD hides, all but the bar of the bypass mode. An app has it while it hides the menu bar,
as a slide show or a game does, and while it is in full-screen mode and keeps the display awake, as
for a film. An app for calls may do that too; none was tried. Over an app that is only in
full-screen mode the HUD stays, since many people work in that mode all day. Terminals, editors and
players that have a full-screen mode of their own count the same in it: such an app covers the
display with a window and has the menu bar and the Dock hide by themselves.

macOS has no function that says whether an app in full-screen mode has a display. So the HUD shows a
window of one point there, all but clear, which may stand on every desktop and beside no such app
(`fullScreenNone`), and asks whether that window is visible. The system tells the HUD when the
answer changes, and when the app in front hides or shows the menu bar. It tells nobody when an app
starts to keep the display awake, so the HUD looks every 2 seconds, and only while that window does
not show. A look took 0.4 to 1.2 ms on GitHub's Macs, with macOS 15, 26 and 27. It looks anew for a
place of that window when something else has moved it off the display.

The system tells a program only some moments after its start who has the display: on GitHub's Macs
after up to 259 ms, in 72 starts during slides. A HUD that did not wait showed up on the slides for
a moment in 4 of 54 tries. So one that starts waits half a second before its first look, and shows
nothing but that bar until then.

An app that has the display may have put its window above every other. To show over Keynote's
slides, a window had to stand above the screen saver's level when [somebody
asked](https://stackoverflow.com/questions/6233702), and a game that uses SDL 2 puts its window at
the level of the one that covers a display which a program has taken for itself. The bar has to show
there too. So while an app has the display, the strip stands one level above that
(`CGShieldingWindowLevel`), and a click on the bar goes to the HUD
(`the_bar_of_the_bypass_mode_stays_over_slides_and_a_film`). Apple says that such a window [may not
show](https://developer.apple.com/documentation/coregraphics/cgshieldingwindowlevel%28%29) over a
display that a program has taken (`CGDisplayCapture`), as a game of SDL 2 does in a display mode of
its own. On GitHub's Macs with macOS 15, 26 and 27 it did, and the test does that too. Since macOS
10.13 no app's window shows above the screen saver ([Apple's
reply](https://developer.apple.com/forums/thread/91303)), so on a locked Mac it tells nobody
anything.

- **Read.** What keeps the display awake for a film, and in which process: Safari's engine
  ([WebPageProxy.cpp](https://github.com/WebKit/WebKit/blob/main/Source/WebKit/UIProcess/WebPageProxy.cpp),
  [SleepDisablerCocoa.cpp](https://github.com/WebKit/WebKit/blob/main/Source/WebCore/PAL/pal/system/cocoa/SleepDisablerCocoa.cpp),
  BSD-2-Clause), Chromium 140
  ([power_save_blocker_mac.cc](https://github.com/chromium/chromium/blob/140.0.7339.80/services/device/wake_lock/power_save_blocker/power_save_blocker_mac.cc),
  [video_wake_lock.cc](https://github.com/chromium/chromium/blob/140.0.7339.80/third_party/blink/renderer/core/html/media/video_wake_lock.cc),
  BSD-3-Clause), Firefox
  ([nsAppShell.mm](https://github.com/mozilla-firefox/firefox/blob/main/widget/cocoa/nsAppShell.mm),
  MPL-2.0), IINA 1.4.1
  ([SleepPreventer.swift](https://github.com/iina/iina/blob/v1.4.1/iina/SleepPreventer.swift),
  GPL-3.0), mpv 0.41
  ([common.swift](https://github.com/mpv-player/mpv/blob/v0.41.0/video/out/mac/common.swift),
  LGPL-2.1) and VLC
  ([iokit-inhibit.c](https://github.com/videolan/vlc/blob/master/modules/misc/inhibit/iokit-inhibit.c),
  LGPL-2.1). In all six it is the process that owns the window. What apps ask of the menu bar in a
  full-screen mode of their own: iTerm2 3.5.14
  ([iTermPresentationController.m](https://github.com/gnachman/iTerm2/blob/v3.5.14/sources/iTermPresentationController.m),
  GPL-2.0), kitty
  ([cocoa_window.m](https://github.com/kovidgoyal/kitty/blob/master/glfw/cocoa_window.m), GPL-3.0),
  Emacs ([nsterm.m](https://github.com/emacs-mirror/emacs/blob/master/src/nsterm.m), GPL-3.0), MacVim
  ([MMFullScreenWindow.m](https://github.com/macvim-dev/macvim/blob/master/src/MacVim/MMFullScreenWindow.m),
  Vim), Electron for VS Code
  ([native_window_mac.mm](https://github.com/electron/electron/blob/main/shell/browser/native_window_mac.mm),
  MIT), and again mpv
  ([window.swift](https://github.com/mpv-player/mpv/blob/v0.41.0/video/out/mac/window.swift)), IINA
  ([MainWindowController.swift](https://github.com/iina/iina/blob/v1.4.1/iina/MainWindowController.swift))
  and VLC
  ([NSScreen+VLCAdditions.m](https://github.com/videolan/vlc/blob/master/modules/gui/macosx/extensions/NSScreen%2BVLCAdditions.m)).
  Where games and overlays put their window: SDL 2.32.10
  ([SDL_cocoawindow.m](https://github.com/libsdl-org/SDL/blob/release-2.32.10/src/video/cocoa/SDL_cocoawindow.m),
  zlib), SDL 3.2.24, GLFW 3.4
  ([cocoa_window.m](https://github.com/glfw/glfw/blob/3.4/src/cocoa_window.m), zlib), Godot 4.5
  ([display_server_macos.mm](https://github.com/godotengine/godot/blob/4.5-stable/platform/macos/display_server_macos.mm),
  MIT) and Hammerspoon's canvas
  ([libcanvas.m](https://github.com/Hammerspoon/hammerspoon/blob/master/extensions/canvas/libcanvas.m),
  MIT). How boring.notch 2.7.3 finds an app in full-screen mode
  ([FullscreenMediaDetection.swift](https://github.com/TheBoredTeam/boring.notch/blob/v2.7.3/boringNotch/observers/FullscreenMediaDetection.swift),
  GPL-3.0;
  [FullScreenMonitor.swift](https://github.com/TheBoredTeam/MacroVisionKit/blob/v0.2.0/Sources/MacroVisionKit/FullScreenMonitor.swift),
  MIT). Ideas only; no code was copied.
- **The same.** As in boring.notch, full-screen mode alone need not hide what stands above: it can
  stay for all but the app that plays something.
- **Better here.**
  - boring.notch asks the window server through functions that Apple documents nowhere
    (`CGSCopyManagedDisplaySpaces`), and which any update can change. Here every call is a public one.
  - It hides for the app that macOS names as the one that plays, which is a browser in full-screen
    mode with music in another tab too. Here the app has to keep the display awake, and browsers do
    that only for a video that shows. A tool that keeps the Mac awake all day does not count, nor
    does the sound system, which asks for it while music plays on the display's own speakers: neither
    has a window that goes from one side of the display to the other.
  - All eight apps with a full-screen mode of their own ask the same two things of the system, that
    the menu bar and the Dock hide by themselves. A menu bar that the user has set to hide by itself
    reads so to other programs too, but without the Dock, even when both are set to hide (macOS 15.8,
    26.7 and 27.0 on GitHub's Macs, 2026-12-25). So the HUD goes by both.
  - In such a mode the window stands on the desktop, among those of other apps. The system lists a
    film that plays in a browser behind an editor as on the screen, so only the front one counts of
    the windows that go from one side of the display to the other
    (`a_film_counts_in_the_front_one_of_the_wide_windows`). IINA puts its window above those of other
    apps there, so a window counts at every level below the Dock's.
  - An overlay of Hammerspoon's stands at the screen saver's level all day. There a game of SDL 2
    covers it, and it covers open menus and the system's questions. The strip goes above all others
    only while an app has the display for itself, and to a level that such a game stays below.
  - For a film the answer is about the display that the HUD is on. `isOnActiveSpace` of a window, the
    other public sign, is about the display that the user works on: with a film on the first display
    and the user's click on the second, the HUD would come back over the film.
- **Left.**
  - For slides, and for a film in an app's own full-screen mode, the answer is about the app in front,
    since the system knows no other: a click into an app on a second display brings the menu bar back,
    and the HUD with it.
  - A web app that Chromium installed shows its windows from a process of its own, and the browser
    asks to keep the display awake
    ([remote_cocoa](https://github.com/chromium/chromium/blob/140.0.7339.80/components/remote_cocoa/README.md)).
    So the HUD stays over a film in such an app.
  - While the display sleeps or is locked over an app in full-screen mode, the HUD goes on looking
    every 2 seconds for as long as the Mac itself is awake.

### A demo of the HUD (`claude/project-thread-4aet1j`)

The example `demo` of `eileen-hud` shows the HUD on a Mac with nobody behind it. A short story plays
the core's part: what Eileen hears and says, a long reply in pages, two jobs, an approval, the bar
of the bypass mode with its list, the settings and a question. It answers the clicks, waits while the
microphone is off, hears nothing, and neither sends nor changes anything. The loop, the layout and
the windows are the program's own,
with two pipes between them and the story. With the word `shared` after its name, screenshots and
screen shares show the demo too.

Eileen takes some clicks only from the user's own hand. The story takes such a click from anyone, and
says whether it had both marks that tell the user's hand from a program (below). The terminal gets
the line of each click, and what macOS says of where it came from: the marks as `pid=` and
`device=`, the number that the press has for the device as `sender=`, and all that this is attached
to as `chain=` (`hud.click_source` in the log). So one sitting at the owner's Mac shows what
[section 9](../MACOS.md#9-risks-to-verify-on-the-owners-mac) has to find out about them.

- **Read.** egui 0.33's demos
  ([demo_app_windows.rs](https://github.com/emilk/egui/blob/0.33.0/crates/egui_demo_lib/src/demo/demo_app_windows.rs),
  MIT or Apache-2.0) and the preview of Zed 0.200's components
  ([component_preview.rs](https://github.com/zed-industries/zed/blob/v0.200.4/crates/zed/src/zed/component_preview.rs),
  GPL-3.0). Ideas only; no code was copied.
- **The same.** A test draws every step, as egui's draws every demo, so a change that breaks the demo
  fails CI on every system. As in Zed, stand-ins take the place of what is behind the parts shown.
- **Better here.** The test also clicks every control of every step, which neither of the two does,
  so no button of the demo is dead (`the_hud_shows_every_step_and_no_control_is_dead`). And on a Mac
  the demo is started, clicked and looked at on the real screen
  (`the_demo_shows_its_words_and_takes_a_click`).

### Telling the user's hand from a program (`claude/project-thread-4aet1j`)

A press names the process that made it, or none, and one that a device made carries that device's own
event. `ffi/source.rs` reads both, and climbs in the kernel's registry from that device to the
computer, by all that it is attached to ([section 4](../MACOS.md#4-each-trait-on-macos)). The first
tells a program's press, and the second a device without hardware behind it. Nobody has seen yet what
the click of a real hand carries. So in the HUD's program every click still counts as a program's, and
only the demo goes by the marks.

- **Read.** LinearMouse 0.11.4
  ([DeviceManager.swift](https://github.com/linearmouse/linearmouse/blob/v0.11.4/LinearMouse/Device/DeviceManager.swift),
  MIT) and Mac Mouse Fix 3.0.8
  ([ButtonInputReceiver.m](https://github.com/noah-nuebling/mac-mouse-fix/blob/3.0.8/Helper/Core/Buttons/ButtonInputReceiver.m),
  its own licence), which both find the mouse behind a click to treat each as its user has set it.
  Keycord ([README.md](https://github.com/Olivia295/keycord/blob/main/README.md), MIT) and Trackpad
  Rotator
  ([MTBridge.c](https://github.com/lazycatlabs/trackpad_rotator/blob/main/Sources/Engine/MTBridge.c),
  no licence), whose authors looked at the events of a real trackpad: they name an entry of the
  driver for touches (`AppleMultitouchDevice`), where those of a mouse name one of the driver for its
  events. And Apple's code of macOS 15.4 and 26.2 (APSL-2.0): the kernel writes a device's number into
  each of its events
  ([IOHIDEventService.cpp](https://github.com/apple-oss-distributions/IOHIDFamily/blob/IOHIDFamily-2222.60.11/IOHIDFamily/IOHIDEventService.cpp)),
  and attaches a device that a program made up to that program's connection
  ([IOHIDResourceUserClient.cpp](https://github.com/apple-oss-distributions/IOHIDFamily/blob/IOHIDFamily-2222.60.11/IOHIDFamily/IOHIDResourceUserClient.cpp)),
  which hangs on `IOResources`
  ([Info-IOHIDFamily.plist](https://github.com/apple-oss-distributions/IOHIDFamily/blob/IOHIDFamily-2222.60.11/IOHIDFamily/Info-IOHIDFamily.plist)).
  Ideas only; no code was copied.
- **The same.** As in LinearMouse, the device is the one whose event the click carries. Mac Mouse
  Fix reads its number from a field of the click itself
  ([EventUtility.m](https://github.com/noah-nuebling/mac-mouse-fix/blob/3.0.8/Helper/Utility/EventUtility.m)),
  since it found drags without such an event. Any program can write into that field, so here it only
  goes into the log.
- **Better here.**
  - LinearMouse takes a click without such an event for one of the mouse used last, and Mac Mouse
    Fix, as it is released, for one of a strange device. Here it is nobody's, since an approval may
    hang on it.
  - Both look among the devices that they know of. Here the registry is asked at each press, so a
    mouse that is gone counts for nothing (`source::tests::a_number_that_nothing_has_is_no_device`).
    What kind of entry the number is of counts for nothing either, since a program can choose the
    number that its press has, and would take a real mouse's.
  - None of them tells a device that a program made up from a real one. Here what it is attached to
    does (`source::tests::what_programs_make_up_hangs_on_no_hardware`). The kernel does mark such a
    device (`HIDVirtualDevice`), and lets its maker take the mark off again (`setPropertiesGated` in
    IOHIDResourceUserClient.cpp). The maker can have it go by any class's name too, since
    `IOObjectGetClass` gives out what a property of the entry says
    ([IOKitLib.c](https://github.com/apple-oss-distributions/IOKitUser/blob/IOKitUser-100222.60.2/IOKitLib.c)).
    What it hangs on no program can change, nor the number that the kernel gives each entry. Apple's
    kernel goes by the same two entries on its other systems, where the drivers of others may have
    real hardware only
    ([IOService.cpp](https://github.com/apple-oss-distributions/xnu/blob/xnu-12377.61.12/iokit/Kernel/IOService.cpp),
    "Third party driver may only match real hardware").
- **Tried.** On macOS 15.8, 26.7 and 27.0 at GitHub, as the user and as root (2026-12-26):
  - A press posted from inside an event tap, and a raw record posted to the app itself, as window
    managers do to give a window the keyboard, leave the program's number and no device's event.
  - A program can put the event of the Mac's own mouse on a press that it posts, with a function of
    the window server's library that Apple does not document (`SLEventSetIOHIDEvent`). The press
    arrives with that event, and with the program's number over the 0 that it had written there. A
    test on the screen clicks the demo like that (`the_demo_shows_its_words_and_takes_a_click`), so
    it would show a macOS that leaves the 0.
  - A press handed to the HID system with the number of the Mac's own mouse on it never arrives, by
    any of the seven kinds of client. A device of the program's own is refused there.
  - Root can have `IOResources` go by the name of the computer's class. Its number stays, so what
    hangs on it still counts for nothing.
  - A program that the user has allowed nothing can move the pointer, and neither a window nor an
    event tap hears of it. Its presses do not arrive.
- **Left.**
  - The marks say whose press it was, and not that it was meant for the strip. Any program can move
    the pointer under the user's finger, for instance between the two presses of a double click in
    its own window (`CGWarpMouseCursorPosition`, and on Windows `SetCursorPos`). In an event tap,
    which the user has to allow, it can move the press itself or make one of a movement, and
    `CGGetEventTapList` names the programs that have one. The first click that counts has to settle
    both, with the windows that let clicks through (above). It could ask that a device brought the
    pointer onto the strip some moments before, which belongs into the half that both systems share.
  - A press that the trackpad's driver makes at a program's word would have both marks. Whether it
    does that for any program shows only on a Mac with a trackpad
    ([section 9](../MACOS.md#9-risks-to-verify-on-the-owners-mac)).
  - A mouse over Bluetooth may read `virtual`, if a program of macOS' own speaks for it. The rule
    has to know that program then. `chain=` names the program that opened the connection.
  - The tools that make the clicks of a mouse anew, and the mouse of Karabiner-Elements, whose driver
    hangs on `IOUserResources`
    ([Info.plist.in](https://github.com/pqrs-org/Karabiner-DriverKit-VirtualHIDDevice/blob/main/src/DriverKit/Karabiner-DriverKit-VirtualHIDDevice/Info.plist.in)),
    count as programs. So did Mouse Keys in CI, where a program pressed the keys. Voice, and the check
    of the person, answer in their place.

## Surprises

On macOS 27.2.1 arm64, `cargo xtask pre-push` stopped before formatting with
`xtask: cannot write the report: No such file or directory (os error 2)`.
The [guard](../../xtask/src/guard.rs) opened its [memory counter](../../crates/eileen-buildguard/src/memory.rs)
by reading `/proc/vmstat` on every non-Windows host, and that file is absent on a Mac.
#226 fixed it with Mach VM statistics. It also found that pageouts can stay flat while
macOS swaps heavily, so the guard counted page-ins and swap-ins instead. Then Mach's
`pageins` turned out to count every file read through the unified buffer cache: a build's
own reads ran it at 6 to 90 MB/s with memory to spare (#254). Swap-ins alone measure
paging; low memory short of swap still refuses through the headroom check.

On macOS, `/var` is a link to `/private/var`, so a temporary folder's canonical path
differs from `std::env::temp_dir()`. The runners have no GNU `timeout` either.

Core Audio's header says that listeners are called on the main thread's run loop unless a
process says otherwise, which would leave a process without one deaf to a changed device. On
macOS 27.2.1 they are called either way. `eileen-audio-mac` still says so, for 15.4.

GitHub's macOS runners ship BSD `touch`, which has no `-d @seconds`. The step that dates
cached build artifacts before `main` saves them now uses `touch -t`, which GNU, Git Bash
and BSD all accept.

Of the sockets on macOS: an `accept` that finds no free descriptor closes the client it took
from the backlog, where Linux leaves it waiting (`uipc_syscalls.c`). A connect to a full backlog
is refused exactly like one to a socket nobody serves. A freshly copied program whose file is
removed before it has finished starting is killed: 92 of 300 runs of a test did that until it
waited for the program to say it runs.

## Decisions

- [D90](../DECISIONS.md#d90-macos-is-a-v01-platform) sets Apple Silicon only and
  requires S1 on macOS and Windows before v0.1 ships.
- [The plan](../MACOS.md#1-summary) set macOS 15.0 as the oldest release so the
  hosted arm64 checks can run on the same major release as the deployment target. It is
  15.4 since 2026-12-21: before it the kernel does not record what Eileen needs to prove
  which job a session's tool call comes from, so every such call would be refused. The
  other way was to accept a weaker proof there, or to say at start that sessions have no
  tools; nobody has to stay on 15.0 to 15.3, since the same Macs run 15.4.
- Core Audio directly, not cpal, for the microphone and speakers (2026-12-21). cpal's macOS
  host sets the device's rate for every app and fails where it cannot, never reports a new
  default microphone, says nothing of a refused one, and may close a stream after its drop
  returns. System frameworks need no crate, so no dependency joins the lock file.
- Recommended, for the owner to settle: Eileen's own canceller with the process tap, not
  Apple's voice processing unit. The unit is one call and Apple's own, but while it runs
  it turns every other app's sound down, and its least setting is not none; it takes over both devices at once; and it cannot be tested in CI. With the
  tap, sonora cancels music and videos as it does on Windows. The tap needs a permission of
  its own, so until it is granted Eileen's own PCM is the reference, which needs none and
  cancels her own voice, though no other sound.
- Before A2, hold `desktop.lock` while verifying which signed process macOS names
  for each permission. Record the result for both manual start and start at login.

## Outcome

Open.

### The screen (`eileen-desktop-mac`)

The Mac's half of the ten direct actions
([D112](../DECISIONS.md#d112-eileens-own-control-of-the-screen-stays-small-and-harder-work-goes-to-a-model-that-drives-it)),
behind the rules of `eileen-desktop` ([WP5](WP5-desktop.md)). It comes in steps.

**The windows and the app in front** come from the window server, which waits for no app.

- **Which windows.** The window server lists all that is on the screen, front to back, with its own
  bars, menus and helpers. A window to the user is an ordinary one, a dialog that its app waits for
  or one that floats above the others (levels 0, 8 and 3), which shows and is at least 40 points
  wide and high. Where macOS asks for the user's finger or password the window counts on any level,
  also while another app is in front, because nothing may come in front of that question. Stage Manager
  puts windows aside in a strip, with a picture of each and the icon of its app. Those are ordinary
  windows of a program of macOS' own, and none to the user: the windows themselves are listed.
- **The one in front** is the first window of the process in front that is no palette, and with
  Accessibility the one that has the keys. `NSWorkspace` knows the app in front only as of the last
  time that the process ran its main loop. So this asks `GetFrontProcess`, which Apple has had
  deprecated since macOS 10.9. It is looked up at run time, and a macOS without it gives an error.
- **What an app is called.** Its folder's name, without `.app`, from the path that the kernel has
  of the process's program. The program itself is called `Electron` in Visual Studio Code, and macOS
  26 has the window server name a process
  [only to one that may record the screen](https://developer.apple.com/forums/thread/839069). The
  bundle identifier comes from Launch Services: reading it from the app's files would make macOS ask
  the user for their Downloads folder when the app is there.
- **Read** in code: cua
  ([which levels it lists](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/windows.rs#L758-L799),
  [the small mark on a window that is recorded](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/windows.rs#L657-L713),
  [the process in front](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/input/skylight.rs#L1160-L1179),
  MIT), Peekaboo
  ([which windows it lists](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Utilities/WindowFiltering.swift),
  MIT) and Rectangle
  ([its list](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/Utilities/WindowUtil.swift),
  [the programs whose windows are none](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/General/AccessibilityElement.swift#L600-L609),
  MIT).
- **Taken.** cua's levels 0 and 8 with a least size, and its question to the window server for the
  process in front, here through a public function in place of a private one.
- **Better here.** cua and Peekaboo leave out windows that float, such as a small player, and those of
  every other level, whatever they ask of the user. cua goes by the window server's name for an app,
  which it does not get on macOS 26 before the user lets it record the screen.
- **Tests** open an app of their own on GitHub's Mac, with a palette, and compare every number and
  place with what the app says of itself.

**Titles, and windows that are not on the screen**, come from the apps themselves, for which the user
has to allow Accessibility.

- **Who tells what.** The window server says where the windows are and in which order. Each app says
  what its own are called, which are minimized, which one gets what the user types, and which of them
  is only a part of another one, such as the list under a browser's address bar. The two are joined
  by the window's number, through a function that Apple's headers do not have. It is looked up at run
  time, and a macOS without it gives an error and no guess.
- **A window, or only a part of one.** While the user is in Safari's address field, on macOS 15, 26
  and 27, the first six that Safari names as its windows are pictures below that field, and each has
  the number of the window that it is in. So one counts only when it says that it is a window, or when
  it can be minimized, because Emacs 28 calls its windows text fields. Hammerspoon goes by
  [the same two signs](https://github.com/Hammerspoon/hammerspoon/blob/f3928953b584a91ed74d0402ddd6dfb2f9b97629/Hammerspoon/HSuicore.m#L390-L393),
  and Rectangle by
  [the kind of window](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/General/AccessibilityElement.swift#L323-L330)
  in place of the second one.
- **Minimized and hidden.** A window that its app names and that is not on the screen is one or the
  other. The window server is asked what exists before the apps are, and what shows after them,
  because an app does not answer while it puts a window away. One that closed in between counts as
  hidden until the next look: a window that is there and not listed would count as closed for good
  to whoever waits for that. On its way to the Dock a window shrinks to 36 points, which is as small
  as the helpers of an app that are no windows, so one from Eileen's last list counts at any size.
- **On another desktop** of the user's a window is hidden too, and there its app names it no more, nor
  for half a second while it leaves full-screen mode. So Eileen keeps what stands for each window of
  her last list, and asks the window itself when its app does not name it. It answers on every desktop.
  Within 25 ms of closing it answers nothing more, also when its app keeps it for the next time.
- **There from the start.** Of a window that was on another desktop before Eileen looked for the first
  time only the window server says anything. It keeps marks of every window, and three of them tell: it
  shows on its desktop, it is an ordinary window or a dialog, and it has no parent. macOS 15, 26 and 27
  give them alike. What an app has put away, a tab behind another one and macOS' own helpers do not
  show. A sheet, a popover and a child window have a parent. The bar over an app in full-screen mode and
  the pictures of Stage Manager are no ordinary windows. One question for 31 windows took less than a
  millisecond. Such a window is listed as hidden and without a title. Which desktops a window is on does
  not tell enough: a minute after an app has put one away, the window server still names its desktop, and
  it would count as open. A palette that was never in sight is not listed, as it is neither kind.
- **Put away by the user, by an app that says nothing.** One that is busy at the first look names
  neither its windows in the Dock nor the hidden ones, and a window that an "open" then brought back
  would count as new. The window server has a mark for each of the two, alike on macOS 15, 26 and 27,
  and what an app has put away itself has neither. They count only while its app says nothing, since one
  that answers names both.
- **An app that hangs** answers nothing, since the answer comes from its main thread. All questions
  together have 1.5 s, for the app in front first, and each has 700 ms: an app also says nothing for
  about half a second while one of its windows minimizes or comes back, on macOS 15, 26 and 27 alike,
  and now and then for longer. An app that let its time run out is left alone for three seconds. Its
  windows stay listed as they stood, and without titles, because those may be others by then. One that
  has only just started says at once that it has no answer, and is asked again the next time.
- **Browsers.** macOS knows which apps the user can choose as their browser: those that open web
  addresses and the files of web pages too. Each of them counts, and so does an app that does not say
  which one it is. The ones on a list count without that, since macOS leaves out what runs from a folder
  for temporary files. iTerm2 opens both and is a terminal, so it does not count.
- **Private windows of a browser.** Neither the window server nor Accessibility says which they are.
  So every window of a browser counts as one, and keeps its title, until that title shows that it is
  none. Chrome, Edge and Brave put their own name after the page's title. In a private window a word for
  that comes next, in brackets, in each of the 55 languages that Chrome 159 has and in the 68 of Brave.
  In any other the title ends there, or a dash or a colon and the user's profile come next, whose name
  can end in brackets too. Russian has brackets around it as well, so there a title is kept once there
  are several profiles. Safari has the page's title alone, and in a private window words around it. They
  come from Safari's own table, for all of its languages at once, and when that cannot be read all of
  its windows count as private. So do those of every other browser, those of a guest, and those that
  show no page. Vivaldi and Opera, for example, give a private window the title that any other has. A
  beta of Chrome has more words in its name, which some languages bend or put around it, so it is such
  a browser too.
- **What a browser asks about a page**, such as whether to translate it, is in a window with a title
  and can get the typing. It is a part of the window with the page: it has no kind and no button to
  close it, and unlike a film in a small window it has the level of the others.
- **Without the permission** there is an answer that tells the user where to give it, and nothing
  makes macOS ask for it. Which window is in front is known all the same.
- **With the permission for some apps alone.** From macOS 27.3 on the user can
  [choose the apps](https://developer.apple.com/documentation/macos-release-notes/macos-27_3-release-notes)
  that a program may control. It then counts as allowed, and each question to any other app fails at
  once. The windows of such an app stay listed, without titles, and whoever wants to change one hears
  which setting is in the way. While it is in front nobody knows whether it is in full-screen mode, so
  nobody but the user changes anything. No Mac of GitHub's has that macOS yet, so this is not tried on
  a screen. Rectangle
  ([the apps it may move](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/AccessibilityAuthorization/AppControlAccess.swift#L5-L42),
  MIT) asks macOS about the app in front before each change, and shows a question of its own.
- **Not read yet.** The address of a browser's page.
- **Read** in code: cua
  ([an app's list with the window in use beside it](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/bindings.rs#L1370-L1420),
  [how the wait tells an app that hangs from one with no answer](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/responsiveness.rs#L4-L11),
  [the list under Chrome's address bar](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/events.rs#L275-L299),
  [the window that LibreOffice names and never shows](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/exact_target.rs#L1600-L1611),
  MIT) and Rectangle
  ([a window's number](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/General/AccessibilityElement.swift#L277-L294),
  MIT). For private windows also screenpipe
  ([its words for them](https://github.com/screenpipe/screenpipe/blob/a9950dad63153f8bfbfcd7509b72ebd3753a43ec/crates/screenpipe-a11y/src/incognito/titles.rs#L57-L172),
  a commercial licence, so for the ideas alone) and ActivityWatch
  ([what it asks Chrome, Safari and Firefox](https://github.com/ActivityWatch/aw-watcher-window/blob/80d572820a9ae805bbd53ebf722afd5c2b03af90/aw_watcher_window/macos.swift#L968-L1030),
  MPL-2.0). For windows on other desktops yabai
  ([the marks that it goes by](https://github.com/asmvik/yabai/blob/b96339d1f8c2bbb45387154da830e96c987a116c/src/space.c#L17-L78),
  MIT), and those that ask on which desktops a window is: cua
  ([one window at a time](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/input/skylight.rs#L943-L1036)),
  Hammerspoon
  ([a window's desktops](https://github.com/Hammerspoon/hammerspoon/blob/f3928953b584a91ed74d0402ddd6dfb2f9b97629/extensions/spaces/libspaces.m#L206-L240),
  MIT) and Peekaboo
  ([the same](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Utilities/SpaceUtilities.swift#L88-L94),
  MIT).
- **Taken.** cua's test for an app that hangs and its signs of a popup, and yabai's marks.
- **Better here.** cua gives each question two seconds, and one list of windows puts many of them.
  Here six questions to a window are one, and no answer waits for longer than 1.5 s. cua and
  Peekaboo tell a private browser window from no other, so its title goes to the model. screenpipe
  looks for its words anywhere in a title. So a private window whose words it lacks counts as none,
  such as Safari's in Japanese, and a page about private browsing counts as one. It and ActivityWatch
  also ask Chrome by script, which the user has to allow for each browser, and for Safari that brings
  nothing: ActivityWatch keeps the titles of its private windows.
- **Tests** have the app of their own minimize a window, hide, take the typing in another window and
  hang, and compare what the crate says with what the app did.

**The screens** are `AppKit`'s to tell: which there are, what each is called, and which part of it the
menu bar and the Dock leave free.

- **On the first thread alone.** `AppKit` answers nowhere else, and it hears that something changed only
  while that thread takes the events that the system sends the process. On macOS 15 and 26 the free
  area followed a Dock that hides itself there, and stayed what it was in a program that ran a plain
  loop. So `beside_the_screens` does a program's work on a thread of its own, and the first one takes
  events. The process counts as an app from then on, with neither an icon in the Dock nor menus, and
  never comes to the front.
- **Without a way to the screen**, as over SSH, `AppKit` ends the process. So the session is asked
  for first, and a program that has none does its work without the screens.
- **Known again.** A display has an identifier that stays the same when it is plugged in again. When
  two have the same one or none, the window server's number stands for it.
- **Lengths** are in points on every display of a Mac, so each has the same scale here. `AppKit` counts
  them from the lower left corner of the first display, and they are turned to the upper left.
- **Read** in code: Peekaboo
  ([its list](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/System/ScreenService.swift#L36-L63),
  MIT), cua
  ([the size of the main display alone](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/get_desktop_state.rs#L102-L126),
  [work for the main thread, which fails fast behind one that hangs](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/main_thread.rs#L28-L31),
  MIT) and Rectangle
  ([the free area, mended after the Dock moved](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/General/ScreenDetection.swift#L212-L343),
  MIT).
- **Taken.** From Peekaboo, that the first in the list is the one with the menu bar, where the main one
  follows the keys. From cua, that nobody waits behind a question that the first thread does not
  answer.
- **Better here.** cua tells a model the size of the main display and nothing of the others, since the
  thread that answers it may not ask `AppKit`.
- **Stays open.** Rectangle finds that macOS can go on giving the old free area after the Dock has
  changed, and reads the Dock's own place then. No run here showed that in a program that runs `AppKit`'s
  loop, so Eileen takes the free area as it is told.
- **Tests** compare what `eileen-desktop call desktop_state` prints with what another program reads of
  the first display, because a test never runs on a process's first thread.

**What is done to a window** goes through Accessibility to the window's own app, and neither moves the
pointer nor presses a key.

- **The answer is what came of it.** An app can refuse a change, or give a window another size than it
  was asked for. So the window is read after each change, and the caller gets where it is and how it
  stands.
- **A new frame** is the place first and then the size. An app can show both by and by, and lets a window
  grow only as far as the screen goes from where it is. So each waits until the window stands where it
  was to go, for the app and for the window server, or has stood still elsewhere for 150 ms. If it is not
  in its place in the end, she sets that once more: an app that keeps its windows on the screen lets a
  large one near the edge only once it is small.
- **Maximized.** macOS has no such state, so the window fills what the menu bar and the Dock leave free
  of its display, never full-screen mode. Eileen remembers where it was and what frame it took, since a
  terminal grows by whole lines. Once it has gone elsewhere it is an ordinary window again, also when it
  comes back to the same place. One whose app keeps the size stays where it is: it would only have gone
  to the corner.
- **Full-screen mode** counts as maximized. What is to be done to such a window waits until it has left
  that mode, which the window server knows better than the app: on macOS 26 an app says so before the
  window is back. One as large as the screen looks the same in that mode and after it, so it has to stay
  so for 700 ms. Minimizing one is refused.
- **Minimizing and coming back** take about half a second, in which the app answers nothing. Before it
  begins it can still answer that the window stands as it did, so one such answer ends no wait. A window
  that comes back gets its new place first, before anybody sees it.
- **What was in front stays there.** macOS puts a window that comes back above every other one, and in
  the app in front it gets the typing too. So the window in front from before is raised again, whatever
  comes of the change, unless the user has turned to a third one meanwhile.
- **To the front** comes a window alone: it is raised, which brings a minimized one back as well, and
  then its app is brought forward. The attribute `AXFrontmost` would bring all of the app's windows.
  `NSRunningApplication` brings one window forward too, but where the process's first thread takes no
  events, any other one waits a second for its answer. The older function that Eileen uses
  (`SetFrontProcessWithOptions`) is done within 30 ms on macOS 15, 26 and 27, whoever asks.
- **Closing** presses the window's own button. A window without that button, or whose app has greyed it
  out, is not closed. An app that asks about unsaved work can leave the press without an answer until
  the user has said what to do, so nobody waits for that answer.
- **Whether it has closed** the window says itself. On macOS 15, 26 and 27 one that has closed answers
  nothing any more, within about 25 ms and also when its app keeps it for later. One that is minimized
  or on another desktop still answers, though its app does not name it there.
- **Left alone** are Eileen's own windows and those in which macOS asks for the user's finger or
  password, whoever asks for the change. A window on another desktop of the user's is not found.
- **Read** in code: cua
  ([a new frame, corrected where it still differs](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_window_frame.rs#L285-L335),
  [one window raised among those of its app](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/bindings.rs#L671-L710),
  MIT), Rectangle
  ([place and size, and the setting it turns off for them](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/General/AccessibilityElement.swift#L159-L235),
  [a window brought to the front](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/General/AccessibilityElement.swift#L414-L427),
  MIT) and Peekaboo
  ([minimizing, restoring and maximizing](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/WindowManagementService%2BStateOperations.swift#L109-L326),
  [when a window counts as closed](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/WindowManagementService%2BStateOperations.swift#L667-L707),
  MIT).
- **Taken.** From cua, that only what still differs is set again. From Rectangle, that a window comes to
  the front by itself and then its app does. From Peekaboo, that maximizing fills the free area.
- **Better here.** cua can only give a window a frame and bring it to the front. Peekaboo says that
  a window has closed after 4 seconds, of which its app does not name it for the last two, and here
  the window tells at once. Peekaboo does not remember where a window was that it maximized, so
  nothing brings it back there, and one that it takes out of the Dock ends up above the window in
  front. Rectangle turns a setting off in the app of a window that it moves, one that assistive
  programs use, and here nothing in another app changes.
- **Tests** do each of these things to windows of an app of their own, on the real screen of GitHub's
  Mac: ones that grow in steps, that keep their size or that are as large as the screen, that have no
  button to close them or a greyed out one, that ask before they close or are only hidden then, an app
  that shows a new size by and by, and ones that hang, one of them just when its window is back. The
  program's own tests move a window through `eileen-desktop call`, as somebody at a terminal does.

**How loud the Mac is** goes through Core Audio, to the output that the sound goes to at that
moment.

- **One level.** Core Audio has one for all channels of an output together
  (`kAudioHardwareServiceDeviceProperty_VirtualMainVolume`), beside the one that each channel can
  have. Eileen reads and sets that one, in whole percents.
- **Never louder on the way.** A change mutes before it sets a level, and has the level before it
  lets the sound come back.
- **What came of it** is read again, for up to 300 ms, because an output need not have it at once.
  `eileen-desktop` then tells the user what the output says, and not what was asked for.
- **An output without a level**, such as the speakers of many a screen, has an answer that says so,
  and one that cannot be muted says that. Without any output there is an answer for that too.
- **Read** in code: Hammerspoon
  ([the level and the mute of a device](https://github.com/Hammerspoon/hammerspoon/blob/f3928953b584a91ed74d0402ddd6dfb2f9b97629/extensions/audiodevice/libaudiodevice.m#L585-L1060),
  MIT). cua and Peekaboo set no volume.
- **Taken.** The one level, and that a device is asked first whether it has one at all.
- **Better here.** Hammerspoon says that a change was made as soon as the call for it is back, and
  the order of a level and a mute is its caller's to know.
- **Tests** compare the level with the one that macOS shows, and set levels and mutes on GitHub's Mac,
  whose output nobody hears.

**Whether somebody may be watching** decides who may change what: while the user presents, films or
shares the screen, nobody but the user changes a window or the volume.

- **macOS does not say that the user presents.** So two signs count, and either is enough.
- **A film of the screen** or of a window, as a recording takes one, or a call that shares it. The
  window server knows of it, and the function that tells (`CGSIsScreenWatcherPresent`) is one that
  Apple does not document. So it is looked up, and a macOS without it gives an error and no guess. On
  macOS 15, 26 and 27 it told of a film by the system's own tool and of a stream through
  ScreenCaptureKit, and not of a single picture. Somebody who watches from another computer has not
  been tried.
- **An app that has a whole display**, the menu bar too, as slides have it. It need not be the one
  in front: slides stay on the projector while the user looks something up. In full-screen mode a
  window beside a notch covers less than its display, so the app in front is asked whether it is in
  that mode. While it hangs that stays open, and nobody but the user changes anything then either.
- **Careful on purpose.** An editor that somebody uses in full-screen mode all day looks no
  different from slides. Eileen still does there what the user asks her for.
- **How long the user has been away** is what macOS counts for the hardware. What a program sends to
  an app or to the user's session does not count, and what it sends in the hardware's place does.
  Whoever holds a mouse button or a key such as Command makes no event and is at the Mac all the
  same.
- **Read** in code: cua
  ([what the user does with the hardware](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/focus_guard.rs#L118-L175),
  MIT). MacPaw's
  [study of a captured screen](https://macpaw.tech/research/is-mac-screen-captured) names the function.
- **Taken.** From cua, that the hardware's state counts, with the buttons that are held.
- **Better here.** cua counts no key that is held, and neither it nor Peekaboo asks whether the user
  presents or films the screen.
- **Tests** have GitHub's Mac filmed, a key held down there and one sent by a program, and show an app
  with a whole display in front of another one and behind it.

**Whether the user is in a call** counts in the same way, and macOS does not say it either.

- **Whoever uses the microphone** counts as a call, by the list and the rules that the core goes by too
  ([above](#which-programs-use-the-microphone)). So a recording does, and a talk with another
  assistant. Nothing tells those apart, and somebody may be listening in each.
- **Not Eileen.** She has the microphone open all day, and in another process than the one that asks
  here. So her programs go by the names of their files, as her windows do. A process that nobody can
  name is not known to be hers, so it counts.
- **A service that hangs.** Core Audio's calls know no limit. So the question goes out on a thread of
  its own (`aside`), and after half a second nobody knows the answer. There is one such thread at most.
  Whoever asks while it hangs is told so at once.
- **While nobody knows it**, nobody but the user changes anything.
- **Read** in code: Hyprnote
  ([when it takes something for a meeting](https://github.com/fastrepl/hyprnote/blob/2f863454b7f526d8f4a38799668ca194dd82ebe9/apps/desktop/src/meeting/automation/detect.rs#L11-L75),
  MIT).
- **Better here.** Hyprnote leaves out a list of apps for dictation and recording, and waits 15
  seconds before it takes the rest for a meeting. Here everybody counts at once, because the first
  seconds of a call are no better a time for a window to move. cua and Peekaboo ask nothing of the
  kind.
- **Tests** open the microphone of GitHub's Mac and close it again.

**What is in a window**, such as its buttons, fields, lists and texts, each app says of its own, for
one element at a time.

- **In the words of UI Automation.** The rules of `eileen-desktop` go by the control types of
  Windows. So a role, its subrole and what the element is in become the type that toolkits and
  browsers give the same control there. A radio button in a tab view is a `TabItem`, for example,
  and a text in a list a `ListItem`. A cell alone is no item, because it would count as one beside
  its own row.
- **A name** is what the element says of itself, or else the text beside it that is there for it,
  its hint, or what shows when the pointer rests on it. `AppKit` has a button's name in the title,
  and SwiftUI has every name in the description. One with both keeps both, because a button that
  says `OK` can be the one that sends.
- **What the user has put in a field** is not asked for. It can be a letter, or a password that its
  app forgot to hide. Nor does it name another field: an app can give one field as the label of the
  next, and `AppKit` then puts in a part of it whose role says nothing, so anything that can have
  the cursor counts as a field there. A page has the words of a larger field, and of a text that can
  be edited in place, as texts of its own, and those are read as the rest of the page is. Those of a
  password are not among them.
- **A file's name** stands in a field too, in the Finder. What another program put there showed at
  once, and the file kept its name on macOS 15, 26 and 27, as
  [cua found](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_value.rs#L488-L509).
  Such a field says which file it is about. So it is read as the text that it is, and nothing can be
  set there.
- **The top comes first.** An app answers on its main thread, which took 0.35 to 0.5 ms for an
  element in sight on GitHub's Macs. So the levels come in turn, and every ten elements side by side
  count as one level. A read that stops at its limit still has the buttons below a long list.
- **Rows in sight.** `AppKit` makes the views of a row for whoever asks what is in it. That took 2
  to 10 ms for each element, and only to name the rows of a table with 20,000 of them took 31 to 83
  ms. So of an app's own table or outline the rows in sight are read, as on Windows. The list says
  how many it has in all without making any, and with more than those in sight it counts as an
  `ItemContainer`, UI Automation's name for a list that makes an item once somebody looks for it. By
  that `desktop_tree` tells its caller that rows can be missing. A page has all of its rows at hand.
- **Tiles and columns.** A list of pictures, and each column of the Finder's column view, has no
  rows. It says which of its children are in sight: 24 of 5,000 in a list of the tests' own, and
  none in a column that is out of sight itself. Those out of sight do not answer. A read that asked
  500 files of the Finder's took 1.2 s on macOS 27 and 2 s on macOS 15, and counted as cut off. So
  here too only what is in sight is read.
- **A closed menu** is not looked into. `AppKit` would fill it for that, which runs code of the app.
- **The same element has the same number** in every read, so that a later call can name it. macOS
  gives it none, and says only whether two are the same. So Eileen keeps the last 20,000 that she
  has read.
- **Read** in code: cua
  ([one question for all that an element says](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/batch.rs#L4-L12),
  [which menus it looks into](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/menu_reads.rs#L6-L20),
  [the room that it keeps for what stands beside a long list](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/accessibility/walk.rs#L174-L191),
  MIT), Peekaboo
  ([its walk](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/AXTreeCollector.swift#L93-L131),
  [an app without an answer for one of many attributes](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/AXDescriptorReader.swift#L39-L53),
  MIT) and AccessKit
  ([what it calls a control on a Mac](https://github.com/AccessKit/accesskit/blob/e3d1bcfb7e71853f182666d8bd9d8c4cdc0bad63/adapters/macos/src/node.rs#L36-L231) and
  [on Windows](https://github.com/AccessKit/accesskit/blob/e3d1bcfb7e71853f182666d8bd9d8c4cdc0bad63/adapters/windows/src/node.rs#L58-L265),
  MIT or Apache-2.0).
- **Taken.** From cua, the one question for an element and the rule for menus. From Peekaboo, that
  an element is read once, however many others name it, and that an attribute without an answer
  costs no more than itself. From AccessKit, what one control is called on both systems.
- **Better here.** cua and Peekaboo go down one branch at a time. cua keeps room for eight elements
  in each of up to 16 that stand side by side, and Peekaboo goes no deeper than 12 levels. So what
  is below a list can be missing for the list's sake, and both read rows that nobody sees. Here a
  list takes no more room than the rest of its window leaves it.
- **Tests** read a window of an app of their own on GitHub's Mac, with a control of each kind and a
  list of 1,000 rows, and check what has to be there and what must not.

**What can be done with an element** stands beside it in the same read, in the words of UI
Automation again: `Invoke`, `Toggle`, `SelectionItem`, `ExpandCollapse`, `Value` or `RangeValue`.

- **By what the app says of it.** An element can be pressed when it names the action for that. A row
  can be chosen, and a field filled in, when macOS says that this can be set. macOS answers a press
  on an element without that action, or on one that is greyed out, as if it were done. So neither is
  said to take one.
- **A row** is chosen in an app, and pressed in a page. `WebKit` says of every row that it can be
  chosen, and does nothing then.
- **Behind a sheet** no element says that it is greyed out, and the app does what a press there asks
  for, though a click there does nothing. So all that stands behind a sheet counts as greyed out
  until that is gone.
- **A page** comes into its window only once somebody has asked what is there. The first question
  starts `WebKit`'s side of it
  ([in the app](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebKit/UIProcess/mac/WebViewImpl.mm#L4518-L4537)),
  and the page's place holds nothing until the page's own process has sent what it shows
  ([the place](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebKit/UIProcess/mac/WebViewImpl.mm#L4539-L4575),
  [the process](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebKit/WebProcess/WebPage/mac/WebPageMac.mm#L141-L167)).
  On GitHub's Macs that took 0.4 to 0.6 s for a page that had loaded, and 2.2 s in a Safari that had
  just started. So a read that finds such a place empty waits for it, up to 2.5 s, and then reads
  the window once more.
- **Which empty part is a page's place** tells a question that only `WebKit`'s own view names
  ([`AXConvertRelativeFrame`](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebKit/UIProcess/API/mac/WKWebViewMac.mm#L990-L995)).
  Many an app has a large part with nothing to show, and nobody waits for those.
- **A page that does not come.** `WebKit` stops a page's process when nobody has been able to see the
  page for four minutes
  ([the time](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebKit/UIProcess/WebProcessPool.cpp#L3398-L3405)),
  and its place is empty until somebody sees it again. So the time counts from the first question
  on, whoever asked it, and for a minute nobody waits again. A read without the page says that the
  window holds more. A page that is there with nothing in it has half a second, and then counts as
  blank.
- **Half of the time** that the caller has is the most that anybody waits, because the window is
  read once more after that. When its app falls silent then, the first read stays.
- **Not there yet.** Chrome, and the apps that are built on it, make the elements of a page only for a
  program that asks them to by an attribute
  ([how cua does](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/enablement.rs#L4-L12)).
- **Read** in code: WebKit (above), cua
  ([what it says to a press behind a sheet](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/click.rs#L73-L90),
  [the pages that it waits for](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/enablement.rs#L4-L12),
  MIT) and Peekaboo
  ([what can be pressed by its role alone](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ElementClassifier.swift#L45-L53),
  [the page that it presses to see more](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/WebFocusFallback.swift#L18-L43),
  MIT).
- **Taken.** From cua, that nothing behind a sheet is pressed. From Peekaboo, that a question about
  actions is worth its time only where the answer is open: a list, a field or a scroll bar is not
  asked.
- **Better here.** cua tells of the sheet when somebody presses, and Peekaboo takes every button for
  one that can be pressed. Here the read says both, so nobody chooses what would do nothing. Neither
  of the two waits for a page of `WebKit`'s, which is what Safari shows, and Peekaboo presses a page
  to get at what is in it. Here a read changes nothing.
- **Tests** read the same window with one button that is greyed out, and a page that nobody has
  asked for before.

**Pressing what is in a window** has its app do what a click does, through Accessibility. The
pointer stays where the user has it, and the window where it stands among the others.

- **Asked once more, and last.** Right before the press the element says what it is called, whether
  it is greyed out and what can be done with it, and what it is in has to lead up to its window. An
  app can keep an element that it has taken out of a window, and that one goes on saying what it
  said before. `AppKit` gives what stood in one row of a list to another when the user scrolls, and
  a button can turn from `Save` into `Send`. So one that is called something else than its caller
  was told last is refused.
- **Behind a question of the app.** An app does what a press behind a sheet asks for, though a click
  there does nothing. Behind an alert it answers that it did, and does nothing. So neither is
  pressed, and the answer says that the question comes first. What stands on the sheet or the alert
  can be pressed. The list of an app's windows can lack an alert, so the app is asked for its main
  window and the one with the keys too.
- **A row** of an app's own list answers no press. It is chosen, as by a click, and those that were
  chosen before are not any more. macOS 15, 26 and 27 do so in a list of `AppKit` that takes
  several, and in Finder's.
- **The app's word is not enough.** What can be on, off or chosen is read back, and so is whether
  the element is still there. An error is none when the element has gone or reads differently since:
  the button that closes its own sheet can end with -25205, which means that there is no such thing.
  After -25202 nobody knows, because an element that is gone then can have gone before the press.
- **An app that asks the user first** keeps the press until they have answered, and answers
  everything else meanwhile. It takes one question after the other. So once it has answered a later
  one, it has begun with the press, and nobody waits for the rest. How a box stands is told then
  too. An app that is slow to open its question answers nothing until it shows, for more than 1.4 s
  once on GitHub's macOS 27, so it is asked again for as long as the call has time.
- **Times.** On GitHub's Macs a button of `AppKit` takes 100 ms, for as long as it lights up, and
  one of SwiftUI 0.4 to 120 ms.
- **What it does not do.** A button that changes the marked text, such as `Bold` in TextEdit, shows
  as on while its window is not the one in use, and the text stays as it was. The rows of Finder's
  sidebar show as chosen, and the window goes on showing the old folder. For both the window has to
  come forward, or a model that drives the screen has to take over. An alert that its app hides from
  Accessibility is named nowhere, so a press behind it counts as made.
- **Read** in code: cua
  ([a press on what names no such action](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/click.rs#L689-L699),
  [whether a control is greyed out, asked right before the press](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/input/ax_actions.rs#L300-L311),
  [the sheet in front](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/exact_target.rs#L546-L557),
  [errors after a press that was made](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/click.rs#L708-L723),
  [the window that a format button needs](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/click.rs#L2747-L2784),
  MIT) and Peekaboo
  ([a press, and the focus for a field that takes none](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ActionInputDriver.swift#L169-L187),
  [errors after which a press may have been made](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ActionInputDriver.swift#L480-L487),
  MIT).
- **Taken.** From cua, the questions right before the press and the way up to a sheet, and from
  both, that an error can come after a press that was made.
- **Better here.** cua looks for a sheet and not for an alert, so there a press behind one counts as
  made. Here an app that asks the user first is known by its next answer, and not by the end of a
  wait or by what opens. cua gets a format button to work by a private call that makes its window
  the one with the keys. That is left out: Eileen takes no keyboard from anybody (decision D112).
- **Tests** press the controls of an app of their own while another app is in front, and compare
  with what that app has heard.

**Moving a slider** has its app do what a drag of its knob does, through Accessibility. The pointer
and the user's cursor stay where they are.

- **What it stands at is read afterwards,** for up to half a second while it is still where it was,
  and once more 200 ms after it has moved. A slider ends somewhere and can have steps, so the answer
  says where it stands, and not what was asked for.
- **One change at a time in each app.** What is read after one change could be what another one has
  done. An app does one thing after the other anyway, so a press waits as well, and says after a
  while that its app is not done with another change.
- **What it does not do.** By cua's code a slider of SwiftUI's shows a number and takes none from
  anybody else. It moves by steps only, which is left for later. So is a text in a field, because it
  needs the user's cursor.
- **Read** in code: cua
  ([a number for a slider](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_value.rs#L1200-L1230),
  [steps where it takes none](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_value.rs#L1586-L1650),
  MIT) and Peekaboo
  ([what it holds, before and after](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ActionInputDriver.swift#L612-L724),
  MIT).
- **Taken.** From both, that a slider gets a number and not a text, and that it is read once more.
- **Better here.** cua is done with a slider once it has moved. Here it is read once more after
  that, so one that its app puts somewhere else a moment later is seen.

**Filling in a field** puts a text there as if the user had typed it, while they are at another app.
Nobody's keyboard is taken for it, and their own cursor is where it was.

- **The field has the cursor first.** Accessibility can set what a field shows. An app of `AppKit`
  or SwiftUI shows such a text and never hears of it, so it keeps the old one. When the field has
  the cursor before that, and another one afterwards, the app hears that somebody begins, what they
  write and that they are done, and a longer text can be taken back.
- **Only what an element says of itself counts** for where the cursor is. An app's answer that it
  takes the cursor does not say that it is there: Chrome moves it by and by. The one that the app
  names does not say so either. Safari goes on naming the last one for up to 600 ms, and behind
  other apps it names nobody.
- **Each window has a cursor of its own, and so has each page.** That of the window is with the
  element that the app names, as long as the field's window gets the typing. An app that is asked
  for it together with something else has an error (-25238) for an element in a page, which is in
  another process, so it is asked for by itself. In the app's other windows no field of `AppKit`'s
  says that it has it, but only the one that is being edited has an answer for what is marked. A
  page keeps its cursor while the typing goes to another app, another window or the address field.
  One question finds all of its fields, and one more all else that the Tab key goes to, and each is
  asked. So is each field that was read in the window when the app names nobody. That finds the
  letter below the subject that is filled in, as in Mail.
- **Both go back,** with the same letters marked: first the one of the page, then the one of the
  window, because that is where the typing goes. That is what ends the work on the field that was
  filled in, so its app checks the text and keeps it. The Return key would do that too, but it can
  send. An app marks the whole text of a field that gets the cursor, and the next letter would take
  its place. So what was marked before is marked again, and where the user has written there since,
  the cursor goes right behind that. Where nobody had the cursor in the page, the field loses it,
  because the page does not hear otherwise that the text is done.
- **An app that is late does all that it was asked once it goes on.** So the cursor is asked back
  also when nobody answers any more, and a third of the time is kept for that. No look at where the
  cursor is may take the last part of it, because a cursor that came back without its mark would
  have the whole text marked. The answer says then that nobody knows what came of it, and never that
  nothing was done. An app that is only busy for a while, as for half a second while a window
  minimizes, is asked again. A page can answer before it has done what it was asked, so the cursor
  is looked for a moment longer before anybody says that it has not come back.
- **Where a page puts a text.** `WebKit` puts a value into the field that has the cursor, whichever
  it was meant for, and over what the user has there. A page can fetch its cursor back between two
  questions, so no look before that is enough. By another question, `AXReplaceRangeWithText`, the
  page marks a part of this very field and puts the text in its place, in one go. On macOS 15 and 26
  that went where it was meant to each time, also with a page that fetched its cursor every 4 ms. On
  macOS 27 it does so for a field that holds something. An empty one takes the text only while it
  has the cursor, and else that goes over the letters that the user has marked in their own field.
  So before a text goes into an empty field, all others of the page are read, and it is taken out
  again where it went into one of them. The fields of `AppKit` and Chrome name this question too,
  and do nothing with it. Those of `AppKit` get a value while they have the cursor. Chrome's keep
  what they hold for now, and the answer says so: its pages are a step of their own.
- **The user comes first.** While they type or click in that app, a text waits for a pause of half a
  second, and does not go in when none comes. It does not either while the cursor is in a field for
  a password anywhere in that app, because the letters would be seen in the other field.
- **One change at a time in each app.** Two that take the cursor from each other would put it back
  in the wrong field, or not at all. An app does one thing after the other anyway.
- **A longer text of the user's stays.** Setting a value replaces all of it. So a field of several
  lines is filled in only while it is empty, or holds what was put there the last time. Of that only
  a short number is kept, and not the text. A field of one line is filled in all the same, and the
  answer says that something of the user's is gone.
- **A document is left to the user.** TextEdit shows a text that was put into a new document, and
  does not count it as an edit. When the document is closed then, it is gone without a question, and
  so is one of Script Editor's, on macOS 15, 26 and 27. So outside of a page a field of several
  lines is not filled in where it can be a document: where the app says in its bundle that it edits
  some (`CFBundleDocumentTypes`), and where nobody can tell. Nobody looks into a bundle in a place
  that macOS asks the user about, such as their folder of downloads. Notes, Stickies and Contacts
  say that they edit documents as well, but a text was still there after they had ended and were
  opened again, so these three are filled in.
- **What its app does not take goes back.** An app can keep the cursor in a field until the text
  there suits it, as one for numbers does with `a lot`, and a page can fetch it back a moment after
  it has left. The user would go on writing there. So the old text goes back in, then the cursor to
  the user, and the answer says that nothing has changed. When the user has pressed a key or a mouse
  button in that app since, they can have gone to the field themselves, and all stays as it is. So
  it does when no time is left to give the cursor back once more. A page that sends the cursor on to
  the next field, as from digit to digit of a code, has taken the text, and gives it back when it is
  asked once more.
- **What nobody can read is left alone.** A name in the `To` field of a mail and a picture are one
  sign in a text, U+FFFC, whatever they stand for. Nobody could tell the user which one is gone, nor
  put it back. After a text has become such a name, the answer says that nobody can tell what the
  field holds.
- **What it holds is read afterwards,** for up to half a second while it is still the old text, and
  once more 200 ms after the new one shows. A field can write `1,934` for `1934`, empty itself after
  `a lot`, or refuse what it does not want, some a moment later, and all of them answer as if they
  had taken it.
- **What else has changed is told:** a text of the user's that is gone, and a cursor that is in the
  field now or somewhere else, where they did not have it. An element that had it can be gone by
  then, and an app's own field cannot give it to nobody.
- **What stays.** The field that the user is in hears that they have left it and are back, as after
  the Tab key. A click of theirs in these milliseconds can be undone, and a letter between the
  cursor's coming back and its mark takes the place of the whole text. Of two pages in one window
  only that of the field has its cursor back, unless the typing goes to the other one. A page that
  the user only reads says nowhere that it had the typing. A word that was marked in it is not
  marked any more, and the answer says that the cursor is in the field.
- **Times.** Each of the steps takes 1 to 30 ms on GitHub's Macs, in `AppKit`, SwiftUI and Safari's
  pages, with macOS 15, 26 and 27. A field of Safari's page is filled in after 0.3 to 1 s while the
  user is in its address field or at another app, because the page takes and loses the cursor by and
  by.
- **Read** in code: cua
  ([what an app does not hear of](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/document_edit.rs#L1-L24),
  [letters typed instead, and a field of several lines that is never done](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_value.rs#L736-L765),
  [the cursor for a page's field that did not take the text](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_value.rs#L1251-L1282),
  [the control's own word for having it](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/input/ax_actions.rs#L409-L443),
  MIT), Peekaboo
  ([what it holds, before and after](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ActionInputDriver.swift#L612-L724),
  MIT) and WebKit
  ([where a value goes](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebCore/accessibility/AccessibilityRenderObject.cpp#L1917-L1950),
  [how a part of a field is replaced](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebCore/accessibility/AccessibilityObject.cpp#L3207-L3269),
  [what of a page is found at once](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebCore/accessibility/AXSearchManager.cpp#L100-L190),
  [which field has the cursor](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebCore/accessibility/AccessibilityNodeObject.cpp#L4894-L4946),
  [whom the app names](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebKit/WebProcess/cocoa/WebProcessCocoa.mm#L252-L325),
  ideas only).
- **Taken.** From cua, that the control itself says whether it has the cursor, and that a text which
  is only set is none that the app knows of. From Peekaboo, that a field which holds the text
  already is left alone.
- **Better here.** cua writes first, and gives the cursor to a page's field when that did not take
  the text. By then the text can stand in the field that the user is in. Into an app's own field of
  one line it types the letters, and after a text in a document a space that it takes back, so that
  the app counts it as an edit. The cursor stays where all that has left it. Here one way does for
  every field, no key is sent, and the user can write on where they were. Neither asks a page to
  replace a part of a field, or says what else has changed.
- **Tests.** The rules run against a made-up app with a page of each kind, where one thing goes wrong
  at every single question in turn: it is silent for a while, sends the cursor somewhere, loses an
  element, or the user writes or clicks. In each of these cases the user's own text, cursor and mark
  have to be as they were, or the answer has to say what is not. On the screen the tests fill in the
  fields of an app of their own and of its pages, behind another app and in front, while a key is
  pressed, and with a page that fetches its cursor back. They compare what the app has heard with
  what it hears when somebody types, and look where its own cursor is.
  every field, no key is sent, and the user can write on where they were.
- **Tests** fill in the fields of an app of their own and of a page while another app is in front.
  They compare what the app has heard with what it hears when somebody types, and look where its own
  cursor is.

**Which apps there are, and opening one** are for `desktop_launch_app`. `eileen-desktop` decides which
app a said name means. Here is what it chooses from, and what macOS does then.

- **Where they are.** In the folders in which macOS and the user keep apps, and up to two folders
  down, where Adobe and Native Instruments have theirs. Nobody looks into a place that macOS asks
  the user about, such as another disk: an app to which only a link leads there goes by the link's
  name, and the user's own folder for apps is left out when it is such a link itself. Safari is
  reached by three paths, and is there once. The list is made anew each time, in 28 to 63 ms for
  about 100 apps on GitHub's Macs, and in 101 to 221 ms the first time.
- **What people call them.** Each app is in the list once for every name that somebody may say: the one
  that the system shows, those that it has in the user's language, its English ones, those that Apple
  still lists for it, such as System Preferences for System Settings, that of its file, and `Apple
  Notes` for `Notes`. A name that its maker has left open is none, such as `ALTERNATE_NAME_1` in
  Apple's own Maps on macOS 27. macOS gives a program without a bundle the English name as the one that
  it shows, on a German Mac too, so the user's language is asked for by itself.
- **Copies** of one app have the same identifier. The one with the plainest name comes first, and of
  equal ones the newest, so `Xcode` is before `Xcode_16` and `Xcode-beta`.
- **Opened as from the Dock,** by `user_launch`: an app that runs comes to the front as it is, out
  of the Dock and out of being hidden too. One that was downloaded and never opened has macOS ask
  the user first, and there is no answer before they have. After four seconds the answer is that
  nobody knows whether it was opened. Why macOS did not open one is passed on in quotation marks,
  because the sentence has the app's own name in it, and without the app's place on the disk.
- **Nothing opens while macOS asks for the user's finger or password,** since the app would come to
  the front and get what they type. The window server shows that question also to a program without
  the permission for Accessibility.
- **Its process** is the one that runs from that folder, because `open` names none. It was known 40
  to 80 ms after Calculator or TextEdit was asked for, and 0.5 to 1.3 s after Notes was. An app that
  is reached by a link runs from where the link leads, so it is looked for there, also where nobody
  may look into the folder itself. One without an identifier is looked for among the apps that have
  a window. One that hands over to another app and ends, as Mission Control does, has none.
- **Its main window** is the one that the app names as such, or else the one with the typing or the
  first. A picture that an app shows while it starts has no kind and no button to close it, so it is
  none. The same goes for a game whose window has no frame. All windows and panels without a frame
  came out so, on macOS 15, 26 and 27, but for one: a panel that takes no keys calls itself a system
  dialog. An app with its picture in such a one, or in a window with a title, has that as its main
  window until it opens another.
- **Without the permission** for Accessibility an app opens all the same. Only its window is not known.
- **Times.** Calculator had its window 1.1 to 1.4 s after it was asked for, Safari 1.7 to 2.8 s and
  System Settings 2.7 to 5.2 s, with macOS 15, 26 and 27. While a large app starts for the first time,
  the window server itself can take 1.5 to 2.2 s to say which windows there are, so a look at such a
  moment can come to nothing.
- **Read** in code: cua
  ([its list of apps](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/apps/names.rs#L46-L170),
  [a helper that asks for the app](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/apps/launch_helper.rs#L4-L24),
  MIT) and Peekaboo
  ([how it finds an app](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/System/ApplicationService%2BLifecycle.swift#L1221-L1336),
  MIT).
- **Taken.** From cua, that an app is known by the names in its bundle and that some are a folder
  further down.
- **Better here.** Peekaboo looks for a file of exactly that name in five folders, then asks Spotlight
  for up to two seconds and takes what holds the name. cua looks one folder down, where Kontakt is not,
  and refuses two equally good copies. An app that Peekaboo opens gets Peekaboo's own variables. cua
  starts a helper with variables that it puts together, and `open` with none at all does the same.
- **Tests** open an app of their own that shows a picture before its window, minimize it, ask for it
  again and end it, and have one that ends at once, one that cannot open and one that has to wait
  for a question for the person.
