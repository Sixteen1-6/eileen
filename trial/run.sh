#!/bin/bash
# Tries the Mac crate on a hosted Mac, and shows how browsers name their windows. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
part=$1
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() {
  cc -fobjc-arc -Wno-deprecated-declarations -framework AppKit -framework ApplicationServices -framework CoreAudio -framework AudioToolbox -o "$T/$1" "trial/$1.m" || exit 1
}
build probe; build fixture
probe() { cap 20 "$T/probe" "$@"; }
sw_vers | tr '\n' ' '; echo; probe
E=target/debug/eileen-desktop
make_ours() { title "building eileen-desktop"; cargo build -q -p eileen-desktop --locked 2>&1 | tail -20; ls -la "$E"; }
told() { cap 20 "$E" call desktop_windows '{"include_minimized":true}' 2>&1 | python3 -I trial/told.py "$@"; }

ours() {
  title "the tests of the Mac crate"
  cargo nextest run -p eileen-desktop-mac --locked --no-fail-fast 2>&1 | grep -v -E "^ *(Compiling|Downloaded|Downloading)" | tail -230
  title "how long the words of Safari take"
  cargo nextest run -p eileen-desktop-mac --locked --no-capture trial_ 2>&1 | grep -v -E "^ *(Compiling|Downloaded|Downloading)" | tail -60
  title "where Safari's framework is"
  find -x /System/Library /System/Volumes/Preboot/Cryptexes /System/Cryptexes /Library/Apple -name "Safari.framework" 2>/dev/null
  make_ours
  title "the program's own test"; cargo nextest run -p eileen-desktop --locked desktop:: 2>&1 | tail -15
  title "the command"; time "$E" call desktop_state '{"detail":"full"}'; time "$E" call desktop_windows; time "$E" call desktop_windows > /dev/null
  "$E" call desktop_volume '{"action":"get"}'; "$E" call desktop_nothing
  title "the enhanced interface, in several orders"
  begin
  tell open Alpha 100 300 500 300; sleep 1; A=$(numbered Alpha); echo "Alpha $A"
  probe enhanced "$P" 1
  watching 2500; probe place "$P" "$A" 40 60 700 500; probe place "$P" "$A" 40 60 700 500; wait $W
  watching 2500; probe place "$P" "$A" 200 160 420 320; sleep 0.45; probe place "$P" "$A" 200 160 420 320; wait $W
  tell quit
}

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

mistakes() {
  export RUSTFLAGS="--cap-lints warn"
  title "planted mistakes"; python3 -I trial/mistakes.py
}

both() { # what the system says of a process's windows, and what eileen-desktop makes of it
  probe state "$1" | cut -c1-420; told "$1"
}

page() { # runs a line of script in the page with this address
  cap 20 node --experimental-websocket trial/page.mjs "$PORT" "$1" "$2"
}

chromium() { # the app's name, its bundle id, its own word for private, its languages
  local app=$1 id=$2 flag=$3; shift 3
  local program="/Applications/$app.app/Contents/MacOS/$app"
  "$program" --version
  PORT=9222
  run() { "$program" --user-data-dir="$dir" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen --use-mock-keychain --password-store=basic --remote-debugging-port=$PORT "$@" > /dev/null 2>&1 & }
  for language in "$@"; do
    title "$app in $language"
    defaults write "$id" AppleLanguages -array "$language"
    local dir="$T/$id-$language" pid=
    run "https://example.com/?ordinary"
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do sleep 1; pid=$(probe pid "$id"); [ -n "$pid" ] && [ "$(probe state "$pid" | grep -c 'Title=')" -gt 0 ] && break; done
    [ -z "$pid" ] && { echo "did not start"; continue; }
    sleep 1; both "$pid"
    if [ "$language" = en ]; then
      title "a second tab"; run "https://example.org/?second"; sleep 2; both "$pid"
      title "the bookmark bubble"; probe menu "$pid" D 0; sleep 1.5; both "$pid"; probe list | grep "pid=$pid "
      run "https://example.com/?third"; sleep 1.5
      title "a film in a small window"; page third "(async()=>{const c=document.createElement('canvas');c.width=320;c.height=180;const x=c.getContext('2d');setInterval(()=>{x.fillStyle='hsl('+Date.now()%360+',80%,50%)';x.fillRect(0,0,320,180)},50);const v=document.createElement('video');v.srcObject=c.captureStream(20);v.muted=true;document.body.append(v);await v.play();await v.requestPictureInPicture();return 'plays'})()"
      sleep 1.5; both "$pid"; probe list | grep "pid=$pid "; page third "document.exitPictureInPicture().then(()=>'ends')"
      title "a page in a small window of its own"; page third "window.open('https://example.com/?popup','x','popup,width=420,height=320') ? 'opens' : 'no'"; sleep 2; both "$pid"
      title "private, from its first moment"; "$T/probe" watch "$pid" 5000 > "$T/watched" & local w=$!; sleep 0.5
      run "$flag" "https://example.com/?private"; wait $w; grep -o "Title='[^']*'" "$T/watched" | sort | uniq -c
      both "$pid"
      title "private pages that change"; "$T/probe" watch "$pid" 6000 > "$T/watched" & w=$!; sleep 0.3
      for n in 1 2 3 4; do page private "location.href='https://example.com/?private$n'; 'goes'" > /dev/null; sleep 0.9; done; wait $w; grep -o "Title='[^']*'" "$T/watched" | sort | uniq -c
      title "a private page in a small window of its own"; page private "window.open('https://example.com/?popup2','y','popup,width=420,height=320') ? 'opens' : 'no'"; sleep 2; both "$pid"
      title "what a private page asks"; page private "document.title='Bank - $app'; 'named'"; sleep 1; probe menu "$pid" D 0; sleep 1.5; both "$pid"
      title "a guest, and an app's window"; run --guest "https://example.com/?guest"; sleep 2; run --app="https://example.com/?app"; sleep 2; run "$flag" --app="https://example.com/?app2"; sleep 2; both "$pid"
      title "in full screen"; local n; n=$(probe state "$pid" | grep "AXStandardWindow" | head -1 | sed 's/.*window \([0-9]*\) .*/\1/'); probe full "$pid" "$n"; sleep 2.5; both "$pid"; probe unfull "$pid" "$n"; sleep 2
      title "a second profile"; run --profile-directory="Profile 1" "https://example.com/?profile"; sleep 4; both "$pid"
    else
      run "$flag" "https://example.com/?private"; sleep 2.5; both "$pid"
      run --profile-directory="Profile 1" "https://example.com/?profile"; sleep 4; both "$pid"
    fi
    kill "$pid"; sleep 1.5
    defaults delete "$id" AppleLanguages
  done
}

