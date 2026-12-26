#!/bin/bash
# Runs tests of the Mac crate many times on a hosted Mac, some while it is busy. It never merges.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d)
export LC_ALL=C
cap() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
title() { echo; echo "=== $* ($(date +%T))"; }
cc -fobjc-arc -Wno-deprecated-declarations -framework Cocoa trial/way.m -o "$T/way" || echo "way does not build"
sw_vers | tr '\n' ' '; echo; sysctl -n hw.ncpu
LOAD=()
busy() { local _; for _ in $(seq "$1"); do yes > /dev/null & LOAD+=($!); done; }
calm() { [ ${#LOAD[@]} -gt 0 ] && kill "${LOAD[@]}" 2>/dev/null; wait "${LOAD[@]}" 2>/dev/null; LOAD=(); }
told() { grep -v -E "^ *(Compiling|Downloaded|Downloading)" | grep -E -A9 "FAIL|TIMEOUT|SIG|panicked|Summary|^error" | grep -v -E "stdout|running 1 test|^ *$|failures:|test result|RUST_BACKTRACE" | cut -c1-1500; }

way() {
  title "a window on its way"; cap 60 "$T/way" 3
  title "the same while the Mac is busy"; busy 4; cap 60 "$T/way" 3; calm
}
again() { # tests many times
  title "building"; cargo nextest run --no-run --locked -p eileen-desktop-mac 2>&1 | tail -3
  local round
  for round in $(seq 8); do title "round $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac on_its_way asks_first hangs_keeps desktop_that_the_user 2>&1 | told | tail -40; done
  busy 4
  for round in $(seq 8); do title "busy round $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac on_its_way asks_first hangs_keeps desktop_that_the_user 2>&1 | told | tail -40; done
  calm
}
all() { title "all tests"; cargo nextest run --locked --no-fail-fast -p eileen-desktop-mac 2>&1 | told | tail -60; }
program() {
  title "the program"; cargo nextest run --locked --no-fail-fast -p eileen-desktop 2>&1 | told | tail -40
  local round
  for round in 2 3 4; do title "once more: $round"; cargo nextest run --locked --no-fail-fast -p eileen-desktop 'mac::' 2>&1 | told | tail -30; done
}
for part in $1; do "$part"; done
title "done"
