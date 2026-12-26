#!/bin/bash
# Runs the program's tests on a hosted Mac, and reads and presses what is in windows there. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { cc -fobjc-arc -Wno-deprecated-declarations -framework AppKit -framework ApplicationServices "trial/$1.m" -o "$T/$1" || echo "$1 does not build"; }
build tree; build front; build controls; build launch
sw_vers | tr '\n' ' '; echo
tree() { cap 60 "$T/tree" "$@"; }
tests() { cargo nextest run --locked --no-fail-fast "$@" 2>&1 | grep -v -E "^ *(Compiling|Downloaded|Downloading)"; }

ours() { # the Mac crate
  title "the tests of the Mac crate"; tests -p eileen-desktop-mac | tail -120 | cut -c1-300
  local round
  for round in 2 3; do title "once more: $round"; tests -p eileen-desktop-mac | grep -E "^ *(FAIL|TIMEOUT|SIG|SLOW|LEAK)|panicked|left:|right:|and not at|Summary" | cut -c1-400 | head -40; done
}

mistakes() { title "planted mistakes"; RUSTFLAGS="--cap-lints warn" python3 -I trial/mistakes.py 0of1; }

program() { # the program that somebody types
  title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20
  title "its tests"; tests -p eileen-desktop | tail -60 | cut -c1-260
  local round
  for round in 2 3; do title "once more: $round"; tests -p eileen-desktop 'mac::' | grep -E "^ *(FAIL|TIMEOUT|SIG|LEAK)|panicked|left:|right:|Summary" | cut -c1-300; done
}

mine() { # an app of our own from one of the programs here: its name, the program and what it is given
  local name=$1 program=$2; shift 2
  mkdir -p "$T/$name.app/Contents/MacOS" "$T/$name.data"
  cp "$program" "$T/$name.app/Contents/MacOS/program" || return 1
  cat > "$T/$name.app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.eileen.$name</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleExecutable</key><string>program</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
  rm -f "$T/$name.data/pid"
  open -n "$T/$name.app" --args "$T/$name.data" "$@"
  for _ in $(seq 100); do [ -s "$T/$name.data/pid" ] && break; sleep 0.1; done
  P=$(cat "$T/$name.data/pid"); J="$T/$name.data/journal"; echo "$name is $P"; sleep 1
}
news() { sed 's/^/    > /' "$J"; : > "$J"; "$T/front" who; }
try() { tree "$P" 0 "$@"; sleep 0.2; news; }

appkit() {
  mine Controls "$T/controls" 200 || return
  title "everything in it"; tree "$P" 0 whole 400 3
  title "its tables"; tree "$P" 0 tables
  title "how long it takes"; tree "$P" 0 walk 4000
  open -a Finder; sleep 1; : > "$J"
  title "presses, while another app is in front"
  try do AXButton "Plain Button" AXPress; try do AXButton "Grey Button" AXPress; try do AXButton Favorite AXPress
  try do AXCheckBox "Check Me" AXPress; try do AXCheckBox Half AXPress; try do AXCheckBox "The Switch" AXPress; try do AXCheckBox "Push On Off" AXPress
  try do AXRadioButton Two AXPress; try do AXRadioButton Month AXPress; try do AXRadioButton Advanced AXPress
  try do AXButton New AXPress
  title "values"
  try set.AXValue AXTextField name-field Ada; try do AXTextField name-field AXConfirm
  try set.AXValue AXTextField hint-field Rome; try set.AXValue AXTextField fixed-field other
  try set.AXValue AXTextField secret-field opensesame; try set.AXValue AXTextField find-field needle
  try set.AXValue AXTextArea long-text "New text"
  try set.AXValue AXSlider Loudness 70; try set.AXValue AXComboBox combo-field Pear; try do AXComboBox combo-field AXConfirm
  try set.AXValue AXPopUpButton colour-popup Green; try set.AXValue AXCheckBox "Check Me" 0
  title "rows"
  try set.AXSelected AXRow "Name 3" yes; try set.AXSelected AXRow "Folder 2" yes; try set.AXDisclosing AXRow "Folder 1" no; try set.AXDisclosing AXRow "Folder 1" yes
  title "menus of a button"
  try do AXPopUpButton colour-popup AXPress; tree "$P" 0 show 400 30 | grep -E -A8 "PopUpButton|MenuButton" | head -40
  try do AXMenuItem Blue AXPress
  try do AXPopUpButton colour-popup AXPress; try do AXMenu "" AXCancel; try do AXPopUpButton colour-popup AXCancel
  try do AXPopUpButton More AXPress; try do AXMenuButton More AXPress; tree "$P" 0 show 400 30 | grep -E -A8 "'More'" | head -30; try do AXMenuItem "Copy It" AXPress
  title "what asks"
  try do AXButton "Ask Me…" AXPress; sleep 6; news
  try do AXButton "Sheet…" AXPress; tree "$P" 0 show 400 30 | grep -E -A14 "^ *Sheet" | head -30; try do AXButton Keep AXPress
  try do AXButton Popover AXPress; tree "$P" 0 show 400 30 | grep -E -A8 "^ *Popover" | head -20; try do AXButton "Popover Button" AXPress
  kill "$P"; sleep 0.5
  title "a table of 20,000 rows"; mine Controls "$T/controls" 20000; tree "$P" 0 tables; tree "$P" 0 once 4000; kill "$P"; sleep 0.5
}