safari() {
  make_ours
  local language w pid
  for language in en ja ko de; do
    title "Safari in $language"
    cap 20 open -a Safari --args -AppleLanguages "($language)"; sleep 5
    pid=$(probe pid com.apple.Safari); [ -z "$pid" ] && { echo "did not start"; continue; }
    [ "$(probe state "$pid" | grep -c 'Title=')" -gt 0 ] || { probe menu "$pid" N 0; sleep 1.5; }
    both "$pid"
    title "private, from its first moment"; "$T/probe" watch "$pid" 5000 > "$T/watched" & w=$!; sleep 0.5; probe menu "$pid" N 1; wait $w; grep -o "Title='[^']*'" "$T/watched" | sort | uniq -c
    title "private pages that change"; "$T/probe" watch "$pid" 9000 > "$T/watched" & w=$!; sleep 0.3
    for address in "https://example.com" "https://www.iana.org/help/example-domains" "https://no-such-place.example" "https://example.org"; do cap 20 open -a Safari "$address"; sleep 2; done; wait $w; grep -o "Title='[^']*'" "$T/watched" | sort | uniq -c
    both "$pid"
    if [ "$language" = en ]; then
      title "its tabs side by side"; probe menu "$pid" '\' 1; sleep 2; both "$pid"; probe menu "$pid" '\' 1; sleep 1
      title "its settings"; probe menu "$pid" , 0; sleep 2; both "$pid"; probe list | grep "pid=$pid "; probe menu "$pid" W 0; sleep 1
      title "in full screen"; local n; n=$(probe state "$pid" | grep "SafariWindow" | head -1 | sed 's/.*window \([0-9]*\) .*/\1/'); probe full "$pid" "$n"; sleep 2.5; both "$pid"; probe unfull "$pid" "$n"; sleep 2
      title "how long the list takes, the first time and then"; time told "$pid"; time told "$pid"
    fi
    kill "$pid"; sleep 2
  done
}

more() {
  make_ours
  title "Firefox"
  /Applications/Firefox.app/Contents/MacOS/firefox -profile "$(mktemp -d)" -no-remote "https://example.com" > /dev/null 2>&1 &
  sleep 9; local pid; pid=$(probe pid org.mozilla.firefox); both "$pid"; probe menu "$pid" P 1; sleep 3; both "$pid"; kill "$pid"
  export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_ANALYTICS=1
  for cask in brave-browser vivaldi opera; do
    title "$cask"; (cap 240 brew install --cask "$cask" 2>&1 | tail -3)
  done
  cap 60 python3 -I trial/words.py Brave "/Applications/Brave Browser.app/Contents/Frameworks" Brave
  cap 60 python3 -I trial/words.py Vivaldi "/Applications/Vivaldi.app/Contents/Frameworks" Vivaldi
  cap 60 python3 -I trial/words.py Opera "/Applications/Opera.app/Contents/Frameworks" Opera
  chromium "Brave Browser" com.brave.Browser --incognito en
  chromium "Vivaldi" com.vivaldi.Vivaldi --incognito en
  chromium "Opera" com.operasoftware.Opera --private en
}

for one in $part; do case $one in
  ours) ours ;;
  mistakes) mistakes ;;
  chrome) make_ours; chromium "Google Chrome" com.google.Chrome --incognito en he ja ;;
  edge) make_ours; cap 100 python3 -I trial/words.py "Microsoft Edge" "/Applications/Microsoft Edge.app/Contents/Frameworks" "Microsoft Edge"; chromium "Microsoft Edge" com.microsoft.edgemac --inprivate en he ja ;;
  safari) safari ;;
  more) more ;;
esac; done
echo; echo "=== done ($(date +%T))"
