#!/bin/bash
# Tries how a Mac's apps are found and opened and which windows are on another desktop, and the tests of windows.
# It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { [ -x "$T/$1" ] || cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices "trial/$1.m" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
PROGRAM=target/debug/eileen-desktop
TRIES=target/debug/examples/tries
now() { perl -MTime::HiRes=time -e 'printf "%d", time * 1000'; }
call() { cap 25 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }
spaces() { build spaces; cap 40 "$T/spaces" "$@" 2>&1 | cut -c1-330; }
tried() { cap 40 "$TRIES" "$@" 2>&1 | cut -c1-600; }
pid() { pgrep -x "$1" | head -1; }

crate() {
  local round; for round in 1 2; do title "the tests: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 2>&1 | told | tail -60; done
  title "the program and the way to open an app"; cargo nextest run --locked --no-fail-fast -p eileen-desktop --test it mac 2>&1 | told | tail -40; cargo nextest run --locked --no-fail-fast -p eileen-supervisor user_launch 2>&1 | told | tail -20
}
mistakes() { title "planted mistakes"; python3 trial/mistakes.py "${MISTAKES:-0of1}"; }
built() { [ -x "$PROGRAM" ] && [ -x "$TRIES" ] || { title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20; cargo build -q --locked -p eileen-desktop-mac --example tries 2>&1 | tail -20; }; }

desks() { # which windows are on which desktops
  built; build spaces; local safari settings
  title "windows at the start"; spaces all; tried windows
  defaults write -g AppleWindowTabbingMode always
  for one in one two three; do echo "$one" > "$T/$one.txt"; done
  open -a TextEdit "$T/one.txt"; sleep 4; open -a TextEdit "$T/two.txt" "$T/three.txt"; sleep 3
  open -a Calculator; sleep 3; spaces set "$(pid Calculator)" AXHidden 1; mkdir -p "$T/shown"; open "$T/shown"; sleep 2
  open -a Safari "$PWD/trial/named.html"; sleep 7; open -a "System Settings"; sleep 4; settings=$(pid "System Settings"); safari=$(pid Safari); spaces set "$settings" AXMinimized 1; open -a Notes; sleep 5; sleep 1
  title "three texts as tabs of one window, one app hidden, one minimized"; spaces all; tried windows; spaces time
  open -a Safari; sleep 2; spaces set "$safari" AXFullScreen 1; sleep 4
  title "with Safari in full-screen mode"; spaces all; tried windows; spaces time
  title "and one minimized, one hidden from there"; spaces set "$(pid Notes)" AXMinimized 1; spaces set "$(pid TextEdit)" AXHidden 1; sleep 3; spaces all; tried windows
  spaces set "$safari" AXFullScreen 0; sleep 4; spaces set "$(pid TextEdit)" AXHidden 0; sleep 2
  title "back again, and Safari's window closed"; spaces close "$safari"; sleep 2; spaces all; tried windows
  title "with Stage Manager"; open -a TextEdit; sleep 1; defaults write com.apple.WindowManager GloballyEnabled -bool true; sleep 4; open -a Safari "$PWD/trial/named.html"; sleep 4; spaces all; tried windows
  defaults write com.apple.WindowManager GloballyEnabled -bool false; sleep 3; defaults delete -g AppleWindowTabbingMode
  for app in TextEdit Calculator Safari "System Settings" Notes; do pkill -x "$app"; done; sleep 2
}

launched() { local from; from=$(now); call desktop_launch_app "$1" | cut -c1-420; echo "    after $(($(now) - from)) ms"; }
opens() { # which apps there are, and what comes of opening one
  built; build spaces; local app path
  title "the apps of this Mac"; tried index; cap 40 "$TRIES" apps "" | cut -c1-230
  title "names in German"; defaults write -g AppleLanguages '("de-DE", "en-US")'; cap 40 "$TRIES" apps com.apple. | grep -E "alculator|systempref|Notes|Music|finder|Preview |DiskUtility|ActivityM" | cut -c1-230; defaults delete -g AppleLanguages
  title "how soon a running app is known"
  spaces open /System/Applications/Calculator.app com.apple.calculator; spaces open /System/Applications/Calculator.app com.apple.calculator; spaces open /System/Applications/TextEdit.app com.apple.TextEdit; spaces open /System/Applications/Notes.app com.apple.Notes; spaces open /Applications/Safari.app com.apple.Safari; spaces open "/System/Applications/Mission Control.app" com.apple.exposelauncher
  for app in Calculator TextEdit Notes Safari; do pkill -x "$app"; done; sleep 3
  title "by the crate"; for app in Calculator Calculator Safari "Google Chrome" "System Settings" Finder Xcode com.apple.Preview Notes; do tried launch "$app"; done
  title "minimized, then hidden"; spaces set "$(pid Calculator)" AXMinimized 1; sleep 2; tried launch Calculator; spaces set "$(pid Calculator)" AXHidden 1; sleep 2; tried launch Calculator
  for app in Calculator TextEdit Notes Safari "System Settings" "Google Chrome" Xcode Preview; do pkill -x "$app"; done; sleep 3
  title "by the program"
  for app in calculator "the text edit app" "calculator app" settings "apple notes" chrome "activity monitor" "mission control" siri; do echo "  $app"; path='{"name":"'$app'"}'; launched "$path"; done
  path='{"name":"calculator","dry_run":true}'; launched "$path"; path='{"name":"xcode","dry_run":true}'; launched "$path"; path='{"name":"utility"}'; launched "$path"; path='{"name":"no such thing"}'; launched "$path"; path='{"name":"preview","wait_main_window_ms":3000}'; launched "$path"
  title "what cannot open"
  mkdir -p "$T/apps"; cp -R /System/Applications/Calculator.app "$T/apps/Broken.app"; rm -rf "$T/apps/Broken.app/Contents/MacOS"; tried path "$T/apps/Broken.app" com.apple.calculator
  osacompile -o "$T/apps/Ends.app" -e 'return 1'; tried path "$T/apps/Ends.app" "$T/apps/Ends.app"
  osacompile -o "$T/apps/Stays.app" -e 'display alert "It stays"'; tried path "$T/apps/Stays.app" "$T/apps/Stays.app"; pkill -f "$T/apps/Stays.app"
  osacompile -o "$T/apps/New.app" -e 'delay 3'; xattr -w com.apple.quarantine "0081;66000000;Safari;11111111-1111-1111-1111-111111111111" "$T/apps/New.app"; tried path "$T/apps/New.app" "$T/apps/New.app"; tried windows | head -12; pgrep -lf CoreServicesUIAgent | cut -c1-200; pkill -x CoreServicesUIAgent
  title "from the front to the back"; tried windows | head -20
}
for part in $1; do "$part"; done
title "done"
