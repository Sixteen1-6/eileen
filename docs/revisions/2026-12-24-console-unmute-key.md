# A console key unmutes a Mac run

`amend/console-unmute-key`, 2026-12-24, asked for by the Mac console's mute key and
`wp1/mac-child-session`. Section 2.9 counted an unmute only from a device, and
[MACOS.md](../MACOS.md) section 4 refused unmute on a Mac until a device check works. On macOS,
until the menu bar and its hotkey run, a run with `--console` in a terminal now takes the key `m`
there as a press of the mute hotkey, by the same rules: it unmutes only a mute the console has
shown for a second, and counts only from the run's own foreground terminal, never from piped
input. No device is named, so what could type into that terminal could unmute; Eileen's children
start in sessions of their own on macOS, with no controlling terminal, so none of them can.
MACOS.md section 4 follows.
