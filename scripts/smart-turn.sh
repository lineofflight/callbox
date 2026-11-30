#!/usr/bin/env bash
# Smart Turn v3.2 for hands-free dictation on a Mac: downloads Pipecat's
# ONNX export (BSD-2-Clause, about 31 MB), converts it to Core ML in a
# throwaway Python environment, and puts it with callbox's models, or in
# the directory given, as smart-turn-v3-coreml/SmartTurn.mlmodelc.
#
#   scripts/smart-turn.sh [models dir]
#
# Needs uv. callbox loads it as dictation turns on: restart dictation to
# pick it up. Without it, the words alone end a tapped dictation.
set -euo pipefail

models="${1:-$HOME/Library/Caches/callbox}"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/model" "$work/out"
curl -fsSL -o "$work/model/smart-turn-v3.2-gpu.onnx" \
  https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/main/smart-turn-v3.2-gpu.onnx
uv venv -q "$work/venv"
VIRTUAL_ENV="$work/venv" uv pip install -q \
  numpy onnx onnxruntime onnx2torch torch coremltools transformers
"$work/venv/bin/python" -I "$here/smart-turn.py" "$work/model/smart-turn-v3.2-gpu.onnx" "$work/out"

mkdir -p "$models/smart-turn-v3-coreml"
rm -rf "$models/smart-turn-v3-coreml/SmartTurn.mlmodelc"
cp -R "$work/out/SmartTurn.mlmodelc" "$models/smart-turn-v3-coreml/"
echo "Smart Turn is in $models/smart-turn-v3-coreml"
