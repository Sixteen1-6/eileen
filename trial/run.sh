#!/bin/bash
# Runs the tests of the crate, of the program and of the way an app is opened, and fills in fields of Safari, Chrome,
# AppKit and SwiftUI. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { [ -x "$T/$1" ] || cc -fobjc-arc -Wno-everything -framework Cocoa -framework ApplicationServices "trial/$1.m" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
TRIES=target/debug/examples/tries
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }
fill() { cap 30 "$T/fill" "$P" "$@" 2>&1 | cut -c1-900; }
tried() { cap 20 "$TRIES" "$@" 2>&1 | cut -c1-600; }
mine() { # an app of our own: its name and the program
  local name=$1
  mkdir -p "$T/$name.app/Contents/MacOS" "$T/$name.data"; cp "$2" "$T/$name.app/Contents/MacOS/program" || return 1
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.%s</string><key>CFBundleName</key><string>%s</string><key>CFBundleExecutable</key><string>program</string><key>CFBundlePackageType</key><string>APPL</string><key>NSPrincipalClass</key><string>NSApplication</string></dict></plist>' "$name" "$name" > "$T/$name.app/Contents/Info.plist"
  open -n "$T/$name.app" --args "$T/$name.data"
  for _ in $(seq 100); do P=$(pgrep -f "$T/$name.app/Contents/MacOS/program" | head -1); [ -n "$P" ] && break; sleep 0.1; done
  J="$T/$name.data/journal"; sleep 2; echo "$name is $P"
}
put() { : > "$J"; tried "$@"; sleep 0.3; sed 's/^/    > /' "$J" | cut -c1-200; }
at() { fill "$1" - cursors | grep -E "focused 1|marked [0-9]+\+[1-9]" | cut -c1-260; }

crate() {
  local round; for round in 1 2; do title "the tests: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 2>&1 | told | tail -70; done
  title "the program and the way to open an app"; cargo nextest run --locked --no-fail-fast -p eileen-desktop --test it mac 2>&1 | told | tail -40; cargo nextest run --locked --no-fail-fast -p eileen-supervisor user_launch 2>&1 | told | tail -20
}
mistakes() { title "planted mistakes"; python3 trial/mistakes.py 0of1; }

appkit() {
  build fields; mine Fields "$T/fields"; local field front
  for front in Calculator "$T/Fields.app"; do
    open -a "$front" 2>/dev/null || open "$front"; sleep 2; title "AppKit, with $(basename "$front") in front"; at Fields
    for field in plain ends bound live search combo tokens; do put Fields Edit $field "new$RANDOM"; put Fields ComboBox $field "new$RANDOM" | grep -v "no ComboBox" | grep -v "^    "; done
    put Fields Edit number 42; put Fields Edit number "a lot"; put Fields Edit plain ""; put Fields Edit long "Dear Kim"; at Fields
    put Another Edit there "new$RANDOM"; at Another; at Fields
  done
  title "what the window itself does with the cursor"; fill Fields - cursors | head -9; fill Fields "#AXWindow" - f; at Fields; put Fields Edit plain "new$RANDOM"; at Fields; fill Fields plain - f; fill Fields "#AXWindow" - f; at Fields
  kill "$P"; sleep 1
}
swiftui() {
  title "building the SwiftUI app"; cap 300 swiftc -parse-as-library -O trial/Fields.swift -o "$T/swiftfields" 2>&1 | tail -5
  mine SwiftFields "$T/swiftfields"; local field; open -a Calculator; sleep 1.5; title "SwiftUI, with Calculator in front"; fill "Swift Fields" - cursors
  for field in name town; do put "Swift Fields" Edit $field "new$RANDOM"; done; put "Swift Fields" Edit count 42; put "Swift Fields" Edit count abc; put "Swift Fields" Edit tall "new$RANDOM"; put "Swift Fields" Edit long "Dear Kim"; at "Swift Fields"
  kill "$P"; sleep 1
}
J="$T/nothing"; : > "$J"
W="A Page of Fields"
filled() { # what comes of a text in a field of the page, what the page heard, and where its cursor is
  tried "$W" Edit "$1" "$2"; fill - cursors | grep -E " '(mine|$1)' " | cut -c1-200; [ -n "$3" ] || { fill - log says; fill - clear press > /dev/null; sleep 0.2; fill - mine - fm > /dev/null; sleep 0.3; }
}
page() {
  local nth
  for nth in 1 2; do filled plain "4$RANDOM" no; filled mail "4$RANDOM" no; done; filled mail "" no; filled plain ""; filled plain 12; filled controlled 12; filled refuses 12; filled number 12; filled number abc; filled tall 12; filled rich 12
}
clings() {
  title "in a page that takes the cursor back every 4 ms"; fill - hold press; sleep 0.5; local nth
  for nth in 1 2 3; do filled plain "5$nth" no; filled mail "6$nth" no; done; fill - hold press > /dev/null; fill - log says | tail -c 300
}
safari() {
  title "a page in Safari, with Calculator in front"; open -a Safari "$PWD/trial/fields.html"; sleep 8; open -a Calculator; sleep 1.5; P=$(pgrep -x Safari | head -1)
  fill - log says; sleep 1.5; page; fill - mail 4 X; fill - mine - fm; fill - plain 7 X; fill - plain 8 x; fill - mail "" X; clings
  title "with the cursor in the address field"; fill - "smart search field" exam fv; sleep 1; filled plain 77 no; filled mail 78 no; fill - log says; fill - cursors | grep -E "smart|mine" | cut -c1-200
  title "with Safari in front"; open -a Safari; sleep 2; fill - mine - fm; page; fill - "smart search field" exam fv; sleep 1; filled plain 79 no; fill - cursors | grep -E "smart|mine" | cut -c1-200
  pkill -x Safari; sleep 1
}
chrome() {
  title "a page in Chrome, with Calculator in front"
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/fields.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; P=$chrome
  W="#$P"; fill - - enhance; sleep 4; open -a Calculator; sleep 1.5; fill - log says; page; clings; kill $chrome; sleep 1
}
looks() {
  title "building"; cargo build -q --locked -p eileen-desktop-mac --example tries 2>&1 | tail -20; build fill
  appkit; swiftui; safari; pkill -x Calculator
}
for part in $1; do "$part"; done
title "done"
