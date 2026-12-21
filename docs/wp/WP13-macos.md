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

A2 started on 2026-12-21 with the real microphone and speakers. The new `eileen-audio-mac`
opens the default device each way through an AUHAL unit, hears of a new default, a lost
device and a new rate from Core Audio's own listeners, and reads the microphone's access
state. `eileen-audio`'s device layer (WP4 part 10) runs on it unchanged but for what macOS
needs and every OS can test: a refused microphone stays closed and is named in the log and
in the stream's health, one that gives exact zeros for 5 s is told from a quiet room, and a
microphone at 24 kHz, a Bluetooth headset's rate, has a conversion of its own, offered on
macOS alone until BUILD.md sections 2.8 and 6.6 list the rate.

After review (2026-12-23): a panic in a callback is caught at the edge of the frameworks'
C, where it would have ended the whole core, and that stream gives no more buffers, so the
device thread opens another within 1 s. A captured buffer is stamped less the device's own
latency, safety offset and stream latency as well, read at the open: some 127 ms on an
iPhone used as the microphone, which the first stamps left out.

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
refused and logged today; the amendment that lists 24 kHz capture. Not verified: everything that needs an
open microphone, a headset, or a default device that changes. The owner tests in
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
