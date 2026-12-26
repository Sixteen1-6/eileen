#!/bin/bash
# Shows how macOS tells of windows, with an app of its own and with the browsers. It never merges.
cd "$(dirname "$0")" || exit 1
T=$(mktemp -d)
part=$1
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $*"; }
build() {
  cc -fobjc-arc -Wno-deprecated-declarations -framework AppKit -framework ApplicationServices -framework CoreAudio -framework AudioToolbox -o "$T/$1" "$1.m" || exit 1
}
build probe; build fixture; build displays
probe() { cap 20 "$T/probe" "$@"; }
sw_vers | tr '\n' ' '; echo; probe; system_profiler SPAudioDataType | head -30

begin() {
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
  numbered() { probe state "$P" | grep "'$1'" | sed 's/.*window \([0-9]*\).*/\1/'; }
}

moves() {
  begin
  title "the volume"; probe volume; probe volume 0.37 0; probe volume 0.37 1; probe volume 0.5 0; osascript -e 'get volume settings'
  tell open Alpha 100 300 500 300; tell open Beta 300 200 400 250; sleep 1; A=$(numbered Alpha); B=$(numbered Beta); echo "Alpha $A, Beta $B"
  title "in and out of full screen, given a place at once"; tell front; sleep 0.5; probe raise "$P" "$A"; sleep 0.5; probe full "$P" "$A"; sleep 2.5; probe state "$P"
  watching 3000; probe unfull "$P" "$A"; wait $W
  probe full "$P" "$A"; sleep 2.5; watching 3000; probe unfull "$P" "$A"; probe place "$P" "$A" 60 70 520 360; wait $W
  title "a place while it is minimized"; probe minimize "$P" "$A"; sleep 1; watching 2500; probe place "$P" "$A" 200 100 420 330; sleep 0.5; probe restore "$P" "$A"; wait $W
  title "restored behind the window in front, of another app"; open -a TextEdit; sleep 3; E=$(probe pid com.apple.TextEdit); probe state "$E"
  N=$(probe state "$E" | grep "window " | head -1 | sed 's/.*window \([0-9]*\).*/\1/'); echo "TextEdit is $E, its window $N"
  probe minimize "$P" "$A"; sleep 1; probe list | grep "^  on "; probe restore "$P" "$A"; sleep 0.8; probe list | grep "^  on "; probe raise "$E" "$N"; sleep 0.2; probe list | grep "^  on "
  title "restored behind the window in front, of its own app"; tell front; sleep 0.5; probe raise "$P" "$B"; sleep 0.3; probe minimize "$P" "$A"; sleep 1
  watching 2500; probe restore "$P" "$A"; probe state "$P" > /dev/null; probe raise "$P" "$B"; wait $W
  title "raised in the app in front"; probe raise "$P" "$A"; sleep 0.3; probe state "$P"
  title "the window that is not the main one raised, then the app activated"; open -a TextEdit; sleep 1; probe raise "$P" "$B"; probe activate "$P"; sleep 0.5; probe state "$P"; probe list | grep "^  on "
  title "the same, made the main one too"; tell front; probe raise "$P" "$A"; sleep 0.3; open -a TextEdit; sleep 1; probe main "$P" "$B"; probe raise "$P" "$B"; probe activate "$P"; sleep 0.5; probe state "$P"; probe list | grep "^  on "
  title "raised and activated while its app is hidden"; tell hide; sleep 1; watching 2000; probe raise "$P" "$B"; probe activate "$P"; wait $W; probe unhide "$P"; sleep 0.5; probe state "$P"
  title "with the enhanced interface"; watching 2500; probe enhanced "$P" 1; probe place "$P" "$A" 40 60 700 500; probe state "$P"; wait $W
  probe enhanced "$P" 0; probe place "$P" "$A" 120 90 440 340; probe state "$P"
  title "a window that grows in steps, as large as the screen"; tell step Alpha 90 70; sleep 0.3; probe place "$P" "$A" 0 25 1024 680; sleep 0.2; probe state "$P"
  title "one larger than the screen, and one far off it"; tell step Alpha 1 1; sleep 0.2; probe place "$P" "$A" 0 25 3000 2000; sleep 0.2; probe state "$P"; probe place "$P" "$A" 5000 5000 400 300; sleep 0.2; probe state "$P"
  probe place "$P" "$A" 100 100 500 300
  title "a window that has neither a button to minimize it nor a size to change"; tell fixed Beta; sleep 0.3; probe names "$P" | grep -i button; probe minimize "$P" "$B"; probe place "$P" "$B" 10 40 900 600; sleep 1; probe state "$P"
  title "one without any button"; tell palette Beta; sleep 0.3; probe state "$P"; probe close "$P" "$B"; sleep 0.5; probe state "$P"
  for how in sheet modal silent; do
    title "closing one that asks: $how"; tell open "Asks$how" 200 200 420 260; sleep 0.7; tell keeps "Asks$how" "$how"; sleep 0.3; C=$(numbered "Asks$how"); watching 3500; probe close "$P" "$C"; wait $W
    probe close "$P" "$C"; sleep 4
  done
  title "closing one that does not ask, and a minimized one"; watching 2500; probe close "$P" "$A"; wait $W; probe list | grep "pid=$P "
  tell open Delta 200 200 400 250; sleep 0.7; D=$(numbered Delta); probe minimize "$P" "$D"; sleep 1; watching 2500; probe close "$P" "$D"; wait $W; probe list | grep "pid=$P "
  tell quit
}

