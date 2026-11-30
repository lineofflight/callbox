#!/bin/sh
# Fetch dictation's models, pinned by revision. On a Mac the Core ML
# exports (FluidInference): Parakeet Ultra, which hears every language
# there, and Parakeet TDT v3, kept for its own tests and the speech round
# trips, which hear through it. Elsewhere the ONNX exports: Parakeet
# Unified (bobNight's), which hears English, and v3 (istupakov's), which
# hears any language. The files are the ones crates/listen/src/models.rs
# pins, each encoder last, or pinned there before Ultra. `callbox models
# dictation --fetch` fetches only what the settings need; the tests and
# the Linux VM hear through all. speech's models come with `callbox models
# speech --fetch`.
#   scripts/fetch-models.sh [directory]
set -eu
# Where callbox looks: the directory given, else the system's cache.
if [ -n "${1:-}" ]; then DEST="$1"
elif [ "$(uname)" = Darwin ]; then DEST="$HOME/Library/Caches/callbox"
else DEST="${XDG_CACHE_HOME:-$HOME/.cache}/callbox"; fi
CM_REV=7dd20fe6b1797d35f5e3307e8b1732d9a178edfe
OX_REV=8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce
UOX_REV=09e9060322d99c5f070010724786e6ee090fd51d
UR_REV=95eaa59a39d4394f047a4dc5cce480388a60d1b6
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
UR="$DEST/parakeet-ultra-coreml"
get FluidInference/parakeet-ultra-coreml $UR_REV Preprocessor.mlmodelc/metadata.json "$UR"
for m in Preprocessor Decoder JointDecisionv3; do
  for p in analytics/coremldata.bin coremldata.bin model.mil weights/weight.bin; do
    get FluidInference/parakeet-ultra-coreml $UR_REV "$m.mlmodelc/$p" "$UR"
  done
done
get FluidInference/parakeet-ultra-coreml $UR_REV parakeet_v3_vocab.json "$UR"
for p in analytics/coremldata.bin coremldata.bin model.mil weights/weight.bin; do
  get FluidInference/parakeet-ultra-coreml $UR_REV "Encoder.mlmodelc/$p" "$UR"
done
du -sh "$CM" "$UR"
exit 0
fi
UOX="$DEST/parakeet-unified-en-0.6b-onnx"
for f in tokenizer.model vocab.txt decoder_joint.int8.onnx encoder.int8.onnx encoder.int8.onnx.data; do get bobNight/parakeet-unified-en-0.6b-onnx $UOX_REV $f "$UOX"; done
OX="$DEST/parakeet-tdt-0.6b-v3-onnx"
for f in vocab.txt nemo128.onnx decoder_joint-model.int8.onnx encoder-model.int8.onnx; do get istupakov/parakeet-tdt-0.6b-v3-onnx $OX_REV $f "$OX"; done
du -sh "$UOX" "$OX"
