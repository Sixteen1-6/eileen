# wp10/real-speech-record

## Progress

- `wp10/real-speech-record` (docs): records the first run of the real speech engines on Linux and
  the first attended runs on an Ubuntu 26.04 desktop, gives the steps of a first talk there, and
  corrects what both, and the owner's merges of the day before, had made false in LINUX.md, in
  WP10's record and in the notes for Linux of `docs/progress/build_data.py`. It changes no code.
  - It advances BUILD.md 6.12 acceptance 3 by evidence alone: the engines hold a conversation under
    WSL2, and the microphone, the speakers, the tray and the mute hotkey have worked on a real
    desktop. No run has had both, and slice S1 has not passed.
  - Two choices are WP10's: that the maintainer's own report stands as the evidence of the laptop's
    runs, and that a first talk uses headphones. Both are merged under the owner's word of
    2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to
    the owner's word.

## Measured, and not yet verified

### The real engines, under WSL2

By an agent on 2026-12-25, on `main` at 216fb599. The machine is a Ryzen 5 5600X under WSL2 with
Ubuntu 24.04.4 and glibc 2.39, not an Ubuntu 26.04 desktop. A WAV file stood for the microphone, a
capture file for the speakers and `eileen-stub-harness` for `claude`. The speaker was Phonon's own
voice, so no person's voice has been heard yet.

- **The conversation.** `eileen run` with Silero, Smart Turn, Nemotron and Phonon heard "Eileen,
  what time is it" and "Eileen, when is my next meeting" word for word and answered both, 3 times of
  3 in a debug build and 3 of 3 in a release build. Ctrl+C's signal ended each run with exit 0 and
  no child left.
- **The models.** `eileen-speech setup --yes` fetched and checked 10 files, 738.0 MB, in 80 s.
- **The owner tests.** Silero's largest difference from its reference is 7.7e-7, Phonon's five
  tests pass, Nemotron hears 12 of 12 short commands word for word, and
  `eileen-speech::it::core::owner_pc::the_real_engines_hear_a_command_and_answer_it_with_sound`
  passes. Smart Turn's stops for want of its reference file (Findings, below).

| | Debug build | Release build |
|---|---|---|
| Start of `eileen` to `mic listening`, 3 runs | 3.62 to 3.80 s | 3.28 to 3.37 s |
| Peak memory of `eileen-speech` in a conversation, 3 runs | 1.47 to 1.49 GB | 1.47 to 1.49 GB |
| Its memory after load, then after a reply, 3 runs | 1.40 to 1.41 GB, 1.43 GB | |
| Nemotron alone after load | 770 MB | |
| Nemotron's settle on 12 short commands | 467 to 474 ms, median 470 | 469 to 475 ms, median 473 |
| Phonon's first piece, 4 threads, medians | 108 to 113 ms | 126 to 136 ms |
| Phonon's first piece, 2 threads, medians | 197 to 198 ms | 224 to 229 ms |
| Phonon's real-time factor, 4 threads, medians | 0.115 to 0.116 | 0.096 to 0.099 |
| First sound after `Speak`, a short reply, 3 runs | 37 to 42 ms | |

- **Memory.** BUILD.md section 4.4 gives the process about 1.25 GB, and WP4's record has 1.31 to
  1.33 GB on a Mac.
- **By engine, debug, 3 loads.** Silero 57 to 87 ms, Smart Turn 223 to 235 ms, Nemotron 2.29 to
  2.70 s, Phonon 0.75 to 0.89 s. Warm, a Smart Turn vote takes 87 to 97 ms and a 560 ms chunk of
  Nemotron's 125 to 133 ms.
- **The library.** With no ONNX Runtime beside a debug `eileen-speech` and no `ORT_DYLIB_PATH`,
  there is no speech; either one is enough. A release build takes only the file beside it.

Not yet verified: any of it on Ubuntu 26.04 or without WSL2; a person's voice, a live microphone,
a wake word across a room, or a barge-in; the real `claude`; Nemotron's word error rate and quiet
speech, whose tests pass by skipping themselves without their corpus; Smart Turn's scores; the
time from the end of speech to the first sound, of which no log was kept; a load from a cold disk;
and any of it beside other work.

### The first runs on a laptop

On a laptop on 2026-12-24, as WP10's maintainer reports: Ubuntu 26.04.1 LTS, GNOME Shell 50.1,
kernel 7.0.0-56-generic.

- **The scripted conversation**, with `--stub-speech`, `--stub-harness` and a generated WAV: the
  console showed its four lines, and both tones came from the laptop's speakers. With
  the maintainer's own microphone recording in place of that WAV, only the first turn came; the
  cause is not known.
- **The shortcut's dialog.** GNOME asked about the mute shortcut on the first run, and not again
  after it was accepted.
- **A normal run.** GNOME's microphone indicator was on. It went off at the hotkey's mute and came
  back at its unmute. The tray's item muted, and the hotkey then unmuted. Ctrl+C ended the run.

Not tried: a device unplugged, the real `claude`, the machine facts within 200 ms, and the other
attended steps of [LINUX.md](../../LINUX.md) section 6. The runs came before #1005, so no real
engine heard or spoke in them.

### The fuzz targets in CI

