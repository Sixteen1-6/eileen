# wp10/settle-sooner-linux

## Progress

- `wp10/settle-sooner-linux` (amendment to WP4's `eileen-speech` and WP2's `eileen-runtime`, on
  Linux alone): Eileen finishes hearing a turn sooner, and the speech process is about 320 MB
  smaller.
  The settle, Nemotron's last four runs of its encoder over silence, decides when a turn ends here.
  - The encoder's weights are packed for ONNX Runtime's kernels once, at load, where each run
    packed them again. The weights they were made from are freed, each in its own allocation
    (`session.use_device_allocator_for_initializers`).
  - The core starts the speech process with `MALLOC_MMAP_THRESHOLD_` at 1 MiB and
    `MALLOC_TRIM_THRESHOLD_` at 64 MiB, so that glibc gives the freed weights back. A value that the
    person's own environment has for either is kept.
  - Windows and macOS do what they did: their weights are not packed, and nothing is set.
  - It advances BUILD.md 6.12 acceptance 3, slice S1 with its latencies recorded, by making two of
    them shorter, and closes nothing.

## Decisions to record

- **The memory rule comes first.** Packing alone takes the process over the 1.25 GB BUILD.md gives
  it, so the two variables are part of the change, and the owner's test of the whole process now
  holds Linux to 1.25 GB as it holds Windows (it was 1.46 GB).
- **The variables are set by the core, not by the speech process**, since glibc reads them before a
  program's first line. `ChildSpec` lets a child inherit the environment and puts its own variables
  over it, so `OsLaunch` leaves out a name that its own environment has. A person's
  `GLIBC_TUNABLES` wins too, as glibc has it.
- **The settle's bar on Linux is what it reaches here**, not section 2.8's 304 ms.

These are WP10's choice, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Sources

- ONNX Runtime 1.28.2's
  [onnxruntime_session_options_config_keys.h](https://github.com/microsoft/onnxruntime/blob/v1.28.2/include/onnxruntime/core/session/onnxruntime_session_options_config_keys.h)
  for each key.
- [mallopt(3)](https://man7.org/linux/man-pages/man3/mallopt.3.html): a block over the first
  threshold is mapped on its own, and setting either stops glibc from raising the first by itself.
- glibc's [dl-tunables.list](https://sourceware.org/git/?p=glibc.git;a=blob;f=elf/dl-tunables.list;hb=glibc-2.39)
  names both variables; 2.39 (Ubuntu 24.04), 2.42 and its main branch have them.

## Measured, and not yet verified

Real runs of `eileen run`, debug builds of main at `ce7903419`, on WSL2 with 12 processors on
2026-12-26: a recording of one synthetic voice for the microphone, a capture file for the speakers,
the real models and a scripted brain. Builds took turns on the same recordings. Medians, with the
median of the paired differences from main in brackets:

| | main | packed once |
|---|---|---|
| "Eileen, what time is it?", logged `first_sound_ms`, idle (24 pairs) | 694 | 652 (-44) |
| The same beside 6 busy processes (8 pairs) | 985 | 884 (-101) |
| A question for the brain, idle | 657 | 581 (-79) |
| End of a later phrase to its `heard` line, idle | 750 | 678 (-60) |
| The same beside 6 busy processes | 972 | 874 (-91) |
| The same beside 12 (8 pairs) | 2034 | 1856 (-177) |
| First sound of a reply while the microphone listens, 8 sessions of 50 turns | 150.1 | 136.2 |
| Settle in the owner's test, median of 12 commands, 5 runs | 472 to 478 | 395 to 399 |
| Peak memory of the speech process, idle; most in any run | 1522; 1571 MB | 1200; 1246 MB |
| Time to load, idle | 3.6 s | 4.3 s |
| Processor time of the speech process in a run, idle | 30.1 s | 28.7 s |

- The words heard were the same in every run, five phrases in each.
- **The first replies after a start begin later.** With the clock's sentence held the same, the
  voice took 25 ms longer at the median in the two clock answers of a run (longer in 11 of 16), and
  37 ms longer in the first reply of a session; in most later ones it was shorter than on main. The
  times above include it. The cause was not looked for.
- "What time is it?" without her name is no faster (1053 and 1055 ms): half of those turns end at
  the 1.2 s cap, which this does not change.
- Loading takes 0.6 s longer.
- Not yet verified: a real Ubuntu desktop, a person's voice, real devices, and release builds.
  Windows and macOS were not measured, so whether they would gain is open.
