# wp10/desktop-grounding

## Progress

- `wp10/desktop-grounding`, #94 (feature): `LinuxDesktop` in `eileen-desktop-linux` serves
  `Grounding::windows` and `Grounding::foreground` from the accessibility bus (AT-SPI2), through the
  client of #87. The rest of `Grounding`, and `Automation`, `WindowControl` and `SystemVolume`, which
  the desktop server's `Setup` asks of a computer, refuse, each method saying why. The pull request
  was opened with the focused element and the selection too and was cut on 2026-12-27: that code and
  its tests are in its history, at 8043100db, for a pull request of their own. Tests:
  `eileen-desktop-linux::it::grounding`, on two private buses with fake apps, some of them in a
  process of their own under a name such as `firefox`, `python3.14` or `gnome-shell`, and the unit
  tests of `known`, `process` and `browsers`. `eileen-desktop call` asks it since
  `wp10/amend-desktop-server-linux` ([desktop-server.md](desktop-server.md)). It advances BUILD.md 6.12 acceptance 3 by a piece of
  phase L2, and the item stays open.

What a listing says:

- **An app that is silent.** It stays listed as the last listing found it, with empty titles and its
  private marks, and no window is in front, since the silent app may have come to the front. An app
  that no listing has read yet makes the call `DeadlineExceeded`. The server asks again on that while
  it waits for something, where a list without the app would say that its windows have closed. An app
  that says it has no root, or that does not give every window it is asked for, counts as silent
  too. Only the bus says that an app has gone.
- **How long it takes.** The apps are asked side by side and each has 800 ms for all it is asked,
  from when the registry has named them, so eight silent ones cost what one does. All of it ends
  within four fifths of the call's 5.5 s, which leaves time to answer from memory.
- **Private windows.** AT-SPI2 has no mark for them. A browser's window is private unless its title
  is the browser's own name alone, or ends in a separator and that name, and only Firefox's, Chrome's
  and Chromium's names are known here. So is every window whose app is not known: one whose process
  is not the app itself (`xdg-dbus-proxy`, through which every Flatpak app is on the bus, and
  `python3`, `gjs`, `node`, `java`, `perl` and `ruby`), whose process name is empty then, or one whose
  executable the kernel does not show.
- **Ids.** 53 bits, so that a reader of JSON that keeps numbers as JavaScript does keeps them whole.
  They are a hash of the window's bus name and path, so each process finds the same one, and a
  window keeps its own while it is there. When two windows want the same id, the one listed later
  takes the next free number, which another process may not find for it.
- **Place.** `frame_rect` is empty: a Wayland desktop tells no program where a window is, and GTK 4
  answers 0,0, so a size alone would be read as a window in the corner of the screen.
- **GNOME Shell.** Its stage, which is the whole screen, is not listed. While it has the keyboard, as
  in the overview or a password prompt, no window is in front.
- **X11 apps' title bars.** GNOME draws them in windows of another program, `mutter-x11-frames`, one
  around each app's own. Those are not listed and never in front, and no window is hidden while that
  program is silent.

## Findings for other packages

- **The words of a window list** (WP5). `eileen-desktop`'s `server/words.rs` heads a list "Windows,
  front to back" and gives each window that is not minimized a place. On Linux only the first place
  in the list means anything, and an empty `frame_rect` would read "at 0,0 0x0". Asked of the
  amendment that wires Linux in: say neither when the system does not tell. Settled by
  `wp10/amend-desktop-server-linux` ([desktop-server.md](desktop-server.md)).
- **The list of browsers** (WP5). `app-categories.toml` is in `eileen-desktop`, which depends on
  this crate and on which BUILD.md section 3.1 does not let it depend, so this crate has a list of its
  own, as `eileen-desktop-mac` does. A browser added to one is to be added to all. Both were gone
  through on 2026-12-27 for browsers with a Linux build: Whale and ungoogled-chromium were missing
  here. NAVER's own Linux package is `naver-whale-stable`; that its program is called `whale` was not
  checked on an install.

## Surprises

