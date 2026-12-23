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
as frameworks, or `objc`, its keys in any order and spacing; anything else is reported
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
