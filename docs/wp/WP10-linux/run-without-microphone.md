# wp10/run-without-microphone

## Progress

- `wp10/run-without-microphone` (docs): LINUX.md section 7 has "The run without a microphone",
  beside the attended run of S1-L. Eileen's own voice says three questions into a file, the file
  takes the microphone's place, her answers come from the speakers, and her log says how long each
  took. This file adds where that wait goes, as measured on `main` at 8618233d5. It changes no code.
  - It advances BUILD.md 6.12 acceptance 3 by a procedure and by measurements under WSL2, and closes
    nothing: nobody has taken the steps on Ubuntu 26.04, and slice S1 needs the attended run.

## Surprises

- **The recording starts with the program, not when she listens.** The audio component captures from
  the start and keeps up to 180 s for the speech process (`eileen-audio`'s `ring`). A question said
  1 s into the file, while the models still loaded, was answered all the same, but its log line had
  no `first_sound_ms`. So the steps put 8 s of quiet first, against the 3.6 s a start took here.
- **`--audio-source` refuses the voice's own files on Linux.** They have 24 kHz; it takes 16, 44.1
  and 48 kHz (`HEARD_HZ` in `crates/eileen-cli/src/wiring/routes.rs`), and `eileen voice render` has
  no option for a rate or a pause. Hence the Python lines in the steps.

## Decisions to record

- The steps join the files with Python. BUILD.md 3.2 keeps Python out of the v0.1 build, which these
  lines are no part of, and `docs/progress/README.md` runs a script the same way. Ubuntu 26.04.1's
  desktop image lists `python3` 3.14.3 in its manifest, so nothing is installed for it.
- Each sample is written twice instead of resampled. What that adds lies above 12 kHz, and Eileen's
  own conversion to 16 kHz filters it out.

These are WP10's choice, not an owner decision, and open to the owner's word.

## Measured, and not yet verified

All of it is on one computer, a Ryzen 5 5600X under WSL2 with Ubuntu 24.04, with one synthetic voice
(Eileen's own), a file in place of a microphone, a file in place of the speakers, a scripted brain
that answers at once, and no real desktop. Nobody timed Windows or macOS, so nothing here compares
systems. A person's voice may give other shares.

### The steps, on 2026-12-26

On `main` at ce7903419, debug build. The steps' own commands, taken out of LINUX.md, with
`--audio-sink capture:<file>` added to each run, a home folder of their own and no session bus.

- Three runs with the script: all three questions heard word for word and answered, `listening`
  3.6 s after the start, and Ctrl+C's signal ended each with 0 within 0.8 s. `first_sound_ms` was
  670 to 717 for "Eileen, what time is it?", 1378 to 1420 for "What time is it?", which ran to the
  limit of 1.2 s each time, and 680 to 714 for the meeting.
- One run without `--stub-harness` and with no `claude` installed: both times were answered, and the
  meeting with "I can't find Claude Code, so I can't answer: make sure it is installed, then start
  me again."
- In these four runs the first sound over -45 dBFS came 85 to 137 ms later after the question's true
  end than the log's number says.
- Run once more each way with `main` at d972b5fef merged in: the same words heard and answered, and
  0 at the end. With the script `first_sound_ms` was 695, 1373 and 668, in the order of the steps.
- Not tried: Ubuntu 26.04 and its Python 3.14 (3.12 ran here), `aplay`, real speakers, GNOME's
  dialog, the real `claude` and a release build.

### How long the answer takes

On `main` at 8618233d5, release build, 12 runs, medians in milliseconds, the range in brackets.
#1441 and #1447 changed the voice's sound and clauses since, so set none of these numbers against
the ones above.

| Question | First sample, by the log | First sound that can be heard, from the question's true end |
|---|---|---|
| "Eileen, what time is it?" | 595 (583 to 657) | 794 (770 to 842) |
| "What time is it?" | 1260 (592 to 1276) | 1450 (782 to 1481) |
| "Eileen, when is my next meeting?", scripted brain | 589 (544 to 712) | 784 (741 to 898) |

"Can be heard" means over -45 dBFS. The log counts from 52 to 66 ms (medians) after the true end,
and each answer then began with 129 or 139 ms of near silence, which #1441 has cut since.

### Which part of the wait is what

"Eileen, what time is it?", 24 turns of the same commit with trace lines added, medians in
milliseconds after the question's true end.

| Part | From | To | What it is |
|---|---|---|---|
| Silence before the vote | 88 | 284 | From the first silent window until Smart Turn is asked |
| The vote | 284 | 335 | 34 ms of work, then seen at the next window |
| The settle | 88 | 580 | The recognizer's four encoder runs of about 122 ms, one after the other, beside the vote |
| The window | 580 | 598 | The turn ends when the next 32 ms window is looked at |
| The core | 598 | 598.5 | Half a millisecond from the turn's end to the order at the voice |
| The voice | 598.5 | 644 | Its first piece of sound |

- So a turn that the vote ends waits for the settle: it finished after the vote in 72 of 72 turns of
  the table's three questions.

### The limit of 1.2 s

A turn whose vote stays under its bar of 90 waits for the limit, about 650 ms longer.

| Phrase | Turns that ran to the limit |
|---|---|
| "What time is it?" | 23 of 36 |
| "Eileen, what time is it?" | 0 of 44 |
| "Eileen, mute." | 15 of 36 |

- For 12 of the 36 "Eileen, mute." the limit is read off the console's times, not off a trace.
- Smart Turn's score jitters as the silence grows. One clip of "What time is it?" scored 86, 82, 8
  and 91 at four lengths of silence in turn, and 29 of 162 clips were under 90 at the first vote.

### An early end of the settle loses words

Two rules were tried on 2,150 settles of 54 phrases, at three speeds and three levels of noise. The
rules were worked out on recorded settles, not built.

| The settle ends once there are words and | Settles that lost a word |
|---|---|
| one encoder run has added nothing | 179 of 2,150 |
| two runs in a row have added nothing | 115 of 2,150 |

What is lost is a short word after her name or a comma: "Eileen, no", "Thanks, bye", "Eileen, wait",
and "Eileen, mute" too. An earlier try on 641 settles lost nothing, because none of its phrases had
a name followed by a short command. Nobody should build either rule again without recordings of
people.

## Findings for other packages

- **Where an answer's wait goes** (WP4; the code is the same on every OS). The turn's end, the
  recognizer and the voice belong to the voice group, so the numbers above are offered to it, and
  this record proposes no change. `wp10/settle-sooner-linux` is to shorten the settle on Linux, and
  its own record will say by how much.
