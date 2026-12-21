"""Writes tests/fixtures/silero-vad.txt, the reference for `silero::tests::owner_pc`.

It scores a synthetic clip with the pinned Silero VAD model the way `silero::Silero` should:
Silero's own OnnxWrapper (snakers4/silero-vad, utils_vad.py: samples over 32768, 64 samples of
context before each window, the state fed back), started from two silent windows and with the
state cleared after 5 s once 5 windows in a row score under 0.1. The clip is made by arithmetic
that `silero::tests::clip` repeats, so no audio and no model file is committed. Run it from
crates/eileen-speech with the model of models.toml already on disk:

    pip install numpy==2.5.3 onnxruntime==1.32.0
    python -I tools/silero_reference.py <path to silero_vad.onnx>
"""

import hashlib
import sys

import numpy as np
import onnxruntime

SHA256 = "1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3"
WINDOWS = 260
# The vowel's formants (730, 1090 and 2440 Hz), as the two feedback terms of a resonator.
FORMANTS = [(1.8872, -0.9691), (1.7946, -0.9653), (1.1240, -0.9540)]


def clip():
    """Bursts of a buzzing vowel of 24 windows in every 40, each at its own pitch, over noise."""
    state = 7
    memory = [[0.0, 0.0] for _ in FORMANTS]
    out = np.zeros(WINDOWS * 512, dtype=np.int16)
    for n in range(len(out)):
        state = (state * 1664525 + 1013904223) % 2**32
        noise = (state >> 16) % 41 - 20
        burst, place = divmod(n // 512, 40)
        # Bursts 4 and 5 stay quiet, so the state is cleared once.
        voiced = 8 <= place < 32 and burst not in (4, 5)
        period = 110 + 9 * burst + (n // 2048) % 7
        value = 1000.0 if voiced and n % period == 0 else 0.0
        total = 0.0
        for (a, b), last in zip(FORMANTS, memory):
            y = value + a * last[0] + b * last[1]
            last[1] = last[0]
            last[0] = y
            total += y
        out[n] = max(-32768, min(32767, int(total) + noise))
    return out


def main():
    with open(sys.argv[1], "rb") as f:
        model = f.read()
    assert hashlib.sha256(model).hexdigest() == SHA256, "not the model models.toml pins"
    options = onnxruntime.SessionOptions()
    options.intra_op_num_threads = options.inter_op_num_threads = 1
    session = onnxruntime.InferenceSession(model, options, providers=["CPUExecutionProvider"])
    state = np.zeros((2, 1, 128), dtype=np.float32)
    context = np.zeros(64, dtype=np.float32)

    def score(window):
        nonlocal state, context
        audio = np.concatenate([context, window.astype(np.float32) / 32768.0])
        inputs = {"input": audio[None], "state": state, "sr": np.array(16000, dtype=np.int64)}
        out, state = session.run(None, inputs)
        context = audio[-64:]
        return float(out[0, 0])

    for _ in range(2):
        score(np.zeros(512, dtype=np.int16))
    age = quiet = 0
    lines = [
        "# Silero VAD v6.2's score for each window of silero::tests::clip, from",
        "# tools/silero_reference.py; `clear` stands where the state is cleared.",
    ]
    for window in clip().reshape(-1, 512):
        probability = score(window)
        lines.append(f"{probability:.6f}")
        age += 1
        quiet = quiet + 1 if probability < 0.1 else 0
        if age >= 156 and quiet >= 5:
            state, context, age, quiet = np.zeros_like(state), np.zeros_like(context), 0, 0
            lines.append("clear")
    with open("tests/fixtures/silero-vad.txt", "w", encoding="ascii", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
