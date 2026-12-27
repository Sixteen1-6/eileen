# wp10/shell-mute-lines

## Progress

- `wp10/shell-mute-lines` (feature): a Linux run says which ways to mute it has, as Windows' does,
  with the same events, fields and meanings. Before, the shell component logged nothing, so a
  person on a desktop with no shortcuts portal or no tray found out by pressing the key.
  - `shell.mutes`: the hotkey and the tray, each `ready` or why not, once the desktop has answered
    for both, and again when one of them changes. It is a WARN while one is missing and an INFO
    when both are there. A hotkey with no tray beside it only mutes, which the line says.
  - `shell.unserved`: `shell` when there is no session bus or the shell did not start, and `toasts`
    when a toast was not shown, the latter again only after one was.
  - A try that fails again leaves no line, nor does the run's end. A reason comes from the kind of
    the error, never its text, so no line holds a toast's words, a path or a bus name.
  - `component/mutes.rs` keeps what the component's thread and the two holders learn, and the
    component's task writes it. It uses `ShellReport`, `Mutes` and `Way` of
    `eileen_platform::shell_component`; Linux keeps a component of its own.
  - The hotkey counts as ready once the desktop has bound it, not once `register_hotkey` answers
    `Ok`, which on Linux says only that the desktop has the request. While its dialog waits for the
    user there is no line, for up to 5 minutes (`CONSENT_WAIT`). Then the hotkey's field reads
    "nobody answered the desktop's dialog for it: start Eileen again and accept it", since
    `ShortcutsSession::bind` now names the dialog in that error.
  - A portal that took the hotkey and then went "stopped serving it", and only a desktop that has
    had none is told which GNOME has one. A shell whose thread could not start says so, and does
    not blame the session bus.
  - Two answers that nobody heard are told now: whether a watcher has the tray's item
    (`LinuxShell::with_tray_told`, in the crate alone), and a shortcuts session that the portal
    closes, as `LinuxShellEvent::ShortcutsRefused` with an `Io` error.
  - What differs from Windows: the reasons are in Linux's words; a shell that did not start is not
    tried again in that run; and `ready` for the tray means that its item is there and mutes, since
    on Linux it never unmutes. On a portal whose signals carry no time, as KDE Plasma's, `ready`
    for the hotkey means that its key mutes, and no more: no press there ever unmutes
    (`eileen_shell_linux::component`'s doc), and the line does not say so.
  - The choices are WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge
    once its checks pass; not an owner decision, and open to the owner's word: the wording, the wait
    for the user's answer, that a reason which changes between two failed tries is no news, and that
    a shortcut the desktop names no key for counts as missing.
  - Tests, in `eileen-shell-linux`: the nine of `it::shell_mutes` and the seven of
    `component::mutes::tests`.
  - It serves BUILD.md 6.12 acceptance 3's mute and tray piece and closes no item.

## What a person sees

With a terminal on stderr, `eileen run` prints every WARN there, with `--console` or without it
(`eileen_trace`'s console, on every OS). On 2026-12-25 the built `eileen` ran in a terminal, with a
recording for the microphone and a file for the speakers. On a session bus with nothing on it:

```text
WARN eileen_shell_linux::component::mutes: a way to mute and unmute is missing hotkey="the desktop's portal for global shortcuts is not there: GNOME has it from version 48 on" tray="no tray has taken Eileen's icon: on GNOME, the AppIndicator extension must be on"
```

With no session bus:

```text
WARN eileen_shell_linux::component::mutes: this run has no tray, no mute hotkey and no toasts part="shell" reason="there is no session bus: start Eileen from the desktop session"
```

A run that has both ways prints nothing in the terminal: that line is an INFO, in the log file.

## Findings for other packages

- **The log file and the terminal leave out an event's name, for WP0.** `eileen-trace`'s file lines
  have the fields, the target and the source line, and not the name, so a search of the file for
  `shell.mutes` finds nothing, on any OS. The flight recorder keeps the name.

## Measured, and not yet verified

- The 16 tests 20 times on this machine, and 20 times more while 36 busy loops ran on its 12 logical
  cores, on 2026-12-25: none failed, and no test took over 2.2 s.
- Not seen on a real desktop yet: the line of a run on GNOME with the portal and the tray, and
  whether every desktop's portal names the key it bound. One that binds a key and names none would
  make the line say that the hotkey has none.
