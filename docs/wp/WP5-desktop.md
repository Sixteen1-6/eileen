# WP5: Desktop control

The living plan for work package 5 of [BUILD.md](../BUILD.md) section 6.7: the desktop server
and its Windows backend. The agent doing the work keeps it current.

## Goal

The neutral desktop server, `eileen-desktop`: the 18 tool handlers with their `ToolSpec`s, tiers,
`observes` rules and output schemas, the safety rules of section 2.6 with the target-category
tiers, selectors and evidence-based self-healing, DPI mapping, set-of-mark drawing, the app-name
scorer and the insertion ladder.

The Windows backend, `eileen-desktop-win`: UIA on dedicated threads with deadlines, window
management and launch, event hooks feeding `DesktopDelta`s and the DesktopState cache, capture,
guarded `SendInput` with leases, app launch outside Eileen's jobs, the address-bar URL, the web
content tree as the `Dom` rung, text insertion including the port of Handy's clipboard
transaction, and the `test-physical` injector, never enabled in a shipped binary.

It starts from the computer-use proof on the owner's PC, with rmcp bumped to the workspace's
3.6.0. It also fixes the testpad fixture so its controls stay inside its window at any DPI, and
builds the medium-integrity helper the hosted desktop lane needs.

## Branch, dependencies and files

- Branch: `wp5/<topic>`.
- Depends on: WP0 phase A, WP1 and WP2, and so on slice S1 having passed. Wave: W3. Desktop: yes.
- Its first part, the ten tools that need no mouse, no keyboard and no picture of the screen,
  depends on WP0 phase A alone and comes ahead of S1 (decision D112).
- Owns: `crates/eileen-desktop`, `crates/eileen-desktop-win` (including the `testpad` fixture as
  an example binary), `scenarios/desktop/`, and this file.

## Done when

The acceptance list of BUILD.md section 6.7, items 1 to 14, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. On owned fixtures: background Invoke and SetValue, the unsaved-state check, the refusals,
   leases with the spoken notice and hand-back, and physical input stopping a sequence.
2. `desktop_state` p95 under 100 ms from the cache, and `desktop_tree` for Notepad and Explorer
   within the proof's numbers, recorded.
3. A hung UIA provider gives a typed error within its deadline, its thread is replaced, and other
   actions keep working while the core keeps listening.
4. A real Claude worker opens Notepad and writes and reads back a sentence after the per-app
   consent question, with every step of the trajectory recorded.
5. Dictation insertion is exact in RichEdit, Notepad and Edge, the user's clipboard is restored,
   and an excluded clipboard entry is never read.
6. The Chromium probe is recorded: web content over UIA, page password detection, and Chrome's
   cost with Eileen running against not running.
7. `scenarios/desktop/` covers the listed cases and replays in simulation and in the desktop lane.
8. DPI mapping unit tests at 100, 125, 150 and 200 percent and for offset monitors; the testpad
   keeps its controls inside its window at 144 DPI.
9. The hosted lane's medium-integrity helper, and the nightly canary that keeps the hosted desktop
   answer true.
10. Neutral table tests of the tier decisions: send-like actions, `Shift+Delete`, Eileen's own
    hotkeys, card numbers and secrets in typed text, and `Show` while the user types.
11. The web content tree serves `desktop_tree` with rung `Dom`, classed `Web` by
    `observed_source`, with its cost recorded.
12. Apps Eileen launches leave its jobs, carry none of its environment and survive sidecar
    restarts, and the session-role shim rule holds.
13. The address bar gives `WindowInfo.url_host` and the focus-change URL in normal and private
    windows, and an unknown host when the bar cannot be read.
14. The first part on GitHub's Macs and Windows computers, with windows that the test opened: each
    tool's effect shown by the window itself, the refusals, a hang, and macOS without its
    permission.

Every pull request also meets the rules section 6.1 sets for every package.

## Progress

