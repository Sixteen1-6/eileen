#!/bin/bash
# Looks at what comes of the cursor in a letter when a text goes into a field above it. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { [ -x "$T/$1" ] || cc -fobjc-arc -Wno-everything -framework Cocoa -framework ApplicationServices -framework WebKit "trial/$1.m" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
TRIES=target/debug/examples/tries
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }
fill() { cap 30 "$T/fill" "$P" "$@" 2>&1 | cut -c1-900; }
tried() { cap 20 "$TRIES" "$@" 2>&1 | cut -c1-600; }
mine() { # an app of our own: its name, the program and what else it is told
  local name=$1
  mkdir -p "$T/$name.app/Contents/MacOS" "$T/$name.data"; cp "$2" "$T/$name.app/Contents/MacOS/program" || return 1
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.%s</string><key>CFBundleName</key><string>%s</string><key>CFBundleExecutable</key><string>program</string><key>CFBundlePackageType</key><string>APPL</string><key>NSPrincipalClass</key><string>NSApplication</string></dict></plist>' "$name" "$name" > "$T/$name.app/Contents/Info.plist"
  open -n "$T/$name.app" --args "$T/$name.data" $3
  for _ in $(seq 100); do P=$(pgrep -f "$T/$name.app/Contents/MacOS/program" | head -1); [ -n "$P" ] && break; sleep 0.1; done
  J="$T/$name.data/journal"; sleep 2; echo "$name is $P"
}
put() { : > "$J"; tried "$@"; sleep 0.3; sed 's/^/    > /' "$J" | cut -c1-200; }
at() { fill "$1" - cursors | grep -E "focused 1|marked [0-9]+\+[1-9]" | cut -c1-260; }

told_by_both() { # what was asked and what the app wrote down meanwhile, in the order of time
  cat "$T/asked" "$J" | sort -n -s -k1,1 | awk '{ if (!from) from = $1; $1 = sprintf("%6d", $1 - from); print }' | cut -c1-520
}
letter() { # <kind> <in front or behind> <steps>
  build letter; build asks; local name=Letter$RANDOM
  mine "$name" "$T/letter" "$1" > /dev/null; sleep 1; [ "$2" = behind ] && { open -a Calculator; sleep 1.5; }
  echo; echo "--- the letter is the $1 page, its app is $2: $3"
  if [ "$3" = crate ]; then
    cap 20 "$T/asks" "$P" '?' > "$T/asked" 2>&1; told_by_both; : > "$J"
    cap 20 "$TRIES" Letter Edit Subject Lunch 2>&1 | cut -c1-600; sleep 0.5
    cap 20 "$T/asks" "$P" '?xW?' > "$T/asked" 2>&1; told_by_both
  else
    cap 30 "$T/asks" "$P" "$3" > "$T/asked" 2>&1; sleep 0.3; told_by_both
  fi
  kill "$P"; sleep 0.5
}
letters() {
  title "a letter under a field"
  letter whole front '?rSw?vw?Pw?W?Rw?W?xW?'
  letter whole front '?SwvwPW?xW?'
  letter whole front '?rSwvwPRw?W?xW?'
  letter part front '?gSw?vw?Lw?W?Gw?W?xW?'
  letter part front '?rSwvwPw?W?Rw?W?xW?'
  letter part front '?rSwvwLw?Rw?W?xW?'
  letter whole behind '?rSw?vw?Pw?W?Rw?W?xW?'
  letter part behind '?gSw?vw?Lw?W?Gw?W?xW?'
}
crate() {
  title "building"; cargo build -q --locked -p eileen-desktop-mac --example tries 2>&1 | tail -20
  title "a letter under a field, by the crate"; local front
  for front in front behind; do letter whole $front crate; letter part $front crate; done
}
chrome() {
  title "what a field in Chrome names"; build names
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/fields.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; P=$chrome
  build fill; fill - - enhance; sleep 4; cap 20 "$T/names" "$P" plain; cap 20 "$T/names" "$P" rich; kill $chrome; sleep 1
  title "what a field in Safari names"; open -a Safari "$PWD/trial/fields.html"; sleep 8; P=$(pgrep -x Safari | head -1); cap 20 "$T/names" "$P" plain; pkill -x Safari
}
for part in $1; do "$part"; done
title "done"
