# /// script
# requires-python = ">=3.12,<3.13"
# dependencies = [
#     "numpy==2.5.3",
#     "regex==2026.9.29",
#     "spacy==3.8.16",
#     "thinc==8.3.13",
#     "en_core_web_sm @ https://github.com/explosion/spacy-models/releases/download/en_core_web_sm-3.8.0/en_core_web_sm-3.8.0-py3-none-any.whl",
# ]
# ///
"""Export spaCy's small English part-of-speech tagger for say.

Run it from the repository root, in a throwaway environment uv builds from
the pins above:

    uv run scripts/export-spacy-tagger.py

Python is only needed to regenerate crates/say/assets/tagger/ and
crates/say/tests/tagger/spacy.txt. say embeds the assets in the binary and
never runs this script.

en_core_web_sm tags with a thinc network, which has no ONNX exporter, and
half of it is string hashing ONNX can't express anyway. So say runs the
network itself, in its src/tts/tagger.rs, from the weights this script
writes.
Only the tagger's part of the pipeline is kept: tok2vec (MultiHashEmbed
over NORM, PREFIX, SUFFIX, SHAPE, SPACY and IS_SPACE, then a
MaxoutWindowEncoder) and the tagger's linear layer. To
crates/say/assets/tagger/:

- weights.bin: every tensor in model.json's `tensors`, in order, as
  little-endian f32.
- model.json: the architecture's sizes, each embedded attribute's table
  and hash seed, the tag labels, spaCy's reserved symbols (whose string ids
  are small integers, not hashes), the model's `lexeme_norm` table (keyed,
  as spaCy keys it, by string id) and spaCy's BASE_NORMS.
- LICENSE: the model's.

The script then checks that a numpy forward pass over those files, with
the attributes and hashes computed as say computes them, tags every
sentence in crates/say/tests/tagger/sentences.txt as spaCy does, and writes
spaCy's tags to crates/say/tests/tagger/spacy.txt, one line per sentence,
for say's parity test. Each sentence is split as misaki-rs splits text
(including keeping a hyphenated word its lexicon knows whole, which needs
the lexicon's US gold and silver tables: they are read from data/ in the
misaki-rs checkout cargo made for the rev pinned in Cargo.toml, under
~/.cargo/git/checkouts, or from $MISAKI_RS_DIR; run `cargo fetch` first if
it is missing), and tagged as pre-split words (`Doc(vocab, words=...)`,
every word followed by a space) through tok2vec and the tagger alone: the
only other component that sets a tag, the attribute ruler, sets it only on
whitespace, which misaki never passes on.
"""

import json
import os
import re
import sys
from pathlib import Path

import en_core_web_sm
import numpy as np
import regex
import spacy
from spacy.lang.norm_exceptions import BASE_NORMS
from spacy.strings import hash_string
from spacy.symbols import IDS
from spacy.tokens import Doc

MODEL_VERSION = "3.8.0"
ATTRS = ["NORM", "PREFIX", "SUFFIX", "SHAPE", "SPACY", "IS_SPACE"]
ROOT = Path(__file__).resolve().parent.parent
SAY = ROOT / "crates" / "say"
OUT = SAY / "assets" / "tagger"
SENTENCES = SAY / "tests" / "tagger" / "sentences.txt"
GOLDEN = SAY / "tests" / "tagger" / "spacy.txt"
M64 = (1 << 64) - 1

# misaki-rs's split: whitespace, then its subtoken regex (src/g2p.rs), then
# hyphenated runs its lexicon knows rejoined.
WORD = regex.compile(r"\S+")
SUBTOKEN = regex.compile(
    r"""(?x)
    ^['‘’]+ |
    (?:^-)?(?:\d?[,.]?\d)+ |
    [\-_]+ |
    ['‘’]{2,} |
    \p{L}+(?:[''']\p{L}+)* |
    [^\s\-_0-9\p{L}''] |
    ['‘’]+$
    """
)


