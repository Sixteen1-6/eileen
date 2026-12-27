#!/bin/bash
# Looks at what the window server has of windows on other desktops, at what slows a list of windows down, and at the
# names of apps in the user's language. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
cc -fobjc-arc -Wno-everything -framework Cocoa -framework ApplicationServices trial/spaces.m -o "$T/spaces" || exit 1
cc -fobjc-arc -Wno-everything -framework Cocoa trial/names.m -o "$T/names" || exit 1
cat > "$T/mixed.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.names</string><key>CFBundleAllowMixedLocalizations</key><true/></dict></plist>
PLIST
cc -fobjc-arc -Wno-everything -framework Cocoa trial/names.m -sectcreate __TEXT __info_plist "$T/mixed.plist" -o "$T/mixed" || exit 1
spaces() { cap 60 "$T/spaces" "$@" 2>&1 | cut -c1-420; }
pid() { pgrep -x "$1" | head -1; }

title "what slows a list down while apps start for the first time"
xcode=$(xcode-select -p); xcode=${xcode%/Contents/Developer}
cap 120 "$T/spaces" slow 60 "$xcode" Safari "System Settings" Notes Preview 2>&1 | cut -c1-300
for app in Xcode Safari "System Settings" Notes Preview; do pkill -x "$app"; done; sleep 3

title "windows of every kind"
"$T/spaces" own 200 "$T/own.txt" > "$T/own.log" 2>&1 &
own=$!
sleep 6; spaces all "$T/own.txt"
title "one ordered out and one closed, and what the window server has of them"; sleep 6; cat "$T/own.log"
defaults write -g AppleWindowTabbingMode always
for one in one two three; do echo "$one" > "$T/$one.txt"; done
open -a TextEdit "$T/one.txt"; sleep 4; open -a TextEdit "$T/two.txt" "$T/three.txt"; sleep 3
open -a Calculator; sleep 3; spaces set "$(pid Calculator)" AXHidden 1; mkdir -p "$T/shown"; open "$T/shown"; sleep 2
open -a Safari "$PWD/trial/named.html"; sleep 6; open -a "System Settings"; sleep 4; safari=$(pid Safari); spaces set "$(pid "System Settings")" AXMinimized 1; open -a Notes; sleep 6
title "behind others: three texts as tabs of one window, one app hidden, one minimized"; spaces all "$T/own.txt"
open -a Safari; sleep 2; spaces set "$safari" AXFullScreen 1; sleep 4
title "with Safari in full-screen mode"; spaces all "$T/own.txt"
title "and a window closed from there"; spaces close "$own"; spaces all "$T/own.txt" | grep -E "in sight|plain|child|sheet"; sleep 4; spaces all "$T/own.txt" | grep -E "in sight|plain|child|sheet"
title "back at the others, with Safari still in that mode"; open -a TextEdit; sleep 4; spaces all "$T/own.txt" | grep -E "in sight|Safari|TextEdit"
open -a Safari; sleep 3; spaces set "$safari" AXFullScreen 0; sleep 4
title "with Stage Manager, and after it"; defaults write com.apple.WindowManager GloballyEnabled -bool true; sleep 4; open -a TextEdit; sleep 3; spaces all "$T/own.txt" | grep -E "in sight|a helper"
defaults write com.apple.WindowManager GloballyEnabled -bool false; sleep 4; spaces all "$T/own.txt" | grep -E "in sight|a helper"; defaults delete -g AppleWindowTabbingMode
kill "$own"; for app in TextEdit Calculator Safari "System Settings" Notes; do pkill -x "$app"; done; sleep 2

names() { cap 60 "$T/$1" /System/Applications/Calculator.app "/System/Applications/System Settings.app" /System/Applications/Notes.app /System/Applications/Preview.app /System/Library/CoreServices/Finder.app "/System/Applications/Utilities/Activity Monitor.app" /System/Applications/Music.app "/Applications/Google Chrome.app" /System/Cryptexes/App/System/Applications/Safari.app 2>&1 | cut -c1-420; }
title "names on an English Mac"; names names; "$T/names"
defaults write -g AppleLanguages '("de-DE", "en-US")'
title "names on a German Mac"; names names; "$T/names"
title "and for a program that says that it takes all languages"; names mixed
defaults write -g AppleLanguages '("en-US")'
title "done"
