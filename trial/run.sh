#!/bin/bash
# Asks the hosted Macs two things: which apps count as openers of web pages, by where they are and how they are
# signed, and how long it takes to bring a window forward. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
build() { local name=$1; shift; cc -fobjc-arc -Wno-deprecated-declarations -framework AppKit -framework ApplicationServices -framework CoreAudio -framework AudioToolbox -framework CoreServices "$@" -o "$T/$name" "trial/$name.m" || exit 1; }
build probe; build fixture; build front
probe() { cap 20 "$T/probe" "$@"; }
sw_vers | tr '\n' ' '; echo; probe
L=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister

plist() { # id, name, what it opens
  cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$1</string>
<key>CFBundleName</key><string>$2</string>
<key>CFBundleExecutable</key><string>fixture</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSPrincipalClass</key><string>NSApplication</string>
$3
</dict></plist>
PLIST
}
LEAN='<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLSchemes</key><array><string>http</string><string>https</string></array></dict></array><key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeRole</key><string>Viewer</string><key>LSItemContentTypes</key><array><string>public.html</string></array></dict></array>'
FULL='<key>CFBundleShortVersionString</key><string>1.0</string><key>CFBundleVersion</key><string>1</string><key>CFBundleURLTypes</key><array><dict><key>CFBundleTypeRole</key><string>Viewer</string><key>CFBundleURLName</key><string>Web site URL</string><key>CFBundleURLSchemes</key><array><string>http</string><string>https</string></array></dict></array><key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeName</key><string>HTML document</string><key>CFBundleTypeRole</key><string>Viewer</string><key>LSHandlerRank</key><string>Default</string><key>LSItemContentTypes</key><array><string>public.html</string></array></dict></array>'

begin() { # folder, name, what it opens, whether to sign
  local folder=$1 name=$2 opens=$3 sign=$4 app="$1/$2.app"
  mkdir -p "$app/Contents/MacOS"
  cp "$T/fixture" "$app/Contents/MacOS/fixture"
  plist "dev.eileen.$name" "$name" "$opens" > "$app/Contents/Info.plist"
  [ "$sign" = sign ] && codesign -f -s - "$app" 2>&1 | tail -1
  O="$T/$name.orders"; : > "$O"
  open -n "$app" --args "$O"
  for _ in $(seq 50); do [ -s "$O.pid" ] && break; sleep 0.1; done
  P=$(cat "$O.pid"); echo "$name is $P in $app"
}
tell() { local app=$1; shift; echo "$*" >> "$T/$app.orders"; }
known() { probe browsers | tr ' ' '\n' | grep -c "dev.eileen.$1$"; }

openers() {
  local one folder name opens sign
  mkdir -p "$PWD/target/tmp" "$HOME/Applications" "$HOME/Library/Caches/trial"
  for one in "$T|InTemp|$LEAN|none" "$PWD/target/tmp|InTarget|$LEAN|none" "$PWD/target/tmp|InTargetSigned|$LEAN|sign" \
             "$PWD/target/tmp|InTargetFull|$FULL|none" "$PWD/target/tmp|InTargetBoth|$FULL|sign" "$T|InTempBoth|$FULL|sign" \
             "$HOME/Applications|InHome|$LEAN|none" "$HOME/Library/Caches/trial|InCaches|$FULL|sign" "/Applications|InApplications|$LEAN|none" \
             "/Applications|InApplicationsBoth|$FULL|sign"; do
    IFS='|' read -r folder name opens sign <<< "$one"
    title "$name"
    begin "$folder" "$name" "$opens" "$sign"
    echo "  known at once $(known "$name"), "; sleep 1; echo "  after 1 s $(known "$name")"; sleep 3; echo "  after 4 s $(known "$name")"
  done
  title "all of them now"
  probe browsers | cut -c1-900
  title "told to register them"
  for one in "$T/InTemp.app" "$PWD/target/tmp/InTarget.app" "$PWD/target/tmp/InTargetBoth.app"; do "$L" -f "$one"; done
  sleep 1; for name in InTemp InTarget InTargetBoth; do echo "  $name $(known "$name")"; done
  title "what Launch Services has of them"
  cap 60 "$L" -dump | grep -A 40 -E "path: .*In(Temp|Target|TargetBoth|Applications)\.app" | grep -E "path:|flags:|bundle flags|trust|claimed|reg date|identifier:|bindings|plist flags|directory:" | head -60
  for name in InTemp InTarget InTargetSigned InTargetFull InTargetBoth InTempBoth InHome InCaches InApplications InApplicationsBoth; do tell "$name" quit; done
}

number() { probe state "$(cat "$T/$1.orders.pid")" | grep "'$2'" | sed 's/.*window \([0-9]*\).*/\1/' | head -1; }

fronts() {
  begin "$T" Own ""; local own=$P
  begin "$T" Other ""; local other=$P
  tell Own open One 100 300 400 240; tell Own open Two 200 260 400 240; sleep 0.5
  tell Other open Far 300 200 400 300; sleep 1
  local one two far how round
  one=$(number Own One); two=$(number Own Two); far=$(number Other Far)
  echo "one $one, two $two of $own; far $far of $other"
  for round in 1 2 3; do for how in plain ignoring carbon none; do
    title "$how, round $round"
    cap 20 "$T/front" "$other" "$far" ignoring; sleep 0.6
    echo " from another app:"; cap 20 "$T/front" "$own" "$one" "$how"; sleep 0.6
    echo " within the app:"; cap 20 "$T/front" "$own" "$two" "$how"; sleep 0.6
    echo " to the one that is in front:"; cap 20 "$T/front" "$own" "$two" "$how"; sleep 0.6
  done; done
  tell Own quit; tell Other quit
}

for one in $1; do "$one"; done
title "done"
