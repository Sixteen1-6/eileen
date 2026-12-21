"""Writes tests/fixtures/nemo-mel.txt, the reference for `nemo_mel::tests`.

The recognizer, Nemotron streaming EN 0.6B, was trained on the log-mel of NeMo's
FilterbankFeatures (nemo/collections/asr/parts/preprocessing/features.py). `features` below is
that class's `forward` on one clip, step by step, without the steps the model's own settings turn
off: dither (training only), normalisation and padding to a multiple. The mel filters come from
the function that `transformers`' extractor for this model takes them from. Neither NeMo nor that
extractor runs here, because both need torch, whose float32 FFT is also less exact than this.

The clips are integer signals that `nemo_mel::tests` builds the same way, so no audio is
committed. Run it from crates/eileen-speech, in a virtual environment with only these packages
(`-B` because the import of mel_reference would leave a __pycache__ folder in the repository):

    pip install numpy==2.5.5 transformers==5.27.1
    python -B -I tools/nemo_mel_reference.py
"""

import sys
from pathlib import Path

import numpy as np
from transformers.audio_utils import mel_filter_bank

# `-I` leaves this folder out of the search path.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from mel_reference import clip

# The model's preprocessor settings: 128 features, window_size 0.025, window_stride 0.01, n_fft
# 512. The other two are NeMo's defaults, which the model does not change.
RATE = 16000
MELS = 128
N_FFT = 512
WINDOW = 400
HOP = 160
PREEMPHASIS = 0.97
GUARD = 2**-24

STRIDE = 97

# `mel_reference`'s clip starts with this much silence, which would hide how the first frames,
# half of them before the clip, are padded.
SILENCE = 8000

# Each clip's name, length and seed, and what is done to its samples, which reach about 4,500.
CLIPS = [
    ("speaking", 64000, 7, lambda sample: sample),
    # At most 9 of the 32,768 steps either way: about -71 dBFS.
    ("quiet", 32000, 11, lambda sample: sample // 512),
    # Cut off at both ends of the 16-bit range.
    ("full", 32000, 13, lambda sample: np.clip(sample * 8, -32768, 32767)),
]


def samples(length, seed, change):
    return change(clip(SILENCE + length, seed)[SILENCE:].astype(np.int32)).astype(np.int16)


def features(audio):
    audio = audio.astype(np.float64) / 32768.0
    audio = np.concatenate([audio[:1], audio[1:] - PREEMPHASIS * audio[:-1]])
    # torch.stft with center=True and pad_mode="constant": zeros on both sides, and a window
    # shorter than the FFT in the FFT's middle. np.hanning is torch's periodic=False.
    padded = np.pad(audio, N_FFT // 2)
    side = (N_FFT - WINDOW) // 2
    window = np.pad(np.hanning(WINDOW).astype(np.float32), side).astype(np.float64)
    frames = np.lib.stride_tricks.sliding_window_view(padded, N_FFT)[::HOP]
    power = np.abs(np.fft.rfft(frames * window, axis=1)) ** 2
    filters = mel_filter_bank(
        num_frequency_bins=N_FFT // 2 + 1,
        num_mel_filters=MELS,
        min_frequency=0.0,
        max_frequency=RATE / 2,
        sampling_rate=RATE,
        norm="slaney",
        mel_scale="slaney",
        dtype=np.float32,
    )
    mel = np.log(power @ filters.astype(np.float64) + GUARD)
    # The frames whose window ends inside the clip. A stream has no end to pad.
    return mel[: 1 + (len(audio) - WINDOW // 2) // HOP]


def main():
    lines = [
        "# The recognizer's log-mel of the clips in nemo_mel::tests, from",
        "# tools/nemo_mel_reference.py. Per clip: its name, length and seed, the 128 mel rows'",
        f"# means, the frames' means, then every {STRIDE}th value, frame after frame.",
    ]
    for name, length, seed, change in CLIPS:
        mel = features(samples(length, seed, change))
        lines.append(f"clip {name} {length} {seed}")
        lines.append("rows " + " ".join(f"{v:.8g}" for v in mel.mean(axis=0)))
        lines.append("frames " + " ".join(f"{v:.8g}" for v in mel.mean(axis=1)))
        lines.append("every " + " ".join(f"{v:.8g}" for v in mel.reshape(-1)[::STRIDE]))
    with open("tests/fixtures/nemo-mel.txt", "w", encoding="ascii", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
