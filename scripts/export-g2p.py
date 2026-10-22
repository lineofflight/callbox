# /// script
# requires-python = ">=3.12"
# dependencies = [
#     "onnx==1.23.0",
#     "onnxruntime==1.28.0",
#     "onnxscript==0.7.2",
#     "safetensors==0.8.0",
#     "torch==2.14.0",
#     "transformers==5.17.0",
# ]
# ///
"""Export PeterReid's grapheme-to-phoneme models to ONNX for say.

Run it from the repository root, in a throwaway environment uv builds from
the pins above:

    uv run scripts/export-g2p.py

Python is only needed to regenerate crates/say/assets/g2p/. say embeds those
files in the binary and never runs this script.

Each model is a tiny BART (1 encoder layer, 1 decoder layer) trained on
misaki's lexicon, so it emits misaki's phoneme alphabet. For each one the
script writes to crates/say/assets/g2p/:

- <name>.encoder.onnx: input_ids i64 [1, n] -> encoder_hidden_states f32
  [1, n, 128]
- <name>.decoder.onnx: decoder_input_ids i64 [1, m] and
  encoder_hidden_states -> logits f32 [1, vocab] for the next token. There
  is no KV cache: each step takes the whole decoder input so far.
- <name>.vocab.json: grapheme and phoneme lists indexed by token id, the
  special token ids, and the longest sequence the model takes.

A word is lowercased, as FluidAudio feeds the model and say does too,
then encoded as <s>, its characters, </s>. Decoding starts from <s>
and appends the argmax of each step's logits until </s>; the model emits
<s> again first, as its training labels began with it. The script checks
that this greedy decode through ONNX Runtime matches PyTorch's `generate`
for every word in WORDS and fails on any mismatch.
"""

import json
import sys
from pathlib import Path

import numpy as np
import onnx
import onnxruntime as ort
import torch
from torch import nn
from transformers import BartForConditionalGeneration

MODELS = {
    "en_us": (
        "PeterReid/graphemes_to_phonemes_en_us",
        "a5631b285d18d59483c32c0c3379cb9fac924f4b",
    ),
    "en_gb": (
        "PeterReid/graphemes_to_phonemes_en_gb",
        "d8357d5067fa26a5c34134d6bbcf4bbf000c0ac8",
    ),
}

WORDS = [
    # Common words, most of them in misaki's lexicon.
    "hello",
    "world",
    "water",
    "schedule",
    "through",
    "colour",
    "question",
    "tomorrow",
    "beautiful",
    # Names and jargon misaki doesn't know.
    "Zustand",
    "Catppuccin",
    "Ghostty",
    "Namecheap",
    "Perikles",
    "Authe",
    "Kokoro",
    "Heroku",
    "Tailscale",
    "Zellij",
    "Supabase",
    "Vercel",
    "kubectl",
    "nginx",
    "Hakan",
    "Ensari",
    "misaki",
    "OpenWhisperer",
    # Odd shapes: punctuation, an unknown character, a long word.
    "don't",
    "e-mail",
    "Ωmega",
    "supercalifragilisticexpialidocious",
]

SPECIALS = ["<pad>", "<s>", "</s>", "<unk>"]
PAD, BOS, EOS, UNK = range(4)
OPSET = 18
ROOT = Path(__file__).resolve().parent.parent
SAY = ROOT / "crates" / "say"
OUT = SAY / "assets" / "g2p"


def max_tokens(chars, positions):
    """The most tokens the decoder may emit before </s> for a word of
    `chars` characters: its own leading <s>, then the phonemes. say's
    src/tts/fallback.rs uses the same bound."""
    return min(3 * chars + 4, positions - 1)


def attend(attn, x, memory, mask=None):
    """One-head attention of `x` over `memory`, as BartAttention computes
    it."""
    q = attn.q_proj(x) * attn.scaling
    k = attn.k_proj(memory)
    v = attn.v_proj(memory)
    weights = q @ k.transpose(-1, -2)
    if mask is not None:
        weights = weights + mask
    return attn.out_proj(weights.softmax(-1) @ v)


def feed_forward(layer, x):
    return layer.final_layer_norm(
        x + layer.fc2(layer.activation_fn(layer.fc1(x)))
    )