- **The browser's name at the end of a title is not enough to call the window ordinary.** Firefox's
  private title ends in its name in French, Russian, Ukrainian, Greek, Hebrew and at least fifteen
  more languages, with other words before it. Hence the separator. In Czech even the separator is not
  enough: where the build's name comes without the language's cases, the private title is the Czech
  for private browsing, the dash and the name, so those words are looked for too.
- Chromium joins page and name with an en dash in some languages, Danish among them, so three
  separators count for it. Its private mark comes last in all 81 of its languages.
- The names on the bus are `python3.14` and `gjs-console`, not `python3` and `gjs`: a version at the
  end of the name is left out before it is looked up.
- `mutter-x11-frames` is a GTK program with accessibility on, so its windows carry the X11 apps'
  titles, and each looks `ACTIVE` while the app inside it has the keyboard: the X server tells the
  outer window of that focus too, and GTK takes it for its own. It starts before the X11 apps, so its
  window came first and was named as the one in front [inferred from the source of mutter and GTK,
  not seen on a desktop].
- The bus refuses a connection that waits for too many answers (`LimitsExceeded`): more than 128 where
  its configuration sets no limit, as on the tests' private bus, and 50,000 on Ubuntu's session and
  accessibility buses. An app's 64 windows asked at once are 320 calls, which failed a listing on a
  busy machine only. They are asked eight at a time. That bounds one app's share alone: the apps are
  asked side by side, and 26 of them have 130 calls waiting for their roots, so a desktop with many
  apps relies on the 50,000.

## Decisions to record

- An app that has never answered fails the whole call, and one that stops is told from memory. The
  other ways were to leave it out, which lets a wait for "closed" come true though nothing closed,
  and to fail on any silent app, which lets one hung app hide every window. cua's Linux driver
  ([native.rs](https://github.com/trycua/cua/blob/165cbe026b8a803ef7d2c18e33619deeb204bc33/libs/cua-driver/rust/crates/platform-linux/src/atspi/native.rs),
  MIT, read for ideas only) leaves silent apps out.
- An unknown browser is always private, and so is Edge, whose private title is reported to have its
  mark before its name. The cost is more than a title: the desktop server neither reads a window
  that counts as private, or whose app is not known, nor acts on it. So of these browsers' windows and
  of every Flatpak app's only a line in the list is left, without a title, and for a Flatpak app
  without the app's name.
- D112's words name macOS first and then Windows. Proposed beside them: on Linux the same tools run
  through `eileen-desktop-linux` where the desktop allows them, and refuse where it does not; the
  order is unchanged.

All three are WP10's choices, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Measured, and not yet verified

- On a WSL2 machine (Ubuntu 24.04, 12 cores), debug builds, on 2026-12-27: with eight apps that no
  longer answer, a listing ends inside a test of 1.0 s that also starts them, where one after the
  other would take 6.4 s. The crate's 77 tests take 2.4 s. The tests of the window list passed 20
  times of 20 beside 24 busy loops.
- Each rule above was broken on purpose, 47 breakages in all, and each time a test here failed and
  passed again after: the list is in the pull request's Evidence.
- Read in source on 2026-12-27, not seen on a screen: Firefox's window titles in `mozilla-firefox`
  and `mozilla-l10n/firefox-l10n`, in every language that has them, Chromium's in its 81
  `generated_resources` files, and when GNOME Shell's stage is `ACTIVE` in mutter 50.1
  (`src/backends/meta-stage.c`, `clutter/clutter/clutter-stage.c`).
- Not checked, for want of a GNOME 50 desktop: which windows Ubuntu's own apps, Firefox and Chrome
  show on the bus; whether `ACTIVE` is right for each toolkit; whether a browser's title reaches the
  bus as it is written in its source; whether the shell's stage is there at all; and whether a new
  private Firefox window has the browser's name alone for its title for a moment, before its first
  page, when it would read as ordinary.
- Not found: a browser that is on no list here and has no `browser` in its name; its private windows
  read as any other app's. An app whose tree is not on the bus is not listed at all. Qt, Chromium,
  Electron and Firefox wait for the person to turn accessibility on, and Eileen never does that.
