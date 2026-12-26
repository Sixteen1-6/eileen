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
build probe; build fixture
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

out() { # what a window's own element says once its app shows it no more
  begin Own; local own=$P
  begin Other; local other=$P
  tell Own open Hides 100 300 400 240; sleep 0.3
  tell Own open Left 200 260 400 240; sleep 0.3
  tell Own open Right 300 220 400 240; sleep 0.3
  tell Other open Far 500 200 400 300; sleep 0.8
  probe front "$own"; sleep 0.5; tell Own panel Tools; sleep 0.5
  local hides left right tools
  hides=$(number Own Hides); left=$(number Own Left); right=$(number Own Right); tools=$(number Own Tools)
  echo "hides $hides, left $left, right $right, tools $tools"
  title "a window that its app takes off the screen, and shows again"
  following "$own" "$hides" 3500; tell Own out Hides; sleep 1.5; tell Own back Hides; wait $F
  title "a panel that shows only while its app is in front"
  following "$own" "$tools" 4000; probe front "$other"; sleep 1.5; probe front "$own"; wait $F
  title "a window that becomes a tab behind another one, and is chosen"
  following "$own" "$left" 5000; tell Own tab Right Left; sleep 1; tell Own choose Right; sleep 1.5; tell Own choose Left; wait $F
  probe list | grep -E "Own|active"
  tell Own quit; tell Other quit; sleep 0.5
}

mistakes() { title "planted mistakes, $1"; RUSTFLAGS="--cap-lints warn" python3 -I trial/mistakes.py "$1"; }

both() { # what the system says of a process's windows, and what eileen-desktop makes of it
  probe state "$1" | cut -c1-420; told "$1"
}

chromium() { # the app's name, its bundle id, its own word for private, its languages
  local app=$1 id=$2 flag=$3; shift 3
  local program="/Applications/$app.app/Contents/MacOS/$app"
  "$program" --version
  run() { "$program" --user-data-dir="$dir" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen --use-mock-keychain --password-store=basic --remote-debugging-port=9222 "$@" > /dev/null 2>&1 & }
  for language in "$@"; do
    title "$app in $language"
    defaults write "$id" AppleLanguages -array "$language"
    local dir="$T/$id-$language" pid=
    run "https://example.com/?ordinary"
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do sleep 1; pid=$(probe pid "$id"); [ -n "$pid" ] && [ "$(probe state "$pid" | grep -c 'Title=')" -gt 0 ] && break; done
    [ -z "$pid" ] && { echo "did not start"; continue; }
    sleep 1; both "$pid"
    run "$flag" "https://example.com/?private"; sleep 2.5; both "$pid"
    run --guest "https://example.com/?guest"; sleep 2.5
    run --profile-directory="Profile 1" "https://example.com/?profile"; sleep 4; both "$pid"
    kill "$pid"; sleep 1.5
    defaults delete "$id" AppleLanguages
  done
}

brave() {
  export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_ANALYTICS=1
  title "installing Brave"; (cap 240 brew install --cask brave-browser 2>&1 | tail -3)
  make_ours; chromium "Brave Browser" com.brave.Browser --incognito en he
  title "Brave with Tor"
  local dir="$T/tor" pid= program="/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"
  "$program" --user-data-dir="$dir" --no-first-run --no-default-browser-check --use-mock-keychain "https://example.com/?ordinary" > /dev/null 2>&1 &
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do sleep 1; pid=$(probe pid com.brave.Browser); [ -n "$pid" ] && [ "$(probe state "$pid" | grep -c 'Title=')" -gt 0 ] && break; done
  "$program" --user-data-dir="$dir" --use-mock-keychain --tor "https://example.com/?tor" > /dev/null 2>&1 & sleep 5
  "$program" --user-data-dir="$dir" --use-mock-keychain --incognito "https://example.com/?private" > /dev/null 2>&1 & sleep 3; both "$pid"
  kill "$pid"
}

safari() {
  make_ours
  local language pid
  for language in en ja; do
    title "Safari in $language"
    cap 20 open -a Safari --args -AppleLanguages "($language)"; sleep 5
    pid=$(probe pid com.apple.Safari); [ -z "$pid" ] && { echo "did not start"; continue; }
    [ "$(probe state "$pid" | grep -c 'Title=')" -gt 0 ] || { probe menu "$pid" N 0; sleep 1.5; }
    cap 20 open -a Safari "https://example.com"; sleep 2; both "$pid"
    probe menu "$pid" N 1; sleep 2; both "$pid"
    cap 20 open -a Safari "https://example.org"; sleep 2; both "$pid"
    kill "$pid"; sleep 2
  done
}

for one in $1; do case $one in
  ours) ours ;;
  out) out ;;
  mistakes*) mistakes "${one#mistakes}" ;;
  chrome) make_ours; chromium "Google Chrome" com.google.Chrome --incognito en he ;;
  edge) make_ours; chromium "Microsoft Edge" com.microsoft.edgemac --inprivate en he ;;
  brave) brave ;;
  safari) safari ;;
esac; done
title "done"
