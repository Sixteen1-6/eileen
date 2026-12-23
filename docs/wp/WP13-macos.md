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
- Hold `desktop.lock` with `cargo xtask desktop-lock --hold` for every desktop
  test on the owner's Mac, including the signed permission probes before A2.
  Touch only windows and devices the test created or the owner agreed to.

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
  a client, holding no thread, and goes before the next start. The loopback listener takes its turn
  through `ipc::accept_uninherited`. A socket another crate opens, such as an HTTP client's, does
  not. Starts take turns with each other as well, because Rust's `Command` makes a child's own pipes
  in the same two steps. Go has this lock (`syscall.ForkLock`, 0066243b) but accepts without it on
  macOS. Chromium (8ea731f8) and libuv (a60e2b55) have the kernel do it
  (`POSIX_SPAWN_CLOEXEC_DEFAULT`), which is better once Rust's `Command` can ask for it.
- **Left open: a start that hangs.** `posix_spawn` took under 1 ms at most, but a program or a
  working folder on a file system that has stopped answering can hold it for as long as that does,
  and nothing here can end it. Until it returns no accept goes through, on any pipe or on the
  loopback, and their clients wait in the backlog. Every other start, bind and connect holds its
  thread for 2 s and then fails. Each such wait, and the start itself, first hands its tokio
  worker's other tasks to another thread (`block_in_place`), so the runtime keeps every worker, its
  timers and its accept loops, and an accept's own deadline or stop still counts. Go does the same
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
  in its own, and only launchd and programs Apple entitles can start one in another. Everything
  else is unknown, and refused in every row of the
  [caller table](../MACOS.md#6-testing-on-macos).
- **Measured** on 27.2.1 (26B8132, arm64) over 1203 processes: 1196 chains reached launchd whole,
  the longest of 8 links, and the 7 broken ones were crash reporters that orphan themselves. A
  child changed its session, its process group and its responsible process at will, so none of
  those can name a job. The audit session is the whole login's, and a coalition of its own takes
  Apple's entitlement.
- **What a descendant can still do.** Alone, while its core lives, it can only become unknown, by
  orphaning itself. If it outlives that core, the next one takes it, and all it starts later, for
  a process of the user's own ("Left open: a survivor of an earlier core" below). It can ask a
  program outside the job to start something for it: launchd (`launchctl`, `open`), a terminal, a
  `tmux` or `ssh` server already running. What that starts is outside. Job Objects have the same
  limit with the Task Scheduler and WMI.
- **What it costs.** A background process that started after the core and whose parent has
  exited is refused where Windows accepts it, and before macOS 15.4 the kernel does not record the
  parent's version, so there only a registered child itself is in its job and a session's shim is refused.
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
- **Left open: a survivor of an earlier core**, for the watchdog's part. It is older than the new
  core, so it reads as outside every job, and a crash leaves such processes behind. The rule: save
  each core's own unique number and coalition with the boot id, and ask the same `place` of every
  earlier core of this boot, with no leaders. A caller is outside only if it is outside for all of
  them. Saved leaders would not help, since an orphan's chain is already broken, and asking for a
  whole chain to launchd would refuse everything under a `tmux` server older than the core. Until
  then nothing may write the owner's token file, which `cli/run/servers.rs` lists.
- **The watchdog of [MACOS.md section 5](../MACOS.md#5-processes-ipc-and-security-on-macos)** is
  not built, and nothing here stands in its way. It kills by process group, whose id the core
  knows from the same spawn that enters the registry. The numbers can also tell it that an id
  still is the child it was given, and find a descendant that left the group while its parents
  live. An orphan that left the group stays the open case of invariant 8.

The test `each_server_takes_a_caller_only_from_its_own_place` runs the caller table over the real
dispatcher sockets and the hook endpoint, with real processes in each place.

Prior art, all read in code: Tailscale's `safesocket` (3b4da244) and `peercred` (35a0c7bd),
Watchman's listener (3549ded8), Chromium's named channel and process requirement (af0fe44f), VS
Code's `ipc.net.ts` (7c72ad73), Zed (424843ec), Santa's process tree (5d9cfbfb) and XNU itself
(xnu-12377.121.6, ac9718fb). Taken: the audit token in place of the process id alone (Chromium,
Santa), the connect that tells a stale socket (Tailscale), the chain of parents (Santa). Better
here: a link is proven by numbers that are never reused and by the version the parent had at the
fork, where Santa's first scan trusts the parent id and so reads an orphan as launchd's child;
the lock closes the race Tailscale's own comment admits, the token's version is kept with the
connection rather than read when the check runs, the folder is checked and then used by its
inode, and nothing is unlinked unchecked as Watchman and Chromium do.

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
- [The plan](../MACOS.md#1-summary) sets macOS 15.0 as the oldest release so the
  hosted arm64 checks can run on the same major release as the deployment target.
- Before A2, hold `desktop.lock` while verifying which signed process macOS names
  for each permission. Record the result for both manual start and start at login.

## Outcome

Open.
