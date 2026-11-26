#!/bin/sh
# Fetch dictation's models, pinned by revision: Parakeet Unified, which
# hears English, and Parakeet TDT v3, which hears any language; and on a
# Mac Parakeet Ultra, which hears every language there. On a Mac the Core
# ML exports (FluidInference), Unified's offline encoder among them, kept
# for Unified's and v3's own tests and the speech round trips, which hear
# through v3; elsewhere the ONNX exports (bobNight's of Unified,
# istupakov's of v3). The files are the ones crates/listen/src/models.rs
# pins, each encoder last, or pinned there before Ultra. `voice models
# dictation --fetch` fetches only what the settings need; the tests and
# the Linux VM hear through all. speech's models come with `voice models
# speech --fetch`.
#   scripts/fetch-models.sh [directory]
set -eu
# Where voice looks: the directory given, else the system's cache.
if [ -n "${1:-}" ]; then DEST="$1"
elif [ "$(uname)" = Darwin ]; then DEST="$HOME/Library/Caches/voice"
else DEST="${XDG_CACHE_HOME:-$HOME/.cache}/voice"; fi
CM_REV=7dd20fe6b1797d35f5e3307e8b1732d9a178edfe
OX_REV=8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce
UCM_REV=d32e972dd4315f1dc3f6be28fb2aab0ab3e80358
UOX_REV=09e9060322d99c5f070010724786e6ee090fd51d
UR_REV=95eaa59a39d4394f047a4dc5cce480388a60d1b6
get() { # repo rev path outdir
  out="$4/$3"; mkdir -p "$(dirname "$out")"
  [ -s "$out" ] && { echo "have $3"; return; }
  curl -fL --retry 3 -sS -o "$out.part" "https://huggingface.co/$1/resolve/$2/$3" && mv "$out.part" "$out" && echo "got $3"
}
if [ "$(uname)" = Darwin ]; then
UCM="$DEST/parakeet-unified-en-0.6b-coreml"
for f in config.json metadata.json vocab.json; do get FluidInference/parakeet-unified-en-0.6b-coreml $UCM_REV $f "$UCM"; done
for m in parakeet_unified_decoder parakeet_unified_joint_decision_single_step parakeet_unified_encoder_streaming_70_7_7_int8 parakeet_unified_encoder_int8; do
  for p in analytics/coremldata.bin coremldata.bin model.mil weights/weight.bin; do
    get FluidInference/parakeet-unified-en-0.6b-coreml $UCM_REV "$m.mlmodelc/$p" "$UCM"
  done
done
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
du -sh "$UCM" "$CM" "$UR"
exit 0
fi
UOX="$DEST/parakeet-unified-en-0.6b-onnx"
for f in tokenizer.model vocab.txt decoder_joint.int8.onnx encoder.int8.onnx encoder.int8.onnx.data; do get bobNight/parakeet-unified-en-0.6b-onnx $UOX_REV $f "$UOX"; done
OX="$DEST/parakeet-tdt-0.6b-v3-onnx"
for f in vocab.txt nemo128.onnx decoder_joint-model.int8.onnx encoder-model.int8.onnx; do get istupakov/parakeet-tdt-0.6b-v3-onnx $OX_REV $f "$OX"; done
du -sh "$UOX" "$OX"