class Encoder(nn.Module):
    """BartEncoder with one layer, written out in plain ops."""

    def __init__(self, model):
        super().__init__()
        encoder = model.model.encoder
        self.embed_tokens = encoder.embed_tokens
        # BART's learned positions start at row 2.
        self.positions = encoder.embed_positions.weight
        self.norm = encoder.layernorm_embedding
        self.layer = encoder.layers[0]

    def forward(self, input_ids):
        n = input_ids.shape[1]
        x = self.embed_tokens(input_ids) + self.positions[2 : n + 2]
        x = self.norm(x)
        x = self.layer.self_attn_layer_norm(x + attend(self.layer.self_attn, x, x))
        return feed_forward(self.layer, x)


class Decoder(nn.Module):
    """BartDecoder with one layer and the LM head, written out in plain ops,
    returning the logits for the token after the last one."""

    def __init__(self, model):
        super().__init__()
        decoder = model.model.decoder
        self.embed_tokens = decoder.embed_tokens
        self.positions = decoder.embed_positions.weight
        self.norm = decoder.layernorm_embedding
        self.layer = decoder.layers[0]
        self.lm_head = model.lm_head
        self.register_buffer("bias", model.final_logits_bias)

    def forward(self, decoder_input_ids, encoder_hidden_states):
        m = decoder_input_ids.shape[1]
        x = self.embed_tokens(decoder_input_ids) + self.positions[2 : m + 2]
        x = self.norm(x)
        steps = torch.arange(m)
        future = steps[None, :] > steps[:, None]
        mask = torch.zeros(m, m).masked_fill(future, float("-inf"))
        layer = self.layer
        x = layer.self_attn_layer_norm(x + attend(layer.self_attn, x, x, mask))
        x = layer.encoder_attn_layer_norm(
            x + attend(layer.encoder_attn, x, encoder_hidden_states)
        )
        x = feed_forward(layer, x)
        return self.lm_head(x[:, -1]) + self.bias


def load(repo, revision):
    model = BartForConditionalGeneration.from_pretrained(repo, revision=revision)
    model.eval()
    config = model.config
    assert config.encoder_layers == 1 and config.decoder_layers == 1, config
    assert config.encoder_attention_heads == 1, config
    assert config.decoder_attention_heads == 1, config
    assert not config.scale_embedding, config
    assert (config.bos_token_id, config.eos_token_id) == (BOS, EOS), config
    assert config.decoder_start_token_id == BOS, config
    return model


def vocab(config):
    # grapheme_chars and phoneme_chars start with 4 underscores standing in
    # for the special tokens.
    graphemes = SPECIALS + list(config.grapheme_chars[4:])
    phonemes = SPECIALS + list(config.phoneme_chars[4:])
    return {
        "pad_token_id": PAD,
        "bos_token_id": BOS,
        "eos_token_id": EOS,
        "unk_token_id": UNK,
        "max_positions": config.max_position_embeddings,
        "graphemes": graphemes,
        "phonemes": phonemes,
    }


def encode(word, graphemes):
    """`word` lowercased, as say feeds it to the model."""
    ids = {g: i for i, g in enumerate(graphemes) if i >= len(SPECIALS)}
    return [BOS] + [ids.get(c, UNK) for c in word.lower()] + [EOS]


def phonemes_of(ids, phonemes):
    return "".join(phonemes[i] for i in ids if i >= len(SPECIALS))


def check_against_hf(model, encoder, decoder):
    """The plain-ops modules compute what the Hugging Face ones do."""
    torch.manual_seed(0)
    with torch.no_grad():
        for n, m in [(3, 1), (9, 4), (64, 64)]:
            ids = torch.randint(4, model.config.vocab_size, (1, n))
            dec = torch.randint(4, model.config.vocab_size, (1, m))
            dec[0, 0] = BOS
            want_hidden = model.model.encoder(input_ids=ids).last_hidden_state
            want = model(input_ids=ids, decoder_input_ids=dec).logits[:, -1]
            hidden = encoder(ids)
            got = decoder(dec, hidden)
            assert torch.allclose(hidden, want_hidden, atol=1e-5), (n, m)
            assert torch.allclose(got, want, atol=1e-4), (n, m)


