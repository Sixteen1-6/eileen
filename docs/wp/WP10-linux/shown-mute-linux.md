# wp10/shown-mute-linux

## Progress

- `wp10/shown-mute-linux` (fix): a mute counts as shown, so that a press of the Linux mute hotkey
  may unmute, only once the tray's item has drawn it and while a tray watcher has the item. BUILD.md
  section 2.9 lets a press unmute when "the tray shows the core muted", but since
  `wp10/portal-press-unmutes` (#848) `LinuxShell::set_tray` counted the mute before it asked the
  tray, whatever the answer. So on a desktop with no tray watcher a press over a second after a
  mute, a spoken one too, turned the microphone back on with nothing showing that it had been off.
  Nothing was heard through it: a Linux `eileen run` has no microphone before
  `wp10/run-microphone-linux`, which follows this.
  - The tray's holder tells the hotkey (`host/tray.rs`, `Shown`): when it draws a state, before any
    host hears of it, and whenever the item is registered, asked for again, refused, stalled or
    left by its watcher, or the holder ends. `set_tray` tells it of an unmute alone, at once. Its
    answer is not used for this: with the item on the bus the component asks again only when the
    mute changes, while a watcher comes and goes by itself, so a watcher that returned during a mute
    would have left the hotkey mute-only. The rules in `host/mute.rs` are as they were.
  - What it costs: where no tray watcher runs, as on GNOME without its `AppIndicator` extension,
    the hotkey now only mutes, as on Windows while the icon cannot be drawn. No other way to unmute
    is left in a run there: the microphone is off, so no spoken "unmute" is heard, `eileen say` may
    not unmute (`eileen-core::tests::eileen_say_cannot_unmute`), the tray's item only mutes,
    `--console` takes no input, and no HUD runs on Linux. A restart without `--muted` unmutes, until
    WP2's store persists the core's snapshot (point 35 of Findings for other packages in
    [WP10-linux.md](../WP10-linux.md)), and so does a press once a watcher has come. A tray
    whose own call failed is asked for again since `wp10/tray-retry-linux` (last section).
  - The choices are WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge
    once its checks pass; not an owner decision, and open to the owner's word: that the hotkey only
    mutes there, that a watcher which has the item counts as a tray that shows it, and that Windows'
    wait of a second after every mute stays out, since BUILD.md section 2.9 has the press after the
    first unmute.
  - Tests, in `eileen-shell-linux`:
    `it::shell_unmute::with_no_watcher_to_show_the_tray_a_press_only_mutes`,
    `it::shell_unmute::from_the_watchers_going_until_another_has_the_tray_a_press_only_mutes`,
    `it::shell_unmute::a_watcher_that_takes_the_item_after_an_unmute_shows_no_mute`,
    `it::shell_inputs::a_press_unmutes_a_tray_muted_from_its_first_state`,
    `host::mute::tests::a_mute_shown_again_is_in_doubt_unless_a_press_came_while_none_showed_it` and
    `host::tray::tests::a_holder_that_ends_tells_that_the_tray_shows_no_mute`.
  - It keeps BUILD.md 6.12 acceptance 3's mute piece to section 2.9 and advances none further.
  - `component.rs` no longer says that `eileen run` refuses `--muted`, and point 34's last sentence
    no longer says that Windows' tray does not follow the mute, as WP2's record asks.

## Surprises

- The code before this passed a test of the watcher's return alone, since it took every mute for
  shown. So the return is the last step of the second test above, not a test of its own, and that
  step fails when the holder does not tell of a registration.
- A press made while no watcher has the item counts as the one that asked for the mute, so once a
  watcher shows that mute the next press unmutes at once, with no second of doubt. Section 2.9
  allows it. A user who saw no icon and presses again to be sure, just as the watcher takes the
  item, turns the microphone on.

## Measured, and not yet verified

- The tests of `it::shell_unmute`, `it::shell_inputs`, `it::core_mute` and `host::mute`, 24 in all,
  40 times on this machine, and 40 times more while 36 busy loops ran on its 12 logical cores, on
  2026-12-23: none failed, and no test took over 1.4 s.
- Not yet verified: a GNOME 50 desktop with its `AppIndicator` extension off. With the tray's item
  there, the hotkey unmuted ([real-speech-record.md](real-speech-record.md)).
- A watcher with no host, as KDE's without a panel, has the item and shows it to no one, and a mute
  counts as shown there. Whether to ask the watcher for its host (`IsStatusNotifierHostRegistered`)
  is open.
- A `set_tray` that fails before the item is on the bus, its connect or first calls refused or cut
  off at the deadline (5.5 s), as at a loaded sign-in, leaves no item for a later watcher. With this
  change alone the component asked again only once the mute changed, so on a core muted by then, as
  by `eileen run --muted`, only a restart unmuted. [`wp10/tray-retry-linux`](tray-retry-linux.md)
  asks again on bounded waits, as for the hotkey, and says what is left once they have run out.
- A watcher that restarts also makes the shell forget that its last press unmuted. Should it do so
  before the tray has drawn that unmute, which a toast on a slow server can hold back, and something
  else mute the core meanwhile, a press over a second after the watcher returned unmuted, as section
  2.9 allows. Since `wp10/mute-press-linux` it mutes: the press names the mute the tray shows, which
  is no longer the core's [inferred: read, and not run].
