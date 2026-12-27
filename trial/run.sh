#!/bin/bash
# Tries another way to put a text into a field without the keyboard, by the question AXReplaceRangeWithText, and how to
# find who has the cursor. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { [ -x "$T/$1" ] || cc -fobjc-arc -Wno-everything -framework Cocoa -framework ApplicationServices "trial/$1.m" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
build fill; build apps; build fields; build splash
fill() { cap 30 "$T/fill" "$P" "$@" 2>&1 | cut -c1-900; }
apps() { cap 60 "$T/apps" "$P" "$@" 2>&1 | cut -c1-420; }
mine() { # an app of our own: its name, the program and what it is given
  local name=$1 program=$2; shift 2
  mkdir -p "$T/$name.app/Contents/MacOS" "$T/$name.data"; cp "$program" "$T/$name.app/Contents/MacOS/program" || return 1
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.%s</string><key>CFBundleName</key><string>%s</string><key>CFBundleExecutable</key><string>program</string><key>CFBundlePackageType</key><string>APPL</string><key>NSPrincipalClass</key><string>NSApplication</string></dict></plist>' "$name" "$name" > "$T/$name.app/Contents/Info.plist"
  open -n "$T/$name.app" --args "$T/$name.data" "$@"
  for _ in $(seq 100); do P=$(pgrep -f "$T/$name.app/Contents/MacOS/program" | head -1); [ -n "$P" ] && break; sleep 0.1; done
  J="$T/$name.data/journal"; sleep 2; echo "$name is $P"
}
N=0
put() { # puts a text that is new each time: window, field, text, steps. Then the user has the cursor in "mine" again.
  local text=$3; [ "$text" = new ] && { N=$((N + 1)); text="new$N"; }
  : > "$J"; fill "$1" "$2" "$text" "$4"; sleep 0.2; sed 's/^/    > /' "$J"; : > "$J"
}
appkit() {
  mine Fields "$T/fields"; local field steps
  title "AppKit, with Calculator in front: what a field can be asked"; open -a Calculator; sleep 1.5
  for field in plain search combo tokens long; do fill Fields $field asks; done
  title "a text by that question"
  for field in plain ends bound live search combo tokens long; do for steps in x fxb; do put Fields $field new $steps; done; done
  for steps in x fxb; do put Fields number 42 $steps; done; put Fields number abc fxb; put Fields number 12 fxb; put Fields plain "" fxb; put Fields plain new fxxb
  title "the app's other window: who has the cursor there"; fill Another - cursors; echo "  the window with the keys:"; fill Fields - cursors
  put Another there new x; fill Another - cursors; put Another there new fv; fill Another - cursors
  echo "  back to the one that had it there, and then to the user's"; put Another beside - fmk; put Fields mine - fmk; fill Another - cursors; fill Fields - cursors
  put Another next new fx; put Another beside - fmk; put Fields mine - fmk; fill Another - cursors; fill Fields - cursors
  title "with its app in front"; open "$T/Fields.app"; sleep 1.5; for field in plain long; do for steps in x fxb; do put Fields $field new $steps; done; done
  kill "$P"; sleep 1
}
swiftui() {
  title "building the SwiftUI app"; cap 300 swiftc -parse-as-library -O trial/Fields.swift -o "$T/swiftfields" 2>&1 | tail -5
  mine SwiftFields "$T/swiftfields"; local field steps
  title "SwiftUI, with Calculator in front"; open -a Calculator; sleep 1.5; for field in name long; do fill "Swift Fields" $field asks; done
  for field in name tall long town; do for steps in x fxb; do put "Swift Fields" $field new $steps; done; done
  for steps in x fxb; do put "Swift Fields" count 42 $steps; done; put "Swift Fields" count abc fxb
  kill "$P"; sleep 1
}
J="$T/nothing"; : > "$J"
paged() { # the same with what a page has heard, and where its cursor is then
  put - "$1" "$2" "$3"; fill - cursors | grep -E " '(mine|$1)' "; fill - mine - fm > /dev/null; sleep 0.2; fill - log says
  fill - clear press > /dev/null; sleep 0.2; fill - mine - fm > /dev/null; sleep 0.2
}
page() {
  local field steps nth
  title "its fields by one question"; fill - "#AXWebArea" search; fill - "#AXWebArea" search | grep ms
  fill - mine - fm; fill - "#AXWebArea" search | grep ms
  title "what they can be asked"; for field in plain tall rich number; do fill - $field asks; done
  title "a text by that question"; for field in plain controlled refuses mail tall rich number; do for steps in x fKx; do paged $field 4$RANDOM $steps; done; done; paged plain "" fKx
  title "in a page that takes the cursor back every 4 ms"; fill - hold press; sleep 0.5
  for steps in v fv fKv x fx P; do for nth in 1 2 3; do fill - plain "$steps$nth" $steps; done; fill - cursors | grep -E "mine|plain"; fill - mine "what the user has begun" fv > /dev/null; fill - plain old x > /dev/null; done
  fill - hold press > /dev/null
}
safari() {
  title "a page in Safari, with Calculator in front"; open -a Safari "$PWD/trial/fields.html"; sleep 8; open -a Calculator; sleep 1.5; P=$(pgrep -x Safari | head -1)
  fill - log says; sleep 1.5; fill - log says; page; pkill -x Safari; sleep 1
}
chrome() {
  title "a page in Chrome, with Calculator in front"
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$PWD/trial/fields.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; P=$chrome
  fill - - enhance; sleep 4; open -a Calculator; sleep 1.5; fill - log says; page; kill $chrome; sleep 1
}
sheets() { fill - - sheets; }
keeps() { # whether an app keeps a text that was put into it so: its name, the item of its menus that makes room for one
  local app=$1 new=$2 text="Dear Kim $RANDOM" button field
  echo; echo "  ---- $app"; cap 20 open -g -a "$app" 2>/dev/null || { echo "  it is not there"; return; }; sleep 5; P=$(pgrep -x "$app" | head -1); [ -n "$P" ] || { echo "  it does not run"; return; }
  for button in Continue "Get Started" "Not Now" OK; do fill - "$button" press | grep "press"; done; sleep 2
  apps menu "$new"; sleep 2.5; apps fields | head -8 | cut -c1-260
  for field in "#AXTextArea" "#AXTextField"; do fill - "$field" asks; fill - "$field" "$text" "$3" > "$T/filled"; cat "$T/filled"; grep -q "x=0" "$T/filled" && break; done
  sleep 2; echo "  then"; apps holds "$text" | head -4 | cut -c1-260; apps windows | grep says: | cut -c1-200
  apps quit; sleep 1; pgrep -x "$app" > /dev/null && { sheets; pkill -9 -x "$app"; sleep 1; }
  cap 20 open -g -a "$app"; sleep 5; P=$(pgrep -x "$app" | head -1); echo "  opened again"; apps holds "$text" | head -4 | cut -c1-260; pkill -x "$app"; sleep 1
}
ends() { pkill -9 -x TextEdit; sleep 1; rm -rf ~/Library/Saved\ Application\ State/com.apple.TextEdit.savedState ~/Library/Containers/com.apple.TextEdit/Data/Library/Saved\ Application\ State ~/Library/Containers/com.apple.TextEdit/Data/Library/Autosave\ Information; }
documents() { # whether an app takes such a text for an edit, and asks before it closes the window
  defaults write com.apple.TextEdit NSShowAppCentricOpenPanelInsteadOfUntitledFile -bool false; defaults write com.apple.TextEdit RichText -int 0
  local steps; for steps in x fxb v; do
    title "a new document in TextEdit: $steps"; open -a TextEdit; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
    fill - "#AXTextArea" "Dear Kim" ${steps}wr; sleep 1; apps menu 'Undo*'; fill - "#AXTextArea" - r; fill - "#AXTextArea" "Dear Ana" ${steps}wr; sleep 1; fill - "#AXCloseButton" press; sleep 2; apps windows | grep says: | cut -c1-200; sheets; ends
  done
  title "a file with something in it: x"; echo "Mine" > "$T/full.txt"; open -a TextEdit "$T/full.txt"; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
  fill - "#AXTextArea" "Dear Kim" xwr; sleep 1; fill - "#AXCloseButton" press; sleep 3; sheets; echo "  the file holds: $(cat "$T/full.txt")"; ends
  title "which apps keep it"; keeps TextEdit New fKxVb; keeps "Script Editor" New fKxVb; keeps Notes "New Note" fKxVb; keeps Stickies "New Note" fKxVb; keeps Contacts "New Card" fKxVb
}
splash() {
  title "windows that apps show while they start"; mine Splash "$T/splash"; open -a Calculator; sleep 1; apps windows; kill "$P"; sleep 1
  title "the same with its window in use"; mine Splash "$T/splash"; echo; open "$T/Splash.app"; sleep 1; apps windows | grep -E "AXMain|AXFocusedW|says"; kill "$P"
}
for part in splash appkit swiftui safari chrome documents; do "$part"; done
pkill -x Calculator
title "done"
