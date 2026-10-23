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
| [Kokoro-82M v1.0](https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX) (weights and per-voice style tensors) | Apache-2.0 | hexgrad (Kokoro-82M); ONNX Community (this conversion) | Downloaded to the cache: the shared model on say's first start on Linux and Windows, each voice the first time it speaks on every system. |
| The same Kokoro-82M v1.0 in FluidInference's Core ML conversion, [`kokoro-82m-coreml`](https://huggingface.co/FluidInference/kokoro-82m-coreml), its `ANE/` chain of 7 compiled models at revision `e61d9ee79a01ad4ebf6b3d8bcfe2a03f6b8da105`, after laishere's split of the model ([kokoro-coreml](https://github.com/laishere/kokoro-coreml), MIT) | Apache-2.0 (the repository); MIT (laishere's conversion); Apache-2.0 (the weights) | hexgrad (Kokoro-82M); Lai Yongkang (the 7-stage conversion); FluidInference (this build) | Downloaded to the cache on a Mac, on say's first start, in place of the ONNX model. Not shipped. |
| [`graphemes_to_phonemes_en_us`](https://huggingface.co/PeterReid/graphemes_to_phonemes_en_us) and [`_en_gb`](https://huggingface.co/PeterReid/graphemes_to_phonemes_en_gb) (the BART G2P fallback) | Apache-2.0 | Peter Reid | Embedded (`crates/say/assets/g2p/*.onnx`, `*.vocab.json`); license text at [`crates/say/assets/g2p/LICENSE`](crates/say/assets/g2p/LICENSE). |
| [CharsiuG2P](https://github.com/lingjzhu/CharsiuG2P) `g2p_multilingual_byT5_tiny_12_layers_100`, int8 | MIT | (c) 2022 jzhu | Embedded (`crates/say/assets/charsiu/*.onnx`); license text at [`crates/say/assets/charsiu/LICENSE`](crates/say/assets/charsiu/LICENSE). |
| [en_core_web_sm](https://github.com/explosion/spacy-models/releases/tag/en_core_web_sm-3.8.0) 3.8.0, spaCy's small English pipeline: its tok2vec and part-of-speech tagger weights, its `lexeme_norm` table, and spaCy's own norm exceptions and symbol names | MIT | (c) 2021 ExplosionAI GmbH | Embedded (`crates/say/assets/tagger/weights.bin`, `model.json`); license text at [`crates/say/assets/tagger/LICENSE`](crates/say/assets/tagger/LICENSE). See the note below. |
| naist-jdic, jpreprocess's build | BSD-3-Clause, with the notices of NAIST, UniDic, OpenJTalk and Lindera | (c) 2009 NAIST; (c) 2011-2017 UniDic Consortium; (c) 2008-2016 Nagoya Institute of Technology; (c) 2019 the Lindera project authors | Downloaded to the cache the first time Japanese is spoken. Its notices are embedded in the binary (`crates/say/assets/jpreprocess/NOTICE-naist-jdic.txt`) and written beside the unpacked dictionary as `NOTICE.txt`. |
| The English pronunciation dictionaries of [`misaki-rs`](https://github.com/lineofflight/misaki-rs) (`data/us_gold.json`, `us_silver.json`, `gb_gold.json`, `gb_silver.json`), lineofflight's fork at the commit the workspace `Cargo.toml` pins | Apache-2.0 for the entries from [hexgrad/misaki](https://github.com/hexgrad/misaki); the other entries are eSpeak NG's output, see the note on the dictionary below | hexgrad (misaki's entries) | Embedded: `misaki-rs` compiles all 4 files into the binary. The crate itself is MIT, (c) 2026 Michele Yin (see Rust crates below). |
| The averaged perceptron part-of-speech tagger model `misaki-rs` embeds (`src/resources/tagger/weights.json`, `tags.json`, `classes.txt`) | None stated: `misaki-rs` names no source or license for these files, see the note on the tagger model below | None stated | Embedded with `misaki-rs`, which builds it for each phonemizer. say replaces it with spaCy's tagger (above) before any text is tagged, so it tags nothing say speaks. |
| NVIDIA's Parakeet Unified 0.6B (`parakeet-unified-en-0.6b`), in FluidInference's Core ML conversion, [`parakeet-unified-en-0.6b-coreml`](https://huggingface.co/FluidInference/parakeet-unified-en-0.6b-coreml), at revision `d32e972dd4315f1dc3f6be28fb2aab0ab3e80358` | CC-BY-4.0 | NVIDIA (the model); FluidInference (this conversion) | Downloaded to the cache on a Mac, on listen's first start. Not shipped. |
| The same model in bobNight's ONNX export, [`parakeet-unified-en-0.6b-onnx`](https://huggingface.co/bobNight/parakeet-unified-en-0.6b-onnx), at revision `09e9060322d99c5f070010724786e6ee090fd51d` | CC-BY-4.0 | NVIDIA (the model); bobNight (this export) | Downloaded to the cache on Linux and Windows, on listen's first start. Not shipped. |

**Note:** the dictionary is a hybrid. By `misaki-rs`'s account, in its
README and `scripts/build_hybrid_dictionary.py`, every word hexgrad/misaki
has, at its commit `e820629`, about 184,000 American and 197,000 British,
keeps misaki's entry under Apache-2.0, changed only in notation: its
one-letter diphthongs and affricates are written as pairs joined by
U+200D. Every word misaki lacks, about 206,000 American and 194,000
British, all in the silver files, has the pronunciation eSpeak NG printed
for it when `misaki-rs`'s `expand_dicts.py` was run over a word list.
Those entries are eSpeak NG's output, not its code: eSpeak NG itself,
which is GPL-3.0-or-later, is neither linked nor shipped. Apache-2.0's
text appears with the Rust crates below.

**Note:** the tagger model's 3 files are unchanged from `misaki-rs`
0.6.0 as published on crates.io, which names no source or license for
them either. They have the form of NLTK's averaged perceptron tagger, the
same feature names over 45 Penn Treebank tags, but that they are NLTK's
own files, and so under whose copyright and what license, is not
confirmed.

**Note:** Explosion trained en_core_web_sm on OntoNotes 5, which it
licenses commercially, and releases the model under MIT. say runs the
tagger itself (`crates/say/src/tts/tagger.rs`), rebuilding spaCy's and
thinc's network, attributes and hashes (both MIT, (c) ExplosionAI GmbH)
from their source; neither library is linked or embedded.

kokoro-vocab.json (`crates/say/assets/kokoro-vocab.json`,
hexgrad/Kokoro-82M's own `config.json` vocabulary) is embedded and
covered by Kokoro's Apache-2.0 above; it carries no separate notice.

## FluidAudio

`crates/listen/src/engine/coreml/` is a Rust port of the streaming
Parakeet Unified code in FluidAudio,
<https://github.com/FluidInference/FluidAudio>, by FluidInference, under
the Apache License 2.0, whose text is in
[licenses/FluidAudio-Apache-2.0.txt](licenses/FluidAudio-Apache-2.0.txt).
The port is changed from the original: rewritten in Rust, without
vocabulary boosting, and adapted to listen's recognizer interface.
`crates/say/src/tts/coreml.rs` likewise ports FluidAudio's
`KokoroAneSynthesizer`, the chain of Kokoro's 7 Core ML stages, to Rust,
fed by say's own text-to-phoneme front end instead of FluidAudio's.

## Native code built into the binary

| What | License | Copyright | Linking |
| --- | --- | --- | --- |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) 1.31 (via the `ort`/`ort-sys` crates, which fetch a prebuilt archive from `cdn.pyke.io` at build time), which runs say's models everywhere and listen's off the Mac, through `parakeet-rs` | MIT | (c) Microsoft Corporation | Statically linked on the Mac: the archive fetched for `aarch64-apple-darwin` is `libonnxruntime.a`, not a `.dylib`, and the release binary loads no ONNX Runtime library. |
| [SQLite](https://sqlite.org) (via `rusqlite`'s and `libsqlite3-sys`'s `bundled` feature) | Public domain | None claimed; the authors' own text: "The author disclaims copyright to this source code. In place of a legal notice, here is a blessing: may you do good and not evil; may you find forgiveness for yourself and forgive others; may you share freely, never taking more than you give." ([sqlite.org/copyright.html](https://sqlite.org/copyright.html)) | Compiled from bundled source and statically linked. |

`ort` and `ort-sys` are also ordinary Rust crates under their own
license (MIT/Apache-2.0); see Rust crates below. The entries above are for
the C and C++ code those crates carry, which crate metadata alone doesn't
cover.

On Windows, built from source, the archive `ort-sys` fetches also holds
Microsoft's `DirectML.dll`, which `scripts/install.ps1` copies beside
`voice.exe`. No release ships it.

Whisper is not in the binary: say's tests alone build whisper.cpp, to
hear back what say speaks.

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

The release binary also compiles in about 340 Rust crates, all under the
permissive licenses `about.toml` accepts. `scripts/notices.sh` lists
each one with its license text, from `Cargo.lock`, and the release runs
it: the copy of this file in every release carries them all here, in
place of this paragraph. A release is for the Mac only, so it leaves out
what only Linux and Windows link, such as `parakeet-rs` (MIT), through
which listen runs ONNX Runtime there; `cargo about` lists those for
another target.
