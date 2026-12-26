#!/bin/bash
# Tries what a Mac does with texts that are put into fields without the keyboard, by Eileen's own code and without it,
# and the tests of the Mac crate. It never merges.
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

seen() { # what is read of the windows that the tests fill in
  build app crates/eileen-desktop-mac/tests/it/mac/desktop/app.m; built; local kind
  for kind in writes:80,60,560,300 fields:80,60,420,460 controls:80,60,420,620; do
    title "our own app: $kind"; mine Seen "$T/app" "$kind"; open -a Calculator; sleep 1; looks "\"${kind%%:*}\""; sed -n 1,60p "$T/two" | cut -c1-140; rm -f "$T/Seen.data/open"; sleep 1.5; pkill -x Calculator
  done
}
numbers() { # what a field does that takes only numbers and is given something else
  build numbers; title "fields that take only numbers"; mine Numbers "$T/numbers"; open -a Finder; sleep 1
  local field; for field in no nobody plain yes looks judges limits; do
    : > "$J"; fill Numbers $field "a lot" fKvVwrkbwrkwr; sed 's/^/    > /' "$J"; : > "$J"; fill Numbers $field 7 vwr; fill Numbers mine - fwrk; sed 's/^/    > /' "$J"
  done; rm -f "$T/Numbers.data/open"; sleep 1
}
TRIES=target/debug/examples/tries
tried() { cap 20 "$TRIES" "$@" 2>&1 | cut -c1-600; }
tries() { [ -x "$TRIES" ] || { title "building the program that fills in"; cargo build -q --locked -p eileen-desktop-mac --example tries 2>&1 | tail -20; }; }
ends() { pkill -9 -x TextEdit; sleep 1; rm -rf ~/Library/Saved\ Application\ State/com.apple.TextEdit.savedState ~/Library/Containers/com.apple.TextEdit/Data/Library/Saved\ Application\ State ~/Library/Containers/com.apple.TextEdit/Data/Library/Autosave\ Information; }
sheets() { fill - - sheets; }
edited() { # whether TextEdit takes a text for an edit, and asks before it closes the window
  tries; build fill; defaults write com.apple.TextEdit NSShowAppCentricOpenPanelInsteadOfUntitledFile -bool false; defaults write com.apple.TextEdit RichText -int 0
  title "a new document in TextEdit"; open -a TextEdit; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
  tried Untitled Edit - "Dear Kim"; sleep 1; tried Untitled Edit - "Dear Ana"; sleep 1; parts windows; fill - "#AXCloseButton" press; sleep 2; parts windows; sheets; ends
  title "a new document that was left alone"; open -a TextEdit; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
  fill - "#AXCloseButton" press; sleep 2; parts windows; sheets; ends
  title "a new document, by the value alone"; open -a TextEdit; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
  fill - "#AXTextArea" "Dear Kim" vVwr; sleep 1; fill - "#AXCloseButton" press; sleep 2; parts windows; sheets; ends
  title "a new document, typed as cua does afterwards"; open -a TextEdit; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
  fill - "#AXTextArea" "Dear Kim" vVwtwr; sleep 1; fill - "#AXCloseButton" press; sleep 2; parts windows; sheets; ends
  local n; for n in 1 2; do
    title "an empty file in TextEdit: $n"; : > "$T/empty$n.txt"; open -a TextEdit "$T/empty$n.txt"; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
    tried empty$n Edit - "Dear Kim"; sleep 1; parts windows
    [ $n = 1 ] && { fill empty$n.txt "#AXCloseButton" press; sleep 3; parts windows; sheets; } || { sleep 35; echo "  after 35 s"; }
    echo "  the file holds: $(cat "$T/empty$n.txt")"; ends
  done
  title "a file with something in it"; echo "Mine" > "$T/full.txt"; open -a TextEdit "$T/full.txt"; sleep 3; P=$(pgrep -x TextEdit | head -1); open -a Calculator; sleep 1.5
  tried full Edit - "Dear Kim"; ends; pkill -x Calculator
}
renamed() { # how files' names read in the Finder's views, and a text for one by Eileen's own code, in its front window and in the one behind it
  tries; built; title "files' names in the Finder"
  local view in; for view in Nlsv clmv icnv glyv; do
    in=names$view; mkdir -p "$T/$in" "$T/other$view"; : > "$T/$in/One.txt"; : > "$T/$in/Two.txt"; : > "$T/other$view/Three.txt"
    defaults write com.apple.finder FXPreferredViewStyle -string $view; pkill -x Finder; sleep 3; open "$T/$in"; sleep 3; open -a Calculator; sleep 1.5; P=$(pgrep -x Finder | head -1); echo "$view"
    looks "\"$in\""; grep -E "One|Two|Edit|List|ItemContainer" "$T/two" | cut -c1-140; fill $in "=One.txt" names
    tried $in Text One.txt "New.txt"; tried $in Edit One.txt "New.txt"; tried $in Edit - "New.txt"
    open "$T/other$view"; sleep 2; open -a Calculator; sleep 1.5; parts windows | head -4; tried $in Text One.txt "New.txt"; tried $in Edit - "New.txt"; ls "$T/$in" | tr '\n' ' '; echo
  done; pkill -x Calculator
}
real() { # fields of macOS' own apps, by Eileen's own code
  tries; title "the search field of System Settings"; open -a "System Settings"; sleep 5; P=$(pgrep -x "System Settings" | head -1); open -a Calculator; sleep 1.5
  tried "#$P" Edit - "Wi"; sleep 1; tried "#$P" Edit - "Bluetooth"; pkill -x "System Settings"; sleep 1
  title "a page in Safari"; open -a Safari "$PWD/trial/named.html"; sleep 6; P=$(pgrep -x Safari | head -1); open -a Calculator; sleep 1.5; parts windows
  local field; for field in plain controlled refuses mail number; do tried "A Page" Edit $field 12; fill "A Page of Fields" log says; done; tried "A Page" Edit number "a lot"; tried "A Page" Edit tall "new"; tried "A Page" Edit rich "new"
  title "the address field of Safari"; tried "A Page" Edit - "example.com"; pkill -x Safari; sleep 1
  title "Contacts"; open -a Contacts; sleep 4; P=$(pgrep -x Contacts | head -1); open -a Calculator; sleep 1.5; tried "#$P" Edit - "Anka"; pkill -x Contacts; pkill -x Calculator
}
for part in $1; do "$part"; done
title "done"
