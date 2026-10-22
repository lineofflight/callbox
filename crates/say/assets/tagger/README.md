# Part-of-speech tagger

The part-of-speech tagger of spaCy's small English pipeline,
[en_core_web_sm](https://github.com/explosion/spacy-models/releases/tag/en_core_web_sm-3.8.0)
3.8.0, for spaCy 3.8. PSST embeds it and tags English with it before
misaki reads each word's sound.

The model is licensed under the MIT License by ExplosionAI GmbH; the full
text is in [LICENSE](LICENSE). Explosion trained it on OntoNotes 5, which
it licenses commercially; the weights are released under MIT.

These files are exported, not the original package. `scripts/export-spacy-tagger.py`
keeps only what tagging needs, tok2vec and the tagger's output layer:

- `weights.bin`: the weights, unchanged, as little-endian f32.
- `model.json`: the layer sizes, the tag labels, and the lookups spaCy
  computes a word's attributes with.

It also checks that PSST's forward pass over these files tags as spaCy
does. To regenerate them:

    uv run scripts/export-spacy-tagger.py
