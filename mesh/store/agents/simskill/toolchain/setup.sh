#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
. toolchain/runtimes.sh
harness_node 22
harness_venv .venv 3.11 3.11 3.12
.venv/bin/python toolchain/studio_fetch.py
exec toolchain/doctor.sh
