#!/bin/bash
# Tries the program and the reader of windows on a hosted Mac. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
ms() { perl -MTime::HiRes=time -e 'my $t = time() * 1000; printf "%.0f", $t - 1e7 * int($t / 1e7)'; }
build() { cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices "$1" -o "$T/$2" || echo "$2 does not build"; }
for one in tree front controls; do build "trial/$one.m" $one; done
build crates/eileen-desktop/tests/it/mac/window.m window
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }

tests() { local round; for round in 1 2; do title "the tests of the Mac crate: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 2>&1 | told | tail -90; done
  for round in 1 2 3; do title "the program's tests: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop 'mac::' 2>&1 | told | tail -40; done; }

mine() { # an app of our own from one of the programs here: its name, the program and what it is given
  local name=$1 program=$2; shift 2
  mkdir -p "$T/$name.app/Contents/MacOS" "$T/$name.data"
  cp "$program" "$T/$name.app/Contents/MacOS/program" || return 1
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.%s</string><key>CFBundleName</key><string>%s</string><key>CFBundleExecutable</key><string>program</string><key>CFBundlePackageType</key><string>APPL</string><key>NSPrincipalClass</key><string>NSApplication</string></dict></plist>' "$name" "$name" > "$T/$name.app/Contents/Info.plist"
  rm -f "$T/$name.data/pid"; open -n "$T/$name.app" --args "$T/$name.data" "$@"
  for _ in $(seq 100); do [ -s "$T/$name.data/pid" ] && break; sleep 0.1; done
  P=$(cat "$T/$name.data/pid"); J="$T/$name.data/journal"; echo "$name is $P"; sleep 1
}
try() { cap 60 "$T/tree" "$P" 0 "$@"; sleep 0.2; sed 's/^/    > /' "$J"; : > "$J"; }
shown() { # an app's first window as the program shows it: how the list names the app, and how many lines
  local line number; line=$(call desktop_windows | grep -m1 -F "$1 "); number=$(sed -E 's/^ *hwnd ([0-9]+) .*/\1/' <<< "$line")
  title "$line" | cut -c1-200; [ -n "$number" ] || { call desktop_windows | cut -c1-160; return; }
  # The bash of a Mac takes braces in quotes inside "$( )" apart, so the arguments have a name of their own.
  local from args; args='{"hwnd":'$number'}'
  from=$(ms); call desktop_tree "$args" > "$T/shown"; echo "  in $(($(ms) - from)) ms, $(wc -l < "$T/shown") lines"
  from=$(ms); call desktop_tree "$args" > /dev/null; echo "  again in $(($(ms) - from)) ms"
  head -"$2" "$T/shown" | cut -c1-170; tail -2 "$T/shown" | cut -c1-300
  args='{"hwnd":'$number',"action":{"snap":{"zone":"left"}}}'; echo "  $(call desktop_window "$args")"
  args='{"hwnd":'$number',"action":"maximize"}'; echo "  $(call desktop_window "$args")"
  args='{"hwnd":'$number',"action":"restore"}'; echo "  $(call desktop_window "$args")"
}
reader() {
  mine Controls "$T/controls" 20000; shown Controls 200; cap 60 "$T/tree" "$P" 0 tables | grep -v "^    " | cut -c1-420
  title "its scroll bars"; cap 60 "$T/tree" "$P" 0 show 3000 4 | grep -A5 ScrollBar | head -14 | cut -c1-260; kill "$P"
  title "building the SwiftUI app"; cap 300 swiftc -parse-as-library -O trial/Controls.swift -o "$T/swiftcontrols" 2>&1 | tail -5
  mine SwiftControls "$T/swiftcontrols"; shown SwiftControls 130
  cap 60 "$T/tree" "$P" 0 tables | grep -v "^    " | cut -c1-420; kill "$P"
  printf 'One line.\nAnother line.\n' > "$T/note.txt"; local name
  open /System/Library/PrivateFrameworks; open -a TextEdit "$T/note.txt"; for name in Calculator "Activity Monitor" "Font Book" Dictionary Notes; do open -a "$name"; done; sleep 7
  shown Finder 60; shown TextEdit 40; shown Calculator 60
  P=$(pgrep -x Calculator); title "Calculator's buttons, pressed"; local key; for key in 7 8 9; do cap 20 "$T/tree" "$P" 0 do AXButton "$key" AXPress; done
  cap 20 "$T/tree" "$P" 0 show 300 60 | cut -c1-260
  shown '"Activity Monitor"' 30; shown '"Font Book"' 30; shown Dictionary 30; shown Notes 30
  for name in TextEdit Calculator "Activity Monitor" "Font Book" Dictionary Notes; do pkill -x "$name"; done
  open -a Safari "file://$PWD/trial/page.html"; sleep 6; shown Safari 60; pkill -x Safari
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/page.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; shown '"Google Chrome"' 60
  title "Chrome after it was asked for its page"; cap 20 "$T/tree" $chrome 0 enhance AXManualAccessibility yes
  for _ in 1 2 3 4 5 6 7 8; do echo "  $(ms)"; cap 20 "$T/tree" $chrome 0 once 4000; sleep 0.5; done; shown '"Google Chrome"' 120; kill $chrome
}
settings() { # what is in the window of System Settings on three of its pages
  local page; for page in com.apple.Appearance-Settings.extension com.apple.settings.PrivacySecurity.extension com.apple.Sound-Settings.extension; do
    open "x-apple.systempreferences:$page"; sleep 3; shown '"System Settings"' 80
  done; pkill -x "System Settings"
}
for part in $1; do "$part"; done
title "done"
