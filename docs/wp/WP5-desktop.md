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
- Owns: `crates/eileen-desktop`, `crates/eileen-desktop-win` (including the `testpad` fixture as
  an example binary), `scenarios/desktop/`, and this file.

## Done when

The acceptance list of BUILD.md section 6.7, items 1 to 13, each recorded under Progress with its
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

Every pull request also meets the rules section 6.1 sets for every package.

## Progress

- `eileen_platform::chord` reads the chord text of `desktop_press_keys` into a key and its
  modifiers and builds the events that press it (moved there from `eileen_desktop::keys`, so
  the shell that registers Eileen's hotkeys reads them the same way), and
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
  bar's host, or by the site name in its title when the host is unknown.
- `send-like-words.toml` and `eileen_desktop::send_like` hold section 2.6's send-like words
  with their forms in German, French, Spanish, Italian, Portuguese, Dutch, Polish, Russian,
  Japanese, Chinese (both scripts) and Korean, and read a control's name or automation id word
  by word (`&Send`, `sendButton` and `btn-submit` match; `Deleted Items` and `Sender` do not).
- `eileen_desktop::tiers` gives one input's tier from the tool's base tier and the safety rules
  of section 2.6, with every rule that fired as a reason for the approval question: Enter, a
  line break or an unreadable control in a mail, chat or social app or page, a send-like control
  in any app (by click, Invoke, Enter or Space, or by the button an unnamed icon sits in), Enter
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

## Surprises

None yet.

## Decisions

- A blocked combo refuses every chord with its key and at least its modifiers, and a left or
  right modifier key counts as the modifier. Some of Windows' shortcuts ignore an extra
  modifier, and refusing `ctrl+alt+shift+m` beside a `ctrl+alt+m` mute costs a worker nothing.
  The "Ctrl+Alt+Del variants" are taken to be that chord on either Delete key (the numeric
  keypad's sends `decimal` with Num Lock on) and `Ctrl+Alt+End`, which a remote desktop window
  forwards as Ctrl+Alt+Del. A modifier a chord holds counts as a key it presses, so a dictation
  key on Ctrl or Shift also refuses `ctrl+c` or `shift+a`.
- While a hotkey in the settings cannot be read by the chord grammar, every chord is tier 2:
  no settings check reads hotkeys with this grammar yet, and until the shell registers its
  hotkeys with it too, it may register one under a spelling a worker's chord reaches. The grammar also reads the `KeyboardEvent.code`
  names hotkey libraries write (`KeyM`, `ArrowUp`), so this stays rare.
- `Show` counts a call as another app using the microphone, the only call signal the desktop
  server has, and quiet hours do not keep a window back: they limit what Eileen says, which the
  core's speech rules decide.

## Outcome

Open.
