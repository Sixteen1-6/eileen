#!/bin/bash
# Shows how macOS tells of windows, with an app of its own and with the browsers. It never merges.
cd "$(dirname "$0")" || exit 1
T=$(mktemp -d)
part=$1
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $*"; }
build() {
  cc -fobjc-arc -Wno-deprecated-declarations -framework AppKit -framework ApplicationServices -o "$T/$1" "$1.m" || exit 1
}
build probe; build fixture; build displays
probe() { cap 20 "$T/probe" "$@"; }
sw_vers | tr '\n' ' '; echo; probe; system_profiler SPAudioDataType | head -30

own() {
  mkdir -p "$T/Fixture.app/Contents/MacOS"
  cp "$T/fixture" "$T/Fixture.app/Contents/MacOS/fixture"
  cat > "$T/Fixture.app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.eileen.trial</string>
<key>CFBundleName</key><string>Fixture</string>
<key>CFBundleExecutable</key><string>fixture</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
  O="$T/orders"; : > "$O"
  open -n "$T/Fixture.app" --args "$O"
  for _ in $(seq 50); do [ -s "$O.pid" ] && break; sleep 0.1; done
  P=$(cat "$O.pid"); echo "own app is $P"
  tell() { echo "$*" >> "$O"; }
  watching() { "$T/probe" watch "$P" "$1" & W=$!; sleep 0.4; }

  title "two windows"; tell open Alpha 100 300 500 300; tell open Beta 300 200 400 250; sleep 1; probe state "$P"; probe list
  title "all attributes of a window"; probe names "$P"
  title "who owns windows, and how long each takes to answer"; probe owners
  title "speed"; probe speed "$P"
  title "idle"; probe idle
  title "its app minimizes Alpha, and shows it again"; watching 4000; tell minimize Alpha; sleep 1.8; tell restore Alpha; wait $W
  title "all windows while Alpha is minimized"; tell minimize Alpha; sleep 1.2; probe list | grep "pid=$P "; tell restore Alpha; sleep 1
  title "its app hides, and comes back"; watching 3000; tell hide; sleep 1.3; probe list | grep "pid=$P "; tell unhide; wait $W
  title "a sheet on Beta"; tell front; sleep 0.5; tell sheet Beta; sleep 1; probe state "$P"; probe list | grep "pid=$P "; tell unsheet Beta; sleep 1
  title "Alpha is given a place and a size"; N=$(probe state "$P" | grep "'Alpha'" | sed 's/.*window \([0-9]*\).*/\1/'); echo "Alpha is $N"
  watching 1500; probe place "$P" "$N" 50 60 640 400; wait $W
  title "one smaller than it can be, and one partly above the screen"; tell least Alpha 450 260; sleep 0.3
  watching 1000; probe place "$P" "$N" 80 90 200 100; wait $W; watching 1000; probe place "$P" "$N" 80 -200 460 300; wait $W
  title "minimized and shown through Accessibility"; watching 4000; probe minimize "$P" "$N"; sleep 1.5; probe restore "$P" "$N"; wait $W
  title "another app in front, then Alpha raised, then the app brought to the front"; open -a TextEdit; sleep 3; probe idle
  watching 4000; probe raise "$P" "$N"; sleep 1; probe front "$P"; wait $W
  title "the same with activate"; open -a TextEdit; sleep 1; watching 2500; probe raise "$P" "$N"; probe activate "$P"; wait $W
  title "Alpha minimized, then restored while another app is in front"; probe minimize "$P" "$N"; sleep 1; open -a TextEdit; sleep 1
  watching 3000; probe restore "$P" "$N"; wait $W
  title "full screen"; tell front; sleep 1; watching 4500; probe full "$P" "$N"; wait $W; probe list; probe options
  title "another app in front of the full screen window"; open -a TextEdit; sleep 2.5; probe state "$P"; probe list | grep -E "pid=$P |front"
  title "back out of full screen"; probe front "$P"; sleep 2; watching 4000; probe unfull "$P" "$N"; wait $W
  title "the menu bar hidden"; tell front; sleep 0.5; tell kiosk; sleep 1; probe options; probe list | head -8; tell unkiosk; sleep 0.5; probe options
  title "two windows as tabs"; tell tab Alpha Beta; sleep 1; probe state "$P"; probe list | grep "pid=$P "
  title "closing an edited window"; tell open Gamma 200 200 300 200; sleep 0.5; tell edited Gamma; sleep 0.5; G=$(probe state "$P" | grep "'Gamma'" | sed 's/.*window \([0-9]*\).*/\1/')
  probe names "$P" | grep -i -E "edit|modif|document"; watching 1500; probe close "$P" "$G"; wait $W
  title "an app that does not answer"; tell block 4; sleep 0.5; probe slow "$P"; probe list | grep -E "pid=$P |front"; sleep 3.5
  title "a process without windows, and one that is gone"; probe slow 1; probe slow 999999
  title "the display changes, with a plain loop, then with the app's loop"; cap 20 "$T/displays"; cap 20 "$T/displays" app
  tell quit
}

