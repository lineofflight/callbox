"""Smart Turn v3.2 to Core ML: Pipecat's unquantized ONNX export through
PyTorch to an ML program, compiled, checked against ONNX Runtime; and the
Whisper features of a chirp, for `listen::smart_turn`'s test.

    python smart-turn.py <smart-turn-v3.2-gpu.onnx> <out dir>

Run by scripts/smart-turn.sh, which makes its environment.
"""

import shutil
import sys
from pathlib import Path

import coremltools as ct
import numpy as np
import onnx
import onnxruntime as ort
import torch
from onnx2torch import convert
from transformers import WhisperFeatureExtractor

src, out = sys.argv[1], Path(sys.argv[2])
RATE = 16000

graph = onnx.load(src)
# onnx2torch has no allowzero=1, which differs only for a 0 in a shape:
# never, with the fixed input of (1, 80, 800).
for node in graph.graph.node:
    if node.op_type == "Reshape":
        for attr in node.attribute:
            if attr.name == "allowzero":
                attr.i = 0
model = convert(graph).eval()
with torch.no_grad():
    traced = torch.jit.trace(model, torch.randn(1, 80, 800))
ml = ct.convert(
    traced,
    inputs=[ct.TensorType(name="input_features", shape=(1, 80, 800), dtype=np.float32)],
    outputs=[ct.TensorType(name="probability", dtype=np.float32)],
    minimum_deployment_target=ct.target.macOS14,
    compute_precision=ct.precision.FLOAT32,
    convert_to="mlprogram",
)
ml.short_description = "Smart Turn v3.2 (pipecat-ai, BSD-2-Clause): how likely a turn is complete"

work = out / "SmartTurn.mlpackage"
ml.save(str(work))
compiled = ct.utils.compile_model(str(work))
target = out / "SmartTurn.mlmodelc"
shutil.rmtree(target, ignore_errors=True)
shutil.copytree(compiled, target)
shutil.rmtree(work)

sess = ort.InferenceSession(src)
worst = 0.0
for seed in range(5):
    f = np.random.default_rng(seed).standard_normal((1, 80, 800)).astype(np.float32) * 0.5
    a = float(np.ravel(sess.run(None, {"input_features": f})[0])[0])
    b = float(np.ravel(ml.predict({"input_features": f})["probability"])[0])
    worst = max(worst, abs(a - b))
print(f"Core ML within {worst:.1e} of ONNX Runtime")
assert worst < 1e-4

# The features listen's test checks against: a 2 s chirp, padded at its
# start to 8 s, as Smart Turn's inference.py gives audio.
t = np.arange(2 * RATE) / RATE
chirp = (0.3 * np.sin(2 * np.pi * (200 * t + 150 * t * t))).astype(np.float32)
audio = np.pad(chirp, (8 * RATE - len(chirp), 0))
features = WhisperFeatureExtractor(chunk_length=8)(
    audio,
    sampling_rate=RATE,
    return_tensors="np",
    padding="max_length",
    max_length=8 * RATE,
    truncation=True,
    do_normalize=True,
).input_features[0]
for m, k in [(0, 799), (10, 700), (12, 700), (13, 700), (8, 650), (3, 610)]:
    print(f"features ({m}, {k}): {features[m, k]:.5f}")
print(f"features mean: {features.mean():.6f}")
print(f"wrote {target}")
