#!/usr/bin/env bash
# Pocket TTS through PyTorch, as Kyutai's own package speaks it: the
# reference say's Core ML port is checked against (`tts::pocket::coreml`'s
# `the_reference_audio_matches_by_level`, and the costs in
# target/pocket-parakeet/say-costs.md).
#
#   scripts/pocket-reference.sh [plan...]
#
# It runs in the speech-engine bake-off's environment, venv-pocket, from
# the main checkout's target/tts-bakeoff (or $BAKEOFF_DIR), and writes
# target/pocket-parakeet/reference/<plan>-<voice>-<n>.wav from seed 0, and
# the same from seeds 1 to 4 as reference/seeds/<plan>-<voice>-<n>-s<seed>.wav,
# so a level is checked against the model's own spread and not one draw of
# its noise. The plans, all of them unless named:
#
#   en    English of April 2026 (FluidInference's and KevinAHM's), charles
#         and alba: the bake-off's 5 sentences and 10 more
#   de    German, juergen: the bake-off's sentence
#   fr24  French, 24 layers, of April 2026 (FluidInference's), estelle: the
#         bake-off's sentence and 4 more
#   en10  English 2026-10 (lineofflight's), as en
#   fr    French, 6 layers (lineofflight's), as fr24
#   nl    Dutch (lineofflight's), daan: the bake-off's sentence and 4 more
#
# The weights are the ones each pack converts: Kyutai's ungated models at
# kyutai/pocket-tts-without-voice-cloning, those of April 2026 at d29db797
# (2026-04-17), whose text embeddings and BOS latent are FluidInference's
# packs' to the bit, and the newer ones at a7056f50 (2026-10-21), which
# lineofflight's packs in target/pocket-packs/coreml converted. Each voice
# is the pack's own state, its tokenizer the pack's SentencePiece model, so
# only the engine differs. Each clip is generated from its seed at the
# package's defaults (temperature 0.3, 1 flow step). `curl` fetches the
# weights once; nothing else uses the network.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
main=$(cd "$(git rev-parse --path-format=absolute --git-common-dir)/.." && pwd)
bakeoff=${BAKEOFF_DIR:-$main/target/tts-bakeoff}
fluid=$HOME/Library/Caches/voice/pocket-tts-coreml/v2.1
ours=$root/target/pocket-packs/coreml/v2.1
out=$root/target/pocket-parakeet/reference
april=d29db7978e464fb90cb3359ee0c69a273b9142cc
newer=a7056f505a4a8ca72d8b5fb1440071d6f1a35739
mkdir -p "$out/weights" "$out/seeds"

fetch() { # <revision> <language dir upstream> <name> <sha256>
  local file=$out/weights/$3.safetensors
  if ! echo "$4  $file" | shasum -a 256 -c --status 2>/dev/null; then
    curl -fsSL --retry 3 -o "$file" \
      "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/$1/languages/$2/model.safetensors"
    echo "$4  $file" | shasum -a 256 -c --status
  fi
}
plans=("$@")
[ ${#plans[@]} -gt 0 ] || plans=(en de fr24 en10 fr nl)
for plan in "${plans[@]}"; do
  case $plan in
    en) fetch $april english_2026-04 english be9c6b4876d3f30740a8225dfcaa2e43dc4aeb753c15272735bee16bbb4abb0a ;;
    de) fetch $april german german 40825d6b86ba45dbd539dc2137a63f5198174eed37e41ab15046055851e93341 ;;
    fr24) fetch $april french_24l french_24l e5f95d55f8524948ef0be523542b15639a4d1b01bc2e1f1974f981d288d20229 ;;
    en10) fetch $newer english_2026-10 english_2026-10 4c56cbd171c63e8a26ea61f5d48b8a0cd8f3c51f4652c0ab9a19bfcced8c931d ;;
    fr) fetch $newer french french 56366cfed6c25bfcd3bf4c61e66e06efaf52e78a5d06e1dcade1c588495bc699 ;;
    nl) fetch $newer dutch dutch 59b5c3249ab05e8b5fcb0a296e9b0cb0c0a20da5e1fd28c04bb90b2175612aeb ;;
    *) echo "no plan $plan: en, de, fr24, en10, fr or nl" >&2; exit 1 ;;
  esac
done

# shellcheck disable=SC1091
. "$bakeoff/env.sh"
HF_HUB_OFFLINE=1 "$bakeoff/venv-pocket/bin/python" -I - "$bakeoff" "$fluid" "$ours" "$out" "${plans[@]}" <<'PY'
import json, sys, wave
from pathlib import Path

