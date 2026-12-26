#!/bin/bash
# Tries what an app hears of a text that is put into its fields, and the tests of the Mac crate. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
ms() { perl -MTime::HiRes=time -e 'my $t = time() * 1000; printf "%.0f", $t - 1e7 * int($t / 1e7)'; }
build() { cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices "trial/$1.m" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }

crate() { local round; for round in 1 2; do title "the Mac crate: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 2>&1 | told | tail -90; done; }
built() { [ -x "$PROGRAM" ] || { title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20; }; }
program() { built; title "the program's tests"; cargo nextest run --locked --no-fail-fast -p eileen-desktop 'mac::' 2>&1 | told | tail -40; }

number() { call desktop_windows | grep -m1 -F "$1 " | sed -E 's/^ *hwnd ([0-9]+) .*/\1/'; }
looks() { # how long the first two looks at an app's first window take, and what they have
  local name=$1 number args from one two; shift
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do number=$(number "$name"); [ -n "$number" ] && break; sleep 0.5; done
  [ -n "$number" ] || { echo "$name shows no window"; return; }
  sleep "${1:-2}"; args='{"hwnd":'$number'}'
  from=$(ms); call desktop_tree "$args" > "$T/one"; one=$(($(ms) - from))
  from=$(ms); call desktop_tree "$args" > "$T/two"; two=$(($(ms) - from))
  echo "$name: $(wc -l < "$T/one") lines in $one ms, then $(wc -l < "$T/two") in $two ms; $(grep -c click "$T/one") to press, $(grep -c ' set' "$T/one") to fill in"
}
first() { built; title "the program's first look at Safari's page"; open -a Safari "file://$PWD/trial/page.html"; looks Safari 4; grep -n -A4 Document "$T/one" | cut -c1-120; pkill -x Safari; sleep 2; }

mine() { # an app of our own from one of the programs here: its name, the program and what it is given
  local name=$1 program=$2; shift 2
  mkdir -p "$T/$name.app/Contents/MacOS" "$T/$name.data"
  cp "$program" "$T/$name.app/Contents/MacOS/program" || return 1
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.%s</string><key>CFBundleName</key><string>%s</string><key>CFBundleExecutable</key><string>program</string><key>CFBundlePackageType</key><string>APPL</string><key>NSPrincipalClass</key><string>NSApplication</string></dict></plist>' "$name" "$name" > "$T/$name.app/Contents/Info.plist"
  rm -f "$T/$name.data/pid"; open -n "$T/$name.app" --args "$T/$name.data" "$@"
  for _ in $(seq 100); do [ -s "$T/$name.data/pid" ] && break; sleep 0.1; done
  P=$(cat "$T/$name.data/pid"); J="$T/$name.data/journal"; echo "$name is $P"; sleep 1.5
}
N=0
put() { # puts a text that is new each time: window, field, text, steps
  local text=$3; if [ "$text" = new ]; then N=$((N + 1)); text="new$N"; fi
  : > "$J"; cap 20 "$T/fill" "$P" "$1" "$2" "$text" "$4"; sleep 0.2; sed 's/^/    > /' "$J"
}
appkit() {
  build fill; build fields; mine Fields "$T/fields"; local field steps
  title "AppKit, with the Finder in front"; open -a Finder; sleep 1; cat "$J"
  for field in plain ends bound live search combo tokens long; do for steps in v fvb fasb fvcb; do put Fields $field new $steps; done; done
  for steps in v fvb fasb; do put Fields number 42 $steps; put Fields number 7 v; done; put Fields number abc fvb; put Fields number 500 fasb; put Fields number 12 fvb
  put Fields combo Plum fvb; put Fields slider 55 v; put Fields stepper 6 v; put Fields plain "" fvb; put Fields plain new fvb; put Fields plain "" fasb
  put Fields plain new fvu; put Fields plain new fvwr
  title "a field of the app's other window"; put Fields mine new fr; for steps in v fvb fasb; do put Another there new $steps; done
  title "with its app in front"; open "$T/Fields.app"; sleep 1.5; put Fields mine new fr; for field in plain bound; do for steps in v fvb fasb; do put Fields $field new $steps; done; done; put Another there new fvb; put Another there new fasb
  kill "$P"
}
swiftui() {
  build fill; title "building the SwiftUI app"; cap 300 swiftc -parse-as-library -O trial/Fields.swift -o "$T/swiftfields" 2>&1 | tail -5
  mine SwiftFields "$T/swiftfields"; local field steps
  title "SwiftUI, with the Finder in front"; open -a Finder; sleep 1; cat "$J"
  for field in name tall long town; do for steps in v fvb fasb fvcb; do put "Swift Fields" $field new $steps; done; done
  for steps in v fvb fasb fvcb; do put "Swift Fields" count 42 $steps; put "Swift Fields" count 7 fvcb; done
  put "Swift Fields" slider 55 v; put "Swift Fields" stepper 6 v
  title "with its app in front"; open "$T/SwiftFields.app"; sleep 1.5; for field in name count; do for steps in v fvb fasb; do put "Swift Fields" $field 1$RANDOM $steps; done; done
  kill "$P"
}
J="$T/nothing"; : > "$J"
paged() { # the same with what a page has heard
  put - "$1" "$2" "$3"; cap 20 "$T/fill" "$P" - log says; cap 20 "$T/fill" "$P" - clear press > /dev/null; sleep 0.2
}
page() {
  local field steps
  for field in plain controlled refuses mail tall rich; do for steps in v fvb fasb; do paged $field new $steps; done; done
  paged plain new fvcb; for steps in v fvb fasb; do paged number 42 $steps; paged number 3 fvb; done
  paged range 7 v; paged range 2 fvb; paged date 2026-12-31 fvb; paged choice Green v
}
safari() {
  build fill; title "a page in Safari, with the Finder in front"; open -a Safari "file://$PWD/trial/fields.html"; sleep 6; open -a Finder; sleep 1; P=$(pgrep -x Safari | head -1)
  cap 20 "$T/fill" "$P" - log says; sleep 1; cap 20 "$T/fill" "$P" - log says; page; pkill -x Safari; sleep 1
}
chrome() {
  build fill; title "a page in Chrome, with the Finder in front"
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/fields.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; P=$chrome
  osascript -l JavaScript -e "ObjC.import('ApplicationServices'); const app = \$.AXUIElementCreateApplication($P); \$.AXUIElementSetAttributeValue(app, 'AXEnhancedUserInterface', true)"
  sleep 4; open -a Finder; sleep 1; cap 20 "$T/fill" "$P" - log says; page; kill $chrome; sleep 1
}
rows() { call desktop_tree '{"hwnd":'"$1"'}' | wc -l; }
real() { # what real apps make of a text in their search fields and names
  build fill; built; title "real apps"; local number
  open "x-apple.systempreferences:com.apple.Appearance-Settings.extension"; sleep 3; open -a Finder; sleep 1; P=$(pgrep -x "System Settings"); number=$(number '"System Settings"')
  echo "  $(rows "$number") lines"; for one in "Sound v" "Sound fv" "Network fas"; do set -- $one; cap 20 "$T/fill" "$P" - Search "$1" "$2"; sleep 1.5; echo "  $(rows "$number") lines"; call desktop_tree '{"hwnd":'"$number"'}' | sed -n 1,14p | cut -c1-110; done; pkill -x "System Settings"
  open -a "Font Book"; sleep 3; open -a Finder; sleep 1; P=$(pgrep -x "Font Book"); number=$(number '"Font Book"'); echo "  $(rows "$number") lines"
  for one in "Helvetica v" "Courier fv" "Times fas"; do set -- $one; cap 20 "$T/fill" "$P" - Search "$1" "$2"; sleep 1; echo "  $(rows "$number") lines"; done; pkill -x "Font Book"
  open -a Safari "file://$PWD/trial/page.html"; sleep 5; open -a Finder; sleep 1; P=$(pgrep -x Safari | head -1)
  for steps in v fv; do cap 20 "$T/fill" "$P" - WEB_BROWSER_ADDRESS_AND_SEARCH_FIELD "https://example.com/$steps" $steps; sleep 1; call desktop_windows | grep -F Safari | cut -c1-120; done; pkill -x Safari
}
for part in $1; do "$part"; done
title "done"
