# Eileen on macOS

This [WP13](BUILD.md#614-wp13-macos) plan follows [the Linux plan](LINUX.md).
[WP13's living file](wp/WP13-macos.md) records progress. The links below point to
the sources for the proposed backends, checked on 2026-12-12. Items marked "to verify
on the owner's Mac" need a test with the signed processes that will use them.

## 1. Summary

- **Apple Silicon only.** [D90](DECISIONS.md#d90-macos-is-a-v01-platform) makes macOS a
  v0.1 platform alongside Windows 11. Slice S1 must pass on both before v0.1 ships.
- **Oldest supported release.** Target macOS 15.4 Sequoia, `aarch64-apple-darwin`. Apple
  documents macOS 14.2 or later for its [Core Audio tap sample][tap] and 15 or later for
  its [ScreenCaptureKit sample][screen]. Starting at 15 lets us exercise both examples
  and run the pull request checks on the same major release on [GitHub's arm64 runners][ci].
  From 15.4 the kernel records which program a process's parent was running at the fork
  ([XNU 11417.101.15][xnu-parent]; 11215.81.4, of 15.3, has no such field). Without it
  Eileen cannot prove which job a session's tool call comes from, and has to refuse it.
  Every Mac that runs 15.0 can update to 15.4.
- **Reference machine.** The [owner's MacBook Pro](OWNER-DIRECTION.md#2026-12-12)
  (M5 Max, 64 GB, macOS 27) is where we measure live speech, idle cost and desktop actions.
  Record the OS build with each result. Test the signed app on the oldest release too.

## 2. Where macOS stands today

The [platform contracts](BUILD.md#34-platform-traits) already specify the platform UUID.
The [connector type](../crates/eileen-contracts/src/connectors.rs) includes `Platform::MacOs`.
The [platform crate](../crates/eileen-platform/src/lib.rs) has the 20 planned traits.
WP0 supplies `MachineProbe` with `wp0/machine-contracts`. WP2 supplies `PathProbe` and its fake.

WP13 adds five crates, each gated by `#![cfg(all(target_os = "macos", target_arch = "aarch64"))]`.
A `-mac` crate links macOS' own frameworks itself, with `#[link]` in its private `ffi` module, and
needs no crate for them: `eileen-audio-mac` links CoreAudio, AudioToolbox, AVFoundation and the
Objective-C runtime, `eileen-shell-mac` LocalAuthentication and that runtime, `eileen-desktop-mac`
ApplicationServices, AppKit, CoreAudio, CoreFoundation, CoreGraphics and that runtime, and
`eileen-hud-mac` AppKit, CoreFoundation, CoreGraphics, CoreText, IOKit, QuartzCore and that runtime.
Any other native dependency goes only in a macOS target table, and the first one still needs an
amendment to [BUILD.md section 4.1](BUILD.md#41-dependency-pins), which AGENTS.md rule 11 follows.
No framework type enters the core. Only `eileen-contracts` types cross a process boundary.

One native library reaches macOS before those crates: ONNX Runtime 1.28.2, which the speech process
and the apps process open through `ort`. `ort` stands in one target table for Windows, macOS and
Linux x64 ([decision D98](DECISIONS.md#d98-every-speech-engine-runs-through-ort-on-windows-and-macos-and-sherpa-onnx-leaves-the-build),
[D100](DECISIONS.md#d100-the-speech-engines-run-through-ort-on-linux-x64-too)), so the speech
engines are the same code on each, and WP4 builds them.
`cargo xtask fetch-native` fetches Microsoft's arm64 archive and checks its hash. Microsoft
[builds it for macOS 14.0 and later][ort-mac], so it runs on every release Eileen supports.

## 3. The reference desktop and its permissions

Ask when the user first chooses the feature. Explain what Eileen needs, what it will do
and what will still work if the user declines. Offer to continue without it. A background
start, a worker request and `eileen doctor` never bring up a permission dialog.

Each process checks its own access. On refusal or revocation, stop only the affected
operation, cancel its queued events and return `PlatformError::Refused`. Name the
feature and the missing permission in the menu and on the HUD or console. Say it aloud
when speech is allowed. For example, "I can't see the chart because Screen Recording is
off. I can still read the labels." Offer the matching pane in System Settings under
Privacy & Security. Only the user changes the setting. Check again on their request,
explain any required restart and never replay a refused action automatically.

| Permission | When and how to ask | If access is withheld |
|---|---|---|
| Microphone | When the user enables listening, the core checks [AVCaptureDevice audio access][mic]. Request only if undecided. Explain listening in `NSMicrophoneUsageDescription`. | Keep capture closed. Listening, dictation and voice enrolment are off. Typed requests, jobs and the menu still work. |
| System Audio Recording | Explain echo cancellation in `NSAudioCaptureUsageDescription`. Starting the [Core Audio tap][tap] in an aggregate device can prompt separately. | Use Eileen's own playback as the echo reference (BUILD.md 2.8). Warn that other audio can leak through. Disable voice approval when quiet cannot be established. Never ask for screen pixels to recover audio. |
| Accessibility. macOS 27 calls it Device Control and Data Access, and from [27.3][chosen] on it is System & App Protection Override. | When asked to inspect or operate controls, the desktop process calls [AXIsProcessTrustedWithOptions][trust]. Set `kAXTrustedCheckOptionPrompt` only after the user opts in. Recheck after Settings returns. From macOS 27.3 on the user can choose single apps. The process then counts as trusted, and an app that they have not chosen answers `kAXErrorAPIDisabled`. | No titles, control tree, window moves, field insertion or synthetic input. Voice and permitted app APIs still work, and Eileen still sees which apps have windows open and where. Apps can start, but Eileen cannot verify their main windows. All of this holds for each app that the user has not chosen, and a refusal names the setting. Never use a screenshot to bypass a refusal. |
| Pasteboard | Before a clipboard paste, explain why the desktop helper needs to read and restore the clipboard. Check [`NSPasteboard.general.accessBehavior`][pasteboard], which came with macOS 15.4. | Skip the clipboard transaction. Direct insertion through Accessibility remains available. If the field cannot accept it, leave the text in the HUD for the user. |
| Screen Recording | When a chart, canvas or requested live view needs pixels that Accessibility cannot supply, name the target. [Check screen access][cg] with `CGPreflightScreenCaptureAccess`, then offer `CGRequestScreenCaptureAccess` before capture. | Stop the stream and clear its preview. Omit screenshots and live thumbnails. Keep reading accessible controls and drawing the rest of the HUD. |
| Input Monitoring | Explain the dictation key and how moving the mouse stops a job. Before observing global events, [check listen access][cg] with `CGPreflightListenEventAccess` and offer `CGRequestListenEventAccess`. | No global event watch, hold-to-dictate or input sequence that depends on detecting a takeover. Keep menu mute, typed requests and voice. Never infer physical input from a shortcut alone. |
| Automation | Before sending Apple events, name the target and operation. Call [AEDeterminePermissionToAutomateTarget][ae] with prompting off first. Ask for that target only after the user agrees. Explain why in `NSAppleEventsUsageDescription`. | Stop scripting that app. Other apps' grants and ordinary launches still work. Do not retry the refused operation through simulated clicks. |

The `Automation` trait uses Accessibility. The Automation permission in Settings concerns
Apple events. A system grant never supplies Eileen's approval for an action. The person's own finger or
password, asked for by Eileen for one question, does (`PersonCheck` in section 4).

For the general pasteboard, `.default` and `.ask` can prompt on a programmatic read.
In either case, attempt the snapshot only after the user explicitly chooses paste
in the foreground. Apply the same rule to unknown values. Skip the read on
`.alwaysDeny`. A worker may request an otherwise permitted snapshot only on
`.alwaysAllow`. Never read to test access.

Request notifications only when the user enables alerts. If refused, keep status in the
menu and HUD. If a file or Keychain item is unavailable, name the affected folder or
feature and leave it out. Never request Full Disk Access or save a secret in plain text.

## 4. Each trait on macOS

The table follows [BUILD.md section 3.4](BUILD.md#34-platform-traits), including the
methods that still await their contracts. The core owns the shell and audio devices.
The desktop sidecar owns the app index and launch tools, as on Windows, so `eileen-desktop-mac`
serves that part of `Apps`. App scripting, media, and opening URLs and files stay in the apps
sidecar.

| Trait | Crate | System interface and work |
|---|---|---|
| `AudioEndpoints` | `eileen-audio-mac` | Core Audio HAL for microphone input, speaker output, formats, defaults and device changes. The streams are an AUHAL unit on each default device, not cpal ([BUILD.md section 4.1](BUILD.md#41-dependency-pins) says why), and no device's rate is ever changed: capture runs at the device's own rate and also takes a headset's 24 kHz, and render opens at 48 kHz stereo, which AUHAL converts to the device's rate on the way out. A private [process tap][tap] on the output mix supplies the echo reference. Use [Audio Workgroups][workgroup] for cooperating audio threads. Report unsupported ducking modes. |
| `SystemVolume` | `eileen-desktop-mac` | Core Audio volume and mute properties on the default output device. Report fixed volume or missing controls. Output mute is separate from microphone mute. |
| `SystemMemory` | `eileen-shell-mac` | `sysctl` for physical memory, Mach [host_statistics64][vm] with `HOST_VM_INFO64` for VM counters. Use the host page size when converting counter deltas to KB/s. |
| `MachineIdentity` | `eileen-shell-mac` | Read the [platform UUID][uuid] (`IOPlatformUUID`) through IOKit. Return `None` when there is no usable ID. Only the neutral [machine hash](../crates/eileen-platform/src/machine.rs) combines it with the salt and random install ID. Never persist or log the raw UUID. |
| `MachineProbe` | `eileen-shell-mac` | [sysctlbyname][cpu] for CPU classes, memory and OS build, Mach tick deltas for load, IOKit for power, Metal for the GPU, `statfs` for the data volume and Core Graphics for displays. Watch power and display changes. |
| `SecretStore` | `eileen-shell-mac` | Security framework [Keychain Services][keychain] for Eileen's own named items. Distinguish a missing item from a denied read. Vendor sign-ins stay with the user. |
| `PersonCheck` | `eileen-shell-mac` | LocalAuthentication, built in [its module](../crates/eileen-shell-mac/src/person_check.rs), which says how a question runs. An [LAContext][la] for each question, with the policy `deviceOwnerAuthentication`, which takes a finger, an Apple Watch or the account's password, or `deviceOwnerAuthenticationWithBiometrics` for the finger alone. A used context lets the next question pass unasked, so each is invalidated after its one answer, which also closes the window. `canEvaluatePolicy` says whether the person can be asked, and shows nothing. It and most other calls wait for a system service without a limit, so they run on a thread that is given up at a deadline, two at most. The window puts `"Eileen" is trying to` before the words. |
| `PathProbe` | `eileen-shell-mac` | Darwin `openat`, `fstatat` and `readlinkat` for a component walk without following unchecked links. Use Foundation for file URLs and [Launch Services][ls] for handlers. Refuse ambiguous aliases, mounts or hard links. |
| `AppHost` | `eileen-apps-mac` | [NSWorkspace][workspace] and `NSRunningApplication` for running apps. Prefer the app's API or MCP server, then its documented Apple events for supported operations. Keep the Resolve process check here. |
| `Grounding` | `eileen-desktop-mac` | The window server's list (`CGWindowListCopyWindowInfo`) for the windows, their order and their frames, which needs no permission. The [Accessibility API][ax] (`AXUIElement`, `AXObserver`) for titles, hit tests, selection, focus and changes. AppKit screens for the displays. `eileen-audio-mac` says who else uses the microphone, through Core Audio. |
| `Automation` | `eileen-desktop-mac` | Walk a bounded Accessibility tree. Find by role and attributes, invoke actions or set writable values, then read back the result. Give roles and actions the names UI Automation has for them, so the server's rules hold on both systems. macOS gives elements no id, so a handle's `runtime_id` is the backend's own number for an element that it keeps. Ask Chromium and Electron for a page's tree (`AXManualAccessibility`) only in the app a call names. Refuse secure fields before reading or writing text. Refuse to set the text of a document too, because its app does not take that for an edit, so it would neither save it nor ask about it ([seen in TextEdit][cua-edit]). |
| `WindowControl` | `eileen-desktop-mac` | Accessibility: `AXPosition` and then `AXSize` for the frame, `AXMinimized`, `AXRaise` for the front, and a press on the window's own close button. The app of a raised window comes forward through `SetFrontProcessWithOptions`, with that window alone. `NSRunningApplication` does the same, but takes a second where the process's first thread takes no events. Read each change back, because an app can refuse it. The window server has the frame that the user sees, but under Stage Manager that is a thumbnail for a window set aside, so where the two differ Accessibility's counts. macOS has no maximized state: maximizing fills the display's free area, never full-screen mode, and the backend remembers the frame from before. |
| `Input` | `eileen-desktop-mac` | AppKit and Accessibility for focus, Quartz `CGEvent` for one event at a time under the foreground lease. Use physical activity to measure idle time. Abort within one event on takeover or focus loss. Restore only if the user has not moved on. The idle time comes first, and the rest with the tools that need it ([D112](DECISIONS.md#d112-eileens-own-control-of-the-screen-stays-small-and-harder-work-goes-to-a-model-that-drives-it)). |
| `Capture` | `eileen-desktop-mac` | Only when Accessibility lacks the requested information, use [ScreenCaptureKit][screen] with an `SCContentFilter` for the chosen window or display. Crop to the target, exclude Eileen and return the pixel mapping. |
| `Apps` | `eileen-desktop-mac` for the index, launching and the main window, `eileen-apps-mac` for URLs and files | Index application bundles from their `Info.plist`, in the folders where the system and the user keep apps. Open an app through [Launch Services][ls], as below. Resolve handlers and open URLs and files through [NSWorkspace][workspace]. Check the main window separately through Accessibility. |
| `TextInsertion` | `eileen-desktop-mac` | Replace selected text through Accessibility where writable. Use `NSPasteboard` only for a permitted paste under section 3. |
| `MediaSessions` | `eileen-apps-mac` | Discover supported players with NSWorkspace. Read, control and follow each through its public API or Apple events. Report missing controls per player. Never depend on a private system player registry. |
| `RecentSources` | `eileen-apps-mac` | Use Eileen's history and Spotlight metadata in allowed folders, [FSEvents][events] for changes and [Quick Look][quicklook] for thumbnails. Watch coverage is incomplete. |
| `ShellHost` | `eileen-shell-mac` | AppKit [NSStatusItem][status] and `NSMenu`, HIToolbox `RegisterEventHotKey` for mute, a listen-only `CGEventTap` for the input watch, UserNotifications for alerts, Service Management for login and IOKit [power assertions][power] while armed. |
| `HudSurface` | `eileen-hud-mac` | AppKit [NSPanel][panel] for a click-through overlay and separate controls, Core Graphics and Core Text for drawing. [BUILD.md section 2.9](BUILD.md#29-the-hud-and-the-claude-app) says how both windows behave and when they hide. For an explicit live view that needs pixels, use a window-filtered ScreenCaptureKit stream inside the HUD. Close it when the view closes. |

**Which window is which.** The window server names a window by a number and Accessibility by an
element. `_AXUIElementGetWindow` gives the number of an element. Apple does not document it, though
cua's driver, Rectangle and Peekaboo all use it, so Eileen looks it up when she starts. Without it
there is an error, because a match by app and frame can take one window for another. Accessibility
leaves out an app's windows on other desktops (Spaces), though the element of such a window answers
there too. So Eileen keeps the elements of the windows that she has listed. Of the others the window
server itself tells, through undocumented calls that yabai uses (`SLSWindowQueryWindows` and those that
read its answer): whether a window shows on its desktop, and whether it is an ordinary one and no part
of another. Such a window is listed as hidden and without a title. On a macOS without those calls it is
listed once the user has been on its desktop. The same answer says which windows are in the Dock or
hidden with their app, for an app that says nothing itself.

**Closing.** No app says in a way that can be trusted that its work is saved. `AXEdited` on the
close button stays false in one that saves by itself, [also after typing][cua-edit]. So every close
asks first, as [section 3.3.9](BUILD.md#339-mcp-tools) has it for an app that does not say, unless
the app is known to hold no documents.

**App launch.** Launch Services gives an app the environment of the program that asks for it
([`open(1)`][open]), on top of the variables that `launchd` gives every app of the user's. So
`eileen_supervisor::user_launch` asks through `/usr/bin/open`, started with no variables at all, and
the app has what it would have from the Dock. It names the app by its bundle's path, so that no
other copy of it opens instead, and asks for nothing but a bundle, because `open -a` also runs a
script. `open` names no process, so `Apps::launch` finds the running app whose bundle is at that
path and returns its PID. It opens nothing while macOS asks for the user's finger or password, which
it can see without Accessibility: the app would come to the front and get what they type. For
`desktop_launch_app`, `Apps::main_window` waits within the deadline for that process's main window,
ignoring any splash. If Accessibility is withheld or revoked, only the window check returns
`PlatformError::Refused`. Report "launched, main window unverified" with the PID and reason, without
a window handle. Never retry the launch. Block window actions until the user restores access and
requests a fresh check that verifies the same process's main window.
[Section 2.6](BUILD.md#26-computer-use-eileens-own-desktop-server) has this partial result, and the
tool's answer names the reason (`LaunchAppOutput::unverified`).

**Local time.** `CoreConfig.local_time` (BUILD.md section 3.3.3) is not a trait. At start
`eileen-cli` reads the zone's offsets for this year and the next from
`eileen_shell_mac::zone::local_offsets`, which asks libSystem's `localtime_r` and needs no
framework and no file format. A zone it cannot read, or not within 2 s, gives UTC and a
`local_time.unread` warning. It follows the `TZ` variable, unlike the Windows and Linux
readers: started from a terminal that sets one, Eileen speaks that zone, as `date` there does.
The [module](../crates/eileen-shell-mac/src/zone.rs) says why, and what would end it.

**Clipboard transaction.** Take a [full-format snapshot](BUILD.md#28-voice) before
clearing or writing anything. If the read is refused, incomplete or ambiguous, leave
the clipboard untouched and use the fallback in section 3. Abort if the pasteboard's
`changeCount` or the target changes before the write. Guard the paste keystroke
and restore the snapshot only if Eileen still owns the clipboard.

**Recent files.** [`RecentSources::watch`](../crates/eileen-platform/src/apps.rs)
requires a notification for every file opened or saved under the watched roots.
FSEvents reports changes and has no open event. Launch Services updates Spotlight's
[`kMDItemLastUsedDate`][last-used] for files it opens. Neither covers an editor
reading an unchanged file directly. Never infer an open from a modification.
Propose separate owner-reviewed amendments to section 3.4 and the trait so a
subscription can report partial coverage to the caller. On macOS, disclose that
the watch can miss opens outside Eileen and Launch Services. Until the amendments
land, return `PlatformError::Unavailable` for an incomplete watch and keep A3
conformance open.

**Memory admission.** Sample every five seconds. Compare [page-in and swap-in counters][counters]
over 30 seconds with the machine's own baseline. Keep the counters separate until their
overlap is known. The runtime and build guard must agree on available MB, commit headroom
and paging. A1 has to measure how reclaimable pages, compression and swap affect those
estimates. Physical RAM alone cannot stand in for a commit limit. If a required value has
no sound equivalent, take the change to the contract and admission rule to the owner by
amendment. Never admit work on a fabricated reading.

Keep the [machine probe](BUILD.md#216-fitting-the-machine-one-machine-profile) under 200 ms.
Audio reports devices and speech reports execution providers. Mark unreadable facts as
degraded. The UUID belongs only to `MachineIdentity`. Use the install ID and salt alone
when it is absent. No serial number, account or raw hardware ID belongs in the facts.

**Physical input.** Request exclusive registration for the mute chord. If it conflicts,
keep the old binding and offer another. Retain only dictation key presses and releases, activity times
and the physical match needed for a protected action. Never store typed keys or positions.
The menu can mute and can never approve. Require evidence of a real device for unmute,
approval hotkeys and protected HUD clicks. Until that check works, refuse those inputs, with
one exception for unmute: until the menu bar and its hotkey run, a run with `--console` in a
terminal takes the key `m` there as a press of the mute hotkey, by
[BUILD.md section 2.9](BUILD.md#29-the-hud-and-the-claude-app)'s rules. It unmutes only a mute
the console has shown for a second, and counts only from the run's own foreground terminal,
never from piped input. Eileen's children start in sessions of their own, with no controlling
terminal, so none of them can type into that terminal.
A click on the HUD is told from a program's by the process that made it. The window server writes
the number of that process into an event (`kCGEventSourceUnixProcessID`), over whatever the process
wrote there, and 0 when none made it. An event of a device also carries that device's own event,
with the device's number in it (`CGEventCopyIOHIDEvent` and `IOHIDEventGetSenderID`, which Apple
does not document). That proves nothing by itself: any program can put the event of a real mouse on
a click of its own (`SLEventSetIOHIDEvent`), and it arrives there. But it says whether there is
hardware behind a click that no process made. So a click is physical when it names no process and
its device is attached to the computer at that moment, and never where the device cannot be told.
The kernel's registry says what a device is attached to, up to the computer itself. A device that a
program made up, and a driver of another maker's that has no hardware, hang there on an entry that
stands in for hardware (`IOResources`, `IOUserResources`), so they do not count. The numbers of the
entries tell that and not their names, because an entry can go by any name (`IOClassNameOverride`).

In CI, on macOS 15, 26 and 27, every click of a program's that arrived had the program's number. For
the user and for root those were `CGEvent` at each tap, at the app itself and from inside a tap,
also with the number and the event of the Mac's own mouse on it, and a raw record for the app
itself; for the user alone also a second press on top of the first, the HID system's own call, and
Mouse Keys with a program at the keys. An event handed to the HID system as a device's never
arrived. To make up a device in the kernel a program needs an entitlement of Apple's, and macOS
ended each one that signed itself with it.

What no mark shows is that a program steers the user's own press. It can move the pointer under the
finger, for which it needs no permission and of which no event tells (`CGWarpMouseCursorPosition`).
In an event tap that the user has allowed it, it can change a device's event on its way or make a
press of a movement. It can also lay a window over the strip that lets the press through. Nor does a
mark show that a device clicked at a program's word, as a mouse can that takes commands over its
cable, or a driver that the user has allowed for some hardware. So these have to be settled before a
click counts. What a hand's click carries is still to be seen too, and whether a program can have
the trackpad's own driver click (section 9). Until then every click counts as a program's. Only the
HUD's demo goes by the marks, and says of a click whether it has them.
`PersonCheck` needs no such evidence for a finger, which the system itself takes. Whether a program can
type the password there is one of the risks of section 9.
Keep the desktop input lock and block Eileen's own hotkeys and windows as in
[BUILD.md section 2.6](BUILD.md#26-computer-use-eileens-own-desktop-server).

**Paths.** Use the volume's case and Unicode rules and check every existing component
before opening a target. An unresolved name, unaccounted hard link, missing handler
information or timeout gives the classifier `Unknown`. WP2 must cover Mac path forms
and protected folders before S1's worker can write to the jobs folder, `~/.eileen/jobs`
([BUILD.md section 2.15](BUILD.md#215-data-directory)).

## 5. Processes, IPC and security on macOS

### Starting Eileen

Ship one `Eileen.app`. On request, register a per-user `launchd` agent with
[SMAppService][service] for the signed-in graphical session. If the user declines
background operation, leave start at login off and allow manual launch. Both paths must
reach the same signed core and only one may own the microphone. Run the menu bar on
AppKit's main thread. Keep blocking work off that thread and the Core Audio callbacks.

The core owns mute, capture, playback and echo cancellation. Only the speech sidecar
loads speech models. It opens `libonnxruntime.dylib` by its full path beside its own program,
and release builds take no other path. Keep the [existing processes](BUILD.md#21-processes), including
separate desktop, apps and HUD sidecars and a supervised session per worker. Apps opened
for the user go through `eileen_supervisor::user_launch` and Launch Services, with no
Eileen tokens or worker environment. They must survive a core restart.

### Killing children when the parent dies

The [supervisor](../crates/eileen-supervisor/src/child.rs) already gives each child a
[process group][pg] on macOS. Process groups lack the kill-on-close behaviour of Windows
Job Objects. A1 proposes this amendment to `eileen-supervisor` so another process can
stop the groups even after a core crash.

1. Start a watchdog outside the managed groups through the supervisor. Give the core
   the only write end of a private pipe. No child inherits it. Arm the watchdog before
   releasing a new sidecar or worker to run, so a crash during launch leaves no gap.
2. On cancellation, drop or leader exit, stop the whole group. On pipe EOF after a
   core crash, the watchdog [kills the groups][killpg] even when no destructor ran.
   Bound shutdown, escalate to `SIGKILL` and reap owned children. Coordinate cleanup
   before reaping a leader so a reused process ID can never target another app.
3. Test the crash during startup, a hung child and a grandchild that outlives its leader.
   A descendant can leave a process group. Include that case explicitly. If a descendant
   survives, [invariant 8](BUILD.md#47-test-strategy) is still open. Keep that worker
   route disabled until the supervisor can contain it.

### Calls and deadlines

Keep MCP and HUD traffic on stdio. Use user-only Unix domain sockets for speech and
the dispatcher under a private directory with mode `0700`. Verify the core before
sending a token. Check the caller's process instance, executable, role and token
against the [caller rules](BUILD.md#212-permission-tiers-and-security).

- For `brain`, `worker`, `librarian` and `dev`, accept only the installed shim in
  the live job registered to that session's token. Require the matching job for
  supervised loopback hooks too. Accept speech only from the spawned speech process.
- The owner's external `session` shim must be the installed shim, present its own
  per-boot token and run **outside every Eileen job**. Require this on its separate
  dispatcher socket and on `/v1/session/notify`. Its calls are ambient and limited
  to session tools and non-gating notifications.

Refuse a call if membership or its absence cannot be verified. A token, user ID or
process group alone proves too little. A job here is the child the supervisor started and
every process whose living parents lead to it, each link shown by the kernel's unique
process numbers and id versions. A child can change its session, group and responsible
process, so none of those is used.

What another run of Eileen started is refused too, whether that run lives beside this one or
crashed hours ago. macOS ends no child with its parent, so each run leaves a mark before its
first child: an empty file, in `runs.d` beside the sockets, whose name says which process of
which boot the run is. A caller is outside every Eileen job only when it is shown to be outside
this run and outside every other run that left a mark in this boot. If a mark cannot be read,
or this run's own is gone, nobody from outside is let in. A run that ends in order takes its
mark away once nothing it started lives, and a run that starts takes away every mark that nothing
needs any more. After that there is at most one for each run that lives and one for each app that
a run was started from.

Some processes of the user's own are refused as well, because nothing tells them from what a run
left behind: a background process whose parent has exited, such as a `tmux` server, or whose
parent lives but has run another program since, as after `foo & exec bar` in a shell. So is
everything started under one, such as every shell and every Claude Code inside that `tmux`. This
holds for a background process that started in the same app after this Eileen, or after another
whose mark is still there, earlier or later than this one. One that started while an Eileen ran
keeps that one's mark there itself, so it is refused for as long as it lives, however often Eileen
restarts. This concerns an Eileen started from a terminal, and not one that is an app of its own.

The [lineage](../crates/eileen-supervisor/src/ipc/macos/lineage.rs) and
[runs](../crates/eileen-supervisor/src/ipc/macos/runs.rs) modules say how each is shown and what a
descendant can still do. macOS records the parent's id version from 15.4, so on 15.0 to 15.3 a
session's shim cannot be placed and is refused.

Every cross-process wait has a deadline, including startup, permission checks, file
access on mounted homes, shutdown and reaping. Use bounded queues. Set the
[Accessibility messaging timeout][timeout] within the caller's remaining budget.
Return `DeadlineExceeded` on expiry, ignore late replies and check state before retrying
a write. Replace a stuck Accessibility thread first, and leave its app alone for a while.
After a missed heartbeat, or when calls to three apps or 32 calls never came back
([BUILD.md](BUILD.md) section 2.1, rule 2), collect diagnostics, kill the sidecar and
let the core restart it with bounded backoff. The menu and mute must keep working
throughout.

### Signing and notarization

Give the app and helpers stable identifiers. Build for arm64 with deployment target
`15.4`. Keep the usage descriptions from section 3 with the responsible bundles.
Limit [Audio Input][audio-entitlement] to the recorder and [Apple Events][events-entitlement]
to the sender. An entitlement does not replace the user's permission.

1. Follow Apple's [signing order][sign]. Sign nested libraries, helpers and sidecars
   first, then the enclosing app, using Developer ID Application, hardened runtime for
   executables and secure timestamps. Verify each signature and its entitlements.
   `libonnxruntime.dylib` is one of those nested libraries. Sign it again with Eileen's own
   identity. Under the hardened runtime macOS loads only [libraries signed by Apple or by the
   same team][library-validation]. Never turn that check off to load it.
2. In a trusted release job, sign the disk image and submit it with `notarytool`.
   Check the [notary service][notary] result and log. On acceptance, staple and validate
   the ticket on the image. Keep signing and notarization credentials out of the repository,
   pull request jobs and logs.
3. Test Gatekeeper on a fresh download, including offline first launch. Repeat the
   permission checks after an update and after login. Record which app or helper the
   system names. A3 ships only after the signed build passes these checks.

## 6. Testing on macOS

**Before the A0 lane.** The owner-reviewed amendment to WP0's `eileen-buildguard`
landed as #226. Its [memory source](../crates/eileen-buildguard/src/memory.rs) reads
Mach VM statistics and swap usage on macOS instead of `/proc/vmstat` and `/proc/meminfo`,
and its [process check](../crates/eileen-buildguard/src/procs.rs) uses `proc_pidinfo`
instead of `/proc/<pid>/stat`. `cargo nextest run -p eileen-buildguard` passed all 62
tests on the owner's arm64 Mac, including plausible real memory samples, a first reading
that covers the minimum interval, live and absent PIDs, and cleanup that keeps a live
holder's record and removes an abandoned one. These tests stay enabled.

**Pull requests.** `ci.yml`'s `logic-macos` job runs on the [`macos-15` arm64 runner][ci],
added by a separate amendment to WP0's [CI workflow](../.github/workflows/ci.yml). It uses
the existing Rust path selection and `all-green` waits for it. A draft runs it only with the
label `macos` ([BUILD.md](BUILD.md) section 4.6). Its first step fails unless
the host is arm64 and writes the runner image and macOS build to the run's summary. It uses
the pinned Rust toolchain and lockfile, saves the `macos` cache key on `main` and runs the
following over the neutral crates and every `-mac` crate as it lands.

- Build and run clippy with warnings denied, once over all targets and once over the
  libraries and binaries with the features that ship.
- Run nextest with the CI profile, doc tests and the docs build with warnings denied.
  Use fake services, recorded inputs and owned fixtures. No system prompts, live
  microphone, signed-in vendor session or signing keys belong in this job.
- `eileen-desktop-mac`'s tests open windows of their own there. [GitHub's images][ci-tcc] give the
  runner the Accessibility permission, and with it what the runner starts. A copy of the test
  without that permission makes the same calls and checks that each one that needs it says so.

`xtask::workflows::tests::macos` holds the job to this list.

**Caller conformance.** Test each role with fixed peer facts, then repeat over the
dispatcher sockets and loopback with test processes. Use the correct token for each
operation, then repeat with another role's token and require refusal in every case.

| Caller location | Supervised shim and hooks | External `session` socket and `/v1/session/notify` |
|---|---|---|
| In the supervised session's own job | Accept | Refuse |
| In another job or an unkeyed Eileen job | Refuse | Refuse |
| Verified outside every Eileen job | Refuse | Accept |
| Identity or membership unknown | Refuse | Refuse |

**On the owner's Mac.** Run the same trait conformance cases against fakes and each real
backend. Record the OS build, app version and results in [WP13](wp/WP13-macos.md).
Hold `desktop.lock` through `cargo xtask` for every desktop test, including the signed
permission probes before A2. `cargo xtask test` takes the lock itself, for the `desktop`
test group and for a run with `--owner`. For a probe that it does not run, start
`cargo xtask desktop-lock --hold` in a separate terminal and wait for it to confirm the
lock before starting. Check that a second probe cannot start while the lock is held.
Release it only after the test ends. Use only windows and devices the test created or the
owner agreed to.

1. For [slice S1](BUILD.md#64-wp2-runtime-binaries-shell-and-the-first-slice), run
   `eileen run --console` with real speakers and microphone. Ask the time on the fast
   path, interrupt speech with "stop", get a brain answer and have one Claude job write
   `hi` to `hello.txt` in the jobs folder. Check the file and completion announcement.
   Record end of speech to first sound, time to silence on barge-in and idle CPU and memory.
2. With Eileen the only mic user, mute once by hotkey and once from the menu, resuming
   between trials. Each time, recognition receives no more audio after one frame,
   the capture stream closes and the system microphone indicator goes off. Muting samples
   while the device stays open fails the test.
3. For acceptance 4, withhold Microphone, Accessibility and Screen Recording one at a
   time. Repeat for Pasteboard, Input Monitoring, Automation for one target and system audio.
   For each row in section 3, check the explanation, the stopped operation and the
   unaffected features. Repeat after revocation while running, then restore access and
   retry only the refused operation on request. No other feature should need a fresh grant.
   On macOS 27.3 or later, allow a single app too, and see that Eileen refuses to change
   another app's window and names the setting.
4. Launch a fixture with a splash and a delayed main window. With Accessibility,
   verify only the main window for the returned PID. In a separate run without
   Accessibility, assert one launch, the fixture's PID and reason in the unverified
   result and no window action. Grant access and check the running process on
   request. The launch count must stay at one.
5. Seed a test pasteboard with several formats. Deny the snapshot and assert unchanged
   contents and `changeCount`, no paste keystroke and the fallback in section 3.
   Test a partial read too. With prompting possible or the access check unavailable,
   a worker must cause no read or prompt.
6. In a watched root, have an external editor open an unchanged file read-only,
   bypassing Eileen and Launch Services. Separately, save a file and open one through Eileen.
   Require a callback for each under the current contract. A missed open blocks
   conformance. If the amendments land, test that the caller sees partial coverage
   and still gets every promised notification.

## 7. Phases and acceptance

| Phase | Work in [BUILD.md section 6.14](BUILD.md#614-wp13-macos) | Evidence to record |
|---|---|---|
| A0 | This plan and the living file, the build guard portability amendment (#226), then the arm64 CI amendment that adds `logic-macos`. | Passing guard tests and a green GitHub-hosted macOS run over neutral and available `-mac` crates. The documents alone leave A0 open. |
| A1 | `eileen-shell-mac` implements `SystemMemory`, `MachineIdentity` and `MachineProbe`. Amend the supervisor and validate build guard admission against runtime memory samples. | Trait results, memory and slot decisions under load, stable machine hash and process cleanup after a crash. |
| A2 | Core Audio, the speech sidecar with WP4's engines on ONNX Runtime, the menu-bar item and mute hotkey. | Live S1 on the owner's Mac, both mute checks and the timings in section 6. |
| A3 | Accessibility grounding and automation, ScreenCaptureKit only where needed, `Apps`, `RecentSources`, HUD and distribution. | Each backend passes its suite on the owner's Mac. Record the refusal tests and a signed, notarized build passing the installation checks. |

## 8. Work package and dependencies

The owner requested [these documents](wp/WP13-macos.md#progress) in advance, and then
work on every package at once. So the A0 amendments, and the parts of later phases that CI
can check, go ahead of [WP12 acceptance 4](BUILD.md#613-wp12-mesh-agents-on-every-computer).
Runs on the owner's Mac (conformance, the signed permission probes and S1) wait for its
home network timings. WP13 then runs beside the Windows waves. No other package waits for it. WP0 phase A supplies
the base traits and phase B the machine contracts. Wiring waits for WP2 (runtime),
WP4 (voice), WP5 (desktop), WP6 (apps) and WP8 (HUD) as each consumer lands.
The [living file](wp/WP13-macos.md) lists the owned files. Changes to neutral crates,
traits, contracts, guidance and workflows go through their owners by amendment.

## 9. Risks to verify on the owner's Mac

- **Which app asks.** The [section 7 risk](BUILD.md#7-owner-decisions-settled-questions-and-risks)
  affects the bundle layout before A2. Hold `desktop.lock` for the signed probes
  in section 6. Test the core requesting microphone and system audio, the desktop
  helper requesting Accessibility, pasteboard and screen access, the HUD requesting
  its own live view and the apps helper sending Apple events.
  Check input monitoring in each process that observes devices. Compare manual launch,
  login and helper restart. Which identifier macOS shows, which grants survive, and
  whether a relaunch is needed are **to verify on the owner's Mac**. Never assume a
  helper inherits the core's grants or ask for blanket access for a terminal.
- **Input and session safety.** Device evidence for hotkeys and clicks, secure input,
  event posting rights, and lock detection and locking through public session APIs are
  **to verify on the owner's Mac**. Test real and injected events separately. Keep
  unattended runs off if the session cannot be checked and locked reliably.
- **The HUD.** Its windows were shown on GitHub's Macs only, which nobody looks at or clicks. These
  are **to verify on the owner's Mac**:
  - What a click carries that a hand makes, with a mouse on a cable and one over Bluetooth, on the
    trackpad with a press and with a tap, over Screen Sharing, from an iPad with Sidecar and from
    another Mac with Universal Control, against the marks of section 4. The demo says of each whether
    it has them, and its terminal what the device is attached to.
  - Whether a program can click through the trackpad's own driver. The library that gives out touches
    has functions named for it (`MTDeviceDispatchButtonEvent` and `MTDeviceInjectFrame` in
    `MultitouchSupport`), and GitHub's Macs have no trackpad.
  - That a live share in the apps the owner calls with leaves both windows out.
  - When the HUD hides: for slides in Keynote, in PowerPoint and in a browser, for a film in
    full-screen mode, maybe for a call there, and not for an editor; beside the camera housing, and
    with a menu bar that hides itself. With two displays it comes back over slides on the first when
    the user clicks into an app on the second.
- **The check of the person.** It is built, and its window was never shown: the tests run the real
  framework without one, and nothing that nextest starts can show it. These are **to verify on the
  owner's Mac**, by hand and outside a test:
  - The window: how much of a sentence of 200 characters it shows, whether its button says Deny,
    which name it gives a program without a bundle (its file's, by the framework's code), whether it
    comes to the front from a terminal, whether `can_ask` leaves an open one alone, and whether it
    has gone when `ask` returns after a deadline or a `take_back`.
  - The finger alone: whether that window ever takes the password, after five wrong fingers too, and
    what the reply then says. Apple's headers contradict each other there. With the lid closed that
    question has to be refused with words about the lid, and the usual one has to come up.
  - Before anything relies on the finger alone on a desktop Mac: what the framework says once its
    keyboard with Touch ID was removed in the Bluetooth settings, and whether a program can remove
    it. -12 makes it the usual question, which takes the password, and -13 refuses.
  - Who else can answer: whether a program can type into the password field (System Events,
    `CGEvent`), whether Eileen's own desktop control would, and which of two programs' windows a
    finger answers. By the framework's code the later one closes the earlier. If a program can type
    there, ask for the finger alone where a sensor is in reach.
  - What `can_ask` and `ask` say while another program's question is open, a password manager's and
    Apple Pay's. By the framework's code neither cancels the look.
  - No window: the reply with the screen locked, another user in front and the keyboard with Touch ID
    switched off, both before the question and while it is open. By the framework's code a locked
    screen refuses at once, and `can_ask` does not see it. Also whether the finger that unlocks the
    screen can answer a question that was open behind the lock.
  - A Mac that sleeps with a question open, whose two minutes are time awake, a session over SSH,
    which is refused by its audit session, and an Apple Watch.
- **Audio and displays.** Tap coverage after changing outputs, distinguishing other
  microphone users from Eileen, indicator timing, presentation detection, matching
  Accessibility windows to capture targets and converting points to physical pixels
  across mixed scales are **to verify on the owner's Mac**. Refuse a capture if the
  target is ambiguous. Check each player's supported events and each app's editable fields.
- **The speech library.** That a signed, notarized app loads the re-signed `libonnxruntime.dylib`,
  and that Nemotron, Smart Turn, Silero and Phonon (through `ptts`, decision D101) meet WP4's
  bars on arm64, are
  **to verify on the owner's Mac**.
- **Admission and containment.** The memory estimates, visibility of the largest
  outside process, worker memory limits, caller identity across sockets and loopback,
  and watchdog behaviour after a crash are **to verify on the owner's Mac**.
  The A0 guard tests establish that macOS can supply readings. A1 checks admission
  under load against the runtime's estimates in section 4.

[ci]: https://docs.github.com/en/actions/reference/runners/github-hosted-runners
[cua-edit]: https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/document_edit.rs
[ci-tcc]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/macos/scripts/build/configure-tccdb-macos.sh
[tap]: https://developer.apple.com/documentation/CoreAudio/capturing-system-audio-with-core-audio-taps
[screen]: https://developer.apple.com/documentation/screencapturekit/capturing-screen-content-in-macos
[xnu-parent]: https://github.com/apple-oss-distributions/xnu/blob/xnu-11417.101.15/bsd/sys/proc_info_private.h#L50
[mic]: https://developer.apple.com/documentation/bundleresources/requesting-authorization-for-media-capture-on-macos
[trust]: https://developer.apple.com/documentation/applicationservices/1459186-axisprocesstrustedwithoptions
[chosen]: https://developer.apple.com/documentation/macos-release-notes/macos-27_3-release-notes
[pasteboard]: https://developer.apple.com/documentation/appkit/nspasteboard/accessbehavior-swift.enum
[cg]: https://developer.apple.com/documentation/coregraphics/core-graphics-functions
[ae]: https://developer.apple.com/documentation/coreservices/3025784-aedeterminepermissiontoautomatet
[workgroup]: https://developer.apple.com/documentation/audiotoolbox/understanding-audio-workgroups
[vm]: https://developer.apple.com/documentation/kernel/1502863-host_statistics64
[counters]: https://developer.apple.com/documentation/kernel/vm_statistics64_data_t
[uuid]: https://developer.apple.com/documentation/iokit/kioplatformuuidkey
[cpu]: https://developer.apple.com/documentation/kernel/1387446-sysctlbyname/determining_system_capabilities
[keychain]: https://developer.apple.com/documentation/security/keychain-services
[la]: https://developer.apple.com/documentation/localauthentication/lacontext
[ls]: https://developer.apple.com/documentation/coreservices/launch_services
[workspace]: https://developer.apple.com/documentation/AppKit/NSWorkspace
[open]: https://keith.github.io/xcode-man-pages/open.1.html
[ax]: https://developer.apple.com/documentation/applicationservices/axuielement_h
[timeout]: https://developer.apple.com/documentation/applicationservices/1459345-axuielementsetmessagingtimeout
[events]: https://developer.apple.com/documentation/coreservices/file_system_events
[last-used]: https://developer.apple.com/library/archive/documentation/CoreServices/Reference/MetadataAttributesRef/Reference/CommonAttrs.html
[quicklook]: https://developer.apple.com/documentation/QuickLookThumbnailing
[status]: https://developer.apple.com/documentation/appkit/nsstatusitem
[power]: https://developer.apple.com/documentation/iokit/1557134-iopmassertioncreatewithname
[panel]: https://developer.apple.com/documentation/appkit/nspanel
[service]: https://developer.apple.com/documentation/servicemanagement/smappservice
[pg]: https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/setpgid.2.html
[killpg]: https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/killpg.2.html
[audio-entitlement]: https://developer.apple.com/documentation/BundleResources/Entitlements/com.apple.security.device.audio-input
[events-entitlement]: https://developer.apple.com/documentation/BundleResources/Entitlements/com.apple.security.automation.apple-events
[sign]: https://developer.apple.com/documentation/xcode/creating-distribution-signed-code-for-the-mac/
[library-validation]: https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.cs.disable-library-validation
[ort-mac]: https://github.com/microsoft/onnxruntime/blob/33ca9628233dc8f002435e868d4c2e9f82766ca1/tools/ci_build/github/azure-pipelines/templates/mac-cpu-packing-jobs.yml
[notary]: https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/
