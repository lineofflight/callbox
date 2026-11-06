"""Pin files of a Hugging Face model repository at a revision, for voice.

Prints a Rust table of `(path, sha256, size)`, one row per file, for the
files under each path given: a directory's files all, recursively, or one
file. The sha256 of a file kept in LFS is the one the tree API gives; any
other file is fetched and hashed. Every request goes through `curl`, which
is allowed on the network where a new program may not be.

Run it from the repository root with the standard library alone:

    python3 -I scripts/pin-models.py --table <NAME> <repo> <revision> <path>... \\
      [--table <NAME> <repo> <revision> <path>...]... > <file.rs>
    python3 -I scripts/pin-models.py --local <NAME> <repo> <root> <path>... \\
      [--local <NAME> <repo> <root> <path>...]... > <file.rs>

Each `--table` or `--local` is a table of its own, named after it, so
several repositories go in one file. `crates/say/src/tts/pocket/onnx_files.rs`
holds Kyutai's state of each voice, daan's too, for the models Task 4b-i
converted:

    voices=(alba anna vera fantine charles paul eponine azelma george mary
            jane michael eve marius javert estelle lola giovanni juergen rafael)
    states=()
    for model in dutch french english_2026-10; do
      for voice in "${voices[@]}" daan; do
        states+=("languages/$model/embeddings/$voice.safetensors")
      done
    done
    python3 -I scripts/pin-models.py \\
      --table VOICES kyutai/pocket-tts-without-voice-cloning \\
      a7056f505a4a8ca72d8b5fb1440071d6f1a35739 "${states[@]}" \\
      > crates/say/src/tts/pocket/onnx_files.rs

That table is all it holds, made online from Kyutai's tree; the ONNX
bundles are pinned with lineofflight's other files, below.

`--local` hashes a copy of a repository on disk in place of the
repository: a tree made here and uploaded from, or files fetched from it
and checked.

The pins of lineofflight's repositories,
`crates/say/src/tts/pocket/lineofflight_files.rs`, are made from the
repositories at the revisions voice pins: the files of each pack say
fetches (a Core ML pack's four models, its tokenizer, embeddings, BOS
latent and Kyutai's voices, and Mimi's initial state, which the packs
share; an ONNX bundle's graphs, tokenizer and manifest), Kyutai's states
of the voices for the models Task 4b-iii converted, and from
`lineofflight/pocket-tts-kokoro-voices`, a folder a pack of every Kokoro
voice's state under Kokoro's own name, the states of the 8 voice offers.
The pack repositories held those 8 too until November 2026, when they
were removed and each repository's history squashed to one commit,
tagged `2026-11`; voice pins that commit.

    kokoro=(bf_emma af_heart af_bella af_nicole ff_siwis em_alex pf_dora if_sara)
    packs=(dutch french english_2026-10 spanish portuguese german italian)
    coreml=(constants_bin/mimi_init_state) onnx=() states=() ours=()
    for pack in "${packs[@]}"; do
      for model in cond_prefill_ane flowlm_step_ane flow_decoder_fused mimi_decoder; do
        coreml+=("v2.1/$pack/$model.mlmodelc")
      done
      for file in tokenizer.model text_embed_table.bin bos_emb.bin; do
        coreml+=("v2.1/$pack/constants_bin/$file")
      done
      # Every Core ML pack has Kyutai's voices but rafael, and daan but
      # English's.
      for voice in "${voices[@]}" daan; do
        case "$voice/$pack" in
          rafael/* | daan/english_2026-10) ;;
          *) coreml+=("v2.1/$pack/constants_bin/$voice.safetensors") ;;
        esac
      done
      for file in bundle.json tokenizer.model flow_lm_main_int8.onnx \\
          flow_lm_flow.onnx mimi_decoder.onnx text_conditioner.onnx; do
        onnx+=("onnx/$pack/$file")
      done
      for voice in "${kokoro[@]}"; do
        ours+=("$pack/$voice.safetensors")
      done
    done
    for model in spanish portuguese german italian; do
      for voice in "${voices[@]}" daan; do
        states+=("languages/$model/embeddings/$voice.safetensors")
      done
    done
    python3 -I scripts/pin-models.py \\
      --table COREML lineofflight/pocket-tts-coreml \\
        f056529a59b35950bfb67750b7e6a021e9db8376 "${coreml[@]}" \\
      --table ONNX lineofflight/pocket-tts-onnx \\
        ce39866d523c9267070bfbd6a76f6a9d2ae66be5 "${onnx[@]}" \\
      --table VOICES kyutai/pocket-tts-without-voice-cloning \\
        a7056f505a4a8ca72d8b5fb1440071d6f1a35739 "${states[@]}" \\
      --table KOKORO lineofflight/pocket-tts-kokoro-voices \\
        5992e828561afeff628010413d01623615ff5636 "${ours[@]}" \\
      > crates/say/src/tts/pocket/lineofflight_files.rs

The first three tables were hashed from the trees they were uploaded
from, `--local`, until those trees were cleared; from the repositories
they give the same rows.
"""

import hashlib
import json
import os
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
    """Each table asked for: its name, repository, revision (or, with
    `--local`, the tree on disk standing in for it) and paths, and whether
    it is local."""
    found = []
    while args:
        if args[0] not in ("--table", "--local") or len(args) < 5:
            sys.exit(__doc__)
        local = args[0] == "--local"
        name, repo, revision = args[1:4]
        args = args[4:]
        paths = []
        while args and args[0] not in ("--table", "--local"):
            paths.append(args.pop(0))
        found.append((name, repo, revision, paths, local))
    return found


def hashed(root, wanted):
    """`(path, sha256, size)` of every file under each of `wanted` in the
    tree at `root`, as `pins` gives a repository's."""
    rows = []
    for path in wanted:
        at = os.path.join(root, path)
        if os.path.isfile(at):
            files = [path]
        else:
            files = sorted(
                posixpath.join(path, posixpath.relpath(os.path.join(d, f), at).replace(os.sep, "/"))
                for d, _, names in os.walk(at)
                for f in names
            )
        if not files:
            sys.exit(f"nothing at {path} in {root}")
        for file in files:
            with open(os.path.join(root, file), "rb") as f:
                body = f.read()
            rows.append((file, hashlib.sha256(body).hexdigest(), len(body)))
    return rows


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
    print("//! Generated by `scripts/pin-models.py`: files say fetches of")
    if len(tables) == 1 and not tables[0][4]:
        _, repo, revision, _, _ = tables[0]
        print(f"//! `{repo}`, at revision")
        print(f"//! `{revision}`, as `(path, sha256, size)`.")
    else:
        print("//! each repository below, at its revision, as `(path, sha256, size)`.")
    print("//! Run the script again rather than edit this.")
    for name, repo, revision, wanted, local in tables:
        rows = hashed(revision, wanted) if local else pins(repo, revision, wanted)
        print()
        if local:
            print(f"/// `{repo}`, hashed from its copy in `{revision}`.")
        elif len(tables) > 1:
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
