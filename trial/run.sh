#!/bin/bash
# Tries the Mac crate on a hosted Mac, plants mistakes in it, and shows it real browsers. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { # a program and the frameworks that it needs
  local name=$1; shift
  cc -fobjc-arc -Wno-deprecated-declarations -framework AppKit -framework ApplicationServices -framework CoreAudio -framework AudioToolbox -framework CoreServices -framework AVFoundation "$@" -o "$T/$name" "trial/$name.m" || exit 1
}
build probe; build fixture; build front; build mic
probe() { cap 20 "$T/probe" "$@"; }
sw_vers | tr '\n' ' '; echo; probe
E=target/debug/eileen-desktop
make_ours() { [ -x "$E" ] && return; title "building eileen-desktop"; cargo build -q -p eileen-desktop --locked 2>&1 | tail -20; ls -la "$E"; }
told() { cap 20 "$E" call desktop_windows '{"include_minimized":true}' 2>&1 | python3 -I trial/told.py "$@"; }
tests() { cargo nextest run -p eileen-desktop-mac --locked --no-fail-fast "$@" 2>&1 | grep -v -E "^ *(Compiling|Downloaded|Downloading)"; }

ours() {
  title "the tests of the Mac crate"; tests -E 'not test(/how_long/) and not test(/microphone/)' | tail -200
  local round
  for round in 2 3; do title "once more: $round"; tests -E 'not test(/how_long/) and not test(/microphone/)' | grep -E "^ *(FAIL|TIMEOUT|SIG|SLOW|LEAK)|panicked|left:|right:|Summary|^ *(now|state) " | cut -c1-260 | head -60; done
  title "how long each change takes"; tests --no-capture -E 'test(/how_long/)' | grep -E "^  [a-z]|panicked|Summary" | cut -c1-200
}

mic() { # which programs use the microphone, and whether a test may open it here
  title "the microphone at rest"; cap 20 "$T/mic" list
  ls /System/Library/PrivateFrameworks/CoreSpeech.framework/ /System/Library/PrivateFrameworks/CoreSpeech.framework/Versions/A 2>&1 | head -30
  codesign -dv /System/Library/PrivateFrameworks/CoreSpeech.framework/corespeechd 2>&1 | grep -E "Identifier|No such"
  codesign -dv /System/Library/PrivateFrameworks/CoreSpeech.framework/corespeechd_system 2>&1 | grep -E "Identifier|No such"
  strings -a /System/Library/PrivateFrameworks/CoreSpeech.framework/corespeechd 2>/dev/null | grep -A1 CFBundleIdentifier | head -4
  pgrep -lf -i "corespeech|avconference|assistantd|SpeechRecognition|callservices" | cut -c1-160
  title "the microphone while a program listens"
  cap 20 "$T/mic" listen 6 & local ear=$!
  sleep 2; cap 20 "$T/mic" list; screencapture -x "$T/ear.png" 2>/dev/null
  wait "$ear"; sleep 0.5; title "and after it"; cap 20 "$T/mic" list
  "$T/front" who
  title "the test of it"; tests --no-capture -E 'test(/microphone/)' | tail -40 | cut -c1-240
  "$T/front" who
}

loud() { # whether the volume that Eileen reads is the one that macOS shows
  title "the volume by two programs"
  local level
  for level in 37 80 0 62; do osascript -e "set volume output volume $level"; osascript -e 'get volume settings'; probe volume; done
}

seen() { # the three tests of windows that cannot be seen, against the code from before them
  title "the list without what it saw before"
  mv crates/eileen-desktop-mac "$T/now"; cp Cargo.lock "$T/lock"
  tar -xzf trial/before-seen.tar.gz
  cargo nextest run -p eileen-desktop-mac --no-fail-fast an_app_that_hangs_keeps a_window_on_a_desktop_that an_app_without_a_place 2>&1 | grep -v -E "^ *(Compiling|Downloaded|Downloading)" | tail -90 | cut -c1-240
  rm -rf crates/eileen-desktop-mac; mv "$T/now" crates/eileen-desktop-mac; cp "$T/lock" Cargo.lock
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

hidden() { # an app whose windows its user has hidden, and what brings one back
  begin Own; local own=$P
  begin Other; local other=$P
  tell Own open One 100 300 400 240; tell Own open Two 200 260 400 240; sleep 0.5
  tell Other open Far 300 200 400 300; sleep 1
  local one two far how again nth
  one=$(number Own One); two=$(number Own Two); far=$(number Other Far)
  for how in ignoring carbon; do for again in ignoring carbon unhide; do
    title "in front by $how, then hidden, then back by $again"
    cap 20 "$T/front" "$other" "$far" "$how"; sleep 0.5
    cap 20 "$T/front" "$own" "$two" "$how"; sleep 0.5; "$T/front" who
    tell Own hide; for nth in 1 2 3 4 5; do sleep 0.3; "$T/front" who; done
    cap 20 "$T/front" "$own" "$one" "$again"; for nth in 1 2 3; do sleep 0.3; "$T/front" who; done
    tell Own unhide; sleep 0.5
  done; done
  tell Own quit; tell Other quit; sleep 0.5
}

mistakes() { title "planted mistakes, $1"; RUSTFLAGS="--cap-lints warn" python3 -I trial/mistakes.py "$1"; }

for one in $1; do case $one in
  ours) ours ;;
  threads) threads ;;
  hidden) hidden ;;
  mic) mic ;;
  loud) loud ;;
  seen) seen ;;
  mistakes*) mistakes "${one#mistakes}" ;;
esac; done
title "done"
