"""Writes tests/fixtures/smart-turn-mel.txt, the reference for `mel::tests`.

Smart Turn's own preparation (pipecat-ai/smart-turn, inference.py and audio_utils.py): keep the
last 8 s, put zeros before a shorter clip, then WhisperFeatureExtractor(chunk_length=8) with
padding to 128,000 samples, truncation and do_normalize on. The two clips are integer signals
that `mel::tests::clip` builds the same way, so no audio file is committed.

The reference is the extractor's numpy path. With torch installed it takes a float32 torch path
instead, about 1e-5 away, so the script refuses to run then. Run it from crates/eileen-speech,
in a virtual environment with only these two packages:

    pip install numpy==2.2.6 transformers==4.57.3
    python -I tools/mel_reference.py
"""

import numpy as np
import transformers
from transformers import WhisperFeatureExtractor

STRIDE = 97


def clip(length, seed):
    """The clip `mel::tests::clip` makes: a 400 Hz triangle, a 667 Hz square in odd half
    seconds and noise, under a gain that changes every half second and is 0 in two of eight."""
    gains = [0, 1, 3, 2, 4, 1, 0, 2]
    state = seed
    out = np.zeros(length, dtype=np.int16)
    for n in range(length):
        state = (state * 1664525 + 1013904223) % 2**32
        noise = (state >> 16) % 1001 - 500
        phase = n % 40
        triangle = -4000 + phase * 400 if phase < 20 else 4000 - (phase - 20) * 400
        half = n // 8000
        square = (1000 if (n // 12) % 2 == 0 else -1000) if half % 2 == 1 else 0
        out[n] = gains[half % 8] * (triangle + square + noise) // 4
    return out


def features(samples):
    audio = samples.astype(np.float32) / 32768.0
    audio = audio[-128000:]
    if len(audio) < 128000:
        audio = np.concatenate([np.zeros(128000 - len(audio), dtype=np.float32), audio])
    extractor = WhisperFeatureExtractor(chunk_length=8)
    out = extractor(
        audio,
        sampling_rate=16000,
        return_tensors="np",
        padding="max_length",
        max_length=8 * 16000,
        truncation=True,
        do_normalize=True,
    )
    return out.input_features[0].astype(np.float32)


def main():
    # The reference is the extractor's numpy path, which it takes only without torch.
    assert not transformers.is_torch_available(), "run in a virtual environment without torch"
    lines = [
        "# Smart Turn's log-mel of the clips in mel::tests, from tools/mel_reference.py.",
        "# Per clip: its length and seed, the 80 rows' means, the 800 frames' means, then every",
        f"# {STRIDE}th value of the 80 x 800 features in row-major order.",
    ]
    for length, seed in [(51200, 7), (150000, 11)]:
        mel = features(clip(length, seed))
        assert mel.shape == (80, 800)
        lines.append(f"clip {length} {seed}")
        lines.append("rows " + " ".join(f"{v:.8g}" for v in mel.mean(axis=1, dtype=np.float64)))
        lines.append("frames " + " ".join(f"{v:.8g}" for v in mel.mean(axis=0, dtype=np.float64)))
        lines.append("every " + " ".join(f"{v:.8g}" for v in mel.reshape(-1)[::STRIDE]))
    with open("tests/fixtures/smart-turn-mel.txt", "w", encoding="ascii", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
