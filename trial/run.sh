#!/bin/bash
# Tries the program and the reader of windows on a hosted Mac. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
ms() { perl -MTime::HiRes=time -e 'my $t = time() * 1000; printf "%.0f", $t - 1e7 * int($t / 1e7)'; }
build() { cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices "$1" -o "$T/$2" || echo "$2 does not build"; }
for one in tree front modal; do build "trial/$one.m" $one; done
build crates/eileen-desktop/tests/it/mac/window.m window
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }

crate() { local round; for round in 1 2; do title "pressing, in the Mac crate: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 'pressing' 'reading' 2>&1 | told | tail -60; done; }
tests() { local round; for round in 1 2 3; do title "the program's tests: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop 'mac::' 2>&1 | told | tail -40; done; }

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
raw() { cap 60 "$T/tree" "$P" 0 show "$1" 60 | cut -c1-230; }
moves() { # what a row or a button of a real app does while its app is behind: a title before and after
  local app=$1; shift
  named "$app"; cap 20 "$T/tree" "$P" 0 "$@"; sleep 1.2; named "$app"
}
named() { call desktop_windows | grep -F "$1 " | cut -c1-140; }
safari() {
  open -a Safari "file://$PWD/trial/page.html"; sleep 6; P=$(pgrep -x Safari); shown Safari 60; shown Safari 60; sleep 2; shown Safari 80
  title "Safari as it says of itself"; raw 90
  title "the same after it was asked for more"; cap 20 "$T/tree" "$P" 0 enhance AXEnhancedUserInterface yes; sleep 3; raw 90; shown Safari 80; cap 60 "$T/tree" "$P" 0 chains 1500; pkill -x Safari
}
chrome() {
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/page.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; P=$chrome
  title "Chrome is asked for its page, and left alone for three seconds"; cap 20 "$T/tree" "$P" 0 enhance AXEnhancedUserInterface yes
  sleep 3; echo "  $(ms)"; cap 20 "$T/tree" "$P" 0 once 4000; echo "  $(ms)"; shown '"Google Chrome"' 130
  title "a button of the page, pressed"; moves '"Google Chrome"' do AXButton "Send it" AXPress
  cap 60 "$T/tree" "$P" 0 chains 1500
  title "a tick, a link, and a tab of the page"; for one in "do AXCheckBox agree AXPress" "do AXLink docs-link AXPress"; do cap 20 "$T/tree" "$P" 0 $one; done
  title "its windows glide now"; local round; for round in 1 2 3; do local args; args='{"hwnd":'$(call desktop_windows | grep -m1 -F '"Google Chrome"' | sed -E 's/^ *hwnd ([0-9]+) .*/\1/')',"action":{"snap":{"zone":"'$([ $round = 2 ] && echo right || echo left)'"}}}'; echo "  $(ms) $(call desktop_window "$args") $(ms)"; done
  kill $chrome; sleep 1
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/page.html" > /dev/null 2>&1 & chrome=$!; sleep 9; P=$chrome
  title "Chrome again, asked and then looked at every half second"; cap 20 "$T/tree" "$P" 0 enhance AXEnhancedUserInterface yes
  for _ in 1 2 3 4 5 6 7 8 9 10; do echo "  $(ms)"; cap 20 "$T/tree" "$P" 0 once 4000 | cut -c1-120; sleep 0.5; done; kill $chrome
}
rows() { # rows and switches of real apps while another app is in front
  open /System/Library/PrivateFrameworks; sleep 2; open "x-apple.systempreferences:com.apple.Appearance-Settings.extension"; sleep 3
  P=$(pgrep -x Finder); title "a row of Finder's sidebar, selected"; open -a "System Settings"; sleep 1; "$T/front"
  moves Finder set.AXSelected AXRow Applications yes; "$T/front"
  title "the same, pressed"; moves Finder do AXRow Documents AXPress; moves Finder do AXStaticText Desktop AXPress
  title "a file of its window, selected"; cap 20 "$T/tree" "$P" 0 set.AXSelected AXImage AACCore.framework yes
  P=$(pgrep -x "System Settings"); open -a Finder; sleep 1; "$T/front"
  title "a page of System Settings, by its row"; moves '"System Settings"' set.AXSelected AXRow Sound yes; moves '"System Settings"' set.AXSelected AXRow General yes; "$T/front"
  title "a button that leads on, and Back"; moves '"System Settings"' do AXButton About AXPress; moves '"System Settings"' do AXButton Back AXPress; raw 40
  title "a switch"; moves '"System Settings"' set.AXSelected AXRow Sound yes; cap 20 "$T/tree" "$P" 0 do AXCheckBox "Play user interface sound effects" AXPress; cap 20 "$T/tree" "$P" 0 do AXCheckBox "Play user interface sound effects" AXPress
  title "what opens a menu"; cap 20 "$T/tree" "$P" 0 do AXPopUpButton "Alert sound" AXPress; sleep 0.3; cap 20 "$T/tree" "$P" 0 show 300 60 | grep -A12 -F "Alert sound" | cut -c1-200 | head -40
  title "an item of it"; cap 20 "$T/tree" "$P" 0 do AXMenuItem Funk AXPress; sleep 0.5; cap 20 "$T/tree" "$P" 0 show 300 60 | grep -F "Alert sound" | cut -c1-200; "$T/front"
  pkill -x "System Settings"
}
number() { call desktop_windows | grep -m1 -F "\"$1\"" | sed -E 's/^ *hwnd ([0-9]+) .*/\1/'; }
in_window() { local of=$1; shift; cap 20 "$T/tree" "$P" "$(number "$of")" "$@"; sleep 0.3; sed 's/^/    > /' "$J"; : > "$J"; }
asks() { # what a press does behind a question, and what an app says of its windows then
  mine Modal "$T/modal"; title "a press behind a sheet"
  in_window Blocked do AXButton Sheet AXPress; sleep 1; cap 20 "$T/tree" "$P" 0 questions; call desktop_windows | grep -F "Modal " | cut -c1-150
  in_window Blocked show 40 14 | cut -c1-200; in_window Blocked do AXButton Behind AXPress; in_window Blocked do AXButton "In The Sheet" AXPress; in_window Blocked chains 400
  in_window Blocked do AXButton End AXPress; sleep 0.7; cap 20 "$T/tree" "$P" 0 questions
  title "behind an alert"; in_window Blocked do AXButton Alert AXPress; cap 20 "$T/tree" "$P" 0 questions; call desktop_windows | grep -F "Modal " | cut -c1-150
  in_window Blocked do AXButton Behind AXPress; cap 20 "$T/tree" "$P" 0 show 30 20 | cut -c1-200; cap 20 "$T/tree" "$P" 0 do AXButton No AXPress; sleep 0.5; sed 's/^/    > /' "$J"; : > "$J"
  title "a save panel in a sheet"; in_window Blocked do AXButton "Save In Sheet" AXPress; sleep 2; cap 20 "$T/tree" "$P" 0 questions; in_window Blocked chains 400
  in_window Blocked show 90 12 | cut -c1-170; in_window Blocked do AXButton Cancel AXPress; sleep 1
  title "a save panel of its own"; in_window Blocked do AXButton "Save As" AXPress; sleep 1; cap 20 "$T/tree" "$P" 0 questions; call desktop_windows | grep -F "Modal " | cut -c1-150
  cap 20 "$T/tree" "$P" 0 chains 400; cap 20 "$T/tree" "$P" 0 do AXButton Cancel AXPress; sleep 1; sed 's/^/    > /' "$J"; : > "$J"
  title "a popover"; in_window Blocked do AXButton Popover AXPress; sleep 0.7; cap 20 "$T/tree" "$P" 0 questions; in_window Blocked show 40 20 | cut -c1-170; in_window Blocked do AXButton "In The Popover" AXPress; in_window Blocked chains 400
  title "a menu"; in_window Blocked do AXPopUpButton Red AXPress; in_window Blocked show 40 20 | grep -A8 PopUp | cut -c1-170; in_window Blocked do AXMenuItem Green AXPress; in_window Blocked show 40 20 | grep -A8 PopUp | cut -c1-170
  title "one that ends its app"; in_window Blocked do AXButton Bye AXPress
}
holders() { # whether what is in real windows leads up to them, and what is left of a page that is gone
  open /System/Library/PrivateFrameworks; sleep 2; P=$(pgrep -x Finder); title "Finder"; cap 60 "$T/tree" "$P" 0 chains 1500
  local app; for app in Calculator TextEdit Notes "Font Book" "Activity Monitor" Dictionary; do open -a "$app"; sleep 3; P=$(pgrep -x "$app"); title "$app"; cap 60 "$T/tree" "$P" 0 chains 1500; pkill -x "$app"; done
  open "x-apple.systempreferences:com.apple.Sound-Settings.extension"; sleep 3; P=$(pgrep -x "System Settings"); title "System Settings"; cap 60 "$T/tree" "$P" 0 chains 1500
  cap 60 "$T/tree" "$P" 0 keep 1.5 AXRow General; cap 60 "$T/tree" "$P" 0 keep 1.5 AXRow Sound; pkill -x "System Settings"
  P=$(pgrep -x Finder); title "Finder shows another folder"; cap 60 "$T/tree" "$P" 0 keep 1.5 AXRow Applications
}
for part in $1; do "$part"; done
title "done"
