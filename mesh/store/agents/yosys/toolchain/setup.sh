#!/usr/bin/env bash
# Use the machine's tools. The downloadable suite includes Icarus Verilog.
set -euo pipefail
cd "$(dirname "$0")/.."
. toolchain/runtimes.sh
work=""
trap 'rm -rf ${work:+"$work"}' EXIT
have() { command -v "$1" >/dev/null 2>&1; }
harness_node 18 || exit 1
have npm || { echo "miss npm on PATH"; exit 1; }
have python3 || { echo "miss python3 (the VCD reader and the verdict)"; exit 1; }

have yosys || export PATH="$PATH:/opt/homebrew/bin:/usr/local/bin"
for t in yosys nextpnr-ice40 icepack iverilog vvp; do
  have "$t" || { echo "miss $t on this machine"; exit 1; }
done
echo "ok   yosys, nextpnr-ice40, icepack, iverilog already on this machine"

echo "     npm ci (netlistsvg $(node -p "require('./package.json').dependencies.netlistsvg"), for the schematic)"
npm ci --silent --no-audit --no-fund
[ -x node_modules/.bin/netlistsvg ] || { echo "miss node_modules/.bin/netlistsvg after npm ci"; exit 1; }

# smoke — simulate, synthesise, place and route, and pack a counter too small to take a second. Prints
# the tool that failed, if one did; its output is in $1/log.
smoke() {
  local d="$1"
  cat > "$d/c.v" <<'EOF'
module c(input clk, output led);
  reg [1:0] n = 0;
  always @(posedge clk) n <= n + 1;
  assign led = n[1];
endmodule
EOF
  cat > "$d/tb.v" <<'EOF'
module tb;
  reg clk = 0;
  wire led;
  c dut(.clk(clk), .led(led));
  initial begin repeat (8) #1 clk = !clk; $display("led %b", led); $finish; end
endmodule
EOF
  printf 'set_io clk 35\nset_io led 39\n' > "$d/c.pcf"
  iverilog -g2012 -o "$d/sim.vvp" "$d/c.v" "$d/tb.v" >"$d/log" 2>&1 || { echo iverilog; return 1; }
  vvp -n "$d/sim.vvp" >>"$d/log" 2>&1 || { echo vvp; return 1; }
  yosys -q -p "read_verilog $d/c.v; synth_ice40 -top c -json $d/c.json" >>"$d/log" 2>&1 || { echo yosys; return 1; }
  nextpnr-ice40 -q --up5k --package sg48 --json "$d/c.json" --pcf "$d/c.pcf" --asc "$d/c.asc" >>"$d/log" 2>&1 || { echo nextpnr-ice40; return 1; }
  icepack "$d/c.asc" "$d/c.bin" >>"$d/log" 2>&1 && [ -s "$d/c.bin" ] || { echo icepack; return 1; }
}

echo "     smoke run: a counter simulated, synthesised, placed, routed and packed (slow only the first time)"
work="$(mktemp -d "${TMPDIR:-/tmp}/yosys-smoke.XXXXXX")"
if ! failed="$(smoke "$work")"; then
  echo "miss $failed does not run on this machine: $(grep -v '^[[:space:]]*$' "$work/log" | tail -1)"
  exit 1
fi

echo "ok   $(yosys -V 2>&1 | head -1)"
echo "ok   nextpnr-ice40 · icepack · $(iverilog -V 2>&1 | head -1)"
echo "ok   netlistsvg $(node -p "require('netlistsvg/package.json').version") · node $(node -v)"
