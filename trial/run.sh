#!/bin/bash
# Runs the new test without the change that it is for, and then with it. It never merges.
cd "$(dirname "$0")/.." || exit 1
sw_vers | tr '\n' ' '; echo
run() {
  cargo nextest run -p eileen-desktop-mac --locked --no-fail-fast "$@" 2>&1 | grep -v -E "^ *(Compiling|Downloaded|Downloading)" | tail -60
}
echo "=== without the change ($(date +%T))"
git apply -R trial/fix.patch || exit 1
run a_question_for_the_person
echo "=== with it ($(date +%T))"
git apply trial/fix.patch || exit 1
run
echo "=== done ($(date +%T))"