- `eileen_platform::chord` reads the chord text of `desktop_press_keys` into a key and its
  modifiers and builds the events that press it (moved there from `eileen_desktop::keys`, so
  a shell that registers Eileen's hotkeys can read them the same way), and
  `eileen_desktop::keys` judges it: the blocked combos of section 2.6
  (`Win+L`, `Win+R`, `Win+X`, `Ctrl+Shift+Esc`, `Win+Ctrl+Shift+B`, `Ctrl+Alt+Del`, `Alt+F4` on a
  window the job did not open) and every hotkey Eileen registered, the approve chord included,
  are refused, and `Shift+Delete` is tier 2. These are two of acceptance 10's cases. The
  `key_chord` fuzz target and its seeds guard both. Run `cargo xtask test -p
  eileen-platform -p eileen-desktop`.
- `app-categories.toml` and `eileen_desktop::categories` name the mail, chat and social apps
  and sites section 2.6 lists (Outlook, Thunderbird, Slack, Teams, Discord, WhatsApp, Telegram,
  Signal; Gmail, Outlook on the web, Slack, WhatsApp Web, Messenger, Discord, X, LinkedIn) and
  more, the terminals, the system tools (the Run dialog in 12 languages, the registry editor,
  Task Manager, Windows Security, and the Settings security pages and the pages below them by
  the page's breadcrumb), the recorders (OBS, ShareX, Loom and others) and the browsers. A
  window is matched by process, package family or class, and a browser page by its address
  bar's host, or by the site name in its title when the host is unknown or on no listed site.
  On macOS an app goes by its bundle identifier, which also covers those that go on from it
  after a dot: a beta of the app, or a page that a browser installed as an app of its own.
  All of System Settings is a system tool there, not its security pages alone.
  Apple's own were looked up on macOS 15, 26 and 27. The others come from
  [Homebrew's casks](https://github.com/Homebrew/homebrew-cask/tree/92bcb1fa0461157b451ebdd5a7f72536d64e62b2/Casks)
  (BSD-2-Clause), from Hyprnote's
  [apps for calls](https://github.com/fastrepl/hyprnote/blob/2f863454b7f526d8f4a38799668ca194dd82ebe9/apps/desktop/src/meeting/automation/apps.rs)
  and cua's
  [terminals](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/terminal.rs#L27-L38)
  and [windows in which macOS asks something](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/security_prompt.rs#L94-L113)
  (both MIT).
- `send-like-words.toml` and `eileen_desktop::send_like` hold section 2.6's send-like words
  with their forms in German, French, Spanish, Italian, Portuguese, Dutch, Polish, Russian,
  Japanese, Chinese (both scripts) and Korean, and read a control's name or automation id word
  by word (`&Send`, `sendButton` and `btn-submit` match; `Deleted Items` and `Sender` do not).
- `eileen_desktop::tiers` gives one input's tier from the tool's base tier and the safety rules
  of section 2.6, with every rule that fired as a reason for the approval question: Enter, a
  line break or an unreadable control in a mail, chat or social app or page, a send-like control
  in any app (by click, Invoke, Enter or Space, or by what the input also reaches), Enter
  in a field of several lines on an unknown page, any input to a terminal, a system tool or a
  Settings security page, an app without the user's grant, keys or text into a password field
  or while one has focus, and text holding a secret or a Luhn-valid card number (every Redactor
  pattern and its registered literals) are tested in `tiers::tests`. With the key policy's cases
  this covers acceptance 10 except `Show` while the user types. The checks that need the live
  desktop (another process at the point, private windows, the foreground) stay with the backend.
- `eileen_desktop::show` gives the outcome of `desktop_window` `Show`: the window comes forward
  with a spoken line and a journaled inverse only after 2 s of physical idle with no call
  (another app on the microphone) and no presentation, full-screen app or recording, and never
  while a condition cannot be read; otherwise nothing moves or is said and the result stays on
  the HUD. `Show` while the user types gives the HUD outcome, the last case of acceptance 10.
  The line is built from the reason kind and the app's name from the apps index or its
  executable, cut to six spoken words, so every line stays within the core's 12.
- `eileen_desktop::mapping` sizes a capture's image by its long edge (1280 pixels unless the
  call asks otherwise, never enlarged), states the mapping line every screenshot reply carries,
  and maps an image pixel to the screen, within a pixel of where the line leads, and back. The
  mapping is in physical pixels and so does not depend on DPI; its tests cover the displays of
  1280x800 logical pixels at 100, 125, 150 and 200 percent, monitors left of and above the
  primary with negative origins, windows, regions and portrait monitors, and a property test
  that every pixel lands inside the capture and maps back to itself (a rounded-up last row
  lands on the capture's last pixel). The testpad at 144 DPI, the rest of acceptance 8, needs
  the backend.
- `eileen_desktop::refind` records an element by identity (process, window class, and the control
  type, name and automation id of the element and of each ancestor) and finds it again in a fresh
  tree. It records only an element that this identity singles out, so once the element is gone,
  nothing that stood beside it is taken for it, unless that has come to read just as the element
  did; a property test takes the recorded element out of random trees to check that. What an app's
  next start, next document or next layout changes by itself is left out, so one step recorded in
  two runs gives one selector: made-up window classes and automation ids, the document and the
  version in a title, and containers that only lay out what they hold. A row without a name is
  known by the text in it, and a window that only asks something by its question. After an app
  update, the only element with the same control types, the same names, an app's own labels
  however they are written (`Export…`, `Sign-in`), and every automation id that was recorded is
  picked. A label with another word, number or sign hands off, and so do several candidates, an
  element without a name and a tree a limit cut short.
- `eileen_desktop::address` gives the page a browser window shows from two readings: the host from
  the text of the address bar, for `WindowInfo.url_host` and the page's category, and the host and
  the whole address from the value of the page's `Document`, for the ledger. A text counts only
  when it is written as a browser writes a loaded web page's address, so a focused bar, a search, a
  page of another scheme and a user name in front give nothing. The `address_bar` fuzz target and
  its seeds guard both. Taking the readings, the rest of acceptance 13, needs the backend.
- `eileen_desktop::state` holds the `DesktopState` cache: filled from the platform's reads and kept
  current by its changes, for whoever follows the desktop between calls. A field it cannot vouch for is
  listed in `degraded` with its last value kept: every field until its first value, a field the
  backend reports lost, and one that newer facts contradict. One rule decides which: when two facts
  disagree, the older one lapses, and a read is as old as its beginning, so a slow one never undoes
  a change that came meanwhile. `Show`'s conditions come from the cache, so a degraded presentation
  or microphone state keeps a window back. Two property tests compare it with random desktops: what
  the cache vouches for is what the desktop shows, however reads and changes overlap, and one read
  of each field makes good whatever the hooks missed. Acceptance 2's timings need the backend.
- `eileen_desktop::unsaved` says what a window's app reports about unsaved work, and from that why
  closing it needs the user's yes: it holds work that is not saved, or nothing says whether it does.
  Windows 11's Notepad says it in the name of each tab, the classic one in its title, and File
  Explorer's folder windows, Settings, Calculator and the Store hold no documents. Every other
  window is silent and is asked about first. A window that Eileen set text in is asked about too,
  until its app is seen to take note of the text, which is the part of acceptance 1 that the app's
  own prompt can miss. Leaving that mark and reading the tabs need the backend.
- `eileen_desktop::placement` numbers the monitors left to right, and from the top where one stands
  above another, whatever order the system lists them in. A monitor that is nudged or goes to sleep
  leaves the numbers as they are. It finds the monitor a window is on (the one its frame overlaps
  most, else the nearest) and gives the rectangle `desktop_window` `Snap` puts a window in: a side
  or a quarter of a monitor's work area, at half its width or height unless the call names another
  share, with opposite zones tiling exactly; or the centre, as large to the eye as the window was
  on its own monitor. A window that refuses the size is put where it stays on its screen. One that
  is moved goes where it is asked to, or to the nearest place where the user can take hold of it.
  Moving the window, with its invisible borders, needs the backend.
- `eileen_desktop::tree` answers `desktop_tree` with an outline of the window, a line for each
  element, that never passes the tool's budget of 6,000 tokens. What does not fit is counted at the
  element it is under, and a call with the `snapshot_id` gets it: by `subtree`, by `query` or by
  `page`. `eileen_desktop::snapshots` keeps the reads those calls answer from, four for each caller
  and known to no other, until its job ends. A property test writes random windows with hostile
  names and checks that every answer fits, that no name passes for a line, and that the pages list
  each element that can be acted on. Reading a live window within acceptance 2's numbers needs the
  backend.
- `eileen_desktop::wait` judges what `desktop_wait_for` waits for: a window that is open, closed or
  in front, and an element that is there or gone, up to four of them at once, of which the first
  that holds ends the wait. It says what it needs next. That is the list of the windows, soon after
  the start and then four times a second, or a read of the window whose elements are waited for: at
  once, then further and further apart, and sooner after a new title. When the time is up it looks
  once more. A property test runs it on windows that answer fast and slowly: it leaves a window
  three quarters of the time to itself and finds what is there when the time is up.
- `eileen_desktop::intent` says where input is about to land and names it (`Click "Send"`, `Type 42
  characters into "Subject"`) for the HUD to show, and runs the wait in which the user can stop it.
  A window the user cannot see shows nothing and does not wait, and what is typed never shows.
  Speech that begins during the wait holds the action until the core has said whether it was meant
  for Eileen. After a cancel it gives the elements that "no, the other one" can mean. Sending the
  event, the core's messages and the action itself need the backend.
- `eileen_desktop::guard` says right before each input event whether it may still be sent: the
  window is the one the call names and stands where it stood, takes input at all, has nothing of
  another window over the point, is in front when the event goes by the input queue, and what the
  event would reach needs no more than was allowed. A window in which the system asks for the user's
  finger or password takes none. A property test compares it with those rules. Reading the desktop
  needs the backend.
- `eileen_desktop::lease` lends a job the screen for a phase of work: it asks the user, or says so
  and counts down when they are away, waits until their hands are off after a yes, pauses at their
  first own input until they say "continue", ends when the time is up, after ten minutes at most,
  and gives the window and the cursor back. A property test checks that no event goes within 3 s of
  the user's own input, without their leave, or for longer than the job said. Reading the hands, the
  questions to the user and the input itself need the backend and the core.
- `eileen_desktop::selection` gives `desktop_selection` its answer: the marked text, or the text on
  the clipboard when nothing is marked and the call allows it. It says when the selection may hold
  more than the answer, keeps the line breaks of Word and Outlook, gives nothing of a password
  field, a window that is left alone or copied data that asks for it, and covers secrets before the
  cut, in the marked text too. A property test checks that the clipboard is opened only when it is
  allowed and needed. Reading both needs the backend.
- `eileen_desktop::hangs` says when an app that did not answer UI Automation is asked again, and
  when the process needs a restart. An app that hangs is left alone for 5 s, then twice as long
  after each further hang, up to five minutes, unless a call that was given up on comes back with an
  answer. A restart takes three apps whose calls never came back, or 32 such calls, and does not
  come within three minutes of the start. Abandoning the worker, saying that its call came back, and
  the heartbeat need the backend and the server.
- `eileen_desktop::app_name` finds the app that a said name means. How a name is written counts for
  nothing, an app is called by the words at its end (`chrome`, `photoshop`), and one that a name
  only resembles, or two that it fits equally well, are suggestions. `desktop_launch_app` goes by
  it.
- The input schemas carry the desktop caps as bounds, from consts in
  `eileen_contracts::tools::desktop`: `text` of `desktop_type_text` and `desktop_insert_text` at
  most 2,000 characters (`TEXT_MAX_CHARS`), `desktop_launch_app`'s `wait_main_window_ms` at most
  60,000 ms (`LAUNCH_WAIT_MAX_MS`), and `desktop_wait_for` 1 to 4 conditions
  (`WAIT_FOR_MAX_CONDITIONS`) and at most 30,000 ms (`WAIT_FOR_MAX_MS`), so a caller learns a cap
  before it calls. `eileen_desktop::wait` keeps caps of its own with the same values, which can
  take them from those consts in a WP5 pull request. The act toolset serves the same launch
  schema; BUILD.md section 2.3's 10 s wait for the brain is a clamp its path is to apply. Nothing in
  the workspace validates a call against its schema, so the handlers must refuse what is past a
  cap; the text and launch refusals arrive with the tool specs. Test
  `it::schemas::desktop_input_caps_reach_the_input_schemas`.
- `eileen_desktop::recheck` says after the last wait whether the element that a call names by its
  index is still the one its caller saw. `Chosen` holds all that the caller can have chosen it by;
  `witnesses` and `is_unchanged` tell from at most 64 elements that nothing of that has changed,
  `find` decides from a second read of the window, and `look_again` gives the caller of a refused
  action what is there now. `deciding-words.toml` adds the words of controls that answer what a
  window shows (`Approve`, `Yes`, `Remove`) to the send-like ones, in the same 13 languages: for
  these all of the window counts, and they raise no tier. In the contract a call names an element
  by the read and its index (`ElementRef`), or, in a replay only, by its selector (`named`).
  `Automation::refresh` reads a few elements again, and `desktop_click_element` goes by all this.
- `eileen_desktop::server` answers calls over the platform's traits, and `eileen_desktop::specs`
  lists the tools it has. Five only look: `desktop_state`, `desktop_windows`, `desktop_tree`,
  `desktop_selection` and `desktop_wait_for`. Five act: `desktop_window`, `desktop_volume`,
  `desktop_click_element`, `desktop_set_value` and `desktop_launch_app`. An answer is text for the
  model, within the tool's budget, and the tool's result struct. Each call reads the desktop anew,
  and what it tells was so at one moment. A private window shows its app and its place alone, and
  what could not be read is named. A property test compares it with a user who turns to other
  windows, pages and fields while it reads. A state has a number, and a caller who gives it back
  learns whether anything has changed. What was read of a window is kept for its caller, and an app
  that hangs is left alone for a while. A wait goes on listing the windows meanwhile. A window that
  is moved, snapped, brought forward or closed is read back, and the answer says what came of it. A
  control is pressed, and a text put into a field, only while that still reads as its caller saw it.
  Closing a window whose work could be lost, and pressing what sends or deletes, bring back what to
  ask the user, and are done with their yes. An app opens by its name, once, and the answer comes
  with its main window. Next comes the sidecar's wire. Until then the binary answers one call at a
  time: `eileen-desktop call`, on a Mac so far.

## Surprises

- `WindowInfo` does not say which window owns another. A dialog whose title ends in the app's
  name (`Delete track - Studio`) is known for one by Win32's dialog class, by standing inside
  another window in the tree, or by only asking something. One of another toolkit with fields or
  lists of its own, read by itself, is taken for the app's window with another document open, and
  only the step's postcondition tells them apart. An owner on `WindowInfo` would close this; it is
  an amendment to the contracts, to propose with the backend.
- `TreeLimits::default` (12 levels, 500 elements) cuts most pages and many windows short, and
  `refind` neither records from nor finds in a tree cut short, because an unread element may look
  the same. The backend's actions by selector need a read of the whole window, with a deadline.

## Decisions

- A blocked combo refuses every chord with its key and at least its modifiers, and a left or
  right modifier key counts as the modifier. Some of Windows' shortcuts ignore an extra
  modifier, and refusing `ctrl+alt+shift+m` beside a `ctrl+alt+m` mute costs a worker nothing.
  The "Ctrl+Alt+Del variants" are taken to be that chord on either Delete key (the numeric
  keypad's sends `decimal` with Num Lock on) and `Ctrl+Alt+End`, which a remote desktop window
  forwards as Ctrl+Alt+Del. A modifier a chord holds counts as a key it presses, so a dictation
  key on Ctrl or Shift also refuses `ctrl+c` or `shift+a`.
- While a hotkey in the settings cannot be read by the chord grammar, every chord is tier 2:
  no settings check reads hotkeys with this grammar yet, and a shell that does not read them
  with it may register one under a spelling a worker's chord reaches. The grammar also reads the
  `KeyboardEvent.code` names hotkey libraries write (`KeyM`, `ArrowUp`), so this stays rare.
- `Show` counts a call as another app using the microphone, the only call signal the desktop
  server has, and quiet hours do not keep a window back: they limit what Eileen says, which the
  core's speech rules decide.
- Finding a recorded element again (`wp5/refind`), after reading how eight projects do it and
  what the common toolkits make up:
  - **Read.** Browser Use
    ([replay in 0.13](https://github.com/browser-use/browser-use/blob/2cc71890e65056b67fdb29d98bb407749c15bb08/browser_use/agent/service.py#L3553-L3715),
    MIT; its 1.0 dropped replay), Terminator
    ([fallbacks](https://github.com/mediar-ai/terminator/blob/73a381c0c1c33eda55f2c0ecb1d918bf5ec7561a/crates/terminator-mcp-agent/src/utils.rs#L2306),
    MIT), Playwright
    ([selector generator](https://github.com/microsoft/playwright/blob/2f0ecd695e14ee0ea228030fe382326150d27805/packages/injected/src/selectorGenerator.ts#L146-L164),
    Apache-2.0), finder
    ([one match only](https://github.com/antonmedv/finder/blob/a8d83110d3d035e029c571b94965b629a10a469f/finder.ts#L102),
    MIT), Healenium
    ([score cap](https://github.com/healenium/healenium-web/blob/b3f7a9be4ca72e9716e75810ba28f9962f5e16b5/README.md#L40),
    Apache-2.0), pywinauto
    ([best match](https://github.com/pywinauto/pywinauto/blob/46b1b0ae8b6cc1a5cb066ada7f88e44677231a47/pywinauto/findbestmatch.py#L42),
    BSD-3-Clause), NVDA
    ([window classes](https://github.com/nvaccess/nvda/blob/546abb2e154f94c2fdba4d543a3896417cfe0646/source/NVDAObjects/window/__init__.py#L25),
    GPL-2.0) and NOCA
    ([its UI Automation provider](https://github.com/NVIDIA/NOCA/blob/0807956d52a0da2664259973ceb5d1e9122dd00f/controllers/computer_controller/platforms/windows/semantic.py),
    Apache-2.0), which ties an action to one reading of the screen and never finds an element
    again. Ideas only; no code was copied. What toolkits make up is read from their own code:
    Windows Forms
    ([classes](https://github.com/dotnet/winforms/blob/1cd9c111ae51ed2bb51b6b594dc89d928d808495/src/System.Windows.Forms/System/Windows/Forms/NativeWindow.WindowClass.cs#L116),
    [rows of a grid](https://github.com/dotnet/winforms/blob/1cd9c111ae51ed2bb51b6b594dc89d928d808495/src/System.Windows.Forms/System/Windows/Forms/Controls/DataGridView/DataGridViewRow.DataGridViewRowAccessibleObject.cs#L86-L103)),
    WPF
    ([classes](https://github.com/dotnet/wpf/blob/6bdc37ecaa75215588bf41ee80704df115756be8/src/Microsoft.DotNet.Wpf/src/Shared/MS/Win32/HwndWrapper.cs#L91),
    [items](https://github.com/dotnet/wpf/blob/6bdc37ecaa75215588bf41ee80704df115756be8/src/Microsoft.DotNet.Wpf/src/PresentationFramework/System/Windows/Automation/Peers/ItemAutomationPeer.cs#L522-L531)),
    [Chromium](https://github.com/chromium/chromium/blob/82d80ef58c5649e3c0adce480df0e1e476d55c7e/ui/accessibility/platform/ax_platform_node_win.cc#L1560-L1566),
    [Qt](https://github.com/qt/qtbase/blob/050113f5bd43d54304557bac3a007c944ac8468e/src/plugins/platforms/windows/qwindowswindowclassregistry.cpp#L39-L73),
    [Avalonia](https://github.com/AvaloniaUI/Avalonia/blob/497d32974d2ec0e6589a48b29a18d324f5458c11/src/Windows/Avalonia.Win32/WindowImpl.cs#L1042),
    [JUCE](https://github.com/juce-framework/JUCE/blob/2c30378c68f3a28774cb91b27bd2321992767d96/modules/juce_gui_basics/native/juce_Windowing_windows.cpp#L2137),
    [JavaFX](https://github.com/openjdk/jfx/blob/702ab6ecd530b1b303f9661cef6ce5a2ec72ac40/modules/javafx.graphics/src/main/native-glass/win/BaseWnd.cpp#L88),
    [React](https://github.com/facebook/react/blob/599f5cd016e136d27f191af4312be13d20284397/packages/react-reconciler/src/ReactFiberHooks.js#L3657)
    and
    [Closure](https://github.com/google/closure-library/blob/b312823ec5f84239ff1db7526f4a75cba0420a33/closure/goog/ui/idgenerator.js#L60);
    MFC's names are in its
    [technical note 70](https://learn.microsoft.com/cpp/mfc/tn070-mfc-window-class-names).
  - **Taken.** From Playwright and finder: a selector is tried on the page it is taken from, and an
    id that reads as made up is no identity. From NVDA: the part of a window class a toolkit makes
    up is cut off before two are compared. From Browser Use: an exact match is tried before a
    looser one. From Terminator: only containers with a name are recorded.
  - **Better here.** Browser Use and Terminator act on the first hit of whichever way of looking
    comes first (Browser Use tries the XPath before the name), and Healenium and pywinauto on the
    best of anything over 0.6, so a look-alike is clicked with no warning. Playwright numbers
    look-alikes when it records (`nth=2`), and the second row is another one tomorrow. Here an
    element with a look-alike is not recorded, one candidate must have every piece of evidence,
    several are a typed answer the caller must handle, and a tree cut short proves nothing.
  - **Certain when it is recorded, or not recorded.** One match later proves little: with the
    `Delete` of two rows alike, the one left tomorrow may be the other. So the check is made on the
    tree the step is recorded from, and with the looser fit, because `Print…` would be taken for
    a `Print` that is gone. A step that is refused goes to a worker each time, which costs a
    model turn; a wrong press can cost a file.
  - **The index decides nothing.** Section 2.10 keeps it "only as a hint", and the only thing it
    could decide is which of several look-alikes is meant, which is what a changed list gets wrong.
  - **A row and a question are known by what they say.** A page's list items have no name, WPF
    calls a row its app did not name by its type (`Studio.Clip`) and a cell by the number of its
    column, and Windows Forms calls its rows by their numbers (`Row 2`), so the name either is
    missing or is every row's. Their text is what tells them apart; a Windows Forms grid shows
    none, so nothing in it is recorded. The same holds for `Yes` in a message box titled with the
    app's name or `Confirm`: the question says which one it is, and one that cannot be read whole
    is not recorded. The rows of a list that a question shows are not part of it.
  - **The threshold is the whole name.** Section 2.10 asks for "name similarity above a
    threshold", and no percentage keeps look-alikes apart. By the share of character pairs two
    names have in common, `Export` and `Export…` score 90, but `Subscribe` and `Subscribed` 94,
    "Enable all notifications" and "Disable all notifications" 88, `Mute` and `Muted` 85,
    `Volume +` and `Volume -` 83, and `Track 1` and `Track 2` 80. So two labels are the same when
    only their case, spaces, punctuation or accelerator differ, or a shortcut in brackets that one
    of them lacks, and a new wording goes to the worker. What people write must be equal, because
    an update does not respell it: a row, a tab, a link, a text, a title and a question
    (`foo_bar.py` is not `foo-bar.py`). A recorded automation id must still be there, because the
    one `Delete` left may be the other, without its id.
  - **What a run changes is no repair.** A selector with the window's whole title, a WPF window's
    class or a page's counted ids matches nothing on the next document, start or load. Every use
    would then count as a repair and start the skill one level down.
  - **What stays open.** Four look-alikes are taken for the recorded element, and only the step
    before it and its postcondition can catch them: one that came later and stands alone in its
    place, such as the `Reset` of another settings page when no page has a name; one that was not
    in the tree when the step was recorded, such as a row that a long list had not loaded; one
    whose text has since become the same; and the only row of a list whose app gives all rows one
    name. The other way round, some elements are refused or not found although they are the same,
    which costs a model turn: in a window whose title does not name its app (`Downloads` in
    Windows 10's Explorer, a site installed as an app); in a small window with a few buttons, whose
    text and version count as a question's do; in a dialog titled with a file; in a row or a
    question whose text changes (`2 min ago`); and a button in a list item that has no name or
    text, as some toolbars on pages are built.
  - A healed element is a new target for approvals and gets its tier from the element found. A
    page's host is not part of a selector, so whoever runs a step in a browser checks it first.
    When the backend lands, `Automation::find` should hand its candidates to these rules rather
    than score them its own way.
- The page's address (`wp5/address`), after reading how three projects read a browser's bar and
  what Chromium and Firefox put in it:
  - **Read.** screenpipe
    ([the bar](https://github.com/screenpipe/screenpipe/blob/35d8627cb8df0b5b66da27eebf8346a44c9de870/crates/screenpipe-screen/src/browser_utils/windows.rs),
    [the page's value](https://github.com/screenpipe/screenpipe/blob/35d8627cb8df0b5b66da27eebf8346a44c9de870/crates/screenpipe-a11y/src/tree/windows.rs#L1138-L1181);
    a commercial licence, so read only), x-win
    ([the bar by its id](https://github.com/miniben-90/x-win/blob/46ffbce1cad065e9bf3f5fe10327eb0c890cb64c/x-win-rs/src/win32/mod.rs#L559),
    MIT) and NOCA (Apache-2.0), which has no page address. Chromium's own code shows
    [what the bar hides](https://github.com/chromium/chromium/blob/82d80ef58c5649e3c0adce480df0e1e476d55c7e/components/omnibox/browser/location_bar_model_impl.cc#L68-L161)
    and [what a page's value is](https://github.com/chromium/chromium/blob/82d80ef58c5649e3c0adce480df0e1e476d55c7e/ui/accessibility/platform/ax_platform_node_win.cc#L8393-L8401),
    and so does Firefox's
    ([bar](https://github.com/mozilla-firefox/firefox/blob/d3afe0fae96bc8cba019db843c74cc3178fdeb05/browser/modules/BrowserUIUtils.sys.mjs#L144),
    [value](https://github.com/mozilla-firefox/firefox/blob/d3afe0fae96bc8cba019db843c74cc3178fdeb05/accessible/windows/uia/uiaRawElmProvider.cpp#L1159)).
    Ideas only; no code was copied.
  - **Taken.** From x-win: find the bar by its id first (`view_1022` in Edge, `urlbar-input` in
    Firefox). From screenpipe: the page's own `Document` carries the address as its value.
  - **Better here.** screenpipe takes the window's first edit field and any word in it for a site,
    so a search box on the page or half-typed text names one. x-win falls back to pressing keys in
    the user's browser. Here a text counts only when a browser would write a page's address that
    way.
  - **The bar gives the host and no more.** The plan has the ledger's address come from the bar
    too. The bar cannot give it: Chromium hides both `http` and `https`, Firefox only `https`, both
    show some escapes as their characters, and Chromium drops a `www.`. The URL rule would then
    vouch for an address nobody opened. The page's value has the address as it was loaded. In
    Chromium its `Document` has the automation id `RootWebArea`, which no page can give an element
    of its own.
  - **The title counts beside a host.** The bar can hold an edit the user left in it, or on
    Firefox the words of a search. A host alone would take a Gmail tab out of the mail rules. A
    title that names a site the page is not on only asks for more approvals. Section 2.6 has the
    title "failing" the host; a host on no listed site is read as one that failed.
  - **What stays open.** A host in another script (`bücher.example`) and a bare name on the local
    network (`intranet/wiki`) give nothing from the bar. The URL rule then asks more often while
    such a page is in sight.
  - For the backend: take the window's own address field, never one inside the page's `Document`.
    In Chromium the button before it has an empty name
    [while the bar holds an edit](https://github.com/chromium/chromium/blob/82d80ef58c5649e3c0adce480df0e1e476d55c7e/chrome/browser/ui/views/location_bar/location_icon_view.cc#L269-L290),
    so an edit left in the bar can be told from the page's address, and the last host kept.
  - For `url_vouched`: compare hosts without a leading `www.` and a trailing point, because the bar
    hides the first and a link can add the second.
- The `DesktopState` cache (`wp5/state`), after reading how three projects keep a copy of something
  that reports its changes:
  - **Read.** Kubernetes' client-go
    ([reflector](https://github.com/kubernetes/client-go/blob/cd977426cd2cf215e1437a2976dbba3e62e8ed29/tools/cache/reflector.go#L676-L781),
    [replacing a list](https://github.com/kubernetes/client-go/blob/cd977426cd2cf215e1437a2976dbba3e62e8ed29/tools/cache/the_real_fifo.go#L587-L661),
    Apache-2.0) and two tiling window managers for Windows that follow the same window events as
    Eileen: GlazeWM
    ([windows that closed without an event](https://github.com/glzr-io/glazewm/blob/5709ad0a3c7c386bbc3e38166a865ffc12937515/packages/wm/src/wm_state.rs#L659-L681),
    GPL-3.0) and komorebi
    ([the same, looked for every 20 ms](https://github.com/LGUG2Z/komorebi/blob/72aa4c97ade72b802a008bdba4bf59cca04df665/komorebi/src/reaper.rs#L172-L211),
    its own licence, so read only). Ideas only; no code was copied.
  - **Taken.** From client-go: a list is as old as the moment its read began, what was reported
    later wins, and a gap in the reports is closed by a new full read. From the window managers:
    a crashed app closes its windows without an event, so the events alone never keep a list true.
  - **Better here.** The window managers act on whatever their state says. Here every field says
    whether it is vouched for, and what depends on it (`Show`, an approval) does not act on a
    guess. Kubernetes numbers its versions; Windows does not, so the cache gives every read and
    change a place in one order, and one rule settles every disagreement: the older fact lapses.
  - **When a full read is refused.** A window that opened, closed or moved while the windows were
    read leaves nobody knowing the order of all of them, so the caller reads again. A window that
    was only renamed keeps its newer title, so a page that renames its window all the time cannot
    hold a full read up.
  - **The focus lapses with the foreground.** A browser that comes forward sends no focus event, so
    a focus known from the last window would be served as current. That holds too when nothing had
    the focus there.
  - For the backend: report a foreground window that the list leaves out (the taskbar, the desktop)
    as none, and a menu's or drop-down's elements by the window that opened it. Begin the read of
    the foreground before the read of the focus. Before serving, check each listed handle with
    `IsWindow`, which asks the app nothing, and report the ones that are gone as closed. Read the
    focus on demand while a `Chrome_WidgetWin_1` window is in front, because no event says that it
    moved inside the window.
- What closing a window could lose (`wp5/unsaved`), after reading how others close windows and mark
  them:
  - **Read.** terminator
    ([closing a window](https://github.com/mediar-ai/terminator/blob/73a381c0c1c33eda55f2c0ecb1d918bf5ec7561a/crates/terminator/src/platforms/windows/element.rs#L1959),
    MIT) closes it, then tries Alt+F4, then ends the process, and never asks what the window holds.
    PowerToys' FancyZones
    ([a mark on another app's window](https://github.com/microsoft/PowerToys/blob/0aadbb8c8229ad86d92aa143fc94b909ee47d173/src/modules/fancyzones/FancyZonesLib/FancyZonesWindowProperties.cpp#L20-L59),
    MIT) keeps what it knows of a window in a property of that window. UI Automation's proxy for an
    edit field
    ([setting its text](https://github.com/dotnet/wpf/blob/6bdc37ecaa75215588bf41ee80704df115756be8/src/Microsoft.DotNet.Wpf/src/UIAutomation/UIAutomationClientSideProviders/MS/Internal/AutomationProxies/WindowsEditBox.cs#L297),
    MIT) sends `WM_SETTEXT`, which clears the field's modified flag
    ([as Wine has it](https://github.com/wine-mirror/wine/blob/4b6832c74120862389b8a273a68a00efd1fbc288/dlls/user32/edit.c#L3971),
    LGPL-2.1). Ideas only; no code was copied.
  - **Taken.** FancyZones' mark on the window itself. It lasts as long as the window and outlives a
    restart of the server, so there is no list of edited windows to keep, to cap or to lose. A
    Notepad tab can be dragged out into a window of its own, so the mark passes on to every window
    that opens in the process of a marked one.
  - **Better here.** Windows 11's Notepad names each tab `Untitled. Unmodified.`
    ([a dump of its elements](https://github.com/pywinauto/pywinauto/issues/1405)), so "close
    Notepad" needs no question when every tab is saved. The mark comes off when the app is seen to
    take note of the text, so "write this, save it, close it" needs none either.
  - **Windows without documents.** Section 3.3.9 has `Close` at tier 1 when the app reports nothing
    unsaved. A folder window, Settings, Calculator and the Store have nothing to report on, and are
    read as reporting nothing unsaved.
  - **What stays open.** `. Modified.` is taken from `. Unmodified.`, and only English is known:
    check both on the owner's PC, and add the words of other languages as they are seen. Check
    there too whether tabs that are scrolled out of sight are in the elements that are read. If not,
    only Notepad's own prompt stands before a close that loses one of them. Office can say through
    its object model whether a document is saved, which is `eileen-apps`' to ask.
  - For the backend: mark the window before `SetValue`, never after, and do not set the text when
    the mark cannot be made. After setting the text of a window of class `Edit`, send it
    `EM_SETMODIFY`, so that the app's own prompt comes too.
- Monitor numbers and snapped windows (`wp5/placement`), after reading how three window tools do it:
  - **Read.** PowerToys' FancyZones
    ([the order of monitors](https://github.com/microsoft/PowerToys/blob/0aadbb8c8229ad86d92aa143fc94b909ee47d173/src/modules/fancyzones/FancyZonesLib/util.cpp#L44-L134),
    [placing a window](https://github.com/microsoft/PowerToys/blob/0aadbb8c8229ad86d92aa143fc94b909ee47d173/src/modules/fancyzones/FancyZonesLib/WindowUtils.cpp#L213-L275),
    MIT), Rectangle
    ([a window that refuses its size](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/WindowMover/WindowMover.swift),
    MIT) and Talon's community commands
    ([snapping by voice](https://github.com/talonhub/community/blob/9ee6baaa4c9f7ecb5d2764be08e3d0177de159cd/core/windows_and_tabs/window_snap.py),
    MIT). Ideas only; no code was copied.
  - **Taken.** From FancyZones, that how two monitors overlap decides their order and not their
    edges alone, so a laptop below a monitor comes second wherever it is centred.
    From Rectangle, that a window with a fixed size or a large smallest size keeps to the edge its
    zone is on. Without that, a wide app snapped to the right half hangs off the screen.
  - **Better here.** A monitor counts as above or below another when a tenth of the narrower one is.
    In FancyZones one pixel is enough, so a nudge can swap two numbers where monitors meet at a
    corner. Numbers stay while a monitor sleeps, where Talon and FancyZones count only the screens
    that are on. A window keeps its size to the eye on a monitor of another DPI, where
    Talon keeps its pixels or its share of the screen.
  - **"Matched by device path across reboots"** (section 2.6) needs nothing on disk: the same
    monitors in the same places get the same numbers again. Numbers remembered on disk would leave
    a gap for good once a monitor is sold.
  - For the backend: give each monitor's interface path (`\\?\DISPLAY#...`) as its device path,
    because Windows can give a short name such as `\\.\DISPLAY1` to another monitor. The example on
    `Monitor.device_path` in the contracts shows the short name, to correct with the amendment.
    Restore a maximized window before placing it. Place it twice when it crosses to
    a monitor of another DPI, as FancyZones does, because the app sizes itself again on the way.
    Read the frame back, and move the window to what `align` gives when it differs.
- The outline of a window (`wp5/tree`), after reading how six projects show a window or a code base
  to a model:
  - **Read.** NVIDIA's NOCA
    ([its folded outline](https://github.com/NVIDIA/NOCA/blob/0807956d52a0da2664259973ceb5d1e9122dd00f/controllers/computer_controller/core/semantic.py#L901-L978),
    Apache-2.0), Chrome DevTools MCP
    ([its page snapshot](https://github.com/ChromeDevTools/chrome-devtools-mcp/blob/264c4c889c22aea63ea6f0b068f6f547ca756e43/src/formatters/SnapshotFormatter.ts),
    Apache-2.0), Playwright MCP
    ([a line for each element](https://github.com/microsoft/playwright/blob/2f0ecd695e14ee0ea228030fe382326150d27805/packages/isomorphic/ariaSnapshotRenderer.ts#L27-L83),
    Apache-2.0), Windows-MCP
    ([its element budget](https://github.com/CursorTouch/Windows-MCP/blob/0490ca950105391a52e158a189b4563be161d3d2/src/windows_mcp/tree/budget.py),
    MIT), Peekaboo
    ([its kept snapshots](https://github.com/steipete/Peekaboo/blob/c28217dbb4e7b259deee1d75f9e9dbf36a564a84/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/Support/InMemorySnapshotManager.swift),
    MIT) and aider
    ([its map of a repository](https://github.com/Aider-AI/aider/blob/5dc9490bb35f9729ef2c95d00a19ccd30c26339c/aider/repomap.py#L629-L706),
    Apache-2.0). Ideas only; no code was copied.
  - **Taken.** From Playwright and Chrome DevTools MCP, one short line for each element with the
    number an action names it by; from the second also that a text which only repeats the name it
    stands in is left out. From NOCA, that the read is kept and the rest of it is given on request.
    From aider, that the text is counted as it will be sent, with a search for the longest part that
    fits.
  - **Better here.** NOCA lists up to 200 elements by a score, and of equals the first in reading
    order, so one long list of files can take them all. Windows-MCP stops at the 500th element it
    walks to. Here every ten elements side by side count as one level, so a list of 1,000 mails
    leaves room for the message beside it. What is left out is counted where it is, not only in one
    sum. The budget holds for the text, so long names cannot break it. An element and what it holds
    stand together whatever order the platform read them in, a large empty element without a name,
    where an app draws on its own, has a line with its place, and a query finds a name as it is
    written or as `refind` compares names.
  - **Text for the model, JSON for recipes.** A File Explorer window of 485 elements was measured
    with the plan's count: the 250 elements listed by default take 3,776 tokens as an outline and
    31,202 as the JSON of `TreeOutput`, and 6,000 tokens hold 412 elements as an outline and 51 as
    JSON. So `ToolResult.content` is the outline and `ToolResult.output` the JSON. The contracts say
    that a model sees `output` as JSON, to correct with the amendment.
  - **A read goes deeper than the answer.** `max_depth` counts the levels listed, without the
    nameless containers in between. What a read costs is the number of its elements, and a web page
    starts about ten levels down, so each read goes 64 levels deep and takes at least 500 elements.
  - **What stays open.** `ElementInfo` has no value and no state (checked, open, greyed out, in
    focus), so neither has the outline. When a read stops at 2,000 elements, the rest is out of
    reach until the platform can read a part of a window. Tune the budget from traces.
  - For the backend: list the `Value` and `RangeValue` patterns only when the value can be set,
    because a link and a cell of a list have a `Value` that cannot. Read a window without holding
    the lock on `Snapshots`, draw its first id at random, and call `forget_job` when a job ends.
    A kept read has the `ObservedSource` of the call that made it, and a follow-up call carries it
    too (section 3.3.9, "Result budgets").
- Waiting for something on the screen (`wp5/wait`), after reading how seven projects wait:
  - **Read.** Playwright MCP
    ([a text that comes or goes](https://github.com/microsoft/playwright/blob/2f0ecd695e14ee0ea228030fe382326150d27805/packages/playwright-core/src/tools/backend/wait.ts),
    Apache-2.0), Chrome DevTools MCP
    ([one of several texts](https://github.com/ChromeDevTools/chrome-devtools-mcp/blob/264c4c889c22aea63ea6f0b068f6f547ca756e43/src/tools/snapshot.ts#L51-L100),
    Apache-2.0), Windows-MCP
    ([its loop](https://github.com/CursorTouch/Windows-MCP/blob/0490ca950105391a52e158a189b4563be161d3d2/src/windows_mcp/tools/input.py#L548-L630),
    MIT), terminator
    ([its loop](https://github.com/mediar-ai/terminator/blob/73a381c0c1c33eda55f2c0ecb1d918bf5ec7561a/crates/terminator-mcp-agent/src/server.rs#L5786-L6070),
    MIT), Peekaboo
    ([its loop](https://github.com/steipete/Peekaboo/blob/c28217dbb4e7b259deee1d75f9e9dbf36a564a84/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/UIAutomationService%2BElementLookup.swift#L201-L236),
    MIT), FlaUI
    ([`Retry`](https://github.com/FlaUI/FlaUI/blob/fd7cc64ab01908a0ae4cc7d05e704caa34f98d16/src/FlaUI.Core/Tools/Retry.cs),
    MIT) and pywinauto
    ([`wait_not`](https://github.com/pywinauto/pywinauto/blob/46b1b0ae8b6cc1a5cb066ada7f88e44677231a47/pywinauto/base_application.py#L403),
    BSD-3-Clause). Ideas only; no code was copied.
  - **Taken.** From Playwright and Chrome DevTools MCP, that a call may name more than one thing and
    the first ends it, and that something can also be waited for to go. From Playwright, gaps that
    grow. From Windows-MCP, a last look when the time is up.
  - **Better here.** The five that read other apps' windows look again every 90 to 250 ms for as
    long as they wait. An app answers on the thread that draws its window, so that slows down the
    work that is waited for. In 30 seconds without a change this reads the window 34 times, where a
    gap of 100 ms makes up to 300, and a new title of the window still brings a read soon. A
    condition about a window needs none. No call of the others can name both a window and an
    element, so a wait for a finished export sits out its whole time while the window of an error is
    on the screen. Playwright's `hidden` also holds before the thing has appeared. Here an element
    that was there has to stay away for 100 ms, because a window can be empty for a moment while it
    is drawn anew, and one that never was gets 500 ms to appear. The answer says which it was. A
    window on another virtual desktop is cloaked like one that was started ahead of time, so it is
    found when the time is up, and the answer shows that it is cloaked.
  - **The contract.** `DesktopWaitFor` has `conditions` in the place of `condition`, an element is
    named by `query`, as in `desktop_tree`, or by the `selector` of a recorded step, and
    `ElementGone` is new. The answer says which condition held and gives the `snapshot_id` of the
    last read, so the next call can act on the element or look at the rest without another read.
    `truncated` says that the read did not take the whole window, so that nobody takes an element it
    lacks for one that is not there.
    `title_contains` and `query` are only compared with what the app shows, so their schemas mark
    them match-only (section 2.10 item 9), and a recorded step keeps them.
  - **What stays open.** `ElementInfo` does not say whether an element is greyed out, so a wait
    cannot be for a button to become usable. A structure-changed event for the window that is
    waited on would replace most of the reads.
  - For the backend: a read cut short does not show that something is gone, so mark it `truncated`.
    The server does that itself for a browser's window that shows only its frame.
- What the user sees before input (`wp5/intent`), after reading how six projects show what they do:
  - **Read.** cua
    ([when an action waits for its cursor](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cursor-overlay/src/render_state.rs#L443-L449),
    MIT), terminator
    ([a frame before an action](https://github.com/mediar-ai/terminator/blob/73a381c0c1c33eda55f2c0ecb1d918bf5ec7561a/crates/terminator/src/element.rs#L1351-L1400),
    MIT), Microsoft's UFO
    ([an outline for a second](https://github.com/microsoft/UFO/blob/eae3c0a8d168c47cb10df0652e293e092eda1078/config/ufo/system.yaml#L18-L22),
    off by default, MIT), Peekaboo
    ([an effect after a click](https://github.com/steipete/Peekaboo/blob/c28217dbb4e7b259deee1d75f9e9dbf36a564a84/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/UIAutomationService%2BOperations.swift#L343-L360),
    MIT), Windows-MCP
    ([a ripple at a click](https://github.com/CursorTouch/Windows-MCP/blob/0490ca950105391a52e158a189b4563be161d3d2/src/windows_mcp/desktop/control_overlay.py#L686-L693),
    MIT) and browser-use
    ([a box after an action](https://github.com/browser-use/browser-use/blob/68dd14f0b5203a086dac0f50acee6b3322e4bd7f/browser_use/repl/highlight.py#L1-L10),
    MIT). Ideas only; no code was copied.
  - **Taken.** From terminator, a frame with words on it before the action. From cua, that an
    action waits for what shows only while the user can see it.
  - **Better here.** Three of them show an action once it has happened. terminator draws its frame,
    with the element's type on it, and acts at once. cua waits until its cursor has arrived, but the
    cursor does not say what comes. Here the label names the action and its target before it
    happens, the action waits, and the user can stop it.
  - **A word begun in time counts.** Section 2.6 lets a stop word cancel during the wait of 400 ms.
    But a word is recognized only after it was said, and the core takes up to 600 ms to decide
    whether speech was meant for Eileen (section 2.8), so most stop words would come too late. So
    speech that begins during the wait holds the action, for a second after the wait at most. When
    the core has not judged every turn by then, the action does not happen. The amendment adds this.
  - **Which windows the user can see.** One wholly behind the window in front counts as unseen, so
    a job in the background neither waits nor draws over the user's work. Only the window in front
    counts as hiding another: a see-through overlay over the whole screen would otherwise end every
    wait. A target partly behind it is named with its app.
  - **"No, the other one"** is first an element of the same type and name, such as the "Delete" of
    the next row, then one beside it. The saved order was that of the tree.
  - **What stays open.** Every action waits, also the second one on the same field. A click on a
    point says only which app it lands in, until the backend gives the element at the point.
  - For the backend: a message with which the core holds an action and lets it go, by turn. Hold
    from the start when someone is speaking already. When the window has to come to the front
    first, ask for the intent after that. Send the event again while the action is held, so that
    the outline stays. Keep the outline off the screenshots a model reads, as Windows-MCP
    (`WDA_EXCLUDEFROMCAPTURE`) and browser-use do.
- The checks right before input (`wp5/guard`), after reading how three projects check a click:
  - **Read.** NVIDIA's NOCA
    ([its checks before a click](https://github.com/NVIDIA/NOCA/blob/0807956d52a0da2664259973ceb5d1e9122dd00f/controllers/computer_controller/services/visual_preflight.py#L34-L46),
    [the window at a point](https://github.com/NVIDIA/NOCA/blob/0807956d52a0da2664259973ceb5d1e9122dd00f/controllers/computer_controller/platforms/windows/native.py#L978-L1005),
    Apache-2.0), Playwright
    ([what a click would hit](https://github.com/microsoft/playwright/blob/2f0ecd695e14ee0ea228030fe382326150d27805/packages/injected/src/injectedScript.ts#L1044-L1110),
    [and again when it arrives](https://github.com/microsoft/playwright/blob/2f0ecd695e14ee0ea228030fe382326150d27805/packages/injected/src/injectedScript.ts#L1160-L1215),
    Apache-2.0) and Wine
    ([on the owner of a menu](https://github.com/wine-mirror/wine/blob/4b6832c74120862389b8a273a68a00efd1fbc288/dlls/win32u/menu.c#L3383-L3387),
    LGPL, for the facts of Windows only). No code was copied.
  - **Taken.** From NOCA, that a window has to stand where it stood when the click was chosen. From
    Playwright, checking again at the event itself and naming what is in the way.
  - **Better here.** NOCA wants the very window under the point, so an open menu, a drop-down list
    or a dialog of the app counts as in the way. Here a window that belongs to the named one is
    its own, through all its owners: a list in a dialog belongs to the dialog too. Neither project
    looks at who owns the window, so a click could press a yes in the program that asks for it.
  - **A click on a window that nobody looked at** is a guess, and is refused. The server keeps, for
    each caller, the frame that a window had in the last screenshot or outline it read.
  - **A dialog that a click opened** is in front, not the window that the call names. The mouse may
    go on in it, because the point says where the input lands. Keys may not: text meant for a
    document would press the buttons of the question that popped up.
  - **More than was allowed.** The tier is judged again with what has the focus, or is under the
    point, right before the event. A call that was let through as safe typing is not sent into a
    password field, or into a chat, where Enter sends.
  - **The core's own stop** of an outside agent (section 2.19) is the one event that reaches the
    Claude app or a private window. It goes through UI Automation and never reaches Eileen.
  - **What stays open.** Between the check and the event the desktop can still change, for a
    millisecond or so.
  - For the backend: test that `WindowFromPoint` passes through the outline of the visible intent,
    which lies right over the point. `SendInput` says nothing when Windows drops the input for an
    app that runs as administrator, so read back what it did. A window that hangs is replaced by one
    of another process, which is refused as closed or in the way.
- Borrowing the screen (`wp5/lease`), after reading how two projects share it with the user:
  - **Read.** Windows-MCP
    ([who has the desktop](https://github.com/CursorTouch/Windows-MCP/blob/0490ca950105391a52e158a189b4563be161d3d2/src/windows_mcp/desktop/control.py#L340-L395),
    [its question](https://github.com/CursorTouch/Windows-MCP/blob/0490ca950105391a52e158a189b4563be161d3d2/src/windows_mcp/desktop/control_consent.py#L14-L22),
    [the keys it holds](https://github.com/CursorTouch/Windows-MCP/blob/0490ca950105391a52e158a189b4563be161d3d2/src/windows_mcp/desktop/control_ledger.py#L52-L78),
    MIT) and cua
    ([when a user is busy](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/user_activity.rs#L33-L62),
    [when it gives the front back](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-windows/src/focus.rs#L83-L128),
    MIT). terminator, UFO, Peekaboo and browser-use do not look at what the user does. Ideas only;
    no code was copied.
  - **Taken.** From Windows-MCP, that the hand which clicked "Allow" does not take the screen back,
    and that someone who said no, or did not answer while working, is not asked again. From cua,
    that someone who types is busy for 3 s after a key, that a button which is held counts, and
    that the front goes back only from the window that the action brought there.
  - **Better here.** Windows-MCP acts while the hand still leaves the mouse, for a second. Here
    nothing is sent until the hands have been off for 3 s, and each touch starts that again. cua
    waits 8 s and then has the agent try again; here a job asks once and then waits. After a
    takeover both leave it to the agent to start over; here "continue" goes on with the time that
    was left, also when the user clicks it or says it before their hands are off.
  - **A job cannot go around the takeover.** One that gives up its paused lease and asks for a new
    one gets none until the user speaks to it. Nothing is moved after a takeover, not even the
    cursor that the plan puts back: one that jumps under a hand on the mouse drags, or takes the
    second click of two elsewhere.
  - **Someone may be there without touching anything.** The plan has Eileen announce after 5 s
    without input. While the user presents, records or watches something in full screen, it asks
    instead. The amendment adds this, the two rules above, that a "no" holds until the user speaks
    to the job again, and the ten minutes.
  - **In a call** the end of a lease makes no sound either: the plan lets nothing be said then.
  - **What stays open.** The slightest touch of the mouse takes over, as the plan has it. If desks
    that shake turn out to stop jobs, Windows-MCP's answer is a distance that the mouse has to
    travel. The HUD shows the countdown and the time that is left alike.
  - For the backend: call `poll` when the time that it gave has come, and for every report of Raw
    Input. `eileen_platform` has no way yet to say that a key or a button is held. Bring the job's
    window to the front once `poll` says go, and note that with `used`. Leave out the reports of a
    mouse that did not move, which some receivers send all the time. The Japanese and Korean input
    keys send no release, so they never count as held. At a pause, let go of every key and button
    that Eileen itself pressed. Bring a window back only while no menu is open, and only if its
    handle still belongs to the same process.
- The selection and the clipboard (`wp5/selection`), after reading how five projects read them:
  - **Read.** selection-hook
    ([the marks of objects](https://github.com/0xfullex/selection-hook/blob/d8ac605db1b0a87f816f6fdfd880e054033737e5/src/windows/core/engine.cc#L33-L75),
    [no document range](https://github.com/0xfullex/selection-hook/blob/d8ac605db1b0a87f816f6fdfd880e054033737e5/src/windows/core/engine.cc#L351-L418),
    [the parents](https://github.com/0xfullex/selection-hook/blob/d8ac605db1b0a87f816f6fdfd880e054033737e5/src/windows/core/engine.cc#L482-L520),
    [one open for all reads](https://github.com/0xfullex/selection-hook/blob/d8ac605db1b0a87f816f6fdfd880e054033737e5/src/windows/core/engine.cc#L842-L870),
    MIT), Handy
    ([the marks on its own text](https://github.com/cjpais/Handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/src/paste_tx/windows.rs#L369-L377),
    [when it restores](https://github.com/cjpais/Handy/blob/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/src/paste_tx/mod.rs#L1-L33),
    MIT), Maccy
    ([the marks on macOS](https://github.com/p0deje/Maccy/blob/4f63376667ef8f104f3e211d615551b1983df0ef/Maccy/Extensions/NSPasteboard.PasteboardType+Types.swift#L9-L13),
    MIT), Ditto
    ([what it leaves alone](https://github.com/sabrogden/Ditto/blob/a80fd3536bc407cac8cce43b5682022282ace983/src/Clip.cpp#L363-L415),
    GPL) and NVDA
    ([the marks in Word's text](https://github.com/nvaccess/nvda/blob/546abb2e154f94c2fdba4d543a3896417cfe0646/source/NVDAObjects/UIA/wordDocument.py#L588-L597),
    GPL). Ideas only; no code was copied.
  - **Taken.** From selection-hook, that a text loses the marks of its pictures, with the line that
    held only a picture. From Handy, that a program marks what it puts on the clipboard itself, so
    no list of our own clipboard states is needed. From Maccy, the marks of macOS. KDE has one too.
    From NVDA, that HTML mails in Outlook break their lines with a vertical tab, which `sanitize`
    would drop with the words on both sides run together, and that Word ends a cell with U+0007.
  - **Better here.** All of them hand over a part of what is selected without a word: a long text
    is cut, a picture or a table is gone. The answer says when the selection may hold more
    (`SelectionOutput.partial`), because a model that rewrites what it got, and puts that in the
    place of the selection, would delete the rest.
  - **What counts as private.** The plan names three formats. `CanUploadToCloudClipboard` with a 0
    counts too, since the text would leave this computer for a model, and so do the marks of macOS
    and KDE. A permission that cannot be read is not given. The amendment adds these.
  - **No numbers are compared.** Nobody can change the clipboard while it is open, so a read in one
    open is one state. The clipboard's number does go up during such a read when Excel or Word
    hands over what it had only promised, so a comparison would refuse their text.
  - **What stays open.** The user may copy something else between "what I just copied" and the
    read. The core would have to note the clipboard's number with the words.
  - For the backend: ask only for `GetSelection`. The range of a whole document froze Chromium for
    about 30 s, and holds everything, not what is marked. When the element with the focus has no
    selection, ask its parents, ten at most: in Chromium a part of a page can have the focus while
    the document has the selection. Join several ranges with line breaks. When a long text is cut,
    keep 4,000 characters after `sanitize`, or nobody sees that it was cut. Mark the text of a paste
    with the three formats of Windows, and put the user's own data back with the marks it had. The
    server asks `Grounding::selection` for the marked text only, and reads the clipboard itself, so
    that the rules here hold on every system.
- Apps that hang (`wp5/hangs`), after reading what four projects do when something never answers:
  - **Read.** cua
    ([one walk for each process](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/recording.rs#L161-L170),
    [its busy answer](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/recording.rs#L252-L332),
    MIT), Windows-MCP
    ([the limits it gives UI Automation](https://github.com/CursorTouch/Windows-MCP/blob/0490ca950105391a52e158a189b4563be161d3d2/src/windows_mcp/uia/core.py#L103-L132),
    MIT), NVDA
    ([when it gives up early](https://github.com/nvaccess/nvda/blob/546abb2e154f94c2fdba4d543a3896417cfe0646/source/watchdog.py#L206-L232),
    GPL) and Envoy
    ([how long it leaves a host alone](https://github.com/envoyproxy/envoy/blob/f6c9fad8b60b6609043c2e2dc367e36cf53b5fe3/source/common/upstream/outlier_detection_impl.cc#L542-L584),
    Apache-2.0). Ideas only; no code was copied.
  - **Taken.** From cua, that a call which never came back holds back the next one to the same
    process and no other, and that its late return is the sign that the process is there again.
    From Envoy, that each failure in a row makes the pause longer, and that many hosts failing at
    once means something else than one of them failing.
  - **Better here.** The plan restarts the process after three abandoned threads in ten minutes.
    One frozen app and a model that asks it again would do that within 15 s, and again after every
    restart, until the supervisor gives up on desktop control after the fifth. A restart does not
    make an app answer. So a slow app, whose calls do come back, never causes one, and one that is
    frozen would have to lose 32 calls first. Three apps at once point at our own process, or at
    something that a restart does not mend, such as a network drive that is gone. So a restart that
    did not help is not repeated for three minutes, and this rule cannot use up the five. The ten
    minutes no longer count, because a thread that is lost stays lost. The amendment changes the
    rule. cua leaves a process alone until the walk returns; here a call that never returns does not
    lock the app out, because it may be ours that is stuck.
  - **Whose window it is.** On Windows a window answers in the thread that made it. Explorer has one
    for each folder window, so a folder on a dead network drive does not hold back the others. For a
    restart the process counts.
  - For the backend: run the calls one at a time and ask `admit` when a call's turn comes. When a
    worker is abandoned, the calls behind it go to the next one, and their time starts when they do.
    Give UI Automation itself a limit below the deadline (`IUIAutomation2`, 2 s to connect and 4 s
    for an answer), so that most hangs cost no worker. Ask `IsHungAppWindow` before each call. NVDA
    looks after half a second whether the window in front is still the same and has a focus, and
    gives up then. That is worth trying, because 5 s are long for someone who speaks.
- An element that changed after it was read (`wp5/recheck`), after reading how five projects tell:
  - **Read.** cua
    ([a row number counts only while its caller has read the window once](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/snapshot_store.rs#L319-L369),
    [what it compares before a repeated step](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/fast_path/fingerprint.rs#L71-L118),
    MIT), NOCA
    ([a state id that any action on the window makes stale](https://github.com/NVIDIA/NOCA/blob/0807956d52a0da2664259973ceb5d1e9122dd00f/controllers/computer_controller/core/reconciler.py#L501-L700),
    Apache-2.0), Playwright
    ([a reference belongs to an element with its role and name](https://github.com/microsoft/playwright/blob/2f0ecd695e14ee0ea228030fe382326150d27805/packages/injected/src/ariaSnapshot.ts#L249-L254),
    [and is only checked to be still there](https://github.com/microsoft/playwright/blob/2f0ecd695e14ee0ea228030fe382326150d27805/packages/injected/src/injectedScript.ts#L774-L780),
    Apache-2.0), chrome-devtools-mcp
    ([the same](https://github.com/ChromeDevTools/chrome-devtools-mcp/blob/264c4c889c22aea63ea6f0b068f6f547ca756e43/src/McpPage.ts#L1399-L1428),
    Apache-2.0) and Windows-MCP
    ([it clicks where the element was](https://github.com/CursorTouch/Windows-MCP/blob/0490ca950105391a52e158a189b4563be161d3d2/src/windows_mcp/desktop/service.py#L1184-L1199),
    MIT). Ideas only; no code was copied.
  - **Taken.** From cua, that an index says which read it is from, and that type, name, id and what
    holds an element are compared with it. From NOCA, that a caller acts on the state it saw. From
    Playwright, that an element is what its type and name say, not which object it is.
  - **Better here.** None of them looks at what stands around the element. But a caller chooses
    `Approve` by the request above it and a message box by the name over the chat, and apps keep
    these controls and change only what is around them. NOCA's states go stale through its own
    actions, and on Windows it does not compare what an element is called, so what the user or the
    app changed goes unnoticed. cua refuses every element that the app built anew and every changed
    name, a clock's too. Here one rule decides: everything that the caller can have chosen the
    element by still stands there, in the same order. That is what the element and all that hold it
    are called, the names nearest to it in its row or its part of the window, what heads each larger
    part, and for an item the one next to it. For one that sends, deletes or decides it is all that
    the window shows, on buttons, in fields and in lists of up to 10 items too. A new name costs
    nothing, so a list or a chat may go on. An element that was built anew is found when it is the
    only one with all of that and with nothing new between. A clock may go on by the time that has
    passed, and a percentage may move, unless that is all that tells two rows apart. A refusal shows
    the part of the window where the element was, so that the next call needs no read of its own.
    What had changed there may do so again, a number after one refusal and a word after two. Only in
    the name of a row, in what says what a press does, and beside what sends, deletes or decides, a
    word never may.
  - **What a press does.** Many a button has no name: a word beside an icon, a box that a page made
    into a button, a row. Such an element goes by what stands in it, when a press does something to
    it and it says at most 8 names and 80 characters. A row that says more shows what it holds, such
    as who wrote a mail and what about, so a subject with `Send` in it asks nobody for a yes. A
    press can also do what another element says: the nearest one around it that can be pressed, and
    what stands in its middle, because `WebKit`
    [presses that instead](https://github.com/WebKit/WebKit/blob/3bc7b87e74f910e378d0e62caa24a0109f04ace4/Source/WebCore/accessibility/AccessibilityObject.cpp#L1736-L1803).
    All of these are judged by their names and ids, for the yes that a press may need and for
    whether it is still the same press. Here something new counts too, when it can be pressed itself
    or sends, deletes or decides: the caller may have read a page before all of it was there. A few
    elements that are read again cannot show what is new, so before a press on what has no name, or
    can pass the press on, the whole window is read again.
  - **When one could be wrong.** A property test changes lists of rows in the three shapes that apps
    give them, with elements that stay with their item, with their place, or are new each time,
    under a heading that may change too. In 80,000 of them a button was never taken for that of an
    item with another name or under another heading. It leaves out three cases: a row whose name was
    not there yet at the first read, numbers that the caller has seen change, and, for a button that
    does not decide, a row that stands alone, is no item, and is named by neither its first text nor
    one of the 16 nearest.
  - **Stays open: a change that goes unnoticed.** What no element shows, such as which row is marked
    behind a toolbar's `Delete`, or the record in a form whose heading and labels stay the same. The
    contract's `ElementInfo` has neither state nor value, and three open pull requests for Linux
    build it field by field, so these two wait for them. That the elements that count only changed
    places, all of them still there and with the same names. For what decides: what stands in a
    longer list, in a tree or on a tab, and a number beside it after two refusals. For all else:
    what only a button or a short list says, such as the month over a calendar or the device over a
    volume, and column heads that are a plain row. A copy whose title only adds ` - Copy`, a picture
    in a title, an item with the same three before it in a tree without levels, and an appointment
    that moves by just the time that has passed. What a button does that has neither a name nor an
    id.
  - **Stays open: a refusal that nobody needs.** Words beside what sends or decides that change at
    every look, such as `online` and `typing` over a chat's `Send`, and a title that does. An item
    whose only neighbour changes, and rows that the app gives to other items each time that it sorts
    them. A clock near what decides stops it once. When either read was cut short, an element that
    was built anew is not found. A key or a click at a point has to do there. The latter has its own
    check, `guard`, which does not compare what is drawn, as cua and NOCA can.
  - For the server: after the last wait, right before the action, read the `witnesses` again. When
    there are none or `is_unchanged` is false, read the window whole, keep that read with
    `Refused::moving` as its `Read::moving`, and act on what `find` gives or answer with
    `look_again`. Put each field that the caller writes into on the `Read::typed` of its read, or
    its own text stops it. The port's `TextInsertion::insert` takes an `InsertTarget`, whose
    `ElementRef` only the server can look up, so it needs the element's handle beside it.
- What the user is looking at (`wp5/server-state`), after reading how two projects tell a model:
  - **Read.** cua
    ([its list of the windows](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/os_backend/window.rs#L183-L254),
    [on a Mac](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/list_windows.rs#L14-L63),
    MIT) and Peekaboo
    ([what it reads before a turn](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooCore/Sources/PeekabooAgentRuntime/Support/DesktopContextService.swift#L51-L133),
    [and how it marks that](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooCore/Sources/PeekabooAgentRuntime/Agent/PeekabooAgentService%2BEnhancements.swift#L245-L271),
    MIT). Ideas only; no code was copied.
  - **Taken.** From cua, that a window's line has the number that the other tools take, and that
    the program's own windows are left out. From Peekaboo, that one short answer says which window
    is in front, and that text from the screen is marked as such on each line.
  - **Better here.** Both write a title into the line as it is, so one that holds a quote or a line
    break can pass for the program's own words. Here text from the screen, and a program's name
    that is more than a word, stand in quotes with their quotes and line breaks escaped, and
    without the characters that hide text. Peekaboo puts the name of the app in front and the title
    of the window with the focus on one line, each from a question of its own, so a user who turns
    to another app between the two gives it a line that was never true. When it cannot read the app
    in front, its model reads that the desktop is. Here an answer was true at one moment, and names
    what could not be read, and why when the system refused it. Neither knows a private window. Here
    an answer has its app and its place, and nothing else of it.
  - **Read at every call.** BUILD.md section 2.6 has the state served from a cache that the events
    keep current. They never keep it true alone: an app that crashes closes its windows without one,
    a browser sends none when the focus moves inside a page, and a window can be reported before it
    is known to be private. So a call would have to ask again anyway, and to say for each answer and
    each report which of them is right. One that only asks has a single rule. What is inside the
    window in front counts when the same element has the focus before the marked text is read and
    after it, and the windows, listed before and after, have the same one in front with the same
    title. The title has to be the same too, because the fields of two notes can read the same. When
    any of that has changed, the look is taken anew, and after the third one only the windows are
    told. It costs about eight questions a call, which acceptance 2 measures with the backend. The
    cache stays for whoever follows the desktop between calls: `Show`, and the changes that go to
    the core. An amendment brings section 2.6 in line.
  - For the backend: `windows` lists the windows on other desktops too, as `is_cloaked`, and marks
    the one in front unless none of them is. A window of a browser is private until the backend
    knows that it is not, at every look anew, because the server remembers nothing of it. `process`
    names the app itself, not the `ApplicationFrameHost.exe` that draws the frame of a packaged one,
    or nobody sees that the user keeps that app private. The focused element, a menu's or a
    drop-down's too, names the window that the list has. Two lists, one `app_id` for each window and
    two questions about the focus are part of every look, so all of them have to be quick. The app
    in front has 500 ms for each question. One that takes longer is not left alone for it as `hangs`
    has it, so a backend that gives up on a worker there has to say so.
  - For the sidecar: `Grounding::windows` has no deadline in the port. When it hangs, its caller has
    an answer after 7.5 s and others are not held up, but the thread stays, so the sidecar limits
    how many calls run at once. An amendment should give the port a deadline there.
  - **Stays open.** A user who goes to another window or page and is back in the same field when the
    next question comes: the marked text can be from where they were, from a private window too. The
    port has to say whose it is, and until it does, the backend gives none unless the same app was
    in front before and after it read. `Recording` while an app of the recorder category runs, which
    `Show` needs. The host of the page in a browser window, which decides the tier of an action
    there. The caret and what the user referred to last (`recent_references`), which only reports
    tell.

- What is inside a window, and the marked text (`wp5/server-inside`), after reading how the same two
  projects read them:
  - **Read.** cua
    ([its answer to a repeated read](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/window_state_view.rs#L1-L45),
    [the number of what a window shows](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/ui_tree_revision.rs#L4-L24),
    [an app that does not answer](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/ax/responsiveness.rs#L4-L32),
    [why a window reads as empty](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/get_window_state.rs#L1319-L1344),
    MIT) and Peekaboo
    ([the field with the focus, read before and after its text](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/DetachedExactWindowFocusReader.swift#L255-L299),
    MIT). Ideas only; no code was copied.
  - **Taken.** From cua, a number that stays while a read shows the same and goes up when it does
    not, and an answer of one line when it is still the one that the caller has. Also from cua,
    that a window which gave no elements is never told as an empty one. From Peekaboo, that a field
    counts only when it is the same one before and after its text is read.
  - **Better here.** cua counts its reads from 1 in every process, so a number from before a restart
    comes to mean another read. Here the host draws the first one at random, for reads and for
    states. An app that hangs costs cua's caller the whole wait again at each call. Here the next one
    is told at once that the app is not answering, and other apps are read meanwhile. A read of
    Eileen's own window, of the Claude app's or of a private one is refused before anybody asks for
    it. So is one that is hidden or on another desktop, which would read as an empty window. What
    was read counts only when the window it starts with is the one that the call named.
  - **The number of a state** is the owner's wish: they use the same computer at the same time. It
    is one for all callers and compares all that a look found, but for the time. A change is told as
    the whole state again, which is short, and not as a list of changes: nobody would keep that true
    between two looks. The contract still says that `since_seq` gives the changes alone. An
    amendment corrects it.
  - **What is never told.** Nobody asks what has the focus or what is marked in a window that is not
    read: Eileen's own, the Claude app's, a private one, or one whose app is not known. A window can
    turn private while it is read, because a browser names it as such a moment after it opened. So
    each read looks at the window again when it ends, and nothing of it is told if it may not be
    read any more, has closed, or belongs to another app by then. Secrets in the marked text are
    covered like those from the clipboard, although the user marked them: a worker can ask at a time
    when a key is marked for something else. The answer then says that it holds a part, and a part
    must not be written back in the place of the whole. It also names the window that the text is
    in. When the focus is in a panel over the window in front, the call is told so.
  - **Bounds.** A read that is kept has about a million characters of names, because a page can give
    an element any name. One name takes at most half of the room that is left, so a long log leaves
    some to what comes after it, and each keeps 120. A read that had to cut one says that the window
    holds more, since nothing finds what was cut off.
  - **What a read could not see** is said at the end of its answer, so that nobody takes it for a
    thing that is not there. cua
    ([its note on a page that is missing](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/get_window_state.rs#L369-L382),
    [its words on rows](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/os_backend/schema.rs#L202))
    says so of a page in Chromium and Electron alone, and asks every caller to compare long lists
    with a picture. Here it goes by what was read. Any browser's window that shows nothing on its
    page counts as one that was cut short, so a wait does not take what it lacks for gone. A list
    that can have rows out of sight is named by its number, and a wait that finds something gone
    from its window adds `unless it is in a row out of sight`. Such a list is known by
    [the pattern that UI Automation has for it](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-implementingitemcontainer),
    which one must have that makes elements for some of its rows only. One that makes them all may
    have it too, so the answer says that there can be more.
  - For the backend: a window that cannot be read is an error, never a tree without elements, and a
    tree starts with the window itself. What has the focus is an error too, and not nothing, when
    the app has not said. `Automation::tree` and the marked text give an app's own words, already
    through `sanitize`. The kind of an element and what it can do are the backend's own words, never
    the app's, because nothing here bounds them. A backend that cuts a name says `truncated`. The
    server asks `hangs` before each question to an app and notes how it ended, by the process alone,
    since the port does not say which thread answers for a window. The app in front has 2 s for each
    question about the marked text when a call asks for that alone. For `desktop_state` it has half
    a second, which does not tell an app that hangs from one that is busy: such a question is not
    asked while the app is left alone, and it notes nothing.
  - **Stays open.** The clipboard: the port has to give the marks that keep copied data private with
    the text, in one open, and until it does a call that allows the clipboard is told that it cannot
    be read. Whose the marked text is: a method that takes the window, or the element that had the
    focus, would let the backend read the text from that element alone, as Peekaboo does. Until
    then, a user who turns to a private window and back within one question can have its marked text
    told as that of the window in front. So this one comes before any backend is connected. Both are
    for the amendment that comes with the backend.
- How the server waits (`wp5/server-wait`), after reading how the same two projects do it:
  - **Read.** cua
    ([one look at what is waited for](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/batch_tools/locate.rs#L824-L889),
    [the pause after it](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/batch_tools/locate.rs#L932-L950),
    [what ends the pause](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/desktop_state/background/mod.rs#L285-L293),
    MIT) and Peekaboo
    ([its loop](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/UIAutomationService%2BElementLookup.swift#L201-L236),
    MIT). Ideas only; no code was copied.
  - **Taken.** From cua, that the first looks are close together, because what an action does is
    mostly there within a moment, and that a pause grows with the time that the look before it took.
  - **Better here.** Both wait for an element alone and read one window after the other, so while an
    app does not answer, nobody sees the window of its error. Here the windows are listed beside the
    read. cua gives up before its time when another read would not end in time, and Peekaboo does
    not look again once the time is up. Here a last list and a last read begin then. cua's pause
    grows to 100 ms at most, so a window whose read takes a second has about a tenth of the time to
    itself. Here it has three quarters.
  - **Lists, and no reports.** As with the state, what the system reports can miss a change, so a
    wait would have to ask anyway. One that only asks has a single rule, and it finds a window
    within about a quarter of a second. A report could bring the next list forward once a backend
    has them.
  - **What the caller learns.** Which condition holds, and of an element 20 lines of the outline, so
    that the next call can press the button that came. A condition that held at the first look is
    told as such, since an old window of the same app also is "open". Only the last read is kept for
    the caller, under its `snapshot_id`, because a wait takes up to 34 and a caller has room for
    four. Eileen's own windows are not told.
  - **When the time is up,** the answer says that nothing happened only when somebody could tell. An
    element that was not found while the window holds more than was read may be there all the same,
    and a window that closed can bring nothing more. The answer names the condition for each, and
    says why the last look failed, if it did.
  - **A look that fails is made again,** because an app that hangs may come back, and so may a window
    that is on another desktop. A refusal ends the wait at once, and so does a platform that hangs:
    each further question would cost one more of the 16 threads that all calls share.
  - **A read is searched whole,** before its long texts are cut to be kept: a terminal gives all of
    its lines as one text. The search runs on the thread of the read, and the lists go on meanwhile.
  - For the backend: 30 seconds take 123 lists, so a list must not wait for an app. A window whose app
    does not answer in time stays listed, with an empty title: the one from before may be another
    page's by then.
  - For the sidecar: a wait can take 54 s, the 30 s of the call and three reads. It has a thread
    only while it looks. When the wire drops a call, its wait ends with it, and a read under way
    ends by its own deadline. The gap between two reads is each wait's own, so four waits for one
    app read it four times as often: how many calls run at once has to be limited there.

- **What nobody sees is no part of a text** (`eileen_contracts::desktop::sanitize`). A character that
  shows nothing still reaches a model, and a row of them can spell out a message in a window's title.
  - **Read** on 2026-12-26: [Imperceptible Jailbreaking against Large Language
    Models](https://arxiv.org/html/2510.05025v1), whose rows of variation selectors change what a
    model answers and nothing on the screen; [zeph-common
    0.20.1](https://docs.rs/zeph-common/0.20.1/src/zeph_common/patterns.rs.html),
    `strip_format_chars` (MIT or Apache-2.0); and the README of [agent-input-sanitizer
    1.47.14](https://cdn.jsdelivr.net/npm/agent-input-sanitizer@1.47.14/README.md). Ideas only; no
    code was copied.
  - **Better here.** zeph-common takes every joiner out, so Persian words run together and an emoji
    made of several falls apart, and it leaves the variation selectors in. Here all that Unicode says
    may be ignored in display goes, and what emoji and scripts need stays where they need it: behind
    one character that shows, at most one that chooses its form and one that joins or parts. ASCII
    needs none, so a "Send" with a joiner inside it reads as "Send" everywhere.
  - **What it costs.** A rare form of an ideograph, as some Japanese names have it, reads as the
    common one, because 240 of those marks are enough to write any byte.

- The windows in which the system asks for the user's finger or password (`wp5/password-windows`),
  which section 2.6 leaves to the user alone:
  - **Read.** cua
    ([the processes that ask](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/security_prompt.rs#L94-L113),
    [the check before each input](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/security_prompt.rs#L50-L72),
    MIT) and Peekaboo
    ([the system's own dialogs](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/Core/Protocols/DialogDiscoveryModels.swift#L3-L23),
    MIT). Ideas and the names of the processes; no code was copied.
  - **Taken.** From cua, that they are known by their process, and that a prompt is left alone
    whichever program brought it up.
  - **Better here.** cua lets an agent read such a window and refuses it input alone, and does not
    know Windows' own password window yet. Peekaboo presses a button of the system's prompts at a
    call's word. Here they are neither read nor changed, on both systems, and the refusal says what
    the window is, so that a model can tell the user what waits for them.
  - **What stays open.** The windows in which the system asks for a permission are system tools
    (tier 2, section 2.6), and their bundle identifiers come with the Mac backend. A password that an
    app asks for in a window of its own is a password field, which nothing reads or fills. What asks
    on Linux, such as a polkit agent, comes with its backend.

- Where a window may be moved to, and what `desktop_state` says while the user records
  (`wp5/window-rules`), after reading how others keep a window in reach:
  - **Read.** Chromium
    ([where a window of its own may open](https://chromium.googlesource.com/chromium/src/+/7452ac6/chrome/browser/ui/window_sizer/window_sizer.cc),
    BSD-3-Clause), Rectangle
    ([a window that does not fit its place](https://github.com/rxhanson/Rectangle/blob/79a922da41a8ecb19c5844591e19cdd90a9fb67c/Rectangle/WindowMover/BestEffortWindowMover.swift#L5-L49),
    MIT) and cua
    ([a frame that a call names](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_window_frame.rs#L86-L106),
    MIT). Ideas only; no code was copied.
  - **Taken.** From Chromium, that the top of a window stays below a menu bar, that a part of it
    stays on the screen, and that a window has a least size.
  - **Better here.** cua gives a window whatever frame a call names, so a wrong number puts it where
    nobody can get it back with the mouse. Rectangle brings all of it onto its screen, though a user
    may want one that is half off the side. Chromium keeps 30 by 30 pixels of it, which on the left
    edge of a Windows screen are a part of its close button. Here 200 by 30 of its top stay in the
    free area of a screen, more where the screen is finer: the buttons, and as much again to take
    hold of. The place that is nearest to the one asked for counts, on whichever screen that is, so
    two numbers that make no sense still end in a window that the user can reach. A snap to a very
    small share gives as much.
  - **Why a close needs a yes is said, not only that it does.** `Report::risk` gives the reason, one
    for work that is known not to be saved and one for a window of which nobody knows, because the
    question to the user says which it is.
  - **A recording is known by its app.** No system says that the screen is being recorded. An app of
    the recorder category counts while it has a window, and not while it waits in the tray, where one
    can sit all day.

- How the server changes a window (`wp5/server-window`), after reading how the same two projects do
  it:
  - **Read.** cua
    ([a frame that is set, corrected and seen](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_window_frame.rs#L86-L106),
    [a window that is brought to the front](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/bring_to_front.rs#L4-L10),
    [a wait for a pause of the user](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/user_activity.rs#L4-L20),
    MIT) and Peekaboo
    ([what a change can end in](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/WindowManagementActionOutcome.swift#L47-L75),
    [a window that is closed](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/WindowManagementService%2BStateOperations.swift#L1384-L1391),
    MIT). Ideas only; no code was copied.
  - **Taken.** From cua, that a frame counts within two points, and that a window is in front when
    it is seen there and not when the system has taken the request. From Peekaboo, that a change
    which was accepted and changed nothing is no success, and that one without an answer may still
    have come.
  - **Better here.** Peekaboo closes a window at a call's word, and asks whether a document is
    edited of a minimized one alone. cua has no tool for it. A model presses the button there, and
    for an app that then asks whether to save, cua names
    [ending it by force](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/kill_app.rs#L4-L14)
    as the way on. Here a close that could lose work does nothing until the user has said yes. cua
    waits for a pause of the user before it presses a menu that would flash a window, and brings a
    window to the front without one. Here nobody but the user has a window brought to the front, or
    one of the app they are at changed, while they are at the keyboard, and in a call or a
    presentation nobody but the user has any changed. When an app does not take a frame, cua gives
    it up to six more times and then says that it does not match. Here the window goes where one of
    its size belongs.
  - **A yes is for one question.** The answer to a call that needs one holds the question: the
    window, the reason, the app and the title, on one line each. The core shows it and sends the
    call again with it. The call is judged anew then. The yes counts only for what asked, while
    window, app and title are the same and nothing worse is known by then, so another text in the
    window is a new question, and the answer says that what they said yes to has changed. The title
    is compared once more at the last look, because an app can take seconds to say what its tabs
    hold, and in up to 4,000 characters, because two texts far down in one folder begin alike. A yes
    to a text that was saved in the meantime counts too. Of a window with tabs the question names
    the one in front, so what the user begins in another tab before they answer goes with their yes.
    The price: a window whose title never stands still, such as a player's with the time in it, is
    asked about once more each time, and a page can do that on purpose.
  - **A yes of now, or one from before.** What the user has just said yes to does not wait for a
    pause of theirs, because saying it takes the keyboard, the mouse or a word. A yes for a whole
    job, or under the bypass mode, says nothing about this moment, so what it allows waits like
    anybody else's idea.
  - **Who is the user.** A turn that was said to Eileen, the fast path, and the core, which changes
    a window on its own only because of a click on something of Eileen's. A session, a worker, a
    recipe and a turn that was only overheard are somebody else. `show` is Eileen's idea, whoever
    asks.
  - **What gets in the way while they are at the keyboard.** Bringing a window forward. Maximizing
    or restoring one, and whatever brings one out of being minimized, because the system can raise
    it on the way. Closing one, because its app can ask something then, in front of the others. And
    every change to a window of the app in front, or while nothing says what is in front: a dialog
    is a window of its own, so the app counts and not the window. While a question for the user's
    password is in front, it is every change, because the question goes away with the window of the
    app that it is about, and nobody knows which that is. All of that waits for a pause of 2 s.
  - **What gets in the way in a call or a presentation.** Every change, wherever the window is.
    Other people may see the screen, and the window behind the user's can be the slides on the other
    screen, or the call itself. The price: a worker does not arrange windows during a call.
  - **Nothing comes in front of a question for the user's password,** whoever asks. A turn takes
    seconds to answer, and by then the user may be typing into it. While nothing says what is in
    front, any such question that shows counts.
  - **The last look comes right before the change.** The system can take a while to say whether the
    user is in a call or presents, so that is asked first. Whatever happens until the last look
    counts: the window closes and its handle goes to a private one, a question for the password
    comes up, or the user turns to the window or minimizes it. Only the idle time is asked after it.
  - **As near as it can.** A window whose app keeps a size of its own is given a second place:
    against the edge that it was snapped to, or where the user can take hold of it. It is judged
    anew for that, because its app may have taken a while. When the user has turned to it by then,
    or nobody can tell, it stays where it is. The same call again ends the same and is no error.
  - **A window that is as it was is an error** when it should not be. So is one that stays
    minimized, or fills the screen again at once, though the frame that it would come back to has
    changed. A maximized window whose frame before is not known, as on a Mac, is not restored, and
    the answer says to move or snap it.
  - **Nothing begins once nobody waits.** The platform can keep a call until its time is up, and the
    user can say stop. No change begins after that. When the time is up after a change has begun, or
    the system reports an error then, or the platform breaks off, the answer says that nobody knows
    what came of it, so that a caller looks before it tries again.
  - **What was checked goes with the answer,** for the learning loop to take as the check of a step
    (section 2.6): where the window is and how it stands, that it is in front, or that it has
    closed. One that stays open to ask something has no such check.
  - **`restore` is not to be repeated.** A window that was maximized before it was minimized comes
    back maximized with the first and in its normal size with the second, so a recipe does not retry
    it.
  - **An app that hangs keeps no other window from moving.** What moves a window has times of its
    own and does not ask `hangs`, which knows only about reads of elements (section 2.6).
  - For the backend: a change that is refused is refused before it is made, and an error that is no
    refusal can come after it. The front goes back to the window that had it when a change other
    than `focus` took it. A window that crosses to a screen of another scale is given its frame
    twice, because the system scales it on the way. On a Mac something has to say whether the user
    presents, such as a window that fills a whole screen, and whether they are in a call. While
    nothing does, `show` is refused, and so is whatever anybody but the user changes.
  - For the core: who is refused because the user is busy is told to try later, and the core could
    hold such a call until their pause, as cua does for 8 s. "Back" returns the front to the window
    that had it. The guard refuses that for a private window or the Claude app's, so the core needs
    a way of its own there. Of a long title it shows the start. Under the bypass mode (section 2.20)
    it gives the yes itself, as one from before. The word that the mode covers a call, which section
    2.6 plans because it lifts more than a yes does, comes with the sidecar's wire. When a second
    yes no longer fits, the title keeps changing, and the user is told to close that window
    themselves.
  - **Stays open.** `Question` and its reasons become contract types before they cross to the core,
    which is an amendment. The mark of a window in which Eileen has set text comes with
    `desktop_set_value`. No Mac app says in a way that can be trusted that its work is saved
    ([MACOS.md](../MACOS.md), section 4), so each close there asks, save of apps that hold none, and
    which apps those are comes with the Mac backend.

- How the server changes the volume (`wp5/server-volume`):
  - **Read.** Hammerspoon
    ([the level of an output](https://github.com/Hammerspoon/hammerspoon/blob/f3928953b584a91ed74d0402ddd6dfb2f9b97629/extensions/audiodevice/libaudiodevice.m#L967-L1011),
    MIT), EarTrumpet
    ([a level that is set](https://github.com/File-New-Project/EarTrumpet/blob/3e76d9128c4d6279edcbcc421396dd8cd0097d85/EarTrumpet/DataModel/WindowsAudio/Internal/AudioDevice.cs#L96-L127),
    MIT) and AutoHotkey
    ([a level, a step and the mute](https://github.com/AutoHotkey/AutoHotkey/blob/f8ac9a2e1377c1bf30c7c6ecc08d569f2ee331e2/source/lib/sound.cpp#L379-L418),
    GPL, read for what it does). Ideas only; no code was copied. cua and Peekaboo have no tool for
    it.
  - **Taken.** From Hammerspoon, that an output may have no level that can be set, or one that moves
    in larger steps than it is asked for, so the answer is read back. From AutoHotkey, that a step
    ends at 0 or 100, and that the level and the mute are two things.
  - **Nobody but the user ends a mute.** EarTrumpet unmutes with every level above 0, because a
    person moves its slider and hears at once what they do. Here a model sets the level, and the
    user may have muted a laptop in a meeting that neither a call nor a presentation shows. So a
    muted computer sounds again only when the user has asked for that, themselves or in a recipe
    they agreed to: with a step up, as with the key for it, or by unmuting it. A level that is set
    leaves it muted, whoever sets it, and the answer says so.
  - **One change after the other.** A model can ask for two steps at once, and both would start from
    the same level. A call waits up to 400 ms for the one before it. Each takes moments, so one that
    takes longer hangs, and the next caller is told so at once.
  - **In a call or a presentation nobody but the user changes it,** by the same rule as for windows.
    The user hears the others by it, and others may hear what they play. Anybody may ask how loud it
    is. The system can take a while to say whether they are in one, so that is asked before the turn
    and the level. A step then starts from the level as it is by now, and somebody else's call that
    hangs there does not keep the user from muting.
  - For the core: an undo mutes before it sets the level when the computer was muted, and unmutes
    after that when it was not. Then nothing sounds louder on the way than it did before.
  - For the backend: `set` comes back once `get` says what was set, and gives an error when the
    output has no level or no mute of its own. Some have neither, such as a screen's speakers.
    Neither call has a deadline, so each has to end by itself.
  - **Stays open.** An answer does not say which output it is about, so an undo after the user has
    put on their headphones would set those. `SystemVolume` has to name the output for that, which
    is an amendment. A call that begins, or a mute that the user presses, in the moment between the
    last look and the change goes unnoticed.

- How the server presses something in a window (`wp5/server-press`), after reading how the same two
  projects do it:
  - **Read.** cua
    ([whether a control is greyed out, asked right before the press](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/input/ax_actions.rs#L300-L311),
    [errors that apps report for a press that they made](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/click.rs#L708-L723),
    [by what it decides whether a person has to agree](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/authorization.rs#L4-L9),
    [the user's app put back after another one came to the front](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/focus_steal.rs#L83-L124),
    [but not when they have just clicked](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/focus_guard.rs#L163-L176),
    MIT) and Peekaboo
    ([errors after which a press may have been made](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ActionInputDriver.swift#L480-L487),
    [a model that is told to ask first](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooCore/Sources/PeekabooAgentRuntime/Agent/Tools/AgentSystemPrompt.swift#L183-L184),
    MIT). Ideas only; no code was copied.
  - **Taken.** From cua, that a control says right before the press whether it can be pressed now.
    From both, that an error can come from a press that was made, so nobody presses again before
    they have looked.
  - **Better here.** Peekaboo tells its model to ask the user before it sends or deletes something,
    so whether it asks is up to the model. cua decides by the tool, in a mode that is set when its
    service starts, so a click on `Delete` counts like any other in that app. Here the server judges
    each press by what the control is called or what stands in it, in 13 languages, by what else the
    press reaches, and by the app that it is in, and the question that comes back names just that
    control. And a press needs all to stand there still that its caller can have chosen the control
    by (`wp5/recheck`), where the other two look at the control alone.
  - **What the caller saw.** An index counts in the read that gave it to this caller. Right before
    the press the server has the app say once more what the few elements are that the caller can
    have gone by, and reads the whole window when that does not settle it. When something differs,
    nothing is pressed, and the answer shows that part of the window as it is now, with a number of
    its own, so that the next call needs no read.
  - **What needs a yes.** A control that sends, deletes, buys or allows something, by its name, or
    by what stands in it when it has none. Anything in a terminal, in the system's settings and
    tools, and in what the system asks. And the first press in an app that is not in
    `permissions.desktop_apps`, unless the user has just asked for it themselves. The yes is for
    that control in that read: its kind, its name, what its row says, and the app and the title of
    its window. The same control in a newer read is a new question, because the `Delete` of the
    first row can stand beside another file by then.
  - **What gets in the user's way.** A press leaves its window where it is, so in the background it
    waits for nobody's pause. In the app that the user is at it does, and in a call or a
    presentation nobody but the user presses anything, by the same rules as for windows. While the
    system asks for the user's finger or password, wherever that question is, nothing is pressed at
    all: it can be about just that.
  - **The last look is at most 50 ms old.** An app can take a second to say what the control is, and
    the user can turn to it meanwhile. So when it took longer, the windows are looked at once more,
    and when that took long as well, the control is too.
  - **The user sees it first** (`wp5/intent`), when they can see the window: a frame around the
    control and its name, for as long as `desktop.visible_intent_ms` says, and 5 s at most. What
    will be refused anyway is not shown, so a press is judged before that, and once more after it.
  - **A word stops it.** The core tells the server when somebody begins to speak (`Server::hold`),
    when that was not meant for Eileen (`release`) and when the user said stop (`stop`). All that is
    being shown waits, stops or goes on together, because a "no" does not say to what. What comes up
    while somebody speaks waits as well. When nobody has judged the words within a second, nothing
    is pressed. A word counts until the press begins, also while the app says once more what the
    control is after the wait.
  - **They keep the window that they are at.** An app can bring a window forward for a press all the
    same. For 300 ms after it the server looks which window is in front, and puts the user's back.
    The idea is cua's, which watches which app comes to the front. Here it is their very window that
    comes back and not only its app, and the answer says whether it did, or that nobody knows. What
    stays in front: in the app that the user is at, a window of that app, and any other when they
    asked for the press or said yes to it; a question for their finger or password; and what they
    can have turned to themselves, a window that was open before or a new one of the app that they
    are at, when their last key or click is no older than the last look before the press. The window
    of the press itself goes back even then, because a user who goes on typing looks the same as one
    who has clicked on it.
  - **Such a press needs the screen from then on.** The control is remembered by its app, type, name
    and id, and the next press on it by anybody but the user waits for a pause of theirs, like all
    that comes forward.
  - **What has begun is seen through,** whether anybody waits for the answer or not, and whether the
    app gives one. So neither a stop in that moment nor an app that has just hung leaves another
    window in front.
  - **How it stands since.** The answer says what the platform saw of the control after the press:
    that it is on, off or chosen, that it is gone, or that its app is not done with the press, as
    when it asks the user something first. A recipe takes that as the check of its step (section
    2.6).
  - For the backend: `refresh` has 1 s and `invoke` 2 s. A press that is refused is refused before
    it is made, and any other error can come after it. What it says of a press is a `Verification`
    of the kind `is_on`, with a flag or nothing for what is half on, `begun`, with the same flag
    where there is one, `gone` or `answered`. The docs of `Automation::invoke` are to say so, which
    is an amendment.
  - For the core: a `Question` now says what the call would do (`Deed`): close a window, or press
    this control. `Setup` takes the apps of `permissions.desktop_apps`. What is to be shown goes to
    `Setup::events`, which has to come back at once. After a stop, the next things that the user can
    have meant (`intent::alternatives`) go to the job with their words, which the core does not ask
    for yet.
  - **Stays open.** A recorded step names its control by a selector, which no call can press yet.
    Which page of the system's settings shows is not read, so each press there counts as one on a
    page about security. A server that lives for one call has no read to name a control in, and
    nobody can say yes to it. A window that comes forward later than 300 ms after the press stays
    there, and so does one that came while another change of Eileen's was under way or had begun
    since. What a press has brought forward is forgotten with the sidecar.

- How the server puts a text into a field (`wp5/server-set`), after reading how the same two
  projects do it:
  - **Read.** cua
    ([what a program does not hear of a value that is only set](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_value.rs#L17-L20),
    [numbers compared as such in a control that has numbers, and nowhere else](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_value.rs#L1541-L1560),
    [a page's own word for a value not taken](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/set_value.rs#L1119-L1128),
    MIT) and Peekaboo
    ([no value for a password field](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ActionInputDriver.swift#L434-L447),
    [a value that cannot be read back is an error](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/UI/ActionInputDriver.swift#L872-L880),
    MIT). Ideas only; no code was copied.
  - **Taken.** From both, that the field is read again after the write and that the answer goes by
    what it holds then. From cua, that `50` and `50.0` are the same for a slider, while `02134` and
    `2134` are not for a field.
  - **Better here.** Both put any text into any field but one for a password. Here a text that holds
    a secret or a card number goes nowhere, whoever asks and whatever they have said yes to: the
    answer has the model ask the user to type it. A text that can send something, because it has a
    line break and the app sends messages, needs the user's yes, and so do the first one in an app,
    and each one in a terminal or in the system's settings. The yes is for that text in that field.
  - **All else is as for a press** (`wp5/server-press`), in the same code: the field has to be the
    one that the caller saw, the user sees which one it is and can stop it, and the window that they
    are at stays in front. What they are shown does not say the text.
  - **A text goes in as it can be shown,** without the characters that nobody sees, since the user
    could not have agreed to those. It has at most 10,000 characters.
  - **What the answer says.** That the field holds the text now, or what it holds instead, such as
    `1,934` where `1934` was asked for. `verified` is true for the text itself alone. What the field
    held before is the user's, so a field that did not take the text is said to hold what it held
    before and no more, and a text that is much longer than the one that was put there is not shown.
  - **What else it says.** That a text of the user's is gone, and that the cursor is in the field
    now, or somewhere else, where the user did not have it. A field needs the cursor to take a text,
    and an app can keep it there or send it on.
  - **What a caller has written is no reason to refuse its next call.** The field is remembered with
    the read that it was named in, so a form can be filled in and sent by one read, also when an app
    calls a field by what stands in it. The field itself can be filled in again by that read,
    whatever its app calls it by then, as long as it is the same element.
  - **A model is not offered what only a replay may give.** A recorded step knows its element by a
    selector, and a model never may. So the list of tools leaves that out where a tool acts on an
    element, and asks for the element. The whole list is an eighth shorter for it.
  - For the backend: `set_value` has 3 s, and refuses before it writes. What it says is a
    `Verification` of the kind `holds`, with the text that is there now, or a number where the
    control has numbers; `kept` when that is what was there before and not what was asked for; or
    `gone`, `begun` or `answered` as after a press. When something else has changed, `observed` is
    an object, with what the field holds under `now` and a list of `replaced`, `here` and `moved`
    under `also`. A field of several lines that holds a text which Eileen has not put there is
    refused, because all of that would be gone, and only the backend can see it. The docs of
    `Automation::set_value` are to say so, which is an amendment. On Windows it marks the window
    first (`wp5/unsaved`), and the server has to learn of the mark before it closes one. On a Mac no
    app says that all is saved, so that needs none.
  - **Stays open.** A line break asks for a yes in a mail or chat app, as typed text does, though no
    app that was tried on a Mac sent anything by it.
- Which app a said name means (`wp5/app-name`):
  - **Read.** cua
    ([every name that an app has, and a tie that is refused](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver-core/src/app_names.rs#L1-L15),
    MIT), Peekaboo
    ([100 for a name, 80 for its beginning, 50 for a part, and the best one opens](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/System/ApplicationService+Lifecycle.swift#L1336-L1402),
    MIT), Talon's community scripts
    ([words that no app is called by alone](https://github.com/talonhub/community/blob/9ee6baaa4c9f7ecb5d2764be08e3d0177de159cd/core/app_switcher/app_switcher.py#L40-L65),
    MIT) and PowerToys
    ([more for the start of a word, nothing for accents and signs](https://github.com/microsoft/PowerToys/blob/0aadbb8c8229ad86d92aa143fc94b909ee47d173/src/modules/cmdpal/Microsoft.CmdPal.Common/Text/PrecomputedFuzzyMatcher.cs#L286-L305),
    MIT). Ideas only; no code was copied.
  - **Taken.** From cua, that an app counts under every name it has, that copies of it are one app,
    and that a tie is refused with a few names to choose from. From PowerToys, what counts for
    nothing. From Talon, that people call an app by a part of its name, and that some parts say
    little.
  - **Better here.** cua and Peekaboo go by how a name begins, but it begins with its maker. With
    WordPress installed `word` opens that by the rules of both. Here the words at the end of a name
    count for more than those at its beginning, and more than the beginning of a word, so `word` is
    Microsoft Word and `photoshop` Adobe Photoshop 2026. Talon has a list of words that never stand
    alone, such as `studio`. Here what is installed decides: `studio` opens the one app whose name
    ends so, and where there are two, somebody is asked.
  - **What was said, and what it is like.** The name comes from speech, and nobody looks at a list
    before the app opens. So a name that was said opens an app: all of it, words of it, first
    letters (`vs code`, `fcp`), or the beginning of a word (`calc`), whatever is installed: `word`
    is WordPress on a computer without Word. Two letters do it only at the end of a name, as for
    Adobe XD, and one letter never, since speech is full of such short words. One wrong letter, more
    words than the name has, or letters with others left out make a suggestion at most. Peekaboo
    opens the best of whatever holds what was said.
  - **Two that fit.** The first has to be ahead of the next by 100 of 1,000 points, else both are
    suggestions. The share of a name that was said decides within a kind, so among `OBS Studio` and
    `Android Studio` nobody guesses, and `code` is Visual Studio Code although CodeEdit is there.
    Where two apps have one name, their identifiers tell them apart, and one in place of a name
    means its app and no other. Two versions of an app can share their identifier, so a path does
    the same.
  - **Uninstallers.**
    [Uninstall Resolve](https://www.blackmagicdesign.com/us/support/content/readme/dfbb6e4233c144d1b328c109c7ebc11e)
    comes with DaVinci Resolve, and its name ends the way people call the app: 787 points against
    800, so nobody would know which one is meant. Flow Launcher (MIT)
    [can leave such apps out](https://github.com/Flow-Launcher/Flow.Launcher/blob/603d3bfe99fae217e812324ee55d4979e8290afd/Plugins/Flow.Launcher.Plugin.Program/Main.cs#L41-L75)
    by how their names begin in many languages. Here one has a tenth of its points wherever the word
    stands, unless it was said. So it never opens for the app's own name and never leaves that one
    open, and somebody can still ask for it. `Remove` counts too, and so does `UnInstall`.
  - **The same in another form.** `one password` is 1Password, `seven zip` is 7-Zip, and
    `visual studio` is Visual Studio 2022: a number is the same as its word, and the numbers at the
    end of a name need not be said.
  - **For the backends.** An app has an entry in the index for each of its names, all with its
    identifier and path, and is shown under the first, so that one comes in the user's language. The
    entry of the copy that is to open comes before those of the others.
  - **Stays open.** What only the user calls an app is not known here, such as `my editor`. That is
    a thing to remember, not a name to match.
- Opening an app (`wp5/launch-app`):
  - **Read.** cua
    ([it looks for windows for half a second, whichever they are](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/platform-macos/src/tools/launch_app.rs#L296-L310),
    MIT) and Peekaboo
    ([it waits for one when it is told to, and fails when none comes in time](https://github.com/openclaw/peekaboo/blob/3b43df70d0994bc879c6cf02a5d825e8b76abbad/Core/PeekabooAutomationKit/Sources/PeekabooAutomationKit/Services/System/ApplicationService+Lifecycle.swift#L734-L755),
    MIT). Ideas only; no code was copied.
  - **Taken.** From Peekaboo, a look every 100 ms, which ends early when the app has ended.
  - **Better here: it is opened once.** With Peekaboo a slow app is a failed call, and a model that
    reads of a failure asks again, which in many an app opens a second window. Here no look for the
    window makes a call fail once the system has taken the request. The answer says then that the
    app was started, why its window is not known, and that it is not to be started again.
  - **Better here: the window is the app's main one.** With cua it is whatever shows after half a
    second, which can be the picture that an app shows while it starts. Here the wait takes as long
    as the call says, ten seconds by itself, and the window that it brings can be moved or snapped
    at once.
  - **Whose screen it is.** An opened app comes forward over all that the user has there. What they
    have just asked for opens at once. Anybody else's idea waits for a pause of theirs, and not in a
    call or a presentation. Nothing opens while the system asks for their password, also when they
    have turned to something else meanwhile.
  - **Where nobody may look at windows,** as on a Mac without the permission for Accessibility, what
    the user has just asked for opens all the same. Nobody else opens anything then, because what
    the user is at cannot be seen.
  - **What an undo may close.** The answer says whether the window is new, by the windows that were
    there before. An app that ran already brings back one of the user's own, which no undo may
    close. When nobody could look before, no window counts as new.
  - **Two versions of an app** can share its identifier, which means the first of them. A suggestion
    for any other goes by its place, so whoever asks for it with that gets the version that they
    were told of.
  - **What the model is offered.** With this tool the list of tools grew past the 18,000 bytes that
    a test allows, so the places of a snap and the reasons to show a window are served by their
    names. The contracts still say what each means.
  - **Stays open.** To say "Opening Premiere Pro." before that happens, the core asks first which
    app a name means, with `dry_run`. That, and saying so when a window takes more than three
    seconds, come with its side of the wire.

- A command that asks one tool (`eileen-desktop call desktop_state '{"detail":"full"}'`):
  - **Read.** cua
    ([its own `call`](https://github.com/trycua/cua/blob/1b2699726e66157669c5c8110bce64317b85a916/libs/cua-driver/rust/crates/cua-driver/src/cli.rs#L2922-L2960),
    MIT). Ideas only; no code was copied.
  - **Taken.** From cua, a command that takes a tool's name and its arguments as JSON, so that a
    person can see what a model gets, and an agent that knows no MCP can use the tools.
  - **Better here.** cua's needs its service to run. This one is the server itself for one call, with
    all its rules, and prints the text that a model would read.
  - **It is nobody's yes.** Any program can start it, so its call counts as a program's: in a call or
    a presentation it changes nothing, and what needs the user's yes says so and does nothing. What
    would get in the user's way is refused until the keyboard has been left alone for two seconds,
    and somebody has just pressed Enter: `sleep 3;` in front of the command is time for that.
  - **Stays open.** A server that lives for one call keeps no read for the next one, so an element
    cannot be pressed by the index that an earlier call gave it, and nothing knows where a window was
    that an earlier call maximized. It does not know the apps in `permissions.private_apps`, because
    nothing reads the settings yet. The program that starts it needs the system's permission, on a
    Mac the terminal's for Accessibility.

## Outcome

Open.
