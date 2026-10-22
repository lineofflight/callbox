#!/bin/sh
# Fetch listen's model, Parakeet Unified, pinned by revision: on a Mac the
# Core ML export (FluidInference), elsewhere the ONNX export (bobNight).
# say's models come with `voice models say --fetch`.
#   scripts/fetch-models.sh [directory]
set -eu
# Where voice looks: the directory given, else the system's cache.
if [ -n "${1:-}" ]; then DEST="$1"
elif [ "$(uname)" = Darwin ]; then DEST="$HOME/Library/Caches/voice"
else DEST="${XDG_CACHE_HOME:-$HOME/.cache}/voice"; fi
CM_REV=d32e972dd4315f1dc3f6be28fb2aab0ab3e80358
OX_REV=09e9060322d99c5f070010724786e6ee090fd51d
get() { # repo rev path outdir
  out="$4/$3"; mkdir -p "$(dirname "$out")"
  [ -s "$out" ] && { echo "have $3"; return; }
  curl -fL --retry 3 -sS -o "$out.part" "https://huggingface.co/$1/resolve/$2/$3" && mv "$out.part" "$out" && echo "got $3"
}
if [ "$(uname)" = Darwin ]; then
CM="$DEST/parakeet-unified-en-0.6b-coreml"
for f in config.json metadata.json vocab.json; do get FluidInference/parakeet-unified-en-0.6b-coreml $CM_REV $f "$CM"; done
for m in parakeet_unified_decoder parakeet_unified_joint_decision_single_step parakeet_unified_encoder_streaming_70_7_1_int8 parakeet_unified_encoder_streaming_70_2_2_int8; do
  for p in analytics/coremldata.bin coremldata.bin model.mil weights/weight.bin; do
    get FluidInference/parakeet-unified-en-0.6b-coreml $CM_REV "$m.mlmodelc/$p" "$CM"
  done
done
du -sh "$CM"
exit 0
fi
OX="$DEST/parakeet-unified-en-0.6b-onnx"
for f in README.md tokenizer.model vocab.txt decoder_joint.int8.onnx encoder.int8.onnx encoder.int8.onnx.data; do get bobNight/parakeet-unified-en-0.6b-onnx $OX_REV $f "$OX"; done
du -sh "$OX"
