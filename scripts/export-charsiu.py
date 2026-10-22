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
"""Export Charsiu's multilingual grapheme-to-phoneme model to ONNX for say.

Run it from the repository root, in a throwaway environment uv builds from
the pins above:

    uv run scripts/export-charsiu.py          # int8, as say embeds it
    uv run scripts/export-charsiu.py --fp32   # the weights unquantised

Python is only needed to regenerate crates/say/assets/charsiu/. say embeds
those files in the binary and never runs this script.

The model is Charsiu's 12-layer tiny ByT5 (8 encoder layers, 4 decoder
layers), trained on pronunciation dictionaries in about 100 languages. It
reads bytes and writes IPA as bytes. The script writes to
crates/say/assets/charsiu/:

- encoder.onnx: input_ids i64 [1, n] -> encoder_hidden_states f32
  [1, n, 256]
- decoder.onnx: decoder_input_ids i64 [1, m] and encoder_hidden_states ->
  logits f32 [1, 384] for the next token. There is no KV cache: each step
  takes the whole decoder input so far.

A word is lowercased and prefixed with its language's tag, as in
`<spa>: hola`, then encoded byte by byte as the UTF-8 byte plus 3, with no
</s>, as Charsiu's own examples tokenise it. Decoding starts from <pad>
and appends the argmax of each step's logits until </s>; the tokens before
it, less 3, are the IPA's UTF-8 bytes.

The script first checks that the ONNX graphs, decoded greedily through ONNX
Runtime, match PyTorch's `generate` for every word in WORDS, and fails on
any mismatch. It then quantises the weights to int8 (dynamic quantisation,
activations quantised at run time) and reports, per language, how many
words the int8 graphs still decode as PyTorch does.
"""

import json
import shutil
import sys
import tempfile
import time
from pathlib import Path

import numpy as np
import onnx
import onnxruntime as ort
import torch
from onnxruntime.quantization import QuantType, quantize_dynamic
from torch import nn
from transformers import T5ForConditionalGeneration

REPO = "charsiu/g2p_multilingual_byT5_tiny_12_layers_100"
REVISION = "aeafa532e442b95296fb35099ba880ef5e523df2"

# Words per phase-1 language, keyed by Charsiu's tag: common words, words
# with a written accent or a silent letter, and tech words said in a reply.
WORDS = {
    "spa": [
        "hola",
        "código",
        "más",
        "rápido",
        "árbol",
        "nación",
        "después",
        "también",
        "configuración",
        "pingüino",
        "guerra",
        "hijo",
        "ahora",
        "ciudad",
        "llamar",
        "mañana",
        "registros",
        "reintentarlo",
        "échale",
        "despliegue",
        "servidor",
        "docker",
        "staging",
    ],
    "fra": [
        "bonjour",
        "maintenant",
        "déploiement",
        "serveur",
        "fenêtre",
        "où",
        "garçon",
        "oiseau",
        "fichier",
        "réessayer",
        "aujourd'hui",
        "journaux",
    ],
    "ita": [
        "ciao",
        "perché",
        "città",
        "gnocchi",
        "sciopero",
        "aggiornamento",
        "prova",
        "servizio",
        "domani",
        "già",
        "configurazione",
    ],
    "por-bz": [
        "olá",
        "obrigado",
        "coração",
        "pão",
        "amanhã",
        "você",
        "atualização",
        "servidor",
        "configuração",
        "tchau",
        "registro",
    ],
    "hin": [
        "नमस्ते",
        "धन्यवाद",
        "कल",
        "सर्वर",
        "परीक्षण",
        "हिंदी",
        "भाषा",
        "क्या",
        "ठीक",
        "फ़ाइल",
    ],
}

PAD, EOS = 0, 1
# ByT5 ids 0 to 2 are <pad> </s> <unk>; byte b is id b + 3.
OFFSET = 3
# The longest word, in UTF-8 bytes, say sends to the model.
MAX_WORD = 64
OPSET = 18
ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "crates" / "say" / "assets" / "charsiu"


def max_tokens(word_bytes):
    """The most tokens the decoder may emit before </s> for a word of
    `word_bytes` UTF-8 bytes. say's src/tts/multilingual.rs uses the same
    bound."""
    return 2 * word_bytes + 16


def encode(tag, word):
    """`word` as say feeds it to the model: lowercased, after its tag."""
    return [b + OFFSET for b in f"<{tag}>: {word.lower()}".encode()]


def ipa_of(ids):
    return bytes(i - OFFSET for i in ids if i >= OFFSET).decode("utf-8", "replace")


class Encoder(nn.Module):
    def __init__(self, model):
        super().__init__()
        self.encoder = model.get_encoder()

    def forward(self, input_ids):
        return self.encoder(input_ids=input_ids, return_dict=True).last_hidden_state


class Decoder(nn.Module):
    """The decoder and LM head, as T5ForConditionalGeneration runs them,
    returning the logits for the token after the last one."""

    def __init__(self, model):
        super().__init__()
        self.model = model

    def forward(self, decoder_input_ids, encoder_hidden_states):
        out = self.model(
            encoder_outputs=(encoder_hidden_states,),
            decoder_input_ids=decoder_input_ids,
            use_cache=False,
            return_dict=True,
        )
        return out.logits[:, -1]