def export(module, args, names, outputs, dims, path):
    torch.onnx.export(
        module,
        args,
        path,
        input_names=names,
        output_names=outputs,
        dynamic_shapes=dims,
        opset_version=OPSET,
        external_data=False,
        dynamo=True,
    )
    # The exporter tags every node with stack traces and FX debug names.
    # Dropped, the files are smaller and change only when the graph does.
    model = onnx.load(path)
    graph = model.graph
    parts = (graph.node, graph.input, graph.output, graph.value_info)
    for items in (*parts, graph.initializer):
        for item in items:
            del item.metadata_props[:]
            item.doc_string = ""
    del model.metadata_props[:]
    onnx.checker.check_model(model)
    onnx.save(model, path)


def greedy(encoder, decoder, ids, limit):
    """say's decode: the tokens before </s>, or None if it doesn't come
    within `limit` of them."""
    input_ids = np.array([ids], dtype=np.int64)
    hidden = encoder.run(None, {"input_ids": input_ids})[0]
    out = [BOS]
    while len(out) <= limit + 1:
        logits = decoder.run(
            None,
            {
                "decoder_input_ids": np.array([out], dtype=np.int64),
                "encoder_hidden_states": hidden,
            },
        )[0]
        token = int(np.argmax(logits[0]))
        if token == EOS:
            return out[1:]
        out.append(token)
    return None


def reference(model, ids, limit):
    """PyTorch's greedy `generate`, with room for `limit` tokens and
    </s>."""
    with torch.no_grad():
        out = model.generate(
            input_ids=torch.tensor([ids]),
            max_new_tokens=limit + 1,
            num_beams=1,
            do_sample=False,
        )[0].tolist()
    assert out[0] == BOS and out[-1] == EOS, out
    return out[1:-1]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    kokoro = json.loads((SAY / "assets" / "kokoro-vocab.json").read_text())
    kokoro = kokoro["vocab"]
    failures = 0
    for name, (repo, revision) in MODELS.items():
        print(f"{name}: {repo}@{revision}")
        model = load(repo, revision)
        v = vocab(model.config)
        positions = v["max_positions"]
        missing = [p for p in v["phonemes"][len(SPECIALS) :] if p not in kokoro]
        assert not missing, f"phonemes Kokoro can't encode: {missing}"

        encoder, decoder = Encoder(model).eval(), Decoder(model).eval()
        check_against_hf(model, encoder, decoder)

        n = torch.export.Dim("n", min=1, max=positions)
        m = torch.export.Dim("m", min=1, max=positions)
        enc_path = OUT / f"{name}.encoder.onnx"
        dec_path = OUT / f"{name}.decoder.onnx"
        example = torch.tensor([encode("example", v["graphemes"])])
        export(
            encoder,
            (example,),
            ["input_ids"],
            ["encoder_hidden_states"],
            {"input_ids": {1: n}},
            enc_path,
        )
        with torch.no_grad():
            hidden = encoder(example)
        export(
            decoder,
            (torch.tensor([[BOS, 5, 6]]), hidden),
            ["decoder_input_ids", "encoder_hidden_states"],
            ["logits"],
            {"decoder_input_ids": {1: m}, "encoder_hidden_states": {1: n}},
            dec_path,
        )
        (OUT / f"{name}.vocab.json").write_text(
            json.dumps(v, ensure_ascii=False, indent=2) + "\n"
        )

        options = ort.SessionOptions()
        options.intra_op_num_threads = 1
        cpu = ["CPUExecutionProvider"]
        enc = ort.InferenceSession(enc_path, options, providers=cpu)
        dec = ort.InferenceSession(dec_path, options, providers=cpu)
        matched = 0
        for word in WORDS:
            ids = encode(word, v["graphemes"])
            limit = max_tokens(len(word.lower()), positions)
            want = reference(model, ids, limit)
            got = greedy(enc, dec, ids, limit)
            want_ps = phonemes_of(want, v["phonemes"])
            if got == want:
                matched += 1
                print(f"  ok  {word} -> {want_ps}")
            else:
                failures += 1
                got_ps = got and phonemes_of(got, v["phonemes"])
                print(f"  BAD {word}: torch {want_ps}, onnx {got_ps}")
        print(f"  {matched}/{len(WORDS)} words matched")
        for path in (enc_path, dec_path):
            print(f"  {path.relative_to(ROOT)}: {path.stat().st_size} bytes")
    if failures:
        sys.exit(f"{failures} mismatches")


if __name__ == "__main__":
    main()