swift() {
  title "building the SwiftUI app"; (time cap 300 swiftc -parse-as-library -O trial/Controls.swift -o "$T/swiftcontrols") 2>&1 | tail -12
  mine SwiftControls "$T/swiftcontrols" || return
  title "everything in it"; tree "$P" 0 whole 500 3
  title "its tables"; tree "$P" 0 tables
  title "how long it takes"; tree "$P" 0 walk 4000
  open -a Finder; sleep 1; : > "$J"
  title "presses, while another app is in front"
  try do AXButton "Plain Button" AXPress; try do AXButton Favorite AXPress; try do AXButton "First text" AXPress; try do AXButton "Grey Button" AXPress
  try do AXCheckBox "Check Me" AXPress; try do AXCheckBox "The Switch" AXPress; try do AXRadioButton Month AXPress; try do AXRadioButton Advanced AXPress
  try do AXStaticText "Tap Me" AXPress; try do AXButton "Tap Me" AXPress; try do AXLink "The Manual" AXPress
  title "values"
  try set.AXValue AXTextField "Your name" Ada; try do AXTextField "Your name" AXConfirm; try set.AXValue AXTextField Town Rome
  try set.AXValue AXSlider Loudness 70; try set.AXSelected AXRow "Person 3" yes
  try do AXPopUpButton Red AXPress; try do AXMenuItem Blue AXPress
  try do AXButton "Ask Me…" AXPress; tree "$P" 0 show 500 30 | grep -E -A14 "^ *Sheet" | head -30; try do AXButton "Go On" AXPress
  kill "$P"; sleep 0.5
}

apps() { # what comes with macOS
  local name
  printf 'One line.\nAnother line.\n' > "$T/note.txt"
  open /System/Library; open -a TextEdit "$T/note.txt"; for name in Calculator "System Settings" "Activity Monitor" "Script Editor" "Font Book" Dictionary; do open -a "$name"; done; sleep 6
  for name in Finder TextEdit Calculator "System Settings" "Activity Monitor" "Font Book" Dictionary; do
    title "$name"; P=$(pgrep -x "$name" | head -1); [ -n "$P" ] || { echo "not there"; continue; }
    tree "$P" 0 once 3000; tree "$P" 0 once 3000; tree "$P" 0 tables | head -12 | cut -c1-400; tree "$P" 0 show 110 6 | cut -c1-330
  done
  title "one that takes long, twice"; P=$(pgrep -x "System Settings" | head -1); tree "$P" 0 walk 3000 | cut -c1-300
  for name in TextEdit Calculator "System Settings" "Activity Monitor" "Script Editor" "Font Book" Dictionary; do pkill -x "$name"; done
}