`long.yml`'s run [51664957791](https://github.com/Sixteen1-6/eileen/actions/runs/51664957791) of
2026-12-24, which the owner's #1029 asked for at 1f5e126b, fuzzed the twelve targets of acceptance 4
for 10 minutes each. Eleven were clean. `recent_xbel` failed after 315 inputs on one that starts
with a byte order mark: "the bookmarks read a byte at a time differ from those read whole". The
reader has not changed since, and the run's summary has the input. It is WP10's to fix, with the
input as a regression.

## A first talk on a real desktop

For Ubuntu 26.04. Install step 1's packages first: step 2 of [LINUX.md](../../LINUX.md) section 11,
which sets up Rust and the clone, itself needs curl and git. Keep the clone out of any folder named
`.claude`, where the harness refuses to start `claude` or its stub. The parts were each run under
WSL2, but for `arecord`, `aplay`, the real speakers and the live microphone; nobody has yet run the
whole. Setup downloads about 740 MB.

```sh
# 1. The packages; then Rust and the clone in ~/eileen, by LINUX.md section 11's step 2; then the
#    pinned ONNX Runtime and the programs. Step 3's setup runs /usr/bin/curl.
sudo apt install -y build-essential curl git alsa-utils
cd ~/eileen && git pull
cargo xtask fetch-native
cargo xtask build -p eileen-cli -p eileen-speech -p eileen-shim -p eileen-stub-harness

# 2. ONNX Runtime beside the programs: once, and again if target/ is deleted or the pin moves.
cp "$(cargo xtask fetch-native --print-env 2>/dev/null | cut -d= -f2-)" target/debug/

# 3. The models, into ~/.local/share/eileen/models. Each ends with "fetched and checked".
target/debug/eileen-speech setup --yes

# 4. A recording and the scripted brain, in a data folder of their own, heard through the speakers.
#    Record 15 s of quiet, "Eileen, what time is it?", 8 s of quiet,
#    "Eileen, when is my next meeting?", then quiet to the end. aplay plays it back: go on only
#    once both questions are clear in it.
mkdir -p ~/eileen-test/data && cd ~/eileen-test
ln -sfn ~/.local/share/eileen/models data/models
arecord -f S16_LE -r 16000 -c 1 -d 45 asked.wav
aplay asked.wav
~/eileen/target/debug/eileen run --no-hud --console --data-dir ~/eileen-test/data \
  --audio-source wav:asked.wav \
  --stub-harness ~/eileen/tests/harness-scripts/brain-two-turns.ndjson

# 5. The live microphone, with headphones on: echo cancellation is not joined yet, so from
#    speakers Eileen would hear herself. Accept GNOME's dialog for the mute shortcut.
~/eileen/target/debug/eileen run --no-hud --console
```

- Step 4 shows `mic    listening`, each question after `heard` and each answer after `says`: the
  time, then "It is half past three." Ctrl+C ends it.
- In step 5, wait for `mic    listening`, then ask "Eileen, what time is it?". The time needs no
  Claude; other questions need Claude Code installed and signed in.
- If the console repeats `speech starting again: it ended by itself`, the library (step 2) or a
  model (step 3) is missing. `~/eileen/target/debug/eileen-speech setup --yes` says whether the
  models are there and fetches what is not.
- For the record: the versions of Ubuntu, GNOME Shell and the kernel, the headset's kind, and what
  the console showed; no user, host or serial number.

## Findings for other packages

- **The console and the log never say why speech cannot start** (WP2, WP4; every OS). Without ONNX
  Runtime or without the models the console repeats `speech starting again: it ended by itself`, and
  the log keeps only the length and hash of the line in which `eileen-speech` names the missing file
  and its fix. An exit code for each of the two causes would let the console say it.
- **Nemotron's settle misses its bar on this machine** (WP4). It is 470 ms at the median against
  the 304 ms of `SETTLE_BAR`, in release as in debug, and only the test that needs the corpus holds
  the bar, so nothing failed. It is one x86-64 machine under WSL2, so measure the owner's PC first.
- **Phonon's int8 kernels are chosen at compile time on x86-64** (WP4; Windows too). `xn` 0.2.15
  picks them by `cfg(target_feature = "avx")`, which a default build lacks, so they run as scalar
  code. Built for x86-64-v3, Phonon's first piece took 26 to 29 ms here in place of 126 to 136.
- **Smart Turn's reference file is not committed yet** (WP4). Its owner test stops at "no reference
  yet" on every machine until `tools/smart_turn_reference.py` has written
  `tests/fixtures/smart-turn.txt`, so its scores are unchecked on Linux.
- **`core::owner_pc` prints no figures when it passes** (WP4). `runs_within` in
  `crates/eileen-speech/tests/it/core.rs` shows the child's output only in a failure, so the load
  time, memory and first sound above came from running the test's core side by hand.
- **Echo cancellation and the loopback are joined to no device** (WP4, WP2). `eileen-audio`'s `aec`
  is unused outside tests, `loopback()` has no caller and `AudioConfig` no field for it, and no pull
  request is open for it, so until then a talk needs headphones on every OS.
- **Lines that #1005, #1108, #888, #930, #982 and #1028 made false** (their owners).
  `docs/HANDOFF.md` calls #930 a draft and #888 open; the crate doc of
  `crates/eileen-cli/src/wiring/sound.rs` says nothing listens to the microphone yet; that of
  `crates/eileen-runtime/src/cli/run/speech.rs` says only setup reads the data folder's variable;
  and in `docs/progress/status.json` the note on WP10's item 3 counts the sound devices and the
  speech models as left, and the note on its item 4 says that `long.yml` does not exist and that no
  workflow builds the fuzz targets.
