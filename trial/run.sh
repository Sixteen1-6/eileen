#!/bin/bash
# Asks macOS where windows go, who watches the screen and which apps are browsers. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
part=$1
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { # a program and the frameworks that it needs
  local name=$1; shift
  cc -fobjc-arc -Wno-deprecated-declarations -framework AppKit -framework ApplicationServices -framework CoreAudio -framework AudioToolbox -framework CoreServices "$@" -o "$T/$name" "trial/$name.m" || exit 1
}
build probe; build fixture; build watch -framework ScreenCaptureKit -framework CoreMedia
probe() { cap 20 "$T/probe" "$@"; }
sw_vers | tr '\n' ' '; echo; probe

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

desktops() {
  begin Own; local own=$P
  begin Other; local other=$P
  tell Own open Kept 100 300 400 240; sleep 0.3
  tell Own open Freed 200 260 400 240; sleep 0.3
  tell Own open Asks 300 220 400 240; sleep 0.3
  tell Own open Stays 340 180 400 240; sleep 0.6
  tell Own frees Freed; tell Own keeps Asks sheet; sleep 0.3
  local kept freed asks stays
  kept=$(number Own Kept); freed=$(number Own Freed); asks=$(number Own Asks); stays=$(number Own Stays)
  echo "kept $kept, freed $freed, asks $asks, stays $stays"
  title "a window that is closed and kept by its app"; following "$own" "$kept" 2000; probe close "$own" "$kept"; wait $F
  title "one that is closed and given back"; following "$own" "$freed" 2000; probe close "$own" "$freed"; wait $F
  title "one that is minimized and comes back"; following "$own" "$stays" 4000; probe minimize "$own" "$stays"; sleep 1.2; probe restore "$own" "$stays"; wait $F
  title "an app that hides"; following "$own" "$stays" 3000; tell Own hide; sleep 1; tell Own unhide; wait $F
  title "one that asks, while the user goes to another desktop and comes back"
  tell Other open Far 500 200 400 300; sleep 0.8; probe front "$other"
  following "$own" "$asks" 9000; probe close "$own" "$asks"; sleep 0.5; tell Other full Far; sleep 2.5
  probe list | grep -E "Own|Other|active"
  tell Other full Far; wait $F
  title "one that closes on the desktop that the user has left"
  probe front "$other"; following "$own" "$stays" 7000; tell Other full Far; sleep 2; tell Own shut Stays; sleep 1; tell Other full Far; wait $F
  title "the tabs of a window"
  tell Own open Left 100 200 400 240; sleep 0.3; tell Own open Right 160 160 400 240; sleep 0.8
  local lefty; lefty=$(number Own Left); following "$own" "$lefty" 2500; tell Own tab Left Right; wait $F
  probe list | grep -E "Own|active"
  title "an app that has no place in the Dock minimizes its only window"
  begin Small; local small=$P; tell Small accessory; sleep 0.3; tell Small open Alone 300 300 400 240; sleep 0.8; tell Small front; sleep 0.5
  local alone; alone=$(number Small Alone); following "$small" "$alone" 3000; probe minimize "$small" "$alone"; wait $F
  probe owners | grep Small
  title "how much it costs to ask for the desktops of many windows"; probe speed "$own"
  for app in Own Other Small; do tell "$app" quit; done; sleep 0.5
}

watched() {
  title "who watches the screen"; cap 20 "$T/watch" ask 300
  title "a picture of the screen"; "$T/watch" ask 3000 & local w=$!; sleep 0.5; cap 5 screencapture -x "$T/one.png"; ls -la "$T/one.png" | awk '{print $5}'; wait $w
  title "a film of the screen, by the system's own tool"; "$T/watch" ask 6000 & w=$!; sleep 0.5; cap 10 screencapture -x -V 2 "$T/one.mov"; ls -la "$T/one.mov" | awk '{print $5}'; wait $w
  title "a stream of the screen"; "$T/watch" ask 6000 & w=$!; sleep 0.5; cap 20 "$T/watch" screen 2000; wait $w
  begin Own; tell Own open Shared 100 300 400 240; sleep 0.8
  title "a stream of one window"; "$T/watch" ask 6000 & w=$!; sleep 0.5; cap 20 "$T/watch" window 2000; wait $w
  tell Own quit
  title "how long nobody has touched anything"; cap 20 "$T/watch" idle
}

apps() {
  export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_ANALYTICS=1 HOMEBREW_NO_ENV_HINTS=1
  title "the apps that come with the image"; probe browsers
  local cask
  for cask in iterm2 iina visual-studio-code firefox@nightly librewolf tor-browser orion arc zen duckduckgo seamonkey helium-browser waterfox floorp mullvad-browser opera-gx yandex vivaldi brave-browser sigmaos min comet chatgpt-atlas dia thebrowsercompany-dia naver-whale chromium ungoogled-chromium choosy velja ghostty warp obsidian; do
    (cap 150 brew install --cask "$cask" > "$T/$cask.log" 2>&1 && echo "installed $cask" || echo "not $cask: $(tail -1 "$T/$cask.log" | cut -c1-100)")
  done
  df -h / | tail -1
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f /Applications/*.app; sleep 3
  title "with them"; probe browsers
  title "what each says of itself"
  for app in /Applications/*.app; do
    python3 -I - "$app" <<'PY'
import plistlib, sys
try: info = plistlib.load(open(sys.argv[1] + "/Contents/Info.plist", "rb"))
except Exception as error: print("  ", sys.argv[1], error); raise SystemExit
schemes = {s for t in info.get("CFBundleURLTypes", []) for s in t.get("CFBundleURLSchemes", [])}
kinds = {k for t in info.get("CFBundleDocumentTypes", []) for k in (t.get("LSItemContentTypes") or []) + (t.get("CFBundleTypeExtensions") or []) if "html" in k.lower() or k in ("public.item", "public.data", "*")}
print("  ", sys.argv[1].split("/")[-1], info.get("CFBundleIdentifier"), "https" if "https" in schemes else "-", sorted(kinds))
PY
  done
}

edge() {
  title "Edge's own words"; cap 100 python3 -I trial/edge.py "/Applications/Microsoft Edge.app/Contents/Frameworks"
}

case "$part" in
  desktops) desktops; watched ;;
  apps) edge; apps ;;
esac
title "done"
