#!/bin/bash
# Tries what a Mac does with texts that are put into fields without the keyboard, what the parts of long lists and
# the labels of fields say, and the tests of the Mac crate. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
ms() { perl -MTime::HiRes=time -e 'my $t = time() * 1000; printf "%.0f", $t - 1e7 * int($t / 1e7)'; }
build() { [ -x "$T/$1" ] || cc -fobjc-arc -Wno-deprecated-declarations -Wno-everything -framework Cocoa -framework ApplicationServices -framework AudioToolbox -framework WebKit "${2:-trial/$1.m}" -o "$T/$1" || echo "$1 does not build"; }
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
PROGRAM=target/debug/eileen-desktop
call() { cap 20 "$PROGRAM" call "$@" 2>&1; }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1800; }
parts() { build parts; cap 60 "$T/parts" "$P" "$@"; }
fill() { build fill; cap 30 "$T/fill" "$P" "$@"; }

crate() { local round; for round in 1 2; do title "the Mac crate: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 2>&1 | told | tail -110; done; }
mistakes() { title "planted mistakes"; python3 trial/mistakes.py "${MISTAKES:-0of1}"; }
built() { [ -x "$PROGRAM" ] || { title "building"; cargo build -q --locked -p eileen-desktop 2>&1 | tail -20; }; }
program() { built; title "the program's tests"; cargo nextest run --locked --no-fail-fast -p eileen-desktop 'mac::' 2>&1 | told | tail -40; }

number() { call desktop_windows | grep -m1 -F -- "$1" | sed -E 's/^ *hwnd ([0-9]+) .*/\1/'; }
looks() { # how long the first two looks at a window take, and what they have: what its line holds, seconds before
  local name=$1 number args from one two
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do number=$(number "$name"); [ -n "$number" ] && break; sleep 0.5; done
  [ -n "$number" ] || { echo "  $name shows no window"; return; }
  sleep "${2:-0}"; args='{"hwnd":'$number'}'
  from=$(ms); call desktop_tree "$args" > "$T/one"; one=$(($(ms) - from))
  from=$(ms); call desktop_tree "$args" > "$T/two"; two=$(($(ms) - from))
  echo "  $name: $(wc -l < "$T/one") lines in $one ms, then $(wc -l < "$T/two") in $two ms"
  grep -n -A4 -E "Document|more|said yet|hides|Rows out" "$T/one" | cut -c1-200 | head -8
}

mine() { # an app of our own from one of the programs here: its name, the program and what it is given
  local name=$1 program=$2; shift 2
  mkdir -p "$T/$name.app/Contents/MacOS" "$T/$name.data"
  [ -x "$T/$name.app/Contents/MacOS/program" ] || cp "$program" "$T/$name.app/Contents/MacOS/program" || return 1
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.eileen.%s</string><key>CFBundleName</key><string>%s</string><key>CFBundleExecutable</key><string>program</string><key>CFBundlePackageType</key><string>APPL</string><key>NSPrincipalClass</key><string>NSApplication</string></dict></plist>' "$name" "$name" > "$T/$name.app/Contents/Info.plist"
  rm -f "$T/$name.data"/*; : > "$T/$name.data/open"; open -n "$T/$name.app" --args "$T/$name.data" "$@"
  for _ in $(seq 100); do P=$(pgrep -f "$T/$name.app/Contents/MacOS/program" | head -1); [ -n "$P" ] && break; sleep 0.1; done
  J="$T/$name.data/journal"; : >> "$J"; echo "$name is $P"; sleep 2
}

labels() { # what the elements say that apps name as the labels of others
  build app crates/eileen-desktop-mac/tests/it/mac/desktop/app.m; title "the labels of our own app"; mine Labels "$T/app" controls:80,60,420,620; parts names; looks '"controls"'; sed -n 1,40p "$T/one" | cut -c1-120; rm -f "$T/Labels.data/open"; sleep 1
  local app; for app in "System Settings" Calendar Contacts Reminders "Font Book" "Disk Utility" "Activity Monitor" "Screenshot"; do
    title "the labels in $app"; open -a "$app" 2>&1 | cut -c1-120; sleep 4; P=$(pgrep -x "$app" | head -1); [ -n "$P" ] || { echo "  does not run"; continue; }
    parts names; kill "$P"; sleep 0.5
  done
}
lists() { # what copying the parts of long lists gives
  built; title "the Finder's views"; mkdir -p "$T/many"; local n view; for n in $(seq 500); do : > "$T/many/File $n.txt"; done
  for view in clmv icnv glyv Nlsv; do
    defaults write com.apple.finder FXPreferredViewStyle -string $view; pkill -x Finder; sleep 3; open "$T/many"; sleep 3; P=$(pgrep -x Finder | head -1); echo "$view"; parts lists; looks '"many"'; sed -n 1,200p "$T/one" | cut -c1-110 | sed 's/^/      /'
  done
}
renamed() { # a text for a file's name, in the Finder's list and in its columns
  local view n=0; mkdir -p "$T/names"; for view in Nlsv clmv icnv; do
    title "a file's name in the Finder: $view"; rm -f "$T/names"/*; : > "$T/names/One.txt"; : > "$T/names/Two.txt"
    defaults write com.apple.finder FXPreferredViewStyle -string $view; pkill -x Finder; sleep 3; open "$T/names"; sleep 3; open -a Calculator; sleep 2; P=$(pgrep -x Finder | head -1)
    n=$((n + 1)); fill names "=One.txt" "New$n.txt" rkfKvVrb; sleep 1; ls "$T/names" | tr '\n' ' '; echo; fill names "=Two.txt" "Other$n.txt" rvVr; sleep 1; ls "$T/names" | tr '\n' ' '; echo
  done; pkill -x Calculator
}
edited() { # whether TextEdit takes a text for an edit, and asks before it closes the window
  defaults write com.apple.TextEdit NSShowAppCentricOpenPanelInsteadOfUntitledFile -bool false; defaults write com.apple.TextEdit RichText -int 0
  local steps; for steps in vV fvVb; do
    title "a new document in TextEdit: $steps"; open -a TextEdit; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
    parts windows; fill - "#AXTextArea" "Dear Kim" $steps; sleep 1; parts windows; fill - "#AXCloseButton" - press; sleep 2; parts windows; pkill -9 -x TextEdit; sleep 1; rm -rf ~/Library/Saved\ Application\ State/com.apple.TextEdit.savedState
  done
  title "an empty file in TextEdit"; : > "$T/empty.txt"; open -a TextEdit "$T/empty.txt"; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
  fill - "#AXTextArea" "Dear Kim" fvVb; sleep 1; parts windows; fill - "#AXCloseButton" - press; sleep 2; parts windows; echo "  the file holds: $(cat "$T/empty.txt")"; pkill -9 -x TextEdit; pkill -x Calculator; sleep 1
}
N=0
paged() { N=$((N + 1)); fill "$1" "$2" "new$N" "$3"; fill "$1" log says; fill "$1" clear press > /dev/null; sleep 0.2; }
chrome() { # how long a field of a page in Chrome takes to have the cursor and the text, in both of its windows
  title "two pages in Chrome, with the Finder in front"; sed 's/A Page of Fields/The Other Page/' trial/fields.html > "$T/other.html"
  local program="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
  "$program" --user-data-dir="$T/chrome" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "file://$T/other.html" > /dev/null 2>&1 & local chrome=$!; sleep 9; P=$chrome
  cap 10 "$program" --user-data-dir="$T/chrome" --new-window "file://$PWD/trial/fields.html" > /dev/null 2>&1; sleep 4
  fill - - enhance; sleep 6; open -a Finder; sleep 1; parts windows
  local window; for window in "$(parts windows | grep -o "A Page of Fields[^']*" | head -1)" "$(parts windows | grep -o "The Other Page[^']*" | head -1)"; do
    echo "  $window"; fill "$window" log says; local field; for field in plain controlled refuses mail tall rich; do paged "$window" $field fKvVb; done
  done; kill $chrome; sleep 1
}
for part in $1; do "$part"; done
title "done"
