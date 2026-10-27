# Third-party notices

voice is MIT-licensed, but it links, embeds or downloads other people's
code, models and data. This file lists it, with the copyright and license
each carries: written by hand and reviewed whenever a model, a native
dependency, or the crates behind one changes, except for the Rust crates,
which each release generates (see the end).

Nothing here is GPL, LGPL or AGPL (AGENTS.md forbids shipping any); where
a crate offers a choice of licenses, voice takes it under a permissive
one. The app icon alone is shared under its own license, CC BY-SA 3.0
(see below).

## Models and data

| What | License | Copyright | How voice gets it |
| --- | --- | --- | --- |
| [Pocket TTS](https://huggingface.co/kyutai/pocket-tts-without-voice-cloning), Kyutai's text-to-speech model, in its 6-layer models of English (`english_2026-10`), French, German, Spanish, Portuguese, Italian and Dutch, at revision `a7056f505a4a8ca72d8b5fb1440071d6f1a35739` of `kyutai/pocket-tts-without-voice-cloning` | CC BY 4.0, with Kyutai's terms of use (below) | Kyutai | Not fetched whole: say speaks lineofflight's conversions of them (the next 2 rows). `voice clone` fetches 3 of their tensors by range into the cache: Mimi's downsampling, once, and a pack's `speaker_proj_weight` and `bos_before_voice` the first time a voice of the user's needs that pack. Not shipped. |
| The same models in lineofflight's Core ML conversion, [`lineofflight/pocket-tts-coreml`](https://huggingface.co/lineofflight/pocket-tts-coreml), at revision `689a7e321f65109ccbc51869bb6a73f16268ca95`, made with FluidInference's [mobius](https://github.com/FluidInference/mobius) recipe (`models/tts/pocket_tts/coreml`, on its branch `feat/pocket-tts-flowlm-ane` at `210d6b6d21177115babfece0de5e1795cffec2a2`) | CC BY 4.0 (the weights); Apache-2.0 (the recipe) | Kyutai (the models); FluidInference (the recipe) | Downloaded to the cache on a Mac: English's pack on say's first start, another language's the first time it is spoken. Not shipped. |
| The same models in lineofflight's ONNX export, [`lineofflight/pocket-tts-onnx`](https://huggingface.co/lineofflight/pocket-tts-onnx), at revision `828270feafd9e608eefdb0213c35c27b138a058d`, made with [lomotron/pocket-tts-onnx-export](https://github.com/lomotron/pocket-tts-onnx-export) at `8f52199533098963fe1cbd90bed35bb20d871b5e`, in the layout of KevinAHM's [`pocket-tts-onnx`](https://huggingface.co/KevinAHM/pocket-tts-onnx) | CC BY 4.0 (the weights); MIT (the exporter) | Kyutai (the models); lomotron (the exporter) | Downloaded to the cache on Linux and Windows, as on a Mac. Not shipped. |
| The voices' states, Kyutai's `languages/<model>/embeddings/<voice>.safetensors` at the revision above, which the Core ML packs also carry, and those of the 8 voices cloned from Kokoro's, which only lineofflight's 2 repositories above carry | Each voice's own (see Pocket TTS's voices below) | See below | Downloaded to the cache with a pack, the state of the voice in use; another voice's the first time it speaks. Not shipped. |
| [Pocket TTS with voice cloning](https://huggingface.co/kyutai/pocket-tts), Kyutai's gated `kyutai/pocket-tts`, at revision `db04f0e653473e5c7333c69686ac92b7460b0c1d`: the 42 tensors of Mimi's encoder in `languages/english_2026-10/model.safetensors`, which the open repository above holds as zeros | CC BY 4.0, with Kyutai's terms of use (below) | Kyutai | The user's own download: `voice clone` fetches the 42 tensors of Mimi's encoder into the cache with the user's token, once they accept Kyutai's terms on Hugging Face; never shipped or uploaded. |
| NVIDIA's [Parakeet Unified 0.6B](https://huggingface.co/nvidia/parakeet-unified-en-0.6b) (`parakeet-unified-en-0.6b`), in FluidInference's Core ML conversion, [`parakeet-unified-en-0.6b-coreml`](https://huggingface.co/FluidInference/parakeet-unified-en-0.6b-coreml), at revision `d32e972dd4315f1dc3f6be28fb2aab0ab3e80358`: its decoder, joint and streaming int8 encoder at 70/7/1 | NVIDIA Open Model License (the model, see the note below); the conversion's repository is labeled CC BY 4.0 | NVIDIA (the model); FluidInference (this conversion) | Downloaded to the cache on a Mac, on listen's first start with `language = "english"`, the default. Not shipped. |
| The same model in bobNight's ONNX export, [`parakeet-unified-en-0.6b-onnx`](https://huggingface.co/bobNight/parakeet-unified-en-0.6b-onnx), at revision `09e9060322d99c5f070010724786e6ee090fd51d` | NVIDIA Open Model License (the model); the export's repository is labeled CC BY 4.0 | NVIDIA (the model); bobNight (this export) | Downloaded to the cache on Linux and Windows, as on a Mac. Not shipped. |
| NVIDIA's [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3), in FluidInference's Core ML conversion, [`parakeet-tdt-0.6b-v3-coreml`](https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml), at revision `7dd20fe6b1797d35f5e3307e8b1732d9a178edfe` | CC BY 4.0 | NVIDIA (the model); FluidInference (this conversion) | Downloaded to the cache on a Mac, on listen's first start with `language = "any"`. Not shipped. |
| The same model in istupakov's ONNX export for [onnx-asr](https://github.com/istupakov/onnx-asr), [`parakeet-tdt-0.6b-v3-onnx`](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx), at revision `8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce` | CC BY 4.0 | NVIDIA (the model); istupakov (this export) | Downloaded to the cache on Linux and Windows, as on a Mac. Not shipped. |

**Kyutai's terms of use.** Pocket TTS's model card sets these terms
beside its license, quoted as it gives them:

> Prohibited use: Use of our model must comply with all applicable laws
> and regulations and must not result in, involve, or facilitate any
> illegal, harmful, deceptive, fraudulent, or unauthorized activity.
> Prohibited uses include, without limitation, voice impersonation or
> cloning without explicit and lawful consent; misinformation,
> disinformation, or deception (including fake news, fraudulent calls,
> or presenting generated content as genuine recordings of real people
> or events); and the generation of unlawful, harmful, libelous,
> abusive, harassing, discriminatory, hateful, or privacy-invasive
> content. We disclaim all liability for any non-compliant use.

**NVIDIA's Open Model License.** Parakeet Unified is licensed by NVIDIA
Corporation under the NVIDIA Open Model License,
<https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/>.
It lets the model be used, changed and passed on, commercially too, as
long as whoever passes it on includes the license and this notice; voice
passes on no copy, as each one is fetched from Hugging Face.

## Pocket TTS's voices

A voice is a state of the model, made from a recording of speech.
voice ships 29 voices, as `crates/say/src/voices.rs` lists them: the 21
Kyutai offers under CC BY 4.0 or CC0, and 8 cloned from Kokoro's. The
sources and licenses of Kyutai's are as Kyutai gives them; its model
card points to [kyutai/tts-voices](https://huggingface.co/kyutai/tts-voices)
for each voice's license. Each voice's language is the one Kyutai's
model card lists it under; `daan`, whom the card leaves out, is from
CML-TTS's Dutch, and each of Kokoro's is in the language Kokoro lists it
under. A voice the user makes with `voice clone` is their own, and
stays on their machine.

The states of `emma`, `heart`, `bella`, `nicole`, `siwis`, `alex`,
`dora` and `sara` were made with Kyutai's voice-cloning model from the
output of `bf_emma`, `af_heart`, `af_bella`, `af_nicole`, `ff_siwis`,
`em_alex`, `pf_dora` and `if_sara`, voices of hexgrad's
[Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) (Apache-2.0).
They are synthetic speech. Kokoro names no real speaker behind any of
them but `ff_siwis`, whose training data it gives as the
[SIWIS French Speech Synthesis Database](https://datashare.ed.ac.uk/handle/10283/2353)
by Junichi Yamagishi, Pierre-Edouard Honnet, Philip Garner and
Alexandros Lazaridis (University of Edinburgh, CC BY 4.0).

| Voice | Language | Source | License |
| --- | --- | --- | --- |
| `alba` | English | Alba MacKenna | CC BY 4.0 |
| `anna` | English | VCTK, speaker p228 | CC BY 4.0 |
| `vera` | English | VCTK, speaker p229 | CC BY 4.0 |
| `fantine` | English | VCTK, speaker p244 | CC BY 4.0 |
| `charles` | English | VCTK, speaker p254 | CC BY 4.0 |
| `paul` | English | VCTK, speaker p259 | CC BY 4.0 |
| `eponine` | English | VCTK, speaker p262 | CC BY 4.0 |
| `azelma` | English | VCTK, speaker p303 | CC BY 4.0 |
| `george` | English | VCTK, speaker p315 | CC BY 4.0 |
| `mary` | English | VCTK, speaker p333 | CC BY 4.0 |
| `jane` | English | VCTK, speaker p339 | CC BY 4.0 |
| `michael` | English | VCTK, speaker p360 | CC BY 4.0 |
| `eve` | English | VCTK, speaker p361 | CC BY 4.0 |
| `marius` | English | Kyutai's voice donations | CC0 |
| `javert` | English | Kyutai's voice donations | CC0 |
| `estelle` | French | Unmute | CC0 |
| `lola` | Spanish | Common Voice | CC0 |
| `giovanni` | Italian | Common Voice | CC0 |
| `juergen` | German | Not stated by Kyutai | CC BY 4.0, as Kyutai offers it |
| `daan` | Dutch | CML-TTS | CC BY 4.0 |
| `rafael` | Portuguese | Not stated by Kyutai | CC BY 4.0, as Kyutai offers it |
| `emma` | English | Kokoro-82M's `bf_emma` voice (hexgrad), synthetic speech | Apache-2.0 |
| `heart` | English | Kokoro-82M's `af_heart` voice (hexgrad), synthetic speech | Apache-2.0 |
| `bella` | English | Kokoro-82M's `af_bella` voice (hexgrad), synthetic speech | Apache-2.0 |
| `nicole` | English | Kokoro-82M's `af_nicole` voice (hexgrad), synthetic speech | Apache-2.0 |
| `siwis` | French | Kokoro-82M's `ff_siwis` voice (hexgrad), synthetic speech, trained on the SIWIS French Speech Synthesis Database | Apache-2.0; SIWIS CC BY 4.0 |
| `alex` | Spanish | Kokoro-82M's `em_alex` voice (hexgrad), synthetic speech | Apache-2.0 |
| `dora` | Portuguese | Kokoro-82M's `pf_dora` voice (hexgrad), synthetic speech | Apache-2.0 |
| `sara` | Italian | Kokoro-82M's `if_sara` voice (hexgrad), synthetic speech | Apache-2.0 |

## FluidAudio

Parts of voice are Rust ports of FluidAudio,
<https://github.com/FluidInference/FluidAudio>, by FluidInference, under
the Apache License 2.0, whose text is in
[licenses/FluidAudio-Apache-2.0.txt](licenses/FluidAudio-Apache-2.0.txt).

- `crates/listen/src/engine/unified/coreml/` ports its streaming Parakeet
  Unified code: `StreamingUnifiedAsrManager`, with
  `UnifiedStreamingWindower`, `UnifiedRnntDecoder`, `UnifiedMelExtractor`
  and `AudioMelSpectrogram`. The port is changed from the original:
  rewritten in Rust, without vocabulary boosting, and adapted to listen's
  recognizer interface.
- `crates/listen/src/engine/tdt.rs`, `window.rs` and `coreml.rs` port its
  Parakeet TDT v3 code: `TdtDecoderV3` and `AsrManager`, with
  `TdtModelInference` and `UnifiedStreamingWindower`. The port is changed
  from the original: rewritten in Rust, each window decoded afresh and a
  word typed once whole, and without vocabulary boosting, the language
  filter, the English blocklist or the recovery for a window decoded to
  nothing.
- `crates/say/src/tts/pocket/` ports its Pocket TTS code:
  `PocketTtsSynthesizer`, its text preparation (`normalizeText`,
  `chunkTextWithMetadata`), `SentencePieceTokenizer` and
  `PocketTtsConstantsLoader`. The port is changed from the original:
  rewritten in Rust, at Kyutai's temperature of 0.3, a short text not
  padded, and the transformer on the CPU.

## Other code followed

- `crates/say/src/tts/pocket/onnx.rs` runs lineofflight's ONNX bundles,
  which have the layout of KevinAHM's, as KevinAHM's `pocket_tts_onnx.py`,
  <https://huggingface.co/KevinAHM/pocket-tts-onnx>, runs its own; that
  repository gives its code as Apache-2.0.
- `crates/listen/src/engine/onnx.rs` runs istupakov's Parakeet export as
  onnx-asr, <https://github.com/istupakov/onnx-asr>, runs it; onnx-asr is
  MIT, (c) 2025 Ilya Stupakov.
- `crates/say/src/tts/pocket/mimi/` ports Mimi's encoder,
  `MimiModel.encode_to_latent`, from Kyutai's `pocket-tts` package,
  <https://github.com/kyutai-labs/pocket-tts>, and `prompt.rs` beside
  it the package's `end_on_pause`; `crates/say/src/clone.rs` makes a
  voice's state as the package does, its latents through a pack's
  `speaker_proj_weight` after `bos_before_voice`. The package gives its
  code as MIT.

- `macos/menubar/` follows the menu bar of PerIPan's OpenWhisperer at
  commit 5c9d764, <https://github.com/PerIPan/OpenWhisperer>: a dropdown
  of the last dictations, each a line cut to 50 characters that copies
  the dictation when clicked, over a native, tabbed Settings window.
  `Sources/VoiceMenuBarKit/History.swift`'s `menuLabel` ports its
  `TranscriptHistoryBuffer.menuLabel`, with its tests. OpenWhisperer is
  MIT, (c) 2026 PerIPan.

## Native code built into the binary

| What | License | Copyright | Linking |
| --- | --- | --- | --- |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) 1.31 (via the `ort`/`ort-sys` crates, which fetch a prebuilt archive from `cdn.pyke.io` at build time), which runs say's and listen's models on Linux and Windows | MIT | (c) Microsoft Corporation | Linked into the binary on Linux and Windows only, statically on Linux, where the binary needs no ONNX Runtime library beside it. A Mac builds none: there both parts run on Core ML. |
| [Oniguruma](https://github.com/kkos/oniguruma) (via `onig_sys`, which `tokenizers` pulls in for `parakeet-rs`), linked off the Mac for listen's Parakeet Unified | BSD-2-Clause | (c) 2002-2021 K.Kosako | Compiled from the source `onig_sys` bundles and statically linked, on Linux and Windows only. |
| [SQLite](https://sqlite.org) (via `rusqlite`'s and `libsqlite3-sys`'s `bundled` feature) | Public domain | None claimed; the authors' own text: "The author disclaims copyright to this source code. In place of a legal notice, here is a blessing: may you do good and not evil; may you find forgiveness for yourself and forgive others; may you share freely, never taking more than you give." ([sqlite.org/copyright.html](https://sqlite.org/copyright.html)) | Compiled from bundled source and statically linked. |

`ort` and `ort-sys` are also ordinary Rust crates under their own
license (MIT/Apache-2.0); see Rust crates below. The entries above are for
the C and C++ code those crates carry, which crate metadata alone doesn't
cover.

On Windows, built from source, the archive `ort-sys` fetches also holds
Microsoft's `DirectML.dll`, which `scripts/install.ps1` copies beside
`voice.exe`. No release ships it.

ONNX Runtime's license text (Microsoft's upstream `LICENSE`; not vendored
in any crate's source since `ort-sys` fetches a prebuilt archive, so it is
reproduced here in full):

```
MIT License

Copyright (c) Microsoft Corporation

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## App icon

`macos/icon.png` and `macos/AppIcon.icns` are made from "Shure mikrofon
55S.jpg" by Holger Ellgaard,
<https://commons.wikimedia.org/wiki/File:Shure_mikrofon_55S.jpg>, under
CC BY-SA 3.0, <https://creativecommons.org/licenses/by-sa/3.0/>. Changed
from the original: the background removed, the maker's badge and plate
removed, the color muted, cropped and set on a macOS icon tile. The icon
is shared under the same license, CC BY-SA 3.0, not voice's MIT license.

## Rust crates

The release binary also compiles in about 270 Rust crates, all under the
permissive licenses `about.toml` accepts; the count is an estimate from
`cargo tree`, and each release regenerates the list. `scripts/notices.sh`
lists each one with its license text, from `Cargo.lock`, and the release
runs it: the copy of this file in every release carries them all here,
in place of this paragraph. A release is for the Mac only, so it leaves
out what only Linux and Windows link, such as `ort` and `ort-sys` (MIT
or Apache-2.0), through which say and listen run ONNX Runtime there, and
`parakeet-rs` (MIT or Apache-2.0), through which listen runs Parakeet
Unified; `cargo about` lists those for another target.
