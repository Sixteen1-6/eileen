#!/bin/bash
# Tries the Mac crate on a hosted Mac, plants mistakes in it, and shows it real browsers. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { # a program and the frameworks that it needs
  local name=$1; shift
  cc -fobjc-arc -Wno-deprecated-declarations -framework AppKit -framework ApplicationServices -framework CoreAudio -framework AudioToolbox -framework CoreServices "$@" -o "$T/$name" "trial/$name.m" || exit 1
}
build probe; build fixture; build front
probe() { cap 20 "$T/probe" "$@"; }
sw_vers | tr '\n' ' '; echo; probe
E=target/debug/eileen-desktop
make_ours() { [ -x "$E" ] && return; title "building eileen-desktop"; cargo build -q -p eileen-desktop --locked 2>&1 | tail -20; ls -la "$E"; }
told() { cap 20 "$E" call desktop_windows '{"include_minimized":true}' 2>&1 | python3 -I trial/told.py "$@"; }
tests() { cargo nextest run -p eileen-desktop-mac --locked --no-fail-fast "$@" 2>&1 | grep -v -E "^ *(Compiling|Downloaded|Downloading)"; }

ours() {
  title "the tests of the Mac crate"; tests -E 'not test(/how_long/)' | tail -200
  local round
  for round in 2 3; do title "once more: $round"; tests -E 'not test(/how_long/)' | grep -E "^ *(FAIL|TIMEOUT|SIG|SLOW|LEAK)|panicked|left:|right:|Summary" | cut -c1-260 | head -40; done
  title "how long each change takes"; tests --no-capture -E 'test(/how_long/)' | grep -E "^  [a-z]|panicked|Summary" | cut -c1-200
}

begin() { # an app of our own, by this name
  local name=$1
  mkdir -p "$T/$name.app/Contents/MacOS"
  cp "$T/fixture" "$T/$name.app/Contents/MacOS/fixture"
  cat > "$T/$name.app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.eileen.$name</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleExecutable</key><string>fixture</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
  O="$T/$name.orders"; : > "$O"
  open -n "$T/$name.app" --args "$O"
  for _ in $(seq 50); do [ -s "$O.pid" ] && break; sleep 0.1; done
  P=$(cat "$O.pid"); echo "$name is $P"
}
tell() { local app=$1; shift; echo "$*" >> "$T/$app.orders"; }
number() { probe state "$(cat "$T/$1.orders.pid")" | grep "'$2'" | sed 's/.*window \([0-9]*\).*/\1/' | head -1; }
following() { "$T/probe" follow "$1" "$2" "$3" & F=$!; sleep 0.5; }

threads() { # how long it takes to come forward, by the thread that asks
  begin Own; local own=$P
  begin Other; local other=$P
  tell Own open One 100 300 400 240; tell Own open Two 200 260 400 240; sleep 0.5
  tell Other open Far 300 200 400 300; sleep 1
  local one two far how where round
  one=$(number Own One); two=$(number Own Two); far=$(number Other Far)
  for round in 1 2; do for where in "" thread loop; do for how in plain ignoring carbon; do
    title "$how, ${where:-the first thread}, round $round"
    cap 20 "$T/front" "$other" "$far" ignoring > /dev/null; sleep 0.5
    cap 20 "$T/front" "$own" "$one" "$how" $where; sleep 0.5
    cap 20 "$T/front" "$own" "$two" "$how" $where; sleep 0.5
  done; done; done
  tell Own quit; tell Other quit; sleep 0.5
}

mistakes() { title "planted mistakes, $1"; RUSTFLAGS="--cap-lints warn" python3 -I trial/mistakes.py "$1"; }

for one in $1; do case $one in
  ours) ours ;;
  threads) threads ;;
  mistakes*) mistakes "${one#mistakes}" ;;
esac; done
title "done"
