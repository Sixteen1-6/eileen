#!/bin/bash
# Tries what apps do with a text that Eileen puts in, what Safari's window has while the user is in its address field,
# and the tests of filling in and of opening an app. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { [ -x "$T/$1" ] || cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices -framework AudioToolbox -framework WebKit "trial/$1.m" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }
fill() { build fill; cap 30 "$T/fill" "$P" "$@"; }
apps() { build apps; cap 60 "$T/apps" "$P" "$@"; }
who() { build who; cap 30 "$T/who" "$P" "$@"; }
TRIES=target/debug/examples/tries
tried() { cap 20 "$TRIES" "$@" 2>&1 | cut -c1-600; }
heard() { fill "$1" log says | cut -c1-900; }

crate() {
  local round; for round in 1 2; do title "filling in and pressing: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac filling documents bundle process words kept reading pressing 2>&1 | told | tail -60; done
  for round in 1 2; do title "opening an app: $round"; cargo nextest run --locked --no-fail-fast -p eileen-supervisor user_launch 2>&1 | told | tail -40; done
}
mistakes() { title "planted mistakes"; python3 trial/mistakes.py "${MISTAKES:-0of1}"; }
built() { [ -x "$PROGRAM" ] && [ -x "$TRIES" ] || { title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20; cargo build -q --locked -p eileen-desktop-mac --example tries 2>&1 | tail -20; }; }

address() { # what is in Safari's window while the user is in its address field
  built; build fill; build apps; build who; local page="A Page of Fields" hwnd args
  title "a page in Safari that the user has begun to fill in"; open -a Safari "$PWD/trial/named.html"; sleep 8; P=$(pgrep -x Safari | head -1); open -a Calculator; sleep 2
  who 300; tried "$page" Edit plain 12; who 900; heard "$page"; who walk; tried "$page" Edit tall "Dear Kim"; tried "$page" Edit rich "Dear Kim"; heard "$page"; who walk
  title "the same with the cursor in the address field"; apps windows; fill "$page" "smart search field" x fw; echo "  -- then"; apps windows
  call desktop_windows '{"include_minimized":true}' | cut -c1-200
  for hwnd in $(call desktop_windows '{"include_minimized":true}' | grep Safari | sed -E 's/^ *hwnd ([0-9]+) .*/\1/'); do
    args='{"hwnd":'$hwnd'}'; echo "  -- hwnd $hwnd"; call desktop_tree "$args" > "$T/tree"; wc -l < "$T/tree"; head -14 "$T/tree" | cut -c1-160; tried "=$hwnd" Edit mail 12
  done
  who 600; heard "$page"; who walk
  title "and with Safari in front"; open -a Safari; sleep 2; apps windows; tried "$page" Edit mail 13; who 300; pkill -x Safari; pkill -x Calculator; sleep 1
}

keeps() { # whether an app keeps a text that was put into it: its name, the item of its menus that makes room for one, the field
  local app=$1 new=$2 text="Dear Kim $RANDOM" button field
  echo; echo "  ---- $app"; cap 20 open -g -a "$app" 2>/dev/null || { echo "  it is not there"; return; }; sleep 5; P=$(pgrep -x "$app" | head -1); [ -n "$P" ] || { echo "  it does not run"; return; }
  for button in Continue "Get Started" "Not Now" OK; do fill - "$button" press 2>/dev/null | grep "press"; done; sleep 2
  apps menu "$new"; sleep 2.5; apps fields | head -14 | cut -c1-260
  for field in "#AXTextArea" "#AXTextField"; do fill - "$field" "$text" fKvVb > "$T/filled"; cut -c1-420 "$T/filled"; grep -q "f=0" "$T/filled" && break; done
  sleep 2; echo "  then"; apps holds "$text" | head -4 | cut -c1-260
  apps quit; sleep 1; pgrep -x "$app" > /dev/null && { fill - - sheets; pkill -9 -x "$app"; sleep 1; }
  cap 20 open -g -a "$app"; sleep 5; P=$(pgrep -x "$app" | head -1); echo "  opened again"; apps holds "$text" | head -4 | cut -c1-260; apps fields | head -5 | cut -c1-200; pkill -x "$app"
}
kept() { # which of Apple's apps keep what is put into them
  build fill; build apps; title "which apps keep a text"; open -a Calculator; sleep 1
  keeps TextEdit New; keeps Notes "New Note"; keeps Stickies "New Note"; keeps Reminders "New Reminder"; keeps Contacts "New Card"; keeps Calendar "New Event"; keeps "Script Editor" New; keeps Journal "New Entry"; keeps Freeform "New Board"; pkill -x Calculator
}
for part in $1; do "$part"; done
title "done"
