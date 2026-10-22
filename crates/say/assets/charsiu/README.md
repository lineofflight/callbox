# Charsiu G2P model

ONNX export of Charsiu's multilingual grapheme-to-phoneme model, a 12-layer
tiny ByT5 trained on pronunciation dictionaries in about 100 languages.
PSST embeds it to phonemise the languages Kokoro's non-English voices speak.

- [charsiu/g2p_multilingual_byT5_tiny_12_layers_100](https://huggingface.co/charsiu/g2p_multilingual_byT5_tiny_12_layers_100)
  at revision `aeafa532e442b95296fb35099ba880ef5e523df2`
- Code and paper: [lingjzhu/CharsiuG2P](https://github.com/lingjzhu/CharsiuG2P)

## Licence

CharsiuG2P is MIT-licensed (copyright 2022 jzhu; [its
LICENSE](https://github.com/lingjzhu/CharsiuG2P/blob/main/LICENSE), copied
here as `LICENSE`), and its README says almost all its training data allow
redistribution. The weights, published by the same author for that project,
are taken to be covered by it. The Hugging Face repositories carry no
licence tag of their own; a word from the author confirming it would remove
any doubt.

## The files

These files are converted, not the originals. `scripts/export-charsiu.py`
exports the encoder and the decoder to ONNX, checks that greedy decoding
through ONNX Runtime matches PyTorch's `generate` on words in each of
Spanish, French, Italian, Brazilian Portuguese and Hindi, then quantises
the weights to int8.

The int8 graphs are 16 MB against 64 MB unquantised. They decode 66 of the
script's 67 words as PyTorch does (Hindi नमस्ते gains a nasal), and Spanish
spoken by Kokoro from them is heard by Whisper exactly as well as from the
unquantised graphs: 1.4% of words misheard. To regenerate them:

    uv run scripts/export-charsiu.py