chrome() { # the app's name, its bundle id, its own word for private
  local app=$1 id=$2 flag=$3
  for language in en de fr es it nl pt-BR sv pl tr ru uk ar he hi ja ko zh-Hans zh-Hant; do
    title "$app in $language"
    defaults write "$id" AppleLanguages -array "$language"
    local dir="$T/$id-$language"
    open -na "$app" --args --user-data-dir="$dir" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "https://example.com"
    sleep 4
    local pid; pid=$(probe pid "$id"); [ -z "$pid" ] && { echo "did not start"; continue; }
    if [ "$language" = en ]; then
      probe state "$pid"
      "$T/probe" watch "$pid" 5000 & local w=$!; sleep 0.5
      open -na "$app" --args --user-data-dir="$dir" "$flag" "https://example.com"; wait $w
      echo "--- the controls"; probe tree "$pid" 12 120
      echo "--- a second profile, a guest, an app's window"
      open -na "$app" --args --user-data-dir="$dir" --profile-directory="Profile 1" --no-first-run "https://example.com"; sleep 3
      open -na "$app" --args --user-data-dir="$dir" --guest "https://example.com"; sleep 2
      open -na "$app" --args --user-data-dir="$dir" --app="https://example.com"; sleep 2
      open -na "$app" --args --user-data-dir="$dir" "$flag" --app="https://example.com"; sleep 2
      probe state "$pid"; probe speed "$pid"; probe list | grep "pid=$pid "
    else
      open -na "$app" --args --user-data-dir="$dir" "$flag" "https://example.com"; sleep 2.5
      probe state "$pid" | grep "window "
    fi
    kill "$pid"; sleep 1
    defaults delete "$id" AppleLanguages
  done
}

firefox() {
  title "Firefox"
  open -na Firefox --args -profile "$(mktemp -d)" -no-remote "https://example.com"; sleep 8
  local pid; pid=$(probe pid org.mozilla.firefox); probe state "$pid"
  "$T/probe" watch "$pid" 6000 & local w=$!; sleep 0.5; probe menu "$pid" P 1; wait $w
  echo "--- the controls"; probe tree "$pid" 9 160; probe names "$pid"; kill "$pid"
}

safari() {
  for language in en de ja; do
    title "Safari in $language"
    open -a Safari --args -AppleLanguages "($language)"; sleep 6
    local pid; pid=$(probe pid com.apple.Safari); probe state "$pid"
    "$T/probe" watch "$pid" 6000 & local w=$!; sleep 0.5; probe menu "$pid" N 1; wait $w
    if [ "$language" = en ]; then echo "--- the controls"; probe tree "$pid" 9 160; probe names "$pid"; fi
    open -a Safari "https://example.com"; sleep 3; probe state "$pid"
    kill "$pid"; sleep 2
  done
}

case $part in
  own) own ;;
  chrome) chrome "Google Chrome" com.google.Chrome --incognito ;;
  edge) chrome "Microsoft Edge" com.microsoft.edgemac --inprivate ;;
  others) safari; firefox ;;
esac
echo; echo "=== done"
