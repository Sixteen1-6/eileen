# wp10/voice-missing-line

## Progress

- `wp10/voice-missing-line` (amendment to WP0's `eileen-contracts`, WP1's `eileen-core`, WP4's
  `eileen-speech` and BUILD.md, on every OS): the console says why Eileen answers without a voice,
  and what to run. Before, it said of each reply how many of its words were not said aloud, and only
  the speech process's log said why.
  - `eileen-speech` sends `VoiceEvent::VoiceLost` with one of three reasons: files of the voice's
    model are missing, it did not load, or it stopped working (three failures in a row, or its
    thread is gone). It sends it at most once in its life, at the start of its connection or when
    the voice is given up. The next process sends it again if it has no voice either.
  - The core puts a `UserError` of the new kind `VoiceLost` on the bus each time, with a sentence
    for each reason. The console prints it as it prints every error, so its code is unchanged. No
    path and no word of a reply is in the event or the sentence.
  - The choices (the event and its three reasons, the sentences, when they are said and that a late
    run is not) are WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge
    once its checks pass; not an owner decision, and open to the owner's word.
  - It advances none of BUILD.md 6.12's acceptance items by itself. It settles the first finding of
    [speech-start-reason.md](speech-start-reason.md).

## Decisions to record

- Why the contracts grew. What the core has without a new field is `ClauseReady` with no samples,
  and that also comes of one failed clause, a voice name the engine does not know, words with
  nothing to say and too much waiting at once, so it cannot name a fix. There is no exit code, since
  the process goes on. The answer to a `Check` has its reason as free text. A look at the data
  folder by `eileen` would need the voice's file list, which only `eileen-speech` has, and would
  miss a voice that does not load or stops.

## Findings for other packages

- **A late run of the voice is told nowhere but in the log** (WP4). While one run of its model is
  past its limit, clauses are only shown. It can come back, and if it does not, the process ends
  for it after 10 s of quiet and the console says that speech starts again.
- **A voice name the engine does not know is told nowhere but in the log** (WP4, WP2): every reply
  in it is only shown.

## Measured, and not yet verified

- The real `eileen` and `eileen-speech`, debug builds linked out of the worktree, on WSL2 on
  2026-12-25, with a recording for the microphone, a capture file for the speakers, the real models
  and the stub for Claude. With `model.q8.gguf` left out, the sentence came with `mic    listening`,
  once over two replies. In a run whose speech process was killed twice, the second process said it
  again; the file was put in place before the third, which said nothing, and its reply was in the
  capture. With that file empty the sentence was the one for a voice that did not load. With every
  file there, nothing was said of the voice.
- The third sentence, of a voice that stops, is seen in unit tests alone.
- Not yet verified: any of it on Windows, on macOS or on a real desktop.
