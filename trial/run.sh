#!/bin/bash
# Tries the reader of windows and what presses buttons on a hosted Mac. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
ms() { perl -MTime::HiRes=time -e 'my $t = time() * 1000; printf "%.0f", $t - 1e7 * int($t / 1e7)'; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
cc -fobjc-arc -Wno-everything -framework Cocoa -framework ApplicationServices trial/first.m -o "$T/first" || echo "first does not build"
cc -Wno-everything -framework CoreAudio -framework CoreFoundation trial/sound.c -o "$T/sound" || echo "sound does not build"
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }

sound() { title "the sound devices"; "$T/sound"; system_profiler SPAudioDataType; }
crate() { local round; for round in 1 2; do title "the Mac crate: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac -p eileen-audio-mac 2>&1 | told | tail -90; done; }
program() { title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20; title "the program's tests"; cargo nextest run --locked --no-fail-fast -p eileen-desktop 'mac::' 2>&1 | told | tail -40; }
mistakes() { title "planted mistakes"; RUSTFLAGS="--cap-lints warn" python3 -I trial/mistakes.py "$1"; }
half1() { mistakes 0of2; }
half2() { mistakes 1of2; }

number() { call desktop_windows | grep -m1 -F "$1 " | sed -E 's/^ *hwnd ([0-9]+) .*/\1/'; }
looks() { # how long the first two looks at an app's first window take, what they have, and what is empty in it
  local name=$1 number args from one two; shift
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do number=$(number "$name"); [ -n "$number" ] && break; sleep 0.5; done
  [ -n "$number" ] || { echo "$name shows no window"; return; }
  sleep "${1:-2}"; args='{"hwnd":'$number'}'
  from=$(ms); call desktop_tree "$args" > "$T/one"; one=$(($(ms) - from))
  from=$(ms); call desktop_tree "$args" > "$T/two"; two=$(($(ms) - from))
  echo "$name: $(wc -l < "$T/one") lines in $one ms, then $(wc -l < "$T/two") in $two ms; $(grep -c click "$T/one") to press, $(tail -1 "$T/one" | cut -c1-120)"
}
apps() {
  title "macOS' own apps, twice each"; local app process
  for app in Calculator TextEdit Notes "Font Book" "Activity Monitor" Dictionary Maps "App Store" Mail Calendar Reminders Contacts Messages Terminal Console "Disk Utility" Weather Stocks News Podcasts Music TV Home Freeform Shortcuts Stickies Chess Automator "Script Editor" Books Clock Passwords Tips "System Information" "Keychain Access" "Digital Color Meter" "Image Capture"; do
    cap 15 open -a "$app" 2> /dev/null || { echo "$app: not here"; continue; }
    case $app in *" "*) process="\"$app\"" ;; *) process=$app ;; esac
    looks "$process" 2; process=$(pgrep -x "$app" | head -1); [ -n "$process" ] && cap 20 "$T/first" "$process" 700
    case $app in "App Store" | Tips | Mail | Dictionary | Podcasts | News) head -40 "$T/two" | cut -c1-150 ;; esac
    pkill -x "$app"
  done
}
pages() {
  title "Safari's page after somebody has asked for it"; open -a Safari "file://$PWD/trial/page.html"; sleep 6
  cap 20 "$T/first" "$(pgrep -x Safari)" 3000; pkill -x Safari; sleep 2
  title "the program's first look at it"; open -a Safari "file://$PWD/trial/page.html"; sleep 5; looks Safari 1; head -90 "$T/one" | cut -c1-150
  title "another page of the same Safari, straight away"; open -a Safari "file://$PWD/trial/page.html#two"; sleep 0.5; looks Safari 0; pkill -x Safari; sleep 2
  title "and once more from the start"; open -a Safari "file://$PWD/trial/page.html"; sleep 5; looks Safari 1; pkill -x Safari
}
for part in $1; do "$part"; done
title "done"