def misaki_dir():
    """The pinned misaki-rs checkout: $MISAKI_RS_DIR if set, else the one
    cargo made for the rev in Cargo.toml's [patch.crates-io]."""
    env = os.environ.get("MISAKI_RS_DIR")
    if env:
        return Path(env)
    pin = re.search(
        r'misaki-rs\s*=.*?rev\s*=\s*"([0-9a-f]{7})', (ROOT / "Cargo.toml").read_text()
    )
    if not pin:
        sys.exit("export-spacy-tagger: no misaki-rs rev in Cargo.toml")
    rev = pin.group(1)
    cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    found = sorted(cargo_home.glob(f"git/checkouts/misaki-rs-*/{rev}"))
    if not found:
        sys.exit(
            f"export-spacy-tagger: misaki-rs {rev} is not checked out under "
            f"{cargo_home}/git/checkouts; run `cargo fetch` or set MISAKI_RS_DIR"
        )
    return found[0]


def load_lexicon():
    """The words misaki-rs's lexicon holds (src/lexicon.rs `has`): its US
    gold and silver tables, read from data/ in the pinned checkout."""
    words = set()
    for name in ("us_gold.json", "us_silver.json"):
        path = misaki_dir() / "data" / name
        if not path.is_file():
            sys.exit(f"export-spacy-tagger: {path} is missing")
        words.update(json.loads(path.read_text(encoding="utf-8")))
    return words


def known(lexicon, word):
    """misaki-rs's `Lexicon::entry`: the word itself; else, for a word of
    two or more characters, its capitalised form if it is all lowercase, or
    its lowercase form if it is capitalised. Any other casing answers only
    itself."""
    if word in lexicon:
        return True
    if len(word) < 2:
        return False
    lower = word.lower()
    cap = lower[:1].upper() + lower[1:]
    if word == lower:
        return cap != lower and cap in lexicon
    if word == cap:
        return lower in lexicon
    return False


def hyphenated_run(lexicon, word, spans, start):
    """misaki-rs's `hyphenated_run`: the last subtoken of the longest run
    from `start` of letters joined by single hyphens, with no gaps, that the
    lexicon knows as one word ("read-only"); `start` when there is none."""

    def piece(k):
        return word[spans[k][0] : spans[k][1]]

    best = j = start
    while (
        j + 2 < len(spans)
        and piece(j).isalpha()
        and piece(j + 1) == "-"
        and piece(j + 2).isalpha()
        and spans[j][1] == spans[j + 1][0]
        and spans[j + 1][1] == spans[j + 2][0]
    ):
        j += 2
        if known(lexicon, word[spans[start][0] : spans[j][1]]):
            best = j
    return best


def split(text, lexicon):
    words = []
    for word in WORD.findall(text):
        spans = [m.span() for m in SUBTOKEN.finditer(word)]
        if not spans:
            words.append(word)
            continue
        i = 0
        while i < len(spans):
            end = hyphenated_run(lexicon, word, spans, i)
            words.append(word[spans[i][0] : spans[end][1]])
            i = end + 1
    return words


def murmur64a(data, seed):
    """MurmurHash64A, spaCy's string hash."""
    m, r = 0xC6A4A7935BD1E995, 47
    h = (seed ^ (len(data) * m)) & M64
    n = len(data) // 8
    for i in range(n):
        k = int.from_bytes(data[i * 8 : i * 8 + 8], "little")
        k = (k * m) & M64
        k ^= k >> r
        k = (k * m) & M64
        h ^= k
        h = (h * m) & M64
    tail = data[n * 8 :]
    if tail:
        for i in range(len(tail) - 1, -1, -1):
            h ^= tail[i] << (8 * i)
        h = (h * m) & M64
    h ^= h >> r
    h = (h * m) & M64
    h ^= h >> r
    return h


def murmur3(key, seed):
    """thinc's MurmurHash3_x86_128_uint64 of one 64-bit key: four 32-bit
    row keys."""

    def fmix(k):
        k ^= k >> 33
        k = (k * 0xFF51AFD7ED558CCD) & M64
        k ^= k >> 33
        k = (k * 0xC4CEB9FE1A85EC53) & M64
        return k ^ (k >> 33)

    h1 = (key * 0x87C37B91114253D5) & M64
    h1 = ((h1 << 31) | (h1 >> 33)) & M64
    h1 = (h1 * 0x4CF5AD432745937F) & M64
    h1 ^= seed ^ 8
    h2 = seed ^ 8
    h1 = (h1 + h2) & M64
    h2 = (h2 + h1) & M64
    h1, h2 = fmix(h1), fmix(h2)
    h1 = (h1 + h2) & M64
    h2 = (h2 + h1) & M64
    return [h1 & 0xFFFFFFFF, h1 >> 32, h2 & 0xFFFFFFFF, h2 >> 32]


