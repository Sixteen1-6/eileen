"""Writes tests/fixtures/smart-turn.txt, the reference for `smart_turn::tests::owner_pc`.

It scores eight synthetic turns with the pinned Smart Turn model the way pipecat-ai/smart-turn's
inference.py does: the features of tools/mel_reference.py in, the one number out, which is already
a probability. The turns are the clips of the two other tools, made by arithmetic that the Rust
tests repeat, so no audio and no model file is committed: "tones <samples>" is mel_reference's
clip, and "vowels <samples>" the start of silero_reference's, half of them cut 7 windows into a
pause, where Eileen asks.

The tool refuses to write a reference that would not show a wrong input: some turn's score has to
move well past the test's tolerance when the zeros go after the audio, and some when the rows and
columns are swapped. Run it from crates/eileen-speech, in a virtual environment with only these
packages (without torch, as tools/mel_reference.py says), with the model of models.toml already on
disk; 1.28.0 is the release nearest the shipped ONNX Runtime 1.28.2:

    pip install numpy==2.2.6 transformers==4.57.3 onnxruntime==1.28.0
    python -I tools/smart_turn_reference.py <path to smart-turn-v3.2-cpu.onnx>
"""

import hashlib
import sys
from pathlib import Path

import numpy as np
import onnxruntime
import transformers

# `-I` leaves this folder out of the search path.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import mel_reference
import silero_reference

SHA256 = "2bb026316b14a660486a75b1733cd3fbab8c2fd0314dc9af7be49f8cca967e4f"
TURNS = [
    ("tones", 51200),
    ("tones", 150000),
    # Inside the first vowel, then 7 quiet windows after the first, second and third.
    ("vowels", 28 * 512),
    ("vowels", 39 * 512),
    ("vowels", 79 * 512),
    ("vowels", 119 * 512),
    # 38 quiet windows after the fourth, where the silence cap ends a turn.
    ("vowels", 190 * 512),
    # Over 8 s, and cut inside a vowel.
    ("vowels", 260 * 512),
]
# Three times the test's tolerance.
SHOWS = 0.15


def main():
    assert not transformers.is_torch_available(), "run in a virtual environment without torch"
    with open(sys.argv[1], "rb") as f:
        model = f.read()
    assert hashlib.sha256(model).hexdigest() == SHA256, "not the model models.toml pins"
    options = onnxruntime.SessionOptions()
    options.intra_op_num_threads = 4
    options.inter_op_num_threads = 1
    session = onnxruntime.InferenceSession(model, options, providers=["CPUExecutionProvider"])

    def score(features):
        out = session.run(["logits"], {"input_features": features[None]})[0]
        assert out.size == 1
        return float(out.reshape(-1)[0])

    lines = [
        "# Smart Turn v3.2's score for each turn of smart_turn::tests::owner_pc, from",
        f"# tools/smart_turn_reference.py on ONNX Runtime {onnxruntime.__version__}: the clip, its",
        "# samples and the score.",
    ]
    late_zeros = swapped = 0.0
    for kind, samples in TURNS:
        if kind == "tones":
            audio = mel_reference.clip(samples, 7)
        else:
            audio = silero_reference.clip()[:samples]
        assert len(audio) == samples
        features = mel_reference.features(audio)
        right = score(features)
        zeros = np.zeros(max(0, 128000 - samples), dtype=np.int16)
        after = mel_reference.features(np.concatenate([audio, zeros]))
        late_zeros = max(late_zeros, abs(score(after) - right))
        swapped = max(swapped, abs(score(features.T.reshape(80, 800)) - right))
        lines.append(f"{kind} {samples} {right:.6f}")
    print("\n".join(lines[3:]))
    print(f"zeros after the audio move a score by up to {late_zeros:.3f}, a swap by {swapped:.3f}")
    assert min(late_zeros, swapped) > SHOWS, "these turns would not show a wrong input: change them"
    with open("tests/fixtures/smart-turn.txt", "w", encoding="ascii", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
