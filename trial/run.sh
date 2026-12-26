#!/bin/bash
# Tries the program and the reader of windows on a hosted Mac. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
ms() { perl -MTime::HiRes=time -e 'my $t = time() * 1000; printf "%.0f", $t - 1e7 * int($t / 1e7)'; }
build() { cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices -framework ScreenCaptureKit -framework CoreMedia "$1" -o "$T/$2" || echo "$2 does not build"; }
for one in tree front controls area watch; do build "trial/$one.m" $one; done
build crates/eileen-desktop/tests/it/mac/window.m window
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }

free_area() { # is the program's free area the one that others see, and when does it change
  title "the free area while an app comes and goes"
  "$T/area" 9 & local watch=$!; sleep 1
  sleep 7 | "$T/window" > "$T/number" & local round; for round in 1 2 3 4; do
    while [ ! -s "$T/number" ]; do sleep 0.05; done
    echo "  $(ms) round $round"; echo "  $(call desktop_window "{\"hwnd\":$(cat "$T/number"),\"action\":\"maximize\"}")"
    echo "  $(ms) by another: $("$T/area"), by osascript: $(osascript -l JavaScript -e "ObjC.import('AppKit'); const s = \$.NSScreen.screens.objectAtIndex(0); const {origin, size} = s.visibleFrame; \`\${origin.x},\${s.frame.size.height - origin.y - size.height} \${size.width}x\${size.height}\`")"
    call desktop_window "{\"hwnd\":$(cat "$T/number"),\"action\":\"restore\"}"; sleep 0.8
  done; wait $watch; defaults read com.apple.dock tilesize
}

film() { # one film and how it ends: "$1" says how, the rest starts it
  local how=$1; shift
  if "$T/watch" now; then echo "  still watched before it"; killall replayd; sleep 3; "$T/watch" now && { echo "  and after a new replayd"; return 1; }; fi
  "$T/watch" ask 5000 > "$T/seen" & local watch=$!
  "$@" > "$T/film.log" 2>&1 & local film=$! _
  for _ in $(seq 400); do "$T/watch" now && break; sleep 0.01; done
  echo "  $(ms) $how: ends now"
  case $how in kill) kill -9 $film ;; late) sleep 1.5; kill -9 $film ;; int) kill -INT $film ;; late-int) sleep 1.5; kill -INT $film ;; term) kill $film ;; self) ;; esac
  wait $watch; grep watched: "$T/seen" | tr '\n' ' '; echo; "$T/watch" now && echo "  STILL WATCHED"
  kill -9 $film 2>/dev/null; wait $film 2>/dev/null; rm -f "$T/one.mov"
}
films() {
  title "films that end"; local round how
  for round in 1 2 3; do for how in kill late int late-int term; do film $how /usr/sbin/screencapture -x -V 30 "$T/one.mov"; done; done
  title "streams that end"
  for round in 1 2 3; do film self "$T/watch" screen 600; for how in kill late term; do film $how "$T/watch" screen 9000; done; done
  for _ in $(seq 20); do "$T/watch" now || break; sleep 1; done; "$T/watch" now && { echo "still watched"; killall replayd; sleep 4; "$T/watch" now && echo "and after a new replayd"; }
}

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
  local line number; line=$(call desktop_windows | grep -m1 -F "$1 "); number=$(sed -E 's/^hwnd ([0-9]+) .*/\1/' <<< "$line")
  title "$line" | cut -c1-200; [ -n "$number" ] || { call desktop_windows | cut -c1-160; return; }
  local from=$(ms); call desktop_tree "{\"hwnd\":$number}" > "$T/shown"; echo "  in $(($(ms) - from)) ms, $(wc -l < "$T/shown") lines"
  from=$(ms); call desktop_tree "{\"hwnd\":$number}" > /dev/null; echo "  again in $(($(ms) - from)) ms"
  head -"$2" "$T/shown" | cut -c1-170; tail -2 "$T/shown" | cut -c1-300
}
reader() {
  mine Controls "$T/controls" 20000; shown Controls 200; cap 60 "$T/tree" "$P" 0 tables | grep -v "^    " | cut -c1-420
  title "its scroll bars"; cap 60 "$T/tree" "$P" 0 show 3000 4 | grep -A5 ScrollBar | head -14 | cut -c1-260; kill "$P"
  title "building the SwiftUI app"; cap 300 swiftc -parse-as-library -O trial/Controls.swift -o "$T/swiftcontrols" 2>&1 | tail -5
  mine SwiftControls "$T/swiftcontrols"; shown SwiftControls 130
  title "what a field of SwiftUI hears"; open -a Finder; sleep 1; : > "$J"
  try set.AXFocused AXTextField "Your name" yes; try set.AXValue AXTextField "Your name" Ada; try do AXTextField Ada AXConfirm
  try set.AXSelectedText AXTextField Ada Grace; try do AXTextField Ada AXConfirm; try set.AXFocused AXTextField Ada no
  title "the same while its app is in front"; open "$T/SwiftControls.app"; sleep 1.5; "$T/front" who
  try set.AXFocused AXTextField Ada yes; try set.AXValue AXTextField Ada Ruth; try do AXTextField Ruth AXConfirm; try set.AXSelectedText AXTextField Ruth Grace; try do AXTextField Ruth AXConfirm
  cap 60 "$T/tree" "$P" 0 show 400 40 | grep TextField | cut -c1-200; kill "$P"
  printf 'One line.\nAnother line.\n' > "$T/note.txt"; local name
  open /System/Library/PrivateFrameworks; open -a TextEdit "$T/note.txt"; for name in Calculator "Activity Monitor" "Font Book" Dictionary Notes; do open -a "$name"; done; sleep 7
  shown Finder 40; shown TextEdit 30; shown Calculator 50; shown '"Activity Monitor"' 30; shown '"Font Book"' 30; shown Dictionary 30; shown Notes 30
  for name in TextEdit Calculator "Activity Monitor" "Font Book" Dictionary Notes; do pkill -x "$name"; done
  open -a Safari "file://$PWD/trial/page.html"; sleep 6; shown Safari 60; pkill -x Safari
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/page.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; shown '"Google Chrome"' 40; kill $chrome
}
panes() { # what the window of System Settings says on a page that guards something, and on one below it
  title "the pages of System Settings"; local page
  for page in com.apple.settings.PrivacySecurity.extension "com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility" "com.apple.preference.security?Privacy_Accessibility" "com.apple.preference.security?Privacy_AllFiles" com.apple.Touch-ID-Settings.extension com.apple.Users-Groups-Settings.extension com.apple.Lock-Screen-Settings.extension com.apple.LoginItems-Settings.extension com.apple.Sharing-Settings.extension com.apple.Appearance-Settings.extension; do
    open "x-apple.systempreferences:$page"; sleep 2.5; echo "  $page: $(call desktop_windows | grep -F "System Settings" | cut -c1-150)"
    P=$(pgrep -x "System Settings"); cap 20 "$T/tree" "$P" 0 show 900 60 | grep -E "^ *Row .*Selected=1" -A4 | grep StaticText | cut -c1-160 | head -2
  done; shown '"System Settings"' 70; pkill -x "System Settings"
  title "the question about Accessibility"; find /System/Library -maxdepth 9 -name "universalAccessAuthWarn*" 2>/dev/null | head -3
}
for part in $1; do "$part"; done
title "done"