def string_id(s, symbols):
    if not s:
        return 0
    if s in symbols:
        return symbols[s]
    return murmur64a(s.encode("utf8"), 1)


def shape(text):
    if len(text) >= 100:
        return "LONG"
    out, last, seq = [], "", 0
    for c in text:
        if c.isalpha():
            char = "X" if c.isupper() else "x"
        elif c.isdigit():
            char = "d"
        else:
            char = c
        if char == last:
            seq += 1
        else:
            seq, last = 0, char
        if seq < 4:
            out.append(char)
    return "".join(out)


def features(word, meta):
    """The six attribute ids spaCy's FeatureExtractor gives `word`."""
    symbols = meta["symbols"]
    key = string_id(word, symbols)
    norm = meta["norm_by_key"].get(key)
    if norm is None:
        norm = meta["base_norms"].get(word, word.lower())
    return [
        string_id(norm, symbols),
        string_id(word[0], symbols),
        string_id(word[-3:], symbols),
        string_id(shape(word), symbols),
        1,
        int(word.isspace()),
    ]


def load():
    nlp = spacy.load("en_core_web_sm")
    meta = nlp.meta
    assert meta["version"] == MODEL_VERSION, meta["version"]
    assert meta["license"] == "MIT", meta["license"]
    config = nlp.config["components"]
    embed = config["tok2vec"]["model"]["embed"]
    encode = config["tok2vec"]["model"]["encode"]
    assert embed["@architectures"] == "spacy.MultiHashEmbed.v2", embed
    assert embed["attrs"] == ATTRS and not embed["include_static_vectors"], embed
    assert encode["@architectures"] == "spacy.MaxoutWindowEncoder.v2", encode
    assert (encode["window_size"], encode["maxout_pieces"]) == (1, 3), encode
    tagger = config["tagger"]["model"]
    assert tagger["@architectures"] == "spacy.Tagger.v2", tagger
    assert not tagger["normalize"], tagger
    return nlp


def tensors(nlp):
    """The tagger's weights, in the order src/tts/tagger.rs reads them."""
    tok2vec = nlp.get_pipe("tok2vec").model
    nodes = list(tok2vec.walk())
    embeds = sorted(
        (n for n in nodes if n.name == "hashembed"), key=lambda n: n.attrs["column"]
    )
    maxouts = sorted((n for n in nodes if n.name == "maxout"), key=lambda n: n.id)
    norms = sorted((n for n in nodes if n.name == "layernorm"), key=lambda n: n.id)
    assert len(embeds) == len(ATTRS) and len(maxouts) == len(norms) == 5
    softmax = next(n for n in nlp.get_pipe("tagger").model.walk() if n.name == "softmax")
    out = []
    for attr, node in zip(ATTRS, embeds):
        out.append((f"embed.{attr}", node.get_param("E")))
    for i, (maxout, norm) in enumerate(zip(maxouts, norms)):
        name = "embed" if i == 0 else f"encode.{i - 1}"
        out.append((f"{name}.W", maxout.get_param("W")))
        out.append((f"{name}.b", maxout.get_param("b")))
        out.append((f"{name}.G", norm.get_param("G")))
        out.append((f"{name}.beta", norm.get_param("b")))
    out.append(("tag.W", softmax.get_param("W")))
    out.append(("tag.b", softmax.get_param("b")))
    seeds = [n.attrs["seed"] for n in embeds]
    return out, seeds


def export(nlp):
    OUT.mkdir(parents=True, exist_ok=True)
    weights, seeds = tensors(nlp)
    with open(OUT / "weights.bin", "wb") as f:
        for _, array in weights:
            f.write(np.ascontiguousarray(array, dtype="<f4").tobytes())
    config = nlp.config["components"]["tok2vec"]["model"]
    table = nlp.vocab.lookups.get_table("lexeme_norm")
    meta = {
        "model": f"en_core_web_sm {MODEL_VERSION}",
        "width": config["encode"]["width"],
        "depth": config["encode"]["depth"],
        "attrs": [
            {"name": name, "rows": rows, "seed": seed}
            for name, rows, seed in zip(ATTRS, config["embed"]["rows"], seeds)
        ],
        "labels": list(nlp.get_pipe("tagger").labels),
        "tensors": [[name, list(array.shape)] for name, array in weights],
        "symbols": dict(sorted(IDS.items(), key=lambda kv: kv[1])),
        "norms": sorted([int(k), v] for k, v in table.items()),
        "base_norms": BASE_NORMS,
    }
    (OUT / "model.json").write_text(json.dumps(meta, ensure_ascii=False) + "\n")
    licence = Path(en_core_web_sm.__file__).parent / f"en_core_web_sm-{MODEL_VERSION}"
    (OUT / "LICENSE").write_text((licence / "LICENSE").read_text())


