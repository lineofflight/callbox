# Acknowledgements

voice is MIT-licensed. It uses the open source models, voices and code
below. None of it is GPL, LGPL or AGPL. The models and voices download
to voice's cache as they're needed; the app ships none of them.

[CC BY 4.0]: https://creativecommons.org/licenses/by/4.0/
[CC0]: https://creativecommons.org/publicdomain/zero/1.0/
[Apache-2.0]: https://www.apache.org/licenses/LICENSE-2.0
[NVIDIA Open Model License]: https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/

## Models

 - [Pocket TTS](https://huggingface.co/kyutai/pocket-tts-without-voice-cloning) by Kyutai ([CC BY 4.0], with Kyutai's terms of use below), spoken from lineofflight's [Core ML conversion](https://huggingface.co/lineofflight/pocket-tts-coreml), made with FluidInference's [mobius](https://github.com/FluidInference/mobius) ([Apache-2.0](https://github.com/FluidInference/mobius/blob/main/LICENSE)), and [ONNX export](https://huggingface.co/lineofflight/pocket-tts-onnx), made with lomotron's [pocket-tts-onnx-export](https://github.com/lomotron/pocket-tts-onnx-export) ([MIT](https://github.com/lomotron/pocket-tts-onnx-export/blob/main/LICENSE))
 - [Pocket TTS with voice cloning](https://huggingface.co/kyutai/pocket-tts) by Kyutai ([CC BY 4.0], with the same terms): Mimi's encoder, which `voice clone` fetches with your own Hugging Face token
 - [Parakeet Unified 0.6B](https://huggingface.co/nvidia/parakeet-unified-en-0.6b) by NVIDIA ([NVIDIA Open Model License]), in FluidInference's [Core ML conversion](https://huggingface.co/FluidInference/parakeet-unified-en-0.6b-coreml) and bobNight's [ONNX export](https://huggingface.co/bobNight/parakeet-unified-en-0.6b-onnx)
 - [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) by NVIDIA ([CC BY 4.0]), in FluidInference's [Core ML conversion](https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml) and istupakov's [ONNX export](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx)

## Voices

A voice is a state of Pocket TTS made from a recording. 21 are Kyutai's
[tts-voices](https://huggingface.co/kyutai/tts-voices), with the source
and license Kyutai gives each. 8 were cloned with Kyutai's model from
voices of hexgrad's [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M),
which are synthetic speech. A voice you make with `voice clone` is your
own and stays on your computer.

 - `alba`, English: Alba MacKenna ([CC BY 4.0])
 - `anna`, `vera`, `fantine`, `charles`, `paul`, `eponine`, `azelma`, `george`, `mary`, `jane`, `michael` and `eve`, English: [VCTK](https://datashare.ed.ac.uk/handle/10283/3443) speakers p228, p229, p244, p254, p259, p262, p303, p315, p333, p339, p360 and p361 ([CC BY 4.0])
 - `marius` and `javert`, English: Kyutai's voice donations ([CC0])
 - `estelle`, French: Unmute ([CC0])
 - `lola`, Spanish, and `giovanni`, Italian: Common Voice ([CC0])
 - `juergen`, German, and `rafael`, Portuguese: source not stated by Kyutai ([CC BY 4.0], as Kyutai offers them)
 - `daan`, Dutch: CML-TTS ([CC BY 4.0])
 - `emma`, `heart`, `bella` and `nicole`, English, `alex`, Spanish, `dora`, Portuguese, and `sara`, Italian: Kokoro's `bf_emma`, `af_heart`, `af_bella`, `af_nicole`, `em_alex`, `pf_dora` and `if_sara` ([Apache-2.0])
 - `siwis`, French: Kokoro's `ff_siwis` ([Apache-2.0]), trained on the [SIWIS French Speech Synthesis Database](https://datashare.ed.ac.uk/handle/10283/2353) by Junichi Yamagishi, Pierre-Edouard Honnet, Philip Garner and Alexandros Lazaridis, University of Edinburgh ([CC BY 4.0])

## Code

 - [FluidAudio](https://github.com/FluidInference/FluidAudio) by FluidInference ([Apache-2.0](licenses/FluidAudio-Apache-2.0.txt)): its Parakeet Unified, Parakeet TDT v3 and Pocket TTS code, ported to Rust and changed, as each ported file says
 - [pocket-tts](https://github.com/kyutai-labs/pocket-tts) by Kyutai ([MIT](https://github.com/kyutai-labs/pocket-tts/blob/main/LICENSE)): Mimi's encoder and how a voice is cloned, ported to Rust
 - [pocket-tts-onnx](https://huggingface.co/KevinAHM/pocket-tts-onnx) by KevinAHM ([Apache-2.0]): how its ONNX bundles run, followed off the Mac
 - [onnx-asr](https://github.com/istupakov/onnx-asr) by Ilya Stupakov ([MIT](https://github.com/istupakov/onnx-asr/blob/main/LICENSE)): how Parakeet's ONNX export runs, followed off the Mac
 - [OpenWhisperer](https://github.com/PerIPan/OpenWhisperer) by PerIPan ([MIT](https://github.com/PerIPan/OpenWhisperer/blob/main/LICENSE)): the menu bar's dictation history, its line cut to 50 characters ported
 - [SQLite](https://sqlite.org) ([public domain](https://sqlite.org/copyright.html)), built into the binary
 - [ONNX Runtime](https://github.com/microsoft/onnxruntime) by Microsoft ([MIT](https://github.com/microsoft/onnxruntime/blob/main/LICENSE)) and [Oniguruma](https://github.com/kkos/oniguruma) by K.Kosako ([BSD-2-Clause](https://github.com/kkos/oniguruma/blob/master/COPYING)), built into the binary on Linux and Windows only

## App icon

 - Made from [Shure mikrofon 55S.jpg](https://commons.wikimedia.org/wiki/File:Shure_mikrofon_55S.jpg) by Holger Ellgaard ([CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)), with the background, badge and plate removed, the color muted, and cropped onto a macOS icon tile. The icon is shared under the same license, not voice's.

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
