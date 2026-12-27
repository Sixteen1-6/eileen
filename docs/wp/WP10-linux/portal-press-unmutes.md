# wp10/portal-press-unmutes

## Progress

- `wp10/portal-press-unmutes`, #848 (amendment, after #797): a press of the Linux mute hotkey
  unmutes, option 2 of "The device rule on Linux" (Decisions to record in
  [WP10-linux.md](../WP10-linux.md)) and nothing wider. It departs from D51 for that hotkey alone.
  The choice is WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge
  once its checks pass; not an owner decision, and open to the owner's word. The press must be the
  portal's, new and made just now by the portal's own times, which `ShortcutEvent::Activated` now
  carries, more than 600 ms after the last, and made once the tray had shown the core muted, which
  `set_tray`'s call alone stood for until `wp10/shown-mute-linux`. The first press within
  `eileen-shell-win`'s second of doubt after a mute that no press asked for mutes too. Every other
  press of it, and the tray's item, only mutes, and no event approves or denies. No device is named,
  so whatever presses the desktop's keys can unmute, and so can a program outside a sandbox that
  takes the portal's name on the session bus. An input the core's full queue refuses is offered
  again as a mute. The new tests are `eileen-shell-linux`'s
  `host::mute::tests`, `host::shortcuts::times::tests` and `it::shell_unmute` (the component on
  the private bus: a press unmutes, and a forged, late, replayed, doubled, repeated or closed
  session's one does not), and
  `eileen-shell-linux::it::core_mute::the_mute_hotkey_mutes_the_real_core_and_the_tray_shows_it`
  and `run_stop::e2e`'s hotkey case press again and see the microphone on. BUILD.md sections 2.5,
  2.6, 2.9, 3.3.3, 3.3.4, 3.3.6 and 7 and LINUX.md sections 3, 4, 6 and 7 follow. It closes point
  35 of Findings for other packages there on 26.04, not on 24.04 or KDE Plasma, and advances
  BUILD.md 6.12 acceptance 3's mute piece against fakes. The hotkey has unmuted on GNOME Shell 50.1
  since ([real-speech-record.md](real-speech-record.md)).
