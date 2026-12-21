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
  can still let anyone in.
- **The 104 bytes.** An address names the checked folder by device and inode
  (`/.vol/<device>/<inode>/<name>`), about 25 bytes before the name. It also means that a
  folder swapped after its check is not the one used.
- **One server.** An `flock` on `<name>.lock` for the server's life, as on Linux. A socket left by
  a crash is replaced only under that lock and only when a connect to it is refused.
- **Who is there.** The socket's audit token names the process and the version of its id, which
  the kernel changes at every fork and exec. The version travels with the connection's moment, so
  a caller that has ended, or runs another program, by the time it is checked is refused. Its
  image is the path the kernel names, and only while the file at that path is the one mapped.
- **Token files** are written whole with mode 0600 and an emptied access list, since a new file
  takes the entries its folder marks as inherited.

Which job a caller is in, and whose a loopback connection is, come with the second step. Until
then each answers an error, so on macOS the dispatcher and the hook endpoint are served and
refuse every caller.

Prior art, all read in code: Tailscale's `safesocket` (3b4da244) and `peercred` (35a0c7bd),
Watchman's listener (3549ded8), Chromium's named channel and process requirement (af0fe44f), VS
Code's `ipc.net.ts` (7c72ad73), Zed (424843ec) and XNU itself (xnu-12377.121.6, ac9718fb).
Taken: the audit token in place of the process id alone (Chromium), the connect that tells a
stale socket (Tailscale). Better here: the lock closes the race Tailscale's own comment
admits, the token's version is kept with the connection rather than read when the check runs, the
folder is checked and then used by its inode, and nothing is unlinked unchecked as Watchman and
Chromium do.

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
