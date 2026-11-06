# Part-of-speech tagger

The part-of-speech tagger of spaCy's small English pipeline,
[en_core_web_sm](https://github.com/explosion/spacy-models/releases/tag/en_core_web_sm-3.8.0)
3.8.0, for spaCy 3.8. say embeds it and tags English with it to tell
which sense a word said two ways is meant in, such as live in "go live"
and in "where they live".

The model is licensed under the MIT License by ExplosionAI GmbH; the full
text is in [LICENSE](LICENSE). Explosion trained it on OntoNotes 5, which
it licenses commercially; the weights are released under MIT.

These files are exported, not the original package. They keep only what
tagging needs, tok2vec and the tagger's output layer:

- `weights.bin`: the weights, unchanged, as little-endian f32.
- `model.json`: the layer sizes, the tag labels, and the lookups spaCy
  computes a word's attributes with.

`scripts/export-spacy-tagger.py` wrote them, and checked that say's
forward pass over them tags as spaCy does. It left the repository with
Kokoro, at commit 19f550d, as its check splits text as misaki-rs did;
`git show 19f550d^:scripts/export-spacy-tagger.py` has it.
