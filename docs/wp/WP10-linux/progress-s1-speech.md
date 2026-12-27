# wp10/progress-s1-speech

## Progress

- `wp10/progress-s1-speech` (amendment of WP0's `docs/progress/`, after
  `wp10/run-microphone-linux`): `S1_LINUX` in `build_data.py` judges the six speech steps slice S1
  gained, and corrects the count for Linux. It builds nothing for a user.
  - Phonon (#870), the recognizer's thread (#892), the order of the listening events (#893) and the
    speech rules (#897) are code with no part for one OS, so their merge counts for Linux too. The
    speech process starts Phonon since #1005, and it has spoken with its model on Linux
    ([real-speech-record.md](real-speech-record.md)).
  - `wp4/s1-speech-native` (#888) and `wp4/s1-speech-nemotron` (#930), both merged since, each
    count by their own branch beside `wp10/onnxruntime-linux-row` and `wp10/speech-engines-linux`.
    The series' last step needs both. `wp4/s1-speech-phonemes` (#735, closed unmerged) is gone.
  - The audio devices step and `wp2/s1-live` need `wp10/run-microphone-linux`, since a Windows run
    has its microphone since #889, and the tray step names `wp10/cli-wire-shell-linux`.
  - The notes that `main` had made false are true again. `status.json` is unchanged.
  - At 6070926e the script gave 32 of 44 steps on Linux before, and gives 35 with this change and
    36 with `wp10/run-microphone-linux` merged, the same 36 steps Windows counts.
  - The choice of what each step needs on Linux is WP10's, merged under the owner's word of
    2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to
    the owner's word. It advances none of BUILD.md 6.12's acceptance items.
