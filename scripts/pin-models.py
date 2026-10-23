"""Pin files of a Hugging Face model repository at a revision, for voice.

Prints a Rust table of `(path, sha256, size)`, one row per file, for the
files under each path given: a directory's files all, recursively, or one
file. The sha256 of a file kept in LFS is the one the tree API gives; any
other file is fetched and hashed. Every request goes through `curl`, which
is allowed on the network where a new program may not be.

Run it from the repository root with the standard library alone:

    python3 -I scripts/pin-models.py <repo> <revision> <path>... > <file.rs>
    python3 -I scripts/pin-models.py --table <NAME> <repo> <revision> <path>... \\
      [--table <NAME> <repo> <revision> <path>...]... > <file.rs>

say's Pocket TTS pins, `crates/say/src/tts/pocket/files.rs`, are the six
packs' four models, their tokenizer, embeddings and BOS latent, the voices
voice ships, and Mimi's initial state, which the packs share:

    packs=(english french_24l german spanish portuguese italian)
    voices=(alba anna vera fantine charles paul eponine azelma george mary
            jane michael eve marius javert estelle lola giovanni juergen)
    paths=(constants_bin/mimi_init_state)
    for pack in "${packs[@]}"; do
      for model in cond_prefill_ane flowlm_step_ane flow_decoder_fused mimi_decoder; do
        paths+=("v2.1/$pack/$model.mlmodelc")
      done
      for file in tokenizer.model text_embed_table.bin bos_emb.bin; do
        paths+=("v2.1/$pack/constants_bin/$file")
      done
      for voice in "${voices[@]}"; do
        paths+=("v2.1/$pack/constants_bin/$voice.safetensors")
      done
    done
    python3 -I scripts/pin-models.py FluidInference/pocket-tts-coreml \\
      b51c4854305532b182026259092cc53e4b600f49 "${paths[@]}" \\
      > crates/say/src/tts/pocket/files.rs

Several repositories go in one file as tables of their own, each named
after `--table`. The ONNX pins, `crates/say/src/tts/pocket/onnx_files.rs`,
which every system but the Mac speaks through, are KevinAHM's export of the
six packs and Kyutai's state of each voice for each, with `voices` as above:

    bundles=(english_2026-04 french_24l german spanish portuguese italian)
    paths=() states=()
    for bundle in "${bundles[@]}"; do
      for file in bundle.json tokenizer.model flow_lm_main_int8.onnx \\
          flow_lm_flow.onnx mimi_decoder.onnx text_conditioner.onnx; do
        paths+=("onnx/$bundle/$file")
      done
      for voice in "${voices[@]}"; do
        states+=("languages/$bundle/embeddings/$voice.safetensors")
      done
    done
    python3 -I scripts/pin-models.py \\
      --table BUNDLES KevinAHM/pocket-tts-onnx \\
      58a6d00cf13d239b6748cb0769f35c580a8f606c "${paths[@]}" \\
      --table VOICES kyutai/pocket-tts-without-voice-cloning \\
      a7056f505a4a8ca72d8b5fb1440071d6f1a35739 "${states[@]}" \\
      > crates/say/src/tts/pocket/onnx_files.rs
"""

import hashlib
import json
import posixpath
import re
import subprocess
import sys

API = "https://huggingface.co/api/models"
FILES = "https://huggingface.co"


def curl(url, headers=False):
    """The body of `url`, and its headers when asked for."""
    args = ["curl", "-fsSL", "--retry", "3", "--max-time", "600"]
    if headers:
        args += ["-D", "-"]
    out = subprocess.run(args + [url], check=True, capture_output=True).stdout
    if not headers:
        return out, ""
    # Headers of every response, redirects included, then the body.
    head, _, body = out.partition(b"\r\n\r\n")
    while body.startswith(b"HTTP/"):
        head, _, body = body.partition(b"\r\n\r\n")
    return body, head.decode("latin-1")


def tree(repo, revision, path):
    """Every entry under `path`, recursively, following the API's pages."""
    url = f"{API}/{repo}/tree/{revision}/{path}?recursive=true"
    entries = []
    while url:
        body, head = curl(url, headers=True)
        entries += json.loads(body)
        found = re.search(r'<([^>]+)>;\s*rel="next"', head, re.IGNORECASE)
        url = found.group(1) if found else None
    return entries


def groups(args):
    """Each table asked for: its name, repository, revision and paths. A
    lone table, without `--table`, is `FILES`."""
    if args[:1] != ["--table"]:
        args = ["--table", "FILES"] + args
    found = []
    while args:
        if args[0] != "--table" or len(args) < 5:
            sys.exit(__doc__)
        name, repo, revision = args[1:4]
        args = args[4:]
        paths = []
        while args and args[0] != "--table":
            paths.append(args.pop(0))
        found.append((name, repo, revision, paths))
    return found


def pins(repo, revision, wanted):
    """`(path, sha256, size)` of every file under each of `wanted`."""
    listings = {}
    rows = []
    for path in wanted:
        parent = posixpath.dirname(path)
        if parent not in listings:
            listings[parent] = tree(repo, revision, parent)
        files = [
            e
            for e in listings[parent]
            if e["type"] == "file"
            and (e["path"] == path or e["path"].startswith(path + "/"))
        ]
        if not files:
            sys.exit(f"nothing at {path} in {repo} at {revision}")
        for entry in sorted(files, key=lambda e: e["path"]):
            lfs = entry.get("lfs")
            if lfs:
                sha256, size = lfs["oid"], lfs["size"]
            else:
                body, _ = curl(f"{FILES}/{repo}/resolve/{revision}/{entry['path']}")
                sha256, size = hashlib.sha256(body).hexdigest(), len(body)
            rows.append((entry["path"], sha256, size))
    return rows


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    tables = groups(sys.argv[1:])
    print("//! Generated by `scripts/pin-models.py`: every file say fetches of")
    if len(tables) == 1:
        _, repo, revision, _ = tables[0]
        print(f"//! `{repo}`, at revision")
        print(f"//! `{revision}`, as `(path, sha256, size)`.")
    else:
        print("//! each repository below, at its revision, as `(path, sha256, size)`.")
    print("//! Run the script again rather than edit this.")
    for name, repo, revision, wanted in tables:
        rows = pins(repo, revision, wanted)
        print()
        if len(tables) > 1:
            print(f"/// `{repo}`, at revision `{revision}`.")
        print(f"pub const {name}: &[(&str, &str, u64)] = &[")
        for path, sha256, size in rows:
            print("    (")
            print(f'        "{path}",')
            print(f'        "{sha256}",')
            print(f"        {size},")
            print("    ),")
        print("];")


if __name__ == "__main__":
    main()
