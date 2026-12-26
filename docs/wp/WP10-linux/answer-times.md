# wp10/answer-times

## Progress

- `wp10/answer-times` (amendment to WP2's `eileen-runtime`, with the line's name in WP0's
  `eileen-trace`, on every OS): the core's log has one INFO line, `turn.answered`, for each turn the
  person spoke that is answered aloud. S1's live run has to record "end of speech to first sound for
  each piece" (LINUX.md section 7, BUILD.md 6.4 and 4.3), and nothing in a run wrote that time.
  - It holds the turn's ID, the route (`fast_path`, `brain`, or `job` once the turn has started one)
    and milliseconds: `first_sound_ms`, and the parts that make it up, `silence_ms`, `settle_ms`,
    `words_ms` and `voice_ms`. No word that was said is in it.
  - The driver reads it off the inputs and effects it passes (`driver/answer.rs`, whose doc says
    where each number starts and ends, its error, and which turns have no line). The core, the
    speech pipe and every contract stay as they are.
  - A log file's lines carry no event name, so find it by its message in
    `logs/eileen.<day>.jsonl` of the data folder: `grep "Eileen answered aloud"`.
  - It advances BUILD.md 6.12 acceptance 3, slice S1 with its latencies recorded, by what records
    them, and closes nothing: no run with the real engines and devices has been timed by it.

## Surprises

- **No event says when the person stopped speaking.** The capture ring keeps each frame's time in
  the audio component, on the device's clock, and the driver never sees it. But a turn's ID holds the
  wall time it was minted at, `SpeechStarted` names the frame, and `EndOfTurn` names the last one, so
  the frames between them, 32 ms each, give the time.
- **`Played` is not when samples were heard.** It says how many the device has been handed, once
  50 ms have been, so the first one comes up to 50 ms after the sound began. The number takes the
  count off. But playback counts a whole buffer as it hands it over, so the count reaches back past
  the first sample by up to the buffer that completed the report, or by more when a late device
  takes several at once. The first form of the code took it as it was, and one run logged 1208 ms
  with 1216 ms of silence in it. The sound is now never timed before the words went to the voice, so
  the parts always add up to the whole, but for the parts of a millisecond each drops.
- **Nothing sounds before an answer yet.** The core asks for an earcon on the brain's route, and the
  audio component only logs it; cached phrases are not built. So the line has no field for one.

## Decisions to record

- The line is the driver's, since only there do the speech process's events, playback's reports, the
  route and the job meet.
- The time is taken from the turn's ID rather than from a new field of `EndOfTurn`, which would be a
  change of the wire. Its error is in the code's doc: short by the time a frame takes to reach the
  speech process and by up to the buffer that completed playback's first report (more when a late
  device takes several at once), and without the delay of the output device.
- A turn's first answer alone is timed. One stopped before its first sound has no line, whatever is
  said for the turn later, and a job's announcement is no answer.
- A turn heard late has a line without `first_sound_ms` and `settle_ms`, rather than a wrong number.

These are WP10's choice, merged under the owner's word of 2026-12-20 that an amendment may merge
once its checks pass; not an owner decision, and open to the owner's word.

## Left for later

- How long a barge-in takes to silence her and a mute to stop capture (BUILD.md 4.3), which are no
  answers.
- The output device's own delay, which no event carries.
- A deep answer (BUILD.md 4.3, "Deep answer, end of speech to the better answer spoken"): it is said
  for its job and no turn, so it has no line. When it takes the place of a reply the brain had not
  begun, that turn is answered aloud and has none either. S1's live run asks for no deep answer.

## Measured, and not yet verified

- Five runs of the real `eileen run`, debug builds, on WSL2 on 2026-12-25, with a recording for the
  microphone, a capture file for the speakers, `--stub-speech` and `--stub-harness`. The recording's
  speech ends at 4,000 ms, the end of a window, and at 11,137 ms, 31 ms before the end of one. The
  recording and the capture start together, so the sound's place in the capture gives the same time:

  | Turn | Logged `first_sound_ms` | From the capture |
  |---|---|---|
  | fast path | 1222, 1219, 1231, 1219, 1222 | 1221, 1221, 1231, 1221, 1231 |
  | brain | 1245, 1243, 1246, 1244, 1245 | 1264, 1264, 1264, 1264, 1264 |

  The first is within 9 ms. The second is short by 18 to 21 ms, most of the rest of its window, as
  the code's doc says. These are no latencies of Eileen's: the stub always waits out the silence cap
  (1,216 ms), and it recognizes, thinks and speaks at once.
- Not yet verified: a run with the real engines, the real `claude` or real devices, and any run on
  Windows or macOS.