def read_back():
    """The exported files, as say reads them."""
    meta = json.loads((OUT / "model.json").read_text())
    flat = np.frombuffer((OUT / "weights.bin").read_bytes(), dtype="<f4")
    weights, at = {}, 0
    for name, shape_ in meta["tensors"]:
        n = int(np.prod(shape_))
        weights[name] = flat[at : at + n].reshape(shape_)
        at += n
    assert at == len(flat), (at, len(flat))
    meta["norm_by_key"] = {k: v for k, v in meta["norms"]}
    return meta, weights


def maxout_norm(x, weights, name):
    w = weights[f"{name}.W"]
    n_out, pieces, n_in = w.shape
    y = x @ w.reshape(n_out * pieces, n_in).T + weights[f"{name}.b"].reshape(-1)
    y = y.reshape(-1, n_out, pieces).max(axis=2)
    mu = y.mean(axis=1, keepdims=True)
    var = y.var(axis=1, keepdims=True) + 1e-08
    return (y - mu) * var**-0.5 * weights[f"{name}.G"] + weights[f"{name}.beta"]


def scores(words, meta, weights):
    """say's forward pass, in numpy: the tag scores for `words`."""
    width, depth = meta["width"], meta["depth"]
    ids = [features(w, meta) for w in words]
    columns = []
    for col, attr in enumerate(meta["attrs"]):
        table = weights[f"embed.{attr['name']}"]
        columns.append(
            np.stack(
                [
                    sum(table[k % attr["rows"]] for k in murmur3(row[col], attr["seed"]))
                    for row in ids
                ]
            )
        )
    x = maxout_norm(np.concatenate(columns, axis=1), weights, "embed")
    # with_array(pad=depth) puts `depth` zero rows on each side of the
    # sentence, and the residual layers update them like any other row.
    zeros = np.zeros((depth, width), dtype="f4")
    x = np.concatenate([zeros, x, zeros])
    edge = np.zeros((1, width), dtype="f4")
    for i in range(depth):
        window = np.concatenate(
            [np.concatenate([edge, x[:-1]]), x, np.concatenate([x[1:], edge])], axis=1
        )
        x = x + maxout_norm(window, weights, f"encode.{i}")
    x = x[depth:-depth]
    return x @ weights["tag.W"].T + weights["tag.b"]


def spacy_scores(nlp, words):
    doc = nlp.get_pipe("tok2vec")(Doc(nlp.vocab, words=words))
    return nlp.get_pipe("tagger").model.predict([doc])[0]


def main():
    for s in ["hello", "don't", "é", "abcdefghijk", "😀"]:
        assert murmur64a(s.encode(), 1) == hash_string(s), s
    lexicon = load_lexicon()
    nlp = load()
    export(nlp)
    meta, weights = read_back()
    labels = meta["labels"]
    lines, mismatches, worst = [], 0, 0.0
    for sentence in SENTENCES.read_text().splitlines():
        words = split(sentence, lexicon)
        want = spacy_scores(nlp, words)
        doc = Doc(nlp.vocab, words=words)
        got_ids = doc.to_array(ATTRS).tolist()
        assert got_ids == [features(w, meta) for w in words], sentence
        got = scores(words, meta, weights)
        worst = max(worst, float(np.abs(got - want).max()))
        tags = [labels[i] for i in want.argmax(axis=1)]
        if tags != [labels[i] for i in got.argmax(axis=1)]:
            mismatches += 1
            print(f"  BAD {sentence}")
        lines.append(" ".join(tags))
    GOLDEN.write_text("\n".join(lines) + "\n")
    print(f"{len(lines)} sentences, {mismatches} tagged differently")
    print(f"largest score difference: {worst:.2e}")
    for name in ["weights.bin", "model.json"]:
        print(f"  crates/say/assets/tagger/{name}: {(OUT / name).stat().st_size} bytes")
    if mismatches:
        sys.exit(f"{mismatches} mismatches")


if __name__ == "__main__":
    main()
