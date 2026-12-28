# wp10/amend-desktop-server-linux

## Progress

- `wp10/amend-desktop-server-linux` (amendment, on #94): `eileen-desktop` takes
  `eileen-desktop-linux` under a Linux target table, and its `backend::setup` makes the server's
  parts from `eileen_desktop_linux::system`, one connection for all of them. So `eileen-desktop call`
  answers on Linux: `desktop_windows`, `desktop_state` and waiting for a window work as far as #94
  goes, and every other tool refuses with the reason. A window whose frame is empty is told without a
  place or a screen, on any system, and a list in which no window has a place says "in no particular
  order". The guard knows the programs that ask for a password on Linux, and `app-categories.toml`
  its terminals, system tools, and mail and chat apps. The desktop lane has zenity, whose window the
  program lists there. Tests: `eileen-desktop::it::linux`, `server::tests::look`, `guard::tests`,
  `categories::tests` and `eileen-desktop-linux::session::linux_session`. It advances BUILD.md 6.12
  acceptance 3 by a piece of phase L2, and the item stays open.
- **Only the command line asks it.** `eileen run` serves its models no desktop tool on any system
  yet: `core_tools` is `jobs_dispatch` and `jobs_control`, the desktop sidecar has no client, and
  `eileen-desktop` without a subcommand still says that it is not built.

## Findings for other packages

- **What the desktop tools say of themselves** (WP5). `specs.rs` describes the list of windows
  as front to back, with where each is. Neither is so on Linux, and most of the ten tools can only
  refuse there. Whoever connects the sidecar to `eileen run` should offer only what the system can
  serve, and settle the words then.
- **An unknown front window reads as none** (WP5). `desktop_state` says "No window is in front." also
  when an app that does not answer keeps the front window unknown. The server reads the mark in the
  list and never calls `foreground`, which would say so.
- **KDE's System Settings cannot be listed** (WP5). Its program is `systemsettings`, the name that
  `app-categories.toml` reads from Windows' `SystemSettings.exe`, which is no system tool there. It
  needs an entry for one system alone, or an app id from the platform.
- **Browsers by their Linux names** (WP5). `app-categories.toml` lacks some of them, such as
  Epiphany's. `eileen-desktop-linux` has a list of its own for private windows, so no title is shown
  for want of it.

## Surprises

- `pinentry-gnome3` draws no window: it asks through the system prompter, which is GNOME Shell or
  `gcr-prompter`. The terminal ones draw none either. Of those that Ubuntu 26.04 packages, only the
  GTK 2, Qt, FLTK and X2Go ones do. The EFL, TQt, Qt 4 and Qt 5 ones, which it does not package, do too.
- KDE's polkit agent and lock screen make themselves non-dumpable
  ([agent](https://invent.kde.org/plasma/polkit-kde-agent-1/-/blob/v6.6.4/main.cpp),
  [lock screen](https://invent.kde.org/plasma/kscreenlocker/-/blob/v6.6.4/greeter/main.cpp)), so
  `/proc/<pid>/exe` cannot be read and their name is their `comm`, cut to 15 bytes. The guard has
  `polkit-kde-auth` and `kscreenlocker_g` for them. A rule for the first 15 bytes of every name would
  take `gnome-flashback`, a whole desktop, for its polkit agent.
- GTK 4 puts its windows on the accessibility bus whether or not accessibility is turned on, so the
  lane needs no setting for zenity to be listed.
- weston's headless backend has no seat. zenity's window is listed there and not marked as in front.

## Decisions to record

- On Linux the same tools run through `eileen-desktop-linux`, where the desktop allows them, and
  refuse where it does not. The order in D112, macOS and then Windows, is unchanged.
- `gnome-shell` is not in the guard's list. No press is made while a window of a listed program
  shows, and the shell's stage is there as long as the session is, so listing it would refuse every
  press. #94 does not list the stage, and has nothing in front while the shell has the keyboard. The
  pull request that brings presses is to list the stage only while it is active, and settle this then.
- A program is in the guard's list only if its own source or its package in Ubuntu 26.04 shows both
  its name and that its windows ask for a password. The package contents of 26.04 were searched for
  names with `polkit`, `policykit`, `askpass`, `pinentry` and `prompter`. A prompt with another name
  may be missing, and so may one that a desktop's shell draws itself. The password fields of apps are
  not in the list. Of the prompts that the search found, these were left out:
  - `x11-ssh-askpass`, which is for X11 alone and not on the accessibility bus;
  - what draws no window of its own: `pinentry-gnome3`, `pinentry-curses`, `pinentry-tty`,
    `gcr-ssh-askpass`, `gcr4-ssh-askpass`, Lomiri's polkit agent (a notification), and the prompts for a
    disk at start;
  - what runs as another program: the scripts `backintime-askpass`, `cockpit-askpass`,
    `git-gui--askpass`, `kwalletaskpass`, `mew-pinentry`, `pinentry-kwallet`, `pssh-askpass` and
    `ssh-askpass-noinput`, and `far2l_askpass`, a link to `far2l`;
  - `evolution-user-prompter`, which asks whether to trust a certificate and not for a password.
- Of the lock screens only KDE's is in the list. The others were not looked at one by one.
- An app that runs in Python or gjs cannot be named by its process, so Terminator, Guake and Ubuntu's
  Software & Updates are in no category. Input to them is to be refused anyway: their app is not known
  (#94).
- `system` answers the desktop and the input together, since BUILD.md section 3.1 lets
  `eileen-desktop` depend on this crate and not on `eileen-dbus-linux`, whose bridge both need.

These are WP10's choices, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Measured, and not yet verified

- On a WSL2 machine (Ubuntu 24.04), on 2026-12-28, in a headless weston session with zenity 4.0.1 and
  GTK 4.14.5: `eileen-desktop call desktop_windows` answered in 16 ms with a debug build, one app on
  the bus. The desktop lane has zenity 4.2.1 on Ubuntu 26.04.
- Not checked on a real desktop: anything here. The names of programs come from their sources and
  packages, not from windows on a bus.

### The first look on a real Ubuntu desktop

Reading only: nothing is pressed, typed or changed. Nobody has taken these steps. Each command was
run as it stands here on 2026-12-28 in the weston session above, but for `pkexec true`, which was not
run. `look.sh` found no shell there. Given `zenity` for the shell's name (`bash look.sh 3 zenity`) it
only ever showed `active=0`. The apps, the browsers, the shell and the prompts were not there. The
lists show window titles, so close what is private first, and keep the finding and not the list.

1. Build the program, in the repository: `cargo xtask test -p eileen-desktop`.
2. Open Files, Text Editor, Firefox, Chrome and a Flatpak app, then run
   `./target/debug/eileen-desktop call desktop_windows`. Each window should be there once, with no
   place and no screen, under "Windows, in no particular order". Note which apps are missing.
3. Open a private window in each browser and list again. No title of a private window may show.
4. Run `./target/debug/eileen-desktop call desktop_state '{"detail":"full"}'`. The terminal should be
   the one in front.
5. Read `gsettings get org.gnome.desktop.interface toolkit-accessibility`. If the person wants to, they
   turn Screen Reader on in Settings, under Accessibility, open the apps again, repeat steps 2 to 4,
   and turn it off. Eileen never does it.
6. Save the script below as `look.sh` and run `bash look.sh`. For 30 seconds it reads whether each
   window of the shell is active. In that time open the overview, then a password prompt (`pkexec true`
   in a second terminal, then Cancel), and lock the screen on a second run. If the shell has no
   window here, or it is not `active=1` at those moments, no press may be built on it.

```sh
a=$(gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
  --method org.a11y.Bus.GetAddress | cut -d"'" -f2)
ask() { gdbus call --address "$a" --dest "$1" --object-path "$2" --method "org.a11y.atspi.Accessible.$3"; }
name() { gdbus call --address "$a" --dest "$1" --object-path "$2" \
  --method org.freedesktop.DBus.Properties.Get org.a11y.atspi.Accessible Name; }
children() { ask "$1" "$2" GetChildren | grep -o "(['\"]:[^)]*)" | tr -d "(,)'\"" | sed 's/objectpath //'; }
root=/org/a11y/atspi/accessible/root
for second in $(seq "${1:-30}"); do
  children org.a11y.atspi.Registry $root | while read -r app path; do
    [ "$(name "$app" "$path")" = "(<'${2:-gnome-shell}'>,)" ] || continue
    children "$app" "$path" | while read -r _ window; do
      word=$(ask "$app" "$window" GetState | grep -o '[0-9]\+' | sed -n 2p)
      echo "$second $window active=$((word >> 1 & 1))"
    done
  done
  sleep 1
done
```
