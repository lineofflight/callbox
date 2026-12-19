#!/usr/bin/env bash
# The clips `cargo test --release -p listen --test turn_eval` replays: the
# English ones of Pipecat's Smart Turn v3.2 test set (CC BY 4.0, 7,820
# clips, about 2 GB as WAV), each labelled a finished turn or not, with what
# Pipecat's own code and ONNX model make of it in clips.tsv beside them.
# For measuring only: none of it is committed or shipped.
#
#   scripts/turn-eval-data.sh [dir]
#
# Needs uv. Downloads 4.8 GB, a shard at a time on each of 5 threads, and
# keeps only the clips.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
out="${1:-$here/../target/turn-eval/data}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$out"
curl -fsSL -o "$work/smart-turn.onnx" \
  https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/main/smart-turn-v3.2-gpu.onnx
uv venv -q --python 3.12 "$work/venv"
VIRTUAL_ENV="$work/venv" uv pip install -q numpy pyarrow soundfile onnxruntime transformers
"$work/venv/bin/python" -I "$here/turn-eval-data.py" "$work" "$out"