opened() { cap 40 "$T/launch" open "$@" | cut -c1-700; "$T/front" who | cut -c1-500; sleep 1; }
launch() { # what the apps are, and what `open` does to one
  local calc=/System/Applications/Calculator.app finder=/System/Library/CoreServices/Finder.app
  title "the apps that are there"; cap 90 "$T/launch" list | cut -c1-260
  title "the pages of System Settings"; cap 40 python3 -I trial/panes.py | cut -c1-600
  title "by Spotlight"; time cap 30 mdfind "kMDItemContentType == 'com.apple.application-bundle'" | wc -l
  title "one that does not run"; open -a Finder; sleep 1; opened 15 $calc $calc
  title "one that runs behind another"; open -a Finder; sleep 1; opened 6 $calc $calc
  title "without coming to the front"; open -a Finder; sleep 1; opened 3 $calc -g $calc
  title "a minimized one"; tree "$(pgrep -x Calculator)" 0 set.AXMinimized AXWindow Calculator yes; sleep 1; open -a Finder; sleep 1; opened 6 $calc $calc
  title "a hidden one"; tree "$(pgrep -x Calculator)" 0 enhance AXHidden yes; sleep 1; opened 6 $calc $calc
  title "one that runs and has no window"; opened 6 $finder $finder
  pkill -x Calculator; sleep 1
  title "one that is not there"; opened 3 /Applications/None.app /Applications/None.app; opened 3 $calc -a "No Such App"; opened 3 $calc -b com.example.none
  title "a folder that says it is an app"; mkdir -p "$T/Broken.app"; opened 3 "$T/Broken.app" "$T/Broken.app"
  title "one from the web that nobody has signed"; spctl --status
  mkdir -p "$T/Loaded.app/Contents/MacOS"; cp "$T/controls" "$T/Loaded.app/Contents/MacOS/program"
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.Loaded</string><key>CFBundleExecutable</key><string>program</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>' > "$T/Loaded.app/Contents/Info.plist"
  xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;" "$T/Loaded.app"
  opened 8 "$T/Loaded.app" "$T/Loaded.app"; pgrep -lf "UIAgent|Loaded.app" | cut -c1-200
  pkill -f "Loaded.app/Contents"; pkill -x CoreServicesUIAgent
}

pages() {
  local page="file://$PWD/trial/page.html" wait
  title "Safari"; open -a Safari "$page"; sleep 6; P=$(pgrep -x Safari | head -1)
  tree "$P" 0 once 3000; tree "$P" 0 once 3000; tree "$P" 0 whole 200 14 | cut -c1-420; tree "$P" 0 walk 3000 | cut -c1-300
  title "presses in it"; J="$T/none"; : > "$J"
  try do AXButton "Send it" AXPress; try do AXGroup "A plain div that hears clicks" AXPress; try do AXStaticText "A plain div that hears clicks" AXPress; try do AXCheckBox "I agree" AXPress
  try set.AXValue AXTextField name Ada; try set.AXValue AXTextArea note "New lines"; try set.AXValue AXSlider Loudness 7; try do AXPopUpButton Red AXPress; try do AXPopUpButton Red AXCancel
  pkill -x Safari
  title "Chrome, asked for nothing"
  local chrome="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
  "$chrome" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "$page" > /dev/null 2>&1 & P=$!; sleep 8
  tree "$P" 0 once 3000; sleep 3; tree "$P" 0 once 3000
  for name in AXManualAccessibility AXEnhancedUserInterface; do
    title "Chrome with $name"; tree "$P" 0 enhance $name yes
    for wait in 0.5 1 1.5 2 3 5; do sleep $wait; echo "  $wait s later"; tree "$P" 0 once 3000; done
  done
  tree "$P" 0 whole 200 14 | cut -c1-420; tree "$P" 0 walk 3000 | cut -c1-300
  title "presses in it"
  try do AXButton "Send it" AXPress; try do AXGroup "A plain div that hears clicks" AXPress; try do AXStaticText "A plain div that hears clicks" AXPress; try do AXCheckBox "I agree" AXPress
  try set.AXValue AXTextField name Ada; try set.AXValue AXTextArea note "New lines"; try set.AXValue AXSlider Loudness 7
  kill "$P"; sleep 1
}

electron() {
  export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_ANALYTICS=1 HOMEBREW_NO_ENV_HINTS=1
  title "an Electron app"; cap 200 brew install --cask visual-studio-code > "$T/code.log" 2>&1 || tail -2 "$T/code.log"
  open -n "/Applications/Visual Studio Code.app" --args --user-data-dir "$T/code" "$PWD/trial/page.html"; sleep 15
  P=$(pgrep -f "Visual Studio Code.app/Contents/MacOS/" | head -1); echo "it is $P"; tree "$P" 0 once 3000
  tree "$P" 0 enhance AXManualAccessibility yes
  local wait; for wait in 0.5 1 2 3; do sleep $wait; echo "  $wait s later"; tree "$P" 0 once 3000; done
  tree "$P" 0 show 160 10 | cut -c1-260; pkill -f "Visual Studio Code"
}

for one in $1; do "$one"; done
title "done"
