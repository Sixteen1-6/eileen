# wp10/speech-start-reason

## Progress

- `wp10/speech-start-reason` (amendment to WP0's `eileen-contracts`, WP1's `eileen-core`, WP2's
  `eileen-runtime` and WP4's `eileen-speech`, on every OS): the console says why the speech process
  cannot start when a listening model or the ONNX Runtime library is missing, and what to run. Both
  gave the same `it ended by itself` at every restart.
  - `eileen-speech` ends with 4 when a listening model is missing and with 5 when the library is
    not beside it (`EXIT_MODELS_MISSING` and `EXIT_LIBRARY_MISSING` in `eileen_contracts::speech`),
    after 1, 2 and 3 of its command line. The core reads the code that `SidecarEvent::Exited`
    already carried and gives `SidecarRestarted` a fixed reason for each. Any other code, and an end
    by a signal or a kill, stays `exited`. No wire type changes.
  - The library is asked for once, before the first engine's model is read. All the engines that
    listen need it, and a load on an engine's thread gives its error as text alone, so nothing
    matches on words. Any other fault of the library fails the first engine, as before, and so does
    a file that `ORT_DYLIB_PATH` names to a debug build and that is gone: a copy beside the program
    would not help there, so that end keeps code 1.
  - The console says each of the two once: a start fails for it until the person has put it right,
    and a process that ran goes down for another reason first. The bus has the reason alone, and
    the console names the programs without their folder.
  - The choices (the two codes, the reasons' words, the console's sentences and saying them once)
    are WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge once its
    checks pass; not an owner decision, and open to the owner's word.
  - It advances none of BUILD.md 6.12's acceptance items by itself.

## Findings for other packages

- **A missing voice model is said nowhere but in the log** (WP4, WP1). `eileen-speech` starts
  without it and replies are only shown, so there is no exit code to read; the core would need
  another signal. Settled by [voice-missing-line.md](voice-missing-line.md).
- **`eileen-speech setup` does not know a run's `--data-dir`** (WP2, WP4). Started by hand it fills
  the usual data folder, or the one `EILEEN_DATA_DIR` names, so a person whose run was given another
  folder has to name that one to it. The console says so in a fixed row, at every run, since the
  core's reason does not carry which folder the run has.

## Measured, and not yet verified

- The real `eileen` and `eileen-speech`, debug builds copied out of the worktree, on WSL2 on
  2026-12-25, with a recording for the microphone, a capture file for the speakers and the stub for
  Claude. With no library, and with no models, the console gave its sentence once, 1.1 s after the
  start, and no more at the restarts that followed in 9 s. With both in place it listened after
  4.4 s and answered. In a run that began with neither, the models were put in place at 4.0 s and
  the library at 9.0 s, and it listened at 19.3 s, with no new start by hand.
- With the models in place and `ORT_DYLIB_PATH` naming a file that is not there, the console said
  `it ended by itself` at each start, as before this change.
- In that last run the library's sentence came at 15.2 s, 6 s after the library was there: the core
  gives the reason of an end when it starts the process again, up to 60 s later.
- Not yet verified: either sentence on Windows, on macOS or on a real desktop.
