#!/bin/sh
# Fetch listen's model, Parakeet TDT v3, pinned by revision: on a Mac the
# Core ML export (FluidInference), elsewhere the ONNX export (istupakov).
# The files are the ones crates/listen/src/models.rs pins, the encoder
# last. say's models come with `voice models say --fetch`.
#   scripts/fetch-models.sh [directory]
set -eu
# Where voice looks: the directory given, else the system's cache.
if [ -n "${1:-}" ]; then DEST="$1"
elif [ "$(uname)" = Darwin ]; then DEST="$HOME/Library/Caches/voice"
else DEST="${XDG_CACHE_HOME:-$HOME/.cache}/voice"; fi
CM_REV=7dd20fe6b1797d35f5e3307e8b1732d9a178edfe
OX_REV=8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce
get() { # repo rev path outdir
  out="$4/$3"; mkdir -p "$(dirname "$out")"
  [ -s "$out" ] && { echo "have $3"; return; }
  curl -fL --retry 3 -sS -o "$out.part" "https://huggingface.co/$1/resolve/$2/$3" && mv "$out.part" "$out" && echo "got $3"
}
if [ "$(uname)" = Darwin ]; then
CM="$DEST/parakeet-tdt-0.6b-v3-coreml"
mlmodelc() { # name
  for p in analytics/coremldata.bin coremldata.bin metadata.json model.mil weights/weight.bin; do
    get FluidInference/parakeet-tdt-0.6b-v3-coreml $CM_REV "$1.mlmodelc/$p" "$CM"
  done
}
for m in Preprocessor Decoder JointDecision; do mlmodelc $m; done
get FluidInference/parakeet-tdt-0.6b-v3-coreml $CM_REV parakeet_v3_vocab.json "$CM"
mlmodelc Encoder
du -sh "$CM"
exit 0
fi
OX="$DEST/parakeet-tdt-0.6b-v3-onnx"
for f in vocab.txt nemo128.onnx decoder_joint-model.int8.onnx encoder-model.int8.onnx; do get istupakov/parakeet-tdt-0.6b-v3-onnx $OX_REV $f "$OX"; done
du -sh "$OX"
