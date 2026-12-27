#!/bin/bash
# Tries how a Mac's apps are found and opened, which windows on other desktops are real ones, and the tests.
# It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
PROGRAM=target/debug/eileen-desktop
TRIES=target/debug/examples/tries
now() { perl -MTime::HiRes=time -e 'printf "%d", time * 1000'; }
call() { cap 25 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }
spaces() { cap 40 "$T/spaces" "$@" 2>&1 | cut -c1-330; }
tried() { cap 40 "$TRIES" "$@" 2>&1 | cut -c1-600; }
pid() { pgrep -x "$1" | head -1; }
launched() { local from; from=$(now); echo "  $1"; call desktop_launch_app "$1" | cut -c1-420; echo "    after $(($(now) - from)) ms"; }

crate() {
  local round; for round in 1 2; do title "the tests: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 2>&1 | told | tail -60; done
  title "the program and the way to open an app"; cargo nextest run --locked --no-fail-fast -p eileen-desktop --test it mac 2>&1 | told | tail -40; cargo nextest run --locked --no-fail-fast -p eileen-supervisor user_launch 2>&1 | told | tail -20
}
mistakes() { title "planted mistakes"; python3 trial/mistakes.py "${MISTAKES:-0of1}"; }

looks() {
  title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20; cargo build -q --locked -p eileen-desktop-mac --example tries 2>&1 | tail -20
  cc -fobjc-arc -Wno-everything -framework Cocoa -framework ApplicationServices trial/spaces.m -o "$T/spaces" || return
  local safari question app path
  echo "one" > "$T/one.txt"; open -a TextEdit "$T/one.txt"; sleep 3; open -a Calculator; sleep 3; spaces set "$(pid Calculator)" AXHidden 1
  "$T/spaces" alert 75 "$T/alert.txt" & "$T/spaces" save 75 "$T/save.txt" & sleep 6; cat "$T/alert.txt" "$T/save.txt" > "$T/own.txt"
  title "an alert and a save panel that their apps wait for, in sight"; spaces all "$T/own.txt" | grep -E "in sight|spaces|SavePanel"; tried windows
  open -a Safari "$PWD/trial/named.html"; sleep 7; safari=$(pid Safari); spaces set "$safari" AXFullScreen 1; sleep 4
  title "and from another desktop"; spaces all "$T/own.txt" | grep -E "in sight|spaces|SavePanel|TextEdit|Calculator|Safari"; tried windows
  title "opening what is open on the other desktop"
  path='{"name":"text edit"}'; launched "$path"; sleep 1; open -a Safari; sleep 3
  path='{"name":"calculator"}'; launched "$path"; sleep 1; open -a Safari; sleep 3; pkill -x Calculator; sleep 2
  path='{"name":"calculator"}'; launched "$path"; sleep 1; open -a Safari; sleep 3; spaces set "$safari" AXFullScreen 0; sleep 4
  title "with Stage Manager"; ps -axo comm | grep -E "WindowManager$"
  defaults write com.apple.WindowManager GloballyEnabled -bool true; sleep 4; open -a Safari "$PWD/trial/named.html"; sleep 4; spaces all | grep -E "in sight|SHOWS"; tried windows
  defaults write com.apple.WindowManager GloballyEnabled -bool false; sleep 3
  for app in TextEdit Calculator Safari; do pkill -x "$app"; done; sleep 3
  title "the apps of this Mac"; tried index
  defaults write -g AppleLanguages '("de-DE", "en-US")'
  title "on a German Mac"; tried index; cap 40 "$TRIES" apps com.apple. 2>&1 | grep -E "alculator|systempref|Notes|finder|Preview |DiskUtility|ActivityM|Safari" | cut -c1-230
  for path in '{"name":"rechner"}' '{"name":"die Aktivitätsanzeige"}' '{"name":"systemeinstellungen"}' '{"name":"vorschau","dry_run":true}' '{"name":"notizen","dry_run":true}'; do launched "$path"; done
  defaults write -g AppleLanguages '("en-US")'
  for app in Calculator "Activity Monitor" "System Settings"; do pkill -x "$app"; done; sleep 3
  title "by the crate"; for app in Calculator Calculator Safari "System Settings" Notes; do tried launch "$app"; done
}
for part in $1; do "$part"; done
title "done"
