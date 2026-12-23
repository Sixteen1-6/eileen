# wp10/tray-retry-linux

## Progress

- `wp10/tray-retry-linux` (fix): the shell component asks for the tray again when its call left no
  item on the bus. It dropped `set_tray`'s answer and asked again only when the mute changed. So
  when the first call failed before the item was on the bus, as at a loaded sign-in, a run showed no
  tray until its first mute, and one muted by then, as by `eileen run --muted`, had nothing to
  unmute it but a restart: since `wp10/shown-mute-linux` (#936) a press only mutes while no tray
  shows the mute. #936's review found it by reading. It is rare, and no real session has shown it.
  - The thread tells the component's task, which hands it the tray again after the next of
    `ShellConfig::tray_retry_after`: 2, 10, 30 and 120 s, the hotkey's waits, through the hotkey's
    own path (`component.rs`, `retry`). The mute is drawn as it is by then. Once a call has
    answered in time with the item on the bus, nothing more is asked until the mute changes. The
    hotkey's tries are as they were.
  - The choices are WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge
    once its checks pass; not an owner decision, and open to the owner's word: that the tray has the
    hotkey's waits, and that every failure which leaves no item is tried again, a refused name too.
  - Tests, in `eileen-shell-linux`:
    `it::shell_unmute::a_tray_whose_first_call_failed_is_shown_after_the_first_wait_and_a_press_then_unmutes`,
    `it::shell_unmute::a_tray_whose_first_call_passed_its_deadline_is_shown_after_a_wait` and
    `component::tests::a_tray_that_waits_for_a_watcher_is_not_tried_again`.
  - It keeps BUILD.md 6.12 acceptance 3's mute piece working in this case and advances none further.

## Surprises

- `Unavailable` says two things: the item is on the bus with no watcher to take it, and the holder
  registers it by itself; or the session bus could not be reached, and there is no item. The
  component tells them apart by whether the tray's holder still lives (`LinuxShell::holds_tray`).
  What `set_tray` can answer, and what it leaves:

  | Answer | The item |
  |---|---|
  | `Ok` | on the bus, and a watcher has it |
  | `Unavailable`, the holder alive | on the bus: no watcher, or one that refused, stalled or has not answered |
  | any error of the holder's connect, of serving the item, of taking its name or of following the watcher | none: the holder ends with its connection |
  | `Io`, the holder ended without answering | none |
  | `DeadlineExceeded` from the bridge | none, unless an earlier call's holder is alive, or this call's started just as it ran out |

- After that last answer the holder can look alive for a moment, since the bridge drops the call's
  job only when its thread next runs. So the component counts it as no item without looking. Should
  there be one, as when a change of the mute is late to a holder that an earlier call left, the next
  try only has that holder show the mute as it is, and the waits bound such tries too.

## Measured, and not yet verified

- The three tests 30 times on this machine, and 40 times more while 36 busy loops ran on its 12
  logical cores, on 2026-12-23: none failed, and no test took over 2.3 s.
- Once every wait has run out, about three minutes after the first call, only a change of the mute
  asks for the tray again. A run muted by then still needs a restart to unmute.
- A tray whose connection closes later in the run, after its item was on the bus, is asked for again
  only when the mute changes, as before [inferred: read, and not run].
- Not yet verified: a real sign-in whose first tray call fails.
