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
# its noise. The plans, one a model say speaks, all of them unless named:
#
#   en10  English 2026-10, charles and alba: the bake-off's 5 sentences and
#         10 more
#   fr    French, 6 layers, estelle: the bake-off's sentence and 4 more
#   nl    Dutch, daan: the bake-off's sentence and 4 more
#   es    Spanish, lola: the bake-off's sentence
#   pt    Portuguese, charles: the bake-off's sentence, said in Portuguese
#         here, as the bake-off has none
#   de    German, 6 layers, juergen: the bake-off's sentence
#   it    Italian, giovanni: as pt
#
# The weights are the ones lineofflight's packs in target/pocket-packs/coreml
# converted: Kyutai's ungated models at kyutai/pocket-tts-without-voice-cloning,
# revision a7056f50 (2026-10-21). Each voice is the pack's own state, its
# tokenizer the pack's SentencePiece model, so only the engine differs. Each
# clip is generated from its seed at the package's defaults (temperature
# 0.3, 1 flow step). `curl` fetches the weights once; nothing else uses the
# network.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
main=$(cd "$(git rev-parse --path-format=absolute --git-common-dir)/.." && pwd)
bakeoff=${BAKEOFF_DIR:-$main/target/tts-bakeoff}
ours=$root/target/pocket-packs/coreml/v2.1
out=$root/target/pocket-parakeet/reference
revision=a7056f505a4a8ca72d8b5fb1440071d6f1a35739
mkdir -p "$out/weights" "$out/seeds"

fetch() { # <model> <sha256>
  local file=$out/weights/$1.safetensors
  if ! echo "$2  $file" | shasum -a 256 -c --status 2>/dev/null; then
    curl -fsSL --retry 3 -o "$file" \
      "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/$revision/languages/$1/model.safetensors"
    echo "$2  $file" | shasum -a 256 -c --status
  fi
}
plans=("$@")
[ ${#plans[@]} -gt 0 ] || plans=(en10 fr nl es pt de it)
for plan in "${plans[@]}"; do
  case $plan in
    en10) fetch english_2026-10 4c56cbd171c63e8a26ea61f5d48b8a0cd8f3c51f4652c0ab9a19bfcced8c931d ;;
    fr) fetch french 56366cfed6c25bfcd3bf4c61e66e06efaf52e78a5d06e1dcade1c588495bc699 ;;
    nl) fetch dutch 59b5c3249ab05e8b5fcb0a296e9b0cb0c0a20da5e1fd28c04bb90b2175612aeb ;;
    es) fetch spanish c4988ff376692f2ab1e85b17350755b08f16e49c0b5f0de8b271efa9abd71de7 ;;
    pt) fetch portuguese 28e20f32515ba8bd0eaec69671f11f8921414fcdc375aa072fa09f46cc1057c5 ;;
    de) fetch german 9fe42605604832349e3f495177bde56b77ae8fee73b2ed4b63236092ccde7621 ;;
    it) fetch italian 16365c43eaabee9b222cd414d6a48f0976b4800a21fe5d55253f645eff7eeb1f ;;
    *) echo "no plan $plan: en10, fr, nl, es, pt, de or it" >&2; exit 1 ;;
  esac
done

# shellcheck disable=SC1091
. "$bakeoff/env.sh"
HF_HUB_OFFLINE=1 "$bakeoff/venv-pocket/bin/python" -I - "$bakeoff" "$ours" "$out" "${plans[@]}" <<'PY'
import json, sys, wave
from pathlib import Path

import numpy as np
import torch
import yaml
import pocket_tts
from pocket_tts import TTSModel

bakeoff, ours, out = (Path(a) for a in sys.argv[1:4])
wanted = sys.argv[4:]
configs = Path(pocket_tts.__file__).parent / "config"
sentences = {s["id"]: s["text"] for s in json.loads((bakeoff / "sentences.json").read_text())}
# Beyond the bake-off's: English as an agent speaks it, with numbers,
# acronyms and numbers that end a sentence; Dutch and French alike; and the
# bake-off's sentence in Portuguese and Italian, as its Spanish says it.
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
    "pt-1": "Encontrei o erro e os testes voltam a passar.",
    "it-1": "Ho trovato l'errore e i test passano di nuovo.",
})
# Each plan: its sentences' language, its model (the pack's directory, the
# package's config and the weights), the voices and how many of the
# sentences.
plans = {
    "en10": ("en", "english_2026-10", ["charles", "alba"], 15),
    "fr": ("fr", "french", ["estelle"], 5),
    "nl": ("nl", "dutch", ["daan"], 5),
    "es": ("es", "spanish", ["lola"], 1),
    "pt": ("pt", "portuguese", ["charles"], 1),
    "de": ("de", "german", ["juergen"], 1),
    "it": ("it", "italian", ["giovanni"], 1),
}
for plan in wanted:
    code, name, voices, count = plans[plan]
    pack = ours / name
    spec = yaml.safe_load((configs / f"{name}.yaml").read_text())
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