def load():
    model = T5ForConditionalGeneration.from_pretrained(
        REPO, revision=REVISION, attn_implementation="eager"
    )
    model.eval()
    config = model.config
    assert (config.num_layers, config.num_decoder_layers) == (8, 4), config
    assert (config.pad_token_id, config.eos_token_id) == (PAD, EOS), config
    assert config.decoder_start_token_id == PAD, config
    assert config.vocab_size == 256 + OFFSET + 125, config
    return model


def check_against_hf(model, encoder, decoder):
    """The wrappers compute what the Hugging Face model does."""
    torch.manual_seed(0)
    with torch.no_grad():
        for n, m in [(3, 1), (9, 4), (80, 60)]:
            ids = torch.randint(OFFSET, 256 + OFFSET, (1, n))
            dec = torch.randint(OFFSET, 256 + OFFSET, (1, m))
            dec[0, 0] = PAD
            want_hidden = model.encoder(input_ids=ids).last_hidden_state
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
    strip(path)


def strip(path):
    """Drops the stack traces and debug names exporters tag nodes with, so
    the files are smaller and change only when the graph does."""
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
    hidden = encoder.run(None, {"input_ids": np.array([ids], dtype=np.int64)})[0]
    out = [PAD]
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
    assert out[0] == PAD and out[-1] == EOS, (ipa_of(out), out)
    return out[1:-1]


def sessions(directory):
    options = ort.SessionOptions()
    options.intra_op_num_threads = 1
    cpu = ["CPUExecutionProvider"]
    return (
        ort.InferenceSession(directory / "encoder.onnx", options, providers=cpu),
        ort.InferenceSession(directory / "decoder.onnx", options, providers=cpu),
    )


def compare(model, directory, label, strict):
    """Decodes every word in WORDS through the graphs in `directory` and
    through PyTorch. Returns the number of mismatches."""
    encoder, decoder = sessions(directory)
    mismatches, steps, spent = 0, 0, 0.0
    for tag, words in WORDS.items():
        matched = 0
        for word in words:
            size = len(word.lower().encode())
            assert size <= MAX_WORD, word
            ids = encode(tag, word)
            limit = max_tokens(size)
            want = reference(model, ids, limit)
            started = time.perf_counter()
            got = greedy(encoder, decoder, ids, limit)
            spent += time.perf_counter() - started
            steps += len(want) + 1
            if got == want:
                matched += 1
                if strict:
                    print(f"  ok  <{tag}> {word} -> {ipa_of(want)}")
            else:
                mismatches += 1
                got_ipa = got and ipa_of(got)
                print(f"  BAD <{tag}> {word}: torch {ipa_of(want)}, {label} {got_ipa}")
        print(f"  {label} <{tag}>: {matched}/{len(words)} words match PyTorch")
    count = sum(len(words) for words in WORDS.values())
    print(
        f"  {label}: {spent * 1000 / count:.1f} ms a word, "
        f"{spent * 1000 / steps:.2f} ms a step"
    )
    return mismatches


def main():
    fp32 = "--fp32" in sys.argv[1:]
    print(f"{REPO}@{REVISION}")
    model = load()
    encoder, decoder = Encoder(model).eval(), Decoder(model).eval()
    check_against_hf(model, encoder, decoder)

    with tempfile.TemporaryDirectory() as tmp:
        full = Path(tmp) / "fp32"
        small = Path(tmp) / "int8"
        full.mkdir()
        small.mkdir()
        n = torch.export.Dim("n", min=1, max=4 * MAX_WORD)
        m = torch.export.Dim("m", min=1, max=4 * MAX_WORD)
        example = torch.tensor([encode("spa", "ejemplo")])
        export(
            encoder,
            (example,),
            ["input_ids"],
            ["encoder_hidden_states"],
            {"input_ids": {1: n}},
            full / "encoder.onnx",
        )
        with torch.no_grad():
            hidden = encoder(example)
        export(
            decoder,
            (torch.tensor([[PAD, 110, 106]]), hidden),
            ["decoder_input_ids", "encoder_hidden_states"],
            ["logits"],
            {"decoder_input_ids": {1: m}, "encoder_hidden_states": {1: n}},
            full / "decoder.onnx",
        )
        failures = compare(model, full, "fp32", strict=True)
        if failures:
            sys.exit(f"{failures} fp32 mismatches")

        for name in ("encoder.onnx", "decoder.onnx"):
            quantize_dynamic(full / name, small / name, weight_type=QuantType.QInt8)
            strip(small / name)
        compare(model, small, "int8", strict=False)

        kept = full if fp32 else small
        OUT.mkdir(parents=True, exist_ok=True)
        for name in ("encoder.onnx", "decoder.onnx"):
            shutil.copyfile(kept / name, OUT / name)
        for directory in (full, small):
            sizes = {p.name: p.stat().st_size for p in sorted(directory.iterdir())}
            print(f"  {directory.name}: {json.dumps(sizes)}, {sum(sizes.values())} bytes")
    print(f"  wrote {'fp32' if fp32 else 'int8'} to {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
