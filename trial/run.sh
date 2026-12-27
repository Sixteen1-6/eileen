#!/bin/bash
# Tries whose the cursor of a page is before and after Eileen fills in a field there, which apps keep documents, what an
# app has from whoever opens it, and the tests of the Mac crate. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
ms() { perl -MTime::HiRes=time -e 'my $t = time() * 1000; printf "%.0f", $t - 1e7 * int($t / 1e7)'; }
build() { [ -x "$T/$1" ] || cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices -framework AudioToolbox -framework WebKit "${2:-trial/$1.m}" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }
parts() { build parts; cap 60 "$T/parts" "$P" "$@"; }
fill() { build fill; cap 30 "$T/fill" "$P" "$@"; }

crate() { local round; for round in 1 2; do title "the Mac crate: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 2>&1 | told | tail -110; done; }
mistakes() { title "planted mistakes"; python3 trial/mistakes.py "${MISTAKES:-0of1}"; }
built() { [ -x "$PROGRAM" ] || { title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20; }; }
program() { built; title "the program's tests"; cargo nextest run --locked --no-fail-fast -p eileen-desktop 'mac::' 2>&1 | told | tail -40; }

number() { call desktop_windows | grep -m1 -F -- "$1" | sed -E 's/^ *hwnd ([0-9]+) .*/\1/'; }
looks() { # how long the first two looks at a window take, and what they have: what its line holds, seconds before
  local name=$1 number args from one two
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do number=$(number "$name"); [ -n "$number" ] && break; sleep 0.5; done
  [ -n "$number" ] || { echo "  $name shows no window"; return; }
  sleep "${2:-0}"; args='{"hwnd":'$number'}'
  from=$(ms); call desktop_tree "$args" > "$T/one"; one=$(($(ms) - from))
  from=$(ms); call desktop_tree "$args" > "$T/two"; two=$(($(ms) - from))
  echo "  $name: $(wc -l < "$T/one") lines in $one ms, then $(wc -l < "$T/two") in $two ms"
  grep -n -A4 -E "Document|more|said yet|hides|Rows out" "$T/one" | cut -c1-200 | head -8
}

mine() { # an app of our own from one of the programs here: its name, the program and what it is given
  local name=$1 program=$2; shift 2
  mkdir -p "$T/$name.app/Contents/MacOS" "$T/$name.data"
  [ -x "$T/$name.app/Contents/MacOS/program" ] || cp "$program" "$T/$name.app/Contents/MacOS/program" || return 1
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.%s</string><key>CFBundleName</key><string>%s</string><key>CFBundleExecutable</key><string>program</string><key>CFBundlePackageType</key><string>APPL</string><key>NSPrincipalClass</key><string>NSApplication</string></dict></plist>' "$name" "$name" > "$T/$name.app/Contents/Info.plist"
  rm -f "$T/$name.data"/*; : > "$T/$name.data/open"; open -n "$T/$name.app" --args "$T/$name.data" "$@"
  for _ in $(seq 100); do P=$(pgrep -f "$T/$name.app/Contents/MacOS/program" | head -1); [ -n "$P" ] && break; sleep 0.1; done
  J="$T/$name.data/journal"; : >> "$J"; echo "$name is $P"; sleep 2
}
TRIES=target/debug/examples/tries
tried() { cap 20 "$TRIES" "$@" 2>&1 | cut -c1-600; }
tries() { [ -x "$TRIES" ] || { title "building the program that fills in"; cargo build -q --locked -p eileen-desktop-mac --example tries 2>&1 | tail -20; }; }
who() { build who; cap 30 "$T/who" "$P" "$@"; }
heard() { fill "$1" log says | cut -c1-900; }
wiped() { fill "$1" clear press > /dev/null; sleep 0.3; }

nobody() { sed -e 's/A Page of Fields/A Page of Nobody/' -e "/getElementById('mine').focus/d" -e "/setSelectionRange/d" trial/named.html > "$T/nobody.html"; }
in_pages() { # the same steps in each browser, with two of its windows open: the one where the user is in a field, and one where nobody is
  local mine=$1 none=$2
  parts windows
  echo "  -- the first time, in the window behind"; who 600; tried "$mine" Edit plain 12; who 900; heard "$mine"; who walk
  echo "  -- once more"; tried "$mine" Edit mail 12; tried "$mine" Edit number "a lot"; who 0; heard "$mine"
  echo "  -- where nobody is, in the window in front"; tried "$none" Edit plain 12; who 900; heard "$none"; tried "$none" Edit number "a lot"; tried "$none" Edit refuses 12; heard "$none"; who walk
}
cursors() { # whose the cursor of a page is, before and after Eileen fills in a field there
  tries; build who; build fill; build parts; nobody
  title "pages in Safari"; open -a Safari "$PWD/trial/named.html"; sleep 7; P=$(pgrep -x Safari | head -1); who 0
  open -a Safari "$T/nobody.html"; sleep 4; open -a Calculator; sleep 1.5; in_pages "A Page of Fields" "A Page of Nobody"
  title "with the cursor in Safari's address field"; fill "A Page of Nobody" "smart search field" "example" fw; who 0; tried "A Page of Nobody" Edit mail 12; who 900; heard "A Page of Nobody"
  title "in the page again, with Safari in front"; open -a Safari; sleep 2; who 600; tried "A Page of Nobody" Edit controlled 12; who 600; heard "A Page of Nobody"; pkill -x Safari; pkill -x Calculator; sleep 1
  title "pages in Chrome"; local program="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
  "$program" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/named.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; P=$chrome
  cap 10 "$program" --user-data-dir="$T/chrome" --new-window "file://$T/nobody.html" > /dev/null 2>&1; sleep 4
  fill - - enhance; sleep 4; open -a Calculator; sleep 1.5; in_pages "A Page of Fields" "A Page of Nobody"; kill $chrome; sleep 1
  title "a page in Firefox"; program=/Applications/Firefox.app/Contents/MacOS/firefox
  [ -x "$program" ] && { mkdir -p "$T/firefox"; "$program" --profile "$T/firefox" --no-remote "file://$PWD/trial/named.html" > /dev/null 2>&1 & local firefox=$!; sleep 12; P=$firefox; who 0; fill - - enhance; sleep 3; open -a Calculator; sleep 1.5; parts windows; who 300; tried "A Page of Fields" Edit plain 12; tried "A Page of Fields" Edit plain 13; who 600; heard "A Page of Fields"; kill $firefox; }
  pkill -x Calculator; sleep 1
}
documents() { # which apps keep documents, by what they say of themselves and by their menus
  build documents; title "what apps say that they open"; cap 60 "$T/documents" types
  title "what their menus have to do with documents"; local app
  for app in TextEdit Notes Stickies "Script Editor" Mail Messages Calendar Reminders Contacts Preview Safari Freeform Journal; do
    cap 15 open -g -a "$app" 2>/dev/null || { echo "  $app is not there"; continue; }; sleep 3; P=$(pgrep -x "$app" | head -1); [ -n "$P" ] || { echo "  $app does not run"; continue; }
    echo "  $app:"; cap 20 "$T/documents" menu "$P"; pkill -x "$app"
  done
}
bundle() { # an app that writes down what it has: its path
  mkdir -p "$1/Contents/MacOS"; cp "$T/shows" "$1/Contents/MacOS/shows"; local name; name=$(basename "$1" .app)
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.trial.%s</string><key>CFBundleExecutable</key><string>shows</string><key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/></dict></plist>' "$name" > "$1/Contents/Info.plist"
}
has() { sed -E -e 's/^([A-Z_]*(TOKEN|SECRET|KEY)[A-Z_]*)=.*/\1=(something)/' "$1.says" 2>/dev/null | sort | cut -c1-150; }
opened() { # what an app has from whoever opens it, and what is no app
  build shows; title "what an app has from whoever opens it"; local way; for way in nothing shell cua system; do bundle "$T/env/$way.app"; done
  launchctl setenv EILEEN_TEST yes
  env -i /usr/bin/open -a "$T/env/nothing.app"; echo "  with nothing: $?"
  EILEEN_SECRET=hers /usr/bin/open -a "$T/env/shell.app"; echo "  with all that this shell has: $?"
  env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL=/bin/zsh PATH=/usr/bin:/bin:/usr/sbin:/sbin TMPDIR="$TMPDIR" LANG=en_US.UTF-8 /usr/bin/open -a "$T/env/cua.app"; echo "  with cua's list: $?"
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Label</key><string>dev.eileen.trial.opens</string><key>ProgramArguments</key><array><string>/usr/bin/open</string><string>-a</string><string>%s</string></array><key>RunAtLoad</key><true/></dict></plist>' "$T/env/system.app" > "$T/opens.plist"
  launchctl bootstrap "gui/$(id -u)" "$T/opens.plist"; echo "  from the system itself: $?"; sleep 5
  for way in nothing system; do echo "  -- $way"; has "$T/env/$way.app" | sed 's/^/    /'; done
  for way in shell cua system; do echo "  -- what $way has and nothing has not, by name"; comm -13 <(has "$T/env/nothing.app" | cut -d= -f1 | sort -u) <(has "$T/env/$way.app" | cut -d= -f1 | sort -u) | tr '\n' ' '; echo; done
  echo "  -- what nothing has and the system's has not"; comm -23 <(has "$T/env/nothing.app" | cut -d= -f1 | sort -u) <(has "$T/env/system.app" | cut -d= -f1 | sort -u) | tr '\n' ' '; echo
  launchctl unsetenv EILEEN_TEST; launchctl bootout "gui/$(id -u)/dev.eileen.trial.opens" 2>/dev/null
  title "what is no app"; mkdir -p "$T/Folder"; printf '#!/bin/sh\ntouch "%s/ran"\n' "$T" > "$T/Script.command"; chmod +x "$T/Script.command"; echo words > "$T/Words.txt"
  local what said; for what in Script.command Folder Words.txt None.app; do said=$(cap 20 env -i /usr/bin/open -a "$T/$what" 2>&1); echo "  $what: $? $said"; done; sleep 1; [ -e "$T/ran" ] && echo "  the script ran"
  title "opening one of the system's"; local from; for _ in 1 2; do from=$(ms); env -i /usr/bin/open -a /System/Applications/Calculator.app; echo "  over with $? after $(($(ms) - from)) ms"; sleep 2; done; pkill -x Calculator
  title "the tests of opening an app"; local round; for round in 1 2; do cargo nextest run --locked --no-fail-fast -p eileen-supervisor user_launch 2>&1 | told | tail -60; done
}
for part in $1; do "$part"; done
title "done"
