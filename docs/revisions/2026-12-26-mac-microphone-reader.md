# One reader of who uses the microphone on a Mac

`claude/project-thread-lls9br`, 2026-12-26, from WP13. While the user is in a call, nobody but them
changes a window or the volume (section 2.6), so the desktop process has to know whether another
program uses the microphone. The core has to know it too, to stay silent (section 2.8).

`eileen-audio-mac` reads which processes capture or play since #1486. The crate table let no other
`-mac` crate use it, so `eileen-desktop-mac` would have needed a second reader of the same list,
with the same question to settle twice: which of macOS' own listeners are no call.

- **Section 3.1**: `eileen-audio-mac` is for the desktop process as well, and `eileen-desktop-mac`
  may depend on it. No other `-mac` crate may depend on another one.

`eileen-audioserver-linux` stands between the same processes on Linux. The desktop process opens no
microphone by it: the call reads a list, needs no permission and brings up no question.

Contract change: none. No decision changes.