own() {
  begin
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
  local program="/Applications/$app.app/Contents/MacOS/$app"
  codesign -dv "/Applications/$app.app" 2>&1 | head -3; xattr "/Applications/$app.app"; "$program" --version
  run() { "$program" --user-data-dir="$dir" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen --use-mock-keychain --password-store=basic "$@" > /dev/null 2>&1 & }
  for language in en de fr ar he ja ru zh-Hans; do
    title "$app in $language"
    defaults write "$id" AppleLanguages -array "$language"
    local dir="$T/$id-$language"
    run "https://example.com"
    for _ in 1 2 3 4 5 6 7 8 9 10; do sleep 1; pid=$(probe pid "$id"); [ -n "$pid" ] && [ "$(probe state "$pid" | grep -c 'Title=')" -gt 0 ] && break; done
    [ -z "$pid" ] && { echo "did not start"; continue; }
    if [ "$language" = en ]; then
      probe state "$pid"
      "$T/probe" watch "$pid" 5000 & local w=$!; sleep 0.5
      run "$flag" "https://example.com"; wait $w
      echo "--- the controls"; probe tree "$pid" 12 120
      echo "--- a second profile, a guest, an app's window"
      run --profile-directory="Profile 1" "https://example.com"; sleep 3
      run --guest "https://example.com"; sleep 2
      run --app="https://example.com"; sleep 2
      run "$flag" --app="https://example.com"; sleep 2
      probe state "$pid"; probe speed "$pid"; probe list | grep "pid=$pid "
    else
      run "$flag" "https://example.com"; sleep 2
      probe state "$pid" | grep "window "
    fi
    kill "$pid"; sleep 1
    defaults delete "$id" AppleLanguages
  done
}

firefox() {
  title "Firefox"
  xattr /Applications/Firefox.app
  /Applications/Firefox.app/Contents/MacOS/firefox -profile "$(mktemp -d)" -no-remote "https://example.com" > /dev/null 2>&1 &
  sleep 10
  local pid; pid=$(probe pid org.mozilla.firefox); probe state "$pid"
  "$T/probe" watch "$pid" 6000 & local w=$!; sleep 0.5; probe menu "$pid" P 1; wait $w
  echo "--- the controls"; probe tree "$pid" 9 160; probe names "$pid"; kill "$pid"
}

safari() {
  for language in en de ja; do
    title "Safari in $language"
    cap 20 open -a Safari --args -AppleLanguages "($language)"; sleep 6
    local pid; pid=$(probe pid com.apple.Safari); probe state "$pid"
    "$T/probe" watch "$pid" 6000 & local w=$!; sleep 0.5; probe menu "$pid" N 1; wait $w
    if [ "$language" = en ]; then echo "--- the controls"; probe tree "$pid" 9 160; probe names "$pid"; fi
    cap 20 open -a Safari "https://example.com"; sleep 3; probe state "$pid"
    kill "$pid"; sleep 2
  done
}

case $part in
  own) own ;;
  moves) moves ;;
  chrome) cap 60 python3 -I words.py chrome; chrome "Google Chrome" com.google.Chrome --incognito ;;
  edge) cap 60 python3 -I words.py edge; chrome "Microsoft Edge" com.microsoft.edgemac --inprivate ;;
  others) cap 60 python3 -I words.py others; safari; firefox ;;
esac
echo; echo "=== done"
