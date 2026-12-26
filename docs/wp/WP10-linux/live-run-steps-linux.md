# wp10/live-run-steps-linux

## Progress

- `wp10/live-run-steps-linux` (docs): LINUX.md section 7 has the steps of slice S1's live run on
  Ubuntu 26.04 ("The attended run of S1-L"), in place of an outline of what each piece waited for.
  A person can follow them with headphones: what to install, the build, the models, Claude's
  sign-in, the sound check, one step for each piece, how to read its time, and what to keep. What
  the slice rests on is said there once, by branch. The live step of
  [real-speech-record.md](real-speech-record.md) points there. It changes no code.
  - It advances BUILD.md 6.12 acceptance 3 by the procedure alone, and closes nothing: nobody has
    taken the steps.
  - The times are read from the log line of `wp10/answer-times` ("Eileen answered aloud"), so the
    run needs a head that has it.

## Decisions to record

- The run's "stop" is said over an answer and judged by whether she stops, with no time. BUILD.md
  2.8's interruption, which goes silent as the person begins to speak, needs the voice group's work
  after the owner's open #1288, so this step does not meet the barge-in of S1-L's acceptance.
- The job's time is that of her first words to the request. Its announcement at the end has none.

These are WP10's choice, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Measured, and not yet verified

### The live run on Ubuntu 26.04

Empty until somebody takes the steps. The times are milliseconds, as the log line gives them.

| The run | |
|---|---|
| Date | |
| Head, debug or release | |
| Ubuntu | |
| GNOME Shell | |
| Kernel | |
| claude | |
| Headset: wired, USB or Bluetooth | |

| Step | Went as written | `route` | `first_sound_ms` | `silence_ms` | `settle_ms` | `words_ms` | `voice_ms` |
|---|---|---|---|---|---|---|---|
| 8, the fast path | | | | | | | |
| 9, the brain's answer | | | | | | | |
| 10, the long answer | | | | | | | |
| 10, "stop" over it | | no line | | | | | |
| 11, mute and unmute by the key | | no line | | | | | |
| 12, mute by the tray | | no line | | | | | |
| 13, the Claude job | | | | | | | |

What the console showed where a step did not go as written goes under the table.

### What was checked of the steps, on 2026-12-25

Under WSL2 with Ubuntu 24.04, on debug programs built from `wp10/answer-times`:

- Each command of Eileen's and its options, against the program's `--help` and the code.
  `eileen-speech setup` with no terminal listed its ten files and fetched none; `eileen doctor
  claude` with an empty home folder found no CLI, said how to install it and ended with 1; `eileen
  voice render` without the models named the missing files; and `fetch-native --print-env` gave the
  library's path, which the `cp` line takes.
- A run with a recording for the microphone, a capture file for the speakers, scripted words and the
  scripted `claude`. It showed the start's lines and both answers as the steps give them, and the
  steps' `grep` printed the brain's line. With no session bus, its log said that it had no tray and
  no hotkey.
- The words of the other console lines, of the tray's item and of the mute's rules, in the code
  alone.

### What nobody has done yet

- Step 5 with a signed-in CLI, and steps 8 to 13 with a person's voice.
- On Ubuntu 26.04: the whole of steps 2 to 4, step 6 with `arecord`, `aplay` and Eileen's voice, and
  the recognizer and the voice in a run. They have run under WSL2, but for `arecord` and `aplay`
  ([real-speech-record.md](real-speech-record.md)).
- The brain or a job through the real `claude` on Linux. So nobody knows yet that the real model's
  answer in step 10 is spoken long enough to interrupt: its prompt asks for at most two spoken
  sentences and puts a long answer on the screen. The scripted `claude` cannot show which it does.
- The key and the tray since `wp10/mute-press-linux`. Both muted, and the key unmuted, on a laptop
  with Ubuntu 26.04.1 LTS, GNOME Shell 50.1 and kernel 7.0.0-56-generic on 2026-12-24, as WP10's
  maintainer reports.
- `gnome-extensions list --enabled` naming Ubuntu's extension on 26.04.
