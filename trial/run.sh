#!/bin/bash
# Tries what apps do with a text that Eileen puts in, also while the user is in Safari's address field, and the
# tests of windows. It never merges.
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
  local round; for round in 1 2; do title "the tests: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac filling documents bundle words kept reading pressing changing ffi::window 2>&1 | told | tail -60; done
}
mistakes() { title "planted mistakes"; python3 trial/mistakes.py "${MISTAKES:-0of1}"; }
built() { [ -x "$PROGRAM" ] && [ -x "$TRIES" ] || { title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20; cargo build -q --locked -p eileen-desktop-mac --example tries 2>&1 | tail -20; }; }

address() { # filling in Safari's page while the user is in its address field
  built; build fill; build apps; build who; local page="A Page of Fields" hwnd args
  title "a page in Safari that the user has begun to fill in"; open -a Safari "$PWD/trial/named.html"; sleep 8; P=$(pgrep -x Safari | head -1); open -a Calculator; sleep 2
  who 300; tried "$page" Edit plain 12; who 900; heard "$page"; who walk
  hwnd=$(call desktop_windows '{"include_minimized":true}' | grep Safari | head -1 | sed -E 's/^ *hwnd ([0-9]+) .*/\1/'); args='{"hwnd":'$hwnd'}'
  title "the same with the cursor in the address field ($hwnd)"; fill "$page" "smart search field" x fw; sleep 1; apps windows | head -9 | cut -c1-120
  call desktop_tree "$args" > "$T/tree"; wc -l < "$T/tree"; head -12 "$T/tree" | cut -c1-160
  tried "=$hwnd" Edit mail 12; who 900; heard "$page"; who walk; apps fields | grep -E "smart|mine" | cut -c1-200
  title "and with something written there"; fill "$page" "smart search field" exam fv; sleep 1; apps fields | grep smart | cut -c1-200
  tried "=$hwnd" Edit plain 34; who 900; heard "$page"; apps fields | grep -E "smart|mine" | cut -c1-200
  title "and with Safari in front"; open -a Safari; sleep 2; fill "$page" "smart search field" examp fv; sleep 1; tried "=$hwnd" Edit mail 13; who 300; apps fields | grep -E "smart|mine|mail" | cut -c1-200
  title "and moved meanwhile"; call desktop_windows '{"include_minimized":true}' | cut -c1-160; "$PROGRAM" call desktop_window '{"hwnd":'$hwnd',"action":{"move":{"rect":{"x":60,"y":80,"w":900,"h":600}}}}' 2>&1 | cut -c1-200; call desktop_windows '{"include_minimized":true}' | grep Safari | cut -c1-160
  pkill -x Safari; pkill -x Calculator; sleep 1
}

keeps() { # whether an app keeps a text that Eileen has put into it: its name, the item of its menus that makes room for one, the field
  local app=$1 new=$2 field=$3 text="Dear Kim $RANDOM" button
  echo; echo "  ---- $app"; cap 20 open -g -a "$app" 2>/dev/null || { echo "  it is not there"; return; }; sleep 5; P=$(pgrep -x "$app" | head -1); [ -n "$P" ] || { echo "  it does not run"; return; }
  for button in Continue "Get Started" "Not Now" OK; do fill - "$button" press 2>/dev/null | grep "press"; done; sleep 2
  apps menu "$new"; sleep 2.5; apps fields | head -14 | cut -c1-260
  tried "#$P" Edit "$field" "$text"; apps sheet; sleep 1; tried "#$P" Edit "$field" "$text"; sleep 2; tried "#$P" Edit "$field" "$text and Ana"
  sleep 2; echo "  then"; apps holds "$text" | head -4 | cut -c1-260
  apps quit; sleep 1; pgrep -x "$app" > /dev/null && { fill - - sheets; pkill -9 -x "$app"; sleep 1; }
  cap 20 open -g -a "$app"; sleep 6; P=$(pgrep -x "$app" | head -1); echo "  opened again"; apps holds "$text" | head -4 | cut -c1-260; apps all | head -${4:-6} | cut -c1-200; pkill -x "$app"
}
kept() { # which of Apple's apps keep what Eileen puts into them
  built; build fill; build apps; title "which apps keep a text"; open -a Calculator; sleep 1
  keeps Notes "New Note" Note; keeps Stickies "New Note" _NS:153; keeps Contacts "New Card" "Note|ContactCardDetailsView"; keeps Journal "New Entry" "Journal Text" 40; keeps TextEdit New "First Text View"; pkill -x Calculator
}
for part in $1; do "$part"; done
title "done"
