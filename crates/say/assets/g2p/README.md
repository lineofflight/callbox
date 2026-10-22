# G2P models

ONNX exports of Peter Reid's grapheme-to-phoneme models. PSST embeds them
to guess words misaki's lexicon lacks.

- `en_us.*`:
  [PeterReid/graphemes_to_phonemes_en_us](https://huggingface.co/PeterReid/graphemes_to_phonemes_en_us)
  at revision `a5631b285d18d59483c32c0c3379cb9fac924f4b`
- `en_gb.*`:
  [PeterReid/graphemes_to_phonemes_en_gb](https://huggingface.co/PeterReid/graphemes_to_phonemes_en_gb)
  at revision `d8357d5067fa26a5c34134d6bbcf4bbf000c0ac8`

Both models are licensed under the Apache License 2.0; the full text is in
[LICENSE](LICENSE).

These files are converted, not the originals. `scripts/export-g2p.py`
turns each model into an encoder graph and a decoder graph in ONNX, with
the weights unchanged, and writes its vocabulary as JSON. It also checks
the ONNX output against the original model. To regenerate them:

    uv run scripts/export-g2p.py
