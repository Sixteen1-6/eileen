#!/bin/bash
# Tries what a Mac shows of pages that come late or sleep, of long lists and of alerts, and the tests of the Mac
# crate. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
ms() { perl -MTime::HiRes=time -e 'my $t = time() * 1000; printf "%.0f", $t - 1e7 * int($t / 1e7)'; }
build() { [ -x "$T/$1" ] || cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices -framework WebKit "trial/$1.m" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }
parts() { cap 40 "$T/parts" "$P" "$@"; }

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
  rm -f "$T/$name.data"/*; open -n "$T/$name.app" --args "$T/$name.data" "$@"
  for _ in $(seq 100); do [ -s "$T/$name.data/pid" ] && break; sleep 0.1; done
  P=$(cat "$T/$name.data/pid"); J="$T/$name.data/journal"; : >> "$J"; echo "$name is $P"
}
shelf() { build parts; build shelf; mine Shelf "$T/shelf" "$@"; }
order() { echo "$*" >> "$T/Shelf.data/orders"; sleep "${WAIT:-1}"; }
heard() { sed 's/^/    > /' "$J"; : > "$J"; }

hollow() { # large parts that hold nothing
  built; title "views of our own"; shelf page:60,60,400,250 late:500,60,400,250 never:60,350,400,250 blank:500,350,400,250 empty:300,200,300,200
  parts hollow 5000; kill "$P"; sleep 0.5
  title "a page that comes after 3 s"; shelf late:100,100,500,300; looks '"late"'; kill "$P"; sleep 0.5
  title "a page that never comes"; shelf never:100,100,500,300; looks '"never"'; kill "$P"; sleep 0.5
  title "Safari's own page at its start"; open -a Safari; sleep 5; P=$(pgrep -x Safari | head -1); parts hollow 1500; looks Safari
  python3 -c 'import socket, time
server = socket.create_server(("127.0.0.1", 8123)); held = []
while True: held.append(server.accept())' & local server=$!
  local page; for page in about:blank "file://$PWD/trial/page.html" "http://127.0.0.1:8123/"; do
    title "Safari with $(basename "$page")"; open -a Safari "$page"; sleep 3; P=$(pgrep -x Safari | head -1); parts hollow 1500; looks Safari
  done
  kill $server; pkill -x Safari; sleep 1
  local app; for app in Mail Maps Books News Music "App Store" Tips Dictionary Freeform; do
    title "$app"; open -a "$app" 2>&1 | cut -c1-120; sleep 5; P=$(pgrep -x "$app" | head -1); [ -n "$P" ] || { echo "  does not run"; continue; }
    parts hollow 1500; kill "$P"; sleep 0.5
  done
}
asleep() { # a page whose process macOS has put to sleep
  built; build parts; title "a page that nobody has seen for long, and nobody has read"; defaults write dev.eileen.Shelf DebugWebProcessSuspensionDelay -int 3
  shelf page:100,100,500,300 cover:80,80,540,340; sleep 10; ps -axo pid,state,etime,command | grep "WebKit.WebContent" | grep -v grep | cut -c1-90; looks '"page"'
  parts hollow 1000; title "now it is seen"; order front page; parts hollow 1000; looks '"page"'
  title "covered again"; order front cover; sleep 9; parts hollow 500; looks '"page"'; kill "$P"; sleep 0.5
  title "read first, then covered"; shelf cover:80,80,540,340 page:100,100,500,300; sleep 1; looks '"page"'; order front cover; sleep 9; parts hollow 500; looks '"page"'; kill "$P"
  defaults delete dev.eileen.Shelf DebugWebProcessSuspensionDelay
}
rows() { # how many rows a list says that it has, and which ones choosing leaves chosen
  built; build parts; title "a table with 200,000 rows and a collection of 5,000"; shelf table:60,60,400,300 tiles:500,60,450,300; sleep 1; parts rows; order scroll 1000; parts rows; order scroll 199990; parts rows; looks '"table"'; looks '"tiles"'
  title "choosing several, one after the other"; heard; parts choose s 1 3 3 5; heard; parts choose r 2 4; heard; parts choose sr 1 3 5; heard; kill "$P"
  title "the Finder's views"; mkdir -p "$T/many"; local n view; for n in $(seq 500); do : > "$T/many/File $n.txt"; done
  for view in icnv Nlsv clmv glyv; do
    defaults write com.apple.finder FXPreferredViewStyle -string $view; pkill -x Finder; sleep 3; open "$T/many"; sleep 3; P=$(pgrep -x Finder | head -1); echo "$view"; parts rows; looks '"many"'
    [ $view = Nlsv ] && parts choose s 1 3 && parts choose r 2 4
  done
}
hidden() { # an alert that its app keeps out of its list of windows
  build fill; built; title "an alert that its app does not list"; shelf hidden:100,100,300,200; sleep 1; parts windows
  cap 20 "$T/fill" "$P" hidden Ask press; sleep 1; parts windows; call desktop_windows | grep -F Shelf | cut -c1-140; cap 20 "$T/fill" "$P" hidden Save press; sleep 1; heard; kill -9 "$P"
}
N=0
put() { # puts a text that is new each time: window, field, steps
  N=$((N + 1)); : > "$J"; cap 20 "$T/fill" "$P" "$1" "$2" "new$N" "$3"; sleep 0.2; heard
}
paged() { put - "$1" "$2"; cap 20 "$T/fill" "$P" - log says; cap 20 "$T/fill" "$P" - clear press > /dev/null; sleep 0.2; }
keys() { # whether a field has the keys as soon as it has been given them, and still has them after the text
  build fill; build fields; mine Fields "$T/fields"; sleep 1.5; title "AppKit, with the Finder in front"; open -a Finder; sleep 1; : > "$J"
  local field; for field in plain live search combo tokens long; do put Fields $field fkvkbk; done; put Another there fkvkbk; kill "$P"
  title "building the SwiftUI app"; cap 300 swiftc -parse-as-library -O trial/Fields.swift -o "$T/swiftfields" 2>&1 | tail -5
  mine SwiftFields "$T/swiftfields"; sleep 1.5; title "SwiftUI"; open -a Finder; sleep 1; for field in name tall long town; do put "Swift Fields" $field fkvkbk; done; kill "$P"
  title "a page in Safari"; open -a Safari "file://$PWD/trial/fields.html"; sleep 6; open -a Finder; sleep 1; P=$(pgrep -x Safari | head -1); J="$T/nothing"; : > "$J"
  cap 20 "$T/fill" "$P" - log says; sleep 1; for field in plain controlled refuses mail tall rich; do paged $field fkvkbk; done; pkill -x Safari; sleep 1
}
chrome() {
  build fill; title "a page in Chrome, with the Finder in front"
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/fields.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; P=$chrome
  cap 20 "$T/fill" "$P" - - enhance; sleep 5; open -a Finder; sleep 1; J="$T/nothing"; : > "$J"; cap 20 "$T/fill" "$P" - log says; local field steps
  for field in plain controlled refuses mail tall rich; do for steps in v fkvkbk fasb; do paged $field $steps; done; done; kill $chrome; sleep 1
}
for part in $1; do "$part"; done
title "done"
