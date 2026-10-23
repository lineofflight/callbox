#!/usr/bin/env bash
# Pocket TTS through PyTorch, as Kyutai's own package speaks it: the
# reference say's Core ML port is checked against (`tts::pocket::coreml`'s
# `the_reference_audio_matches_by_level`, and the costs in
# target/pocket-parakeet/say-costs.md).
#
# It runs in the speech-engine bake-off's environment, venv-pocket, from
# the main checkout's target/tts-bakeoff (or $BAKEOFF_DIR), and writes
# target/pocket-parakeet/reference/<lang>-<voice>-<n>.wav: the bake-off's 5
# English sentences in charles and alba, and its German one in juergen, from
# seed 0; and the same from seeds 1 to 4 as
# reference/seeds/<lang>-<voice>-<n>-s<seed>.wav, so a level is checked
# against the model's own spread and not one draw of its noise.
#
# The weights are the ones FluidInference converted: Kyutai's ungated
# `english_2026-04` and `german` at kyutai/pocket-tts-without-voice-cloning
# 2026-04-17 (d29db797), whose text embeddings and BOS latent are the
# packs' to the bit; the package's own `english` and `german` are newer
# models. Each voice is the pack's own state, its tokenizer the pack's
# SentencePiece model, so only the engine differs. Each clip is generated
# from its seed at the package's defaults (temperature 0.3, 1 flow step).
# `curl` fetches the weights once; nothing else uses the network.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
main=$(cd "$(git rev-parse --path-format=absolute --git-common-dir)/.." && pwd)
bakeoff=${BAKEOFF_DIR:-$main/target/tts-bakeoff}
pack=$HOME/Library/Caches/voice/pocket-tts-coreml/v2.1
out=$root/target/pocket-parakeet/reference
rev=d29db7978e464fb90cb3359ee0c69a273b9142cc
mkdir -p "$out/weights" "$out/seeds"

fetch() { # <language dir upstream> <name> <sha256>
  local file=$out/weights/$2.safetensors
  if ! echo "$3  $file" | shasum -a 256 -c --status 2>/dev/null; then
    curl -fsSL --retry 3 -o "$file" \
      "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/$rev/languages/$1/model.safetensors"
    echo "$3  $file" | shasum -a 256 -c --status
  fi
}
fetch english_2026-04 english be9c6b4876d3f30740a8225dfcaa2e43dc4aeb753c15272735bee16bbb4abb0a
fetch german german 40825d6b86ba45dbd539dc2137a63f5198174eed37e41ab15046055851e93341

# shellcheck disable=SC1091
. "$bakeoff/env.sh"
HF_HUB_OFFLINE=1 "$bakeoff/venv-pocket/bin/python" -I - "$bakeoff" "$pack" "$out" <<'PY'
import json, sys, wave
from pathlib import Path

import numpy as np
import torch
import yaml
import pocket_tts
from pocket_tts import TTSModel

bakeoff, pack, out = (Path(a) for a in sys.argv[1:])
configs = Path(pocket_tts.__file__).parent / "config"
sentences = json.loads((bakeoff / "sentences.json").read_text())
plans = [("en", "english", "english_2026-04", ["charles", "alba"]), ("de", "german", "german", ["juergen"])]
for code, name, config, voices in plans:
    spec = yaml.safe_load((configs / f"{config}.yaml").read_text())
    spec["weights_path"] = str(out / "weights" / f"{name}.safetensors")
    spec.pop("weights_path_without_voice_cloning", None)
    spec["flow_lm"]["lookup_table"]["tokenizer"] = "sentencepiece"
    spec["flow_lm"]["lookup_table"]["tokenizer_path"] = str(pack / name / "constants_bin" / "tokenizer.model")
    local = out / "weights" / f"{name}.yaml"
    local.write_text(yaml.safe_dump(spec))
    model = TTSModel.load_model(config=str(local))
    for voice in voices:
        state = model.get_state_for_audio_prompt(str(pack / name / "constants_bin" / f"{voice}.safetensors"))
        for s in sentences:
            if s["language"] != code:
                continue
            n = s["id"].split("-")[-1]
            for seed in range(5):
                torch.manual_seed(seed)
                audio = model.generate_audio(state, s["text"]).detach().cpu().numpy().astype(np.float32)
                clip = f"{code}-{voice}-{n}"
                path = out / f"{clip}.wav" if seed == 0 else out / "seeds" / f"{clip}-s{seed}.wav"
                with wave.open(str(path), "wb") as w:
                    w.setnchannels(1)
                    w.setsampwidth(2)
                    w.setframerate(model.sample_rate)
                    w.writeframes((np.clip(audio, -1, 1) * 32767).astype("<i2").tobytes())
                print(f"{path.name}: {len(audio) / model.sample_rate:.2f} s")
PY
