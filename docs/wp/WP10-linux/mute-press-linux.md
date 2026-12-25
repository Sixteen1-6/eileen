# wp10/mute-press-linux

## Progress

- `wp10/mute-press-linux` (feature): a press of the Linux mute hotkey that may unmute goes to the
  core as `UserInput::MutePress`, with the mute the tray had drawn, by the number the core gave it
  (`MuteMark::epoch`), in place of `ToggleMute`. The core unmutes only while that is still its mute,
  as on Windows since #965 and #996. Before, a press flipped whatever the core had: when something
  else unmuted the core and muted it again before the tray had drawn either, a press turned the
  microphone on, though the user had not seen the new mute. The first test below shows it with the
  real core. No real session has shown it.
  - The number travels with each drawing: the component hands it to `LinuxShell::set_tray_for`, the
    tray's holder tells the hotkey the number of the mute its item has drawn while a watcher has the
    item, and the press names that one, not the newest a snapshot gave. `set_tray`, which gives no
    number, leaves every press a mute.
  - A new mute in place of the one shown changes no icon, but it is drawn, for its number, and
    counts as shown from then. A press made before that only mutes, and so does the first within a
    second after it, unless a press asked for that mute.
  - Presses are numbered from the shell's start, above the last the core answered
    (`MuteMark::answers`), whichever session of the portal's heard them.
  - Everything else holds as before: a press that the portal's times do not vouch for only mutes, as
    the tray's item does, a mute counts as shown only once the tray has drawn it and a watcher has
    the item, the 600 ms and 1 s rules stand, and an input the core refuses is offered again as a
    mute.
  - The choices are WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge
    once its checks pass; not an owner decision, and open to the owner's word: that Linux keeps a
    component of its own, that only a press which may unmute is a `MutePress` and every other stays
    `SetMute(true)`, that a refused one is still offered again as a mute, where Windows offers it as
    it was made, and that BUILD.md section 2.9's rule for Linux stands, so a press after the user's
    own mute need not wait the second for which Windows' tray must have shown it.
  - Tests, in `eileen-shell-linux`:
    `it::core_mute::a_press_after_a_mute_the_tray_has_not_drawn_leaves_the_real_core_muted`,
    `it::core_mute::the_mute_hotkey_mutes_the_real_core_and_the_tray_shows_it`,
    `it::shell_unmute::a_press_number_is_never_used_again_after_the_portal_restarts`,
    `it::shell_inputs::a_press_unmutes_a_tray_muted_from_its_first_state`,
    `host::tray::tests::a_press_names_the_mute_the_holder_drew_not_the_one_the_shell_was_given`,
    `host::mute::tests::a_mute_drawn_in_place_of_another_is_one_the_user_has_yet_to_see` and
    `host::mute::tests::a_press_is_numbered_above_the_last_and_above_the_last_the_core_answered`.
  - It keeps BUILD.md 6.12 acceptance 3's mute piece to section 2.9 and advances none further.

## Findings for other packages

- **`ToggleMute` after Linux, for WP0 and WP1.** No Linux code sends it now, but it cannot go yet.
  On `main` a Windows host still reports a device's press or click as `UserInput::ToggleMute`
  (`eileen-shell-win`'s `hotkey.rs` and `click.rs`), which `eileen_platform::shell_component` turns
  into a `MutePress` before the core. The core still takes one (`eileen-core`'s `lib.rs`), the
  simulator still makes one (`eileen-sim`'s `inputs.rs`), and `eileen-record`'s `trim.rs` keeps
  one. The HUD sends none: `HudInput` has `Mute` and `Unmute` in `eileen-contracts`. So its removal
  is the later amendment that `core_io.rs` names, once the Windows hosts report a press in another
  way.
- **What still says that Linux sends `ToggleMute`, for WP0 and WP1**: BUILD.md section 3.3.3's
  comment on `UserInput`, the docs of `UserInput` and `ToggleMute` in `eileen-contracts`'
  `core_io.rs`, and the doc of `eileen-core`'s `mute.rs`. The pull request's Suggested guidance
  changes give the words.
- **What says that the tray had shown every `seen` for `REACTION`, for WP0 and WP1**: the docs of
  `UserInput::MutePress`'s `seen` (`core_io.rs`) and of `MuteSeen` (`hud.rs`), both in
  `eileen-contracts`, and the schema snapshots made from them. That holds on Windows. On Linux
  `seen` is the mute the tray showed when the press was made, which after the user's own mute may
  have been there for less. The pull request gives the words for these too.

## Surprises

- The shell needs no rule for a core that starts again, which `MuteMark::epoch`'s doc asks of it and
  Windows' component has: `Driver::run` takes the driver, so one core runs with one start of each
  component, and a new core comes with a new shell that has seen nothing.
- The number a press carries also settles the case that [shown-mute-linux.md](shown-mute-linux.md)
  left open, a watcher that restarts before the tray has drawn an unmute.

## Measured, and not yet verified

- The 30 tests of `it::core_mute`, `it::shell_unmute`, `it::shell_inputs` and `host::mute` 20 times
  on this machine, and 20 times more while 36 busy loops ran on its 12 logical cores, on
  2026-12-25: none failed, and no test took over 2.3 s.
- To be made again: the mute checks a person made on a laptop on 2026-12-24, as WP10's maintainer
  reports, on Ubuntu 26.04.1 LTS, GNOME Shell 50.1 and kernel 7.0.0-56-generic. The hotkey muted and
  unmuted a normal `eileen run`, the tray's item muted it and the hotkey unmuted it after that. They
  were made before this change, when a press still sent `ToggleMute`.
