# Acknowledgements

voice is MIT-licensed and uses the open source models, voices and code
below, none of it GPL, LGPL or AGPL. Models and voices download as
they're needed; the app ships only spaCy's small English tagger.

[CC BY 4.0]: https://creativecommons.org/licenses/by/4.0/
[CC0]: https://creativecommons.org/publicdomain/zero/1.0/
[Apache-2.0]: https://www.apache.org/licenses/LICENSE-2.0
[MIT]: https://opensource.org/license/mit
[VCTK]: https://datashare.ed.ac.uk/handle/10283/3443
[Kokoro-82M]: https://huggingface.co/hexgrad/Kokoro-82M

## Models

 - [Pocket TTS](https://huggingface.co/kyutai/pocket-tts-without-voice-cloning) by Kyutai ([CC BY 4.0]), converted to [Core ML](https://huggingface.co/lineofflight/pocket-tts-coreml) and [ONNX](https://huggingface.co/lineofflight/pocket-tts-onnx)
 - [Pocket TTS with voice cloning](https://huggingface.co/kyutai/pocket-tts) by Kyutai ([CC BY 4.0]), its encoder only
 - [Parakeet Unified 0.6B](https://huggingface.co/nvidia/parakeet-unified-en-0.6b) by NVIDIA ([NVIDIA Open Model License](https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/)), in [Core ML](https://huggingface.co/FluidInference/parakeet-unified-en-0.6b-coreml) and [ONNX](https://huggingface.co/bobNight/parakeet-unified-en-0.6b-onnx)
 - [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) by NVIDIA ([CC BY 4.0]), in [Core ML](https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml) and [ONNX](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx)
 - [en_core_web_sm](https://github.com/explosion/spacy-models/releases/tag/en_core_web_sm-3.8.0) 3.8.0 by ExplosionAI ([MIT](crates/say/assets/tagger/LICENSE)), its part-of-speech tagger only, embedded in the binary

## Voices

21 from Kyutai's [tts-voices](https://huggingface.co/kyutai/tts-voices),
and 8 cloned from hexgrad's [Kokoro-82M], which are synthetic. A voice
you make with `voice clone` is your own.

 - `alba`: Alba MacKenna ([CC BY 4.0])
 - `anna`: [VCTK] p228 ([CC BY 4.0])
 - `vera`: [VCTK] p229 ([CC BY 4.0])
 - `fantine`: [VCTK] p244 ([CC BY 4.0])
 - `charles`: [VCTK] p254 ([CC BY 4.0])
 - `paul`: [VCTK] p259 ([CC BY 4.0])
 - `eponine`: [VCTK] p262 ([CC BY 4.0])
 - `azelma`: [VCTK] p303 ([CC BY 4.0])
 - `george`: [VCTK] p315 ([CC BY 4.0])
 - `mary`: [VCTK] p333 ([CC BY 4.0])
 - `jane`: [VCTK] p339 ([CC BY 4.0])
 - `michael`: [VCTK] p360 ([CC BY 4.0])
 - `eve`: [VCTK] p361 ([CC BY 4.0])
 - `marius` and `javert`: Kyutai's voice donations ([CC0])
 - `estelle`: Unmute ([CC0])
 - `lola` and `giovanni`: Common Voice ([CC0])
 - `juergen` and `rafael`: source not stated ([CC BY 4.0])
 - `daan`: CML-TTS ([CC BY 4.0])
 - `emma`, `heart`, `bella`, `nicole`, `alex`, `dora` and `sara`: [Kokoro-82M] ([Apache-2.0])
 - `siwis`: [Kokoro-82M] ([Apache-2.0]), trained on [SIWIS](https://datashare.ed.ac.uk/handle/10283/2353) ([CC BY 4.0])

## Code

 - [FluidAudio](https://github.com/FluidInference/FluidAudio) by FluidInference ([Apache-2.0](licenses/FluidAudio-Apache-2.0.txt)), ported in part to Rust
 - [pocket-tts](https://github.com/kyutai-labs/pocket-tts) by Kyutai ([MIT]), its encoder ported to Rust
 - [pocket-tts-onnx](https://huggingface.co/KevinAHM/pocket-tts-onnx) by KevinAHM ([Apache-2.0])
 - [onnx-asr](https://github.com/istupakov/onnx-asr) by Ilya Stupakov ([MIT])
 - [OpenWhisperer](https://github.com/PerIPan/OpenWhisperer) by PerIPan ([MIT])
 - [Hex](https://github.com/anomalyco/hex) by Christopher Langton ([MIT]), whose speech detector, release tail and pause cut listen's follow
 - [transcribe.cpp](https://github.com/anomalyco/transcribe.cpp) by the transcribe.cpp authors ([MIT]), whose vocabulary rescoring for Parakeet listen's follows
 - [mobius](https://github.com/FluidInference/mobius) by FluidInference ([Apache-2.0]), for the Core ML conversion
 - [pocket-tts-onnx-export](https://github.com/lomotron/pocket-tts-onnx-export) by lomotron ([MIT]), for the ONNX export
 - [spaCy](https://github.com/explosion/spaCy) and [thinc](https://github.com/explosion/thinc) by ExplosionAI ([MIT]), whose tagger network, word attributes and hashes are ported to Rust
 - [SQLite](https://sqlite.org) ([public domain](https://sqlite.org/copyright.html))
 - [ONNX Runtime](https://github.com/microsoft/onnxruntime) by Microsoft ([MIT]), off the Mac
 - [Oniguruma](https://github.com/kkos/oniguruma) by K.Kosako ([BSD-2-Clause](https://github.com/kkos/oniguruma/blob/master/COPYING)), off the Mac

## App icon

 - Cropped and recolored from [a photo](https://commons.wikimedia.org/wiki/File:Shure_mikrofon_55S.jpg) by Holger Ellgaard, and like it [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)

## Kyutai's terms of use

Pocket TTS's model card sets these terms beside its license:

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

## Rust crates

The app also builds in about 270 Rust crates, each under a permissive
license `about.toml` accepts. Each release lists them here, with their
license texts, by running `scripts/notices.sh`.
