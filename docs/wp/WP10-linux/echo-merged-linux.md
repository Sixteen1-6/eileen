# wp10/echo-merged-linux

## Progress

- `wp10/echo-merged-linux` (docs): corrects what the owner's #1469 (echo cancellation in a run) made
  false in LINUX.md and in two of WP10's records, and records what it does on Linux. It changes no
  code.
  - It advances BUILD.md 6.12 acceptance 3 by evidence alone, and closes nothing.

## Decisions to record

- The attended run of S1-L keeps its headphones: nobody has tried echo cancellation on Linux in a
  real room. This is WP10's choice, merged under the owner's word of 2026-12-20 that an amendment
  may merge once its checks pass; not an owner decision, and open to the owner's word.

## Measured, and not yet verified

By an agent on 2026-12-26, on `main` at e1ed0dbd1 with `wp10/settle-sooner-linux` merged in, a debug
build under WSL2. A private PipeWire 1.6.2 from Ubuntu 26.04's packages gave virtual devices, one
room with an echo (35 ms late, 10 dB down) and one without, which is what headphones are. The speech
models were the real ones, the brain was the stub, and the three requests of a run were one
synthetic voice. The same build ran with the canceller and without it, 8 runs of each in each room,
in turns.

| 24 requests each | Dry, without | Dry, with | Echo, without | Echo, with |
|---|---|---|---|---|
| Turns nobody said | 0 | 0 | 16 | 0 |
| End of a request to her first sound, median | 661 ms | 721 ms | 680 ms | 761 ms |
| The same, mean | 667 ms | 957 ms | 816 ms | 889 ms |
| Turns ended by the 1.2 s cap | 0 | 7 | 4 | 4 |

- **It works.** Without it she heard herself twice in every run in the room with the echo. With it,
  never, and every request was answered.
- **It costs about 46 ms on every turn:** about 31 ms in which a frame waits for the next one, whose
  first samples complete its last 10 ms chunk, and about 15 ms in the canceller.
- **The rest is Smart Turn's vote.** The filters change its score a little, and a score that falls
  under 90 leaves the turn to the 1.2 s cap. On the same 48 dry recordings the vote failed 7 times
  before the filters and 15 times after them: 13 votes were lost and 5 were won. On the 16 of them
  that say "Eileen, what time is it?" it failed 3 and 10 times. It hangs on the voice, though: this
  one was slowed to 0.84 of its speed, and at its own speed none of 48 votes failed, before or
  after. So this is no measure of what a person will meet. WP4's record has 154 requests in 14
  voices, where the filters moved a few in a hundred.
- **The trial of #1288 on 2026-12-25 said more than this:** 660 to 700 ms later in the dry room.
  That was the gap between a turn that the vote ends and one that the cap ends, in medians of five
  runs.

Not verified: a person's voice, a real room, a real microphone or headphones, PulseAudio with the
merged form, and a release build. In each group of four runs the form with the canceller came first
and last, so a drift within a group is not ruled out.

## Findings for other packages

- **A second look at a pause would save most capped turns** (WP4). A pause gets one vote, asked
  after 224 ms of silence. Asked again on recordings with 512 ms more, it passed for 10 of the 11
  turns above that the cap had ended with the canceller in. This was tried on recordings only.
  Before anyone builds it, it needs people who pause in the middle of a request, though speech
  within 2 s of a turn goes on with it since #1456.