import numpy as np
import torch
import yaml
import pocket_tts
from pocket_tts import TTSModel

bakeoff, fluid, ours, out = (Path(a) for a in sys.argv[1:5])
wanted = sys.argv[5:]
configs = Path(pocket_tts.__file__).parent / "config"
sentences = {s["id"]: s["text"] for s in json.loads((bakeoff / "sentences.json").read_text())}
# Beyond the bake-off's: English as an agent speaks it, with numbers,
# acronyms and numbers that end a sentence; and Dutch and French alike.
sentences.update({
    "en-6": "The build took 14 minutes, so I've split the integration tests across 4 runners.",
    "en-7": "I've updated the API client, and the JSON parser now handles empty arrays.",
    "en-8": "The SSH key on the CI server had expired, so every deploy failed.",
    "en-9": "I've bumped the timeout to 30 seconds, and the flaky test hasn't failed since.",
    "en-10": "There are 3 open pull requests, and the oldest one has been waiting for 12 days.",
    "en-11": "The error count dropped from 90 to 7.",
    "en-12": "Of the 40 tests in that file, the one that fails is number 17.",
    "en-13": "The queue was backed up all morning, but it's now down to 3.",
    "en-14": "I've raised the retry limit from 5 to 8.",
    "en-15": "The URL in the README still pointed at the old docs, so I've fixed it.",
    "nl-2": "De nieuwe versie staat klaar, maar ik wil eerst de documentatie nog even bijwerken.",
    "nl-3": "Het script draait nu in 12 seconden in plaats van bijna een volle minuut.",
    "nl-4": "Er zat een fout in de configuratie, waardoor de server bij het opstarten steeds vastliep.",
    "nl-5": "Zal ik de wijzigingen samenvoegen met de hoofdtak, of wil je ze eerst zelf bekijken?",
    "fr-2": "La nouvelle version est prête, mais je voudrais d'abord mettre à jour la documentation.",
    "fr-3": "Le script tourne maintenant en 12 secondes au lieu d'une minute entière.",
    "fr-4": "Il y avait une erreur dans la configuration, et le serveur se bloquait à chaque démarrage.",
    "fr-5": "Veux-tu que je fusionne les modifications dans la branche principale, ou préfères-tu les relire d'abord ?",
})
# Each plan: its sentences' language, its pack's directory, the package's
# config, the weights, the voices and how many of the sentences.
plans = {
    "en": ("en", fluid / "english", "english_2026-04", "english", ["charles", "alba"], 15),
    "de": ("de", fluid / "german", "german", "german", ["juergen"], 1),
    "fr24": ("fr", fluid / "french_24l", "french_24l", "french_24l", ["estelle"], 5),
    "en10": ("en", ours / "english_2026-10", "english_2026-10", "english_2026-10", ["charles", "alba"], 15),
    "fr": ("fr", ours / "french", "french", "french", ["estelle"], 5),
    "nl": ("nl", ours / "dutch", "dutch", "dutch", ["daan"], 5),
}
for plan in wanted:
    code, pack, config, name, voices, count = plans[plan]
    spec = yaml.safe_load((configs / f"{config}.yaml").read_text())
    spec["weights_path"] = str(out / "weights" / f"{name}.safetensors")
    spec.pop("weights_path_without_voice_cloning", None)
    spec["flow_lm"]["lookup_table"]["tokenizer"] = "sentencepiece"
    spec["flow_lm"]["lookup_table"]["tokenizer_path"] = str(pack / "constants_bin" / "tokenizer.model")
    local = out / "weights" / f"{name}.yaml"
    local.write_text(yaml.safe_dump(spec))
    model = TTSModel.load_model(config=str(local))
    for voice in voices:
        state = model.get_state_for_audio_prompt(str(pack / "constants_bin" / f"{voice}.safetensors"))
        for n in range(1, count + 1):
            text = sentences[f"{code}-{n}"]
            for seed in range(5):
                torch.manual_seed(seed)
                audio = model.generate_audio(state, text).detach().cpu().numpy().astype(np.float32)
                clip = f"{plan}-{voice}-{n}"
                path = out / f"{clip}.wav" if seed == 0 else out / "seeds" / f"{clip}-s{seed}.wav"
                with wave.open(str(path), "wb") as w:
                    w.setnchannels(1)
                    w.setsampwidth(2)
                    w.setframerate(model.sample_rate)
                    w.writeframes((np.clip(audio, -1, 1) * 32767).astype("<i2").tobytes())
                print(f"{path.name}: {len(audio) / model.sample_rate:.2f} s")
PY
