"""Pin tensors of Kyutai's safetensors files by their place in the file,
for `callbox clone`, which fetches them by range.

Prints `crates/say/src/tts/pocket/clone_files.rs`: each tensor whose name
starts with a prefix given, its type and shape, where its bytes are in the
file (`8 + header length + data offset`) and their sha256, read from a
copy of the file on disk. `--gated` is the file with Mimi's encoder, its
tensors `ENCODER`; each `--open` a pack's file in the open repository, its
`mimi.` tensor the downsampling every pack shares, pinned once as
`DOWNSAMPLE` (and checked the same in every pack), and its two `flow_lm.`
ones the pack's `PROJECTION`, in the order their prefixes are given. A
pack is named by its directory under `languages/`.

Run it from the repository root with the standard library alone:

    gated=$HF_HOME/hub/models--kyutai--pocket-tts/snapshots/db04f0e653473e5c7333c69686ac92b7460b0c1d
    kyutai=.worktrees/pocket-parakeet/target/pocket-packs/sources/kyutai/pocket-tts-without-voice-cloning
    open=()
    for pack in english_2026-10 french german spanish portuguese italian dutch; do
      open+=(--open kyutai/pocket-tts-without-voice-cloning \\
        a7056f505a4a8ca72d8b5fb1440071d6f1a35739 \\
        "$kyutai/languages/$pack/model.safetensors" \\
        "languages/$pack/model.safetensors" \\
        mimi.downsample.conv.conv.weight \\
        flow_lm.speaker_proj_weight flow_lm.bos_before_voice)
    done
    python3 -I scripts/pin-tensors.py \\
      --gated kyutai/pocket-tts db04f0e653473e5c7333c69686ac92b7460b0c1d \\
      "$gated/languages/english_2026-10/model.safetensors" \\
      languages/english_2026-10/model.safetensors mimi.encoder \\
      "${open[@]}" > crates/say/src/tts/pocket/clone_files.rs

with `HF_HOME` the hub cache the gated file was fetched into with a token
that accepted Kyutai's terms (the bake-off's `target/tts-bakeoff/hf`), and
`kyutai` the open files Task 4b-iii fetched and checked against Kyutai's
tree.
"""

import hashlib
import json
import posixpath
import struct
import sys


def groups(args):
    """Each file asked for: whether it is `--gated`, its repository,
    revision, copy on disk, path in the repository and prefixes."""
    found = []
    while args:
        if args[0] not in ("--gated", "--open") or len(args) < 6:
            sys.exit(__doc__)
        gated = args[0] == "--gated"
        repo, revision, local, path = args[1:5]
        args = args[5:]
        prefixes = []
        while args and args[0] not in ("--gated", "--open"):
            prefixes.append(args.pop(0))
        found.append((gated, repo, revision, local, path, prefixes))
    return found


def pins(local, prefixes):
    """Each tensor of the file at `local` under one of `prefixes`, a
    prefix's in the file's order, the prefixes' in theirs, as
    `(name, dtype, shape, start, end, sha256)` with file byte offsets."""
    with open(local, "rb") as f:
        length = struct.unpack("<Q", f.read(8))[0]
        header = json.loads(f.read(length))
        base = 8 + length
        rows = []
        for prefix in prefixes:
            entries = sorted(
                (entry["data_offsets"], name, entry)
                for name, entry in header.items()
                if name != "__metadata__" and name.startswith(prefix)
            )
            if not entries:
                sys.exit(f"no tensor under {prefix} in {local}")
            for (start, end), name, entry in entries:
                f.seek(base + start)
                body = f.read(end - start)
                if len(body) != end - start:
                    sys.exit(f"{name} runs past the end of {local}")
                sha256 = hashlib.sha256(body).hexdigest()
                rows.append(
                    (name, entry["dtype"], entry["shape"], base + start, base + end, sha256)
                )
    return rows


def pin(row, indent):
    """`row` as a Rust `Pin`, its lines indented by `indent` spaces."""
    name, dtype, shape, start, end, sha256 = row
    pad = " " * indent
    shape = ", ".join(str(n) for n in shape)
    return "\n".join(
        [
            f"{pad}Pin {{",
            f'{pad}    name: "{name}",',
            f'{pad}    dtype: "{dtype}",',
            f"{pad}    shape: &[{shape}],",
            f"{pad}    start: {start},",
            f"{pad}    end: {end},",
            f'{pad}    sha256: "{sha256}",',
            f"{pad}}}",
        ]
    )


def main():
    files = groups(sys.argv[1:])
    gated = [f for f in files if f[0]]
    opened = [f for f in files if not f[0]]
    if len(gated) != 1 or not opened:
        sys.exit(__doc__)
    _, gated_repo, gated_revision, local, gated_file, prefixes = gated[0]
    encoder = pins(local, prefixes)
    if {(f[1], f[2]) for f in opened} != {(opened[0][1], opened[0][2])}:
        sys.exit("every --open file is of one repository at one revision")
    open_repo, open_revision = opened[0][1:3]
    downsample = None
    projection = []
    for _, _, _, local, path, prefixes in opened:
        rows = pins(local, prefixes)
        mimi = [r for r in rows if r[0].startswith("mimi.")]
        flow = [r for r in rows if r[0].startswith("flow_lm.")]
        if len(mimi) != 1 or len(flow) != 2 or len(rows) != 3:
            sys.exit(f"{path}: one mimi. tensor and two flow_lm. ones, not {len(rows)}")
        if downsample is None:
            downsample = (path, mimi[0])
        elif mimi[0] != downsample[1]:
            sys.exit(f"{path}'s {mimi[0][0]} is not {downsample[0]}'s")
        projection.append((posixpath.basename(posixpath.dirname(path)), flow))

    print("//! Generated by `scripts/pin-tensors.py`: the tensors `callbox clone`")
    print("//! fetches by range, each by where it is in its file and its sha256.")
    print("//! Run the script again rather than edit this.")
    print()
    print("/// A tensor of a safetensors file: its name, type and shape, where its")
    print("/// bytes are in the file, `start..end`, and their sha256.")
    print("pub struct Pin {")
    print("    pub name: &'static str,")
    print("    pub dtype: &'static str,")
    print("    pub shape: &'static [usize],")
    print("    pub start: u64,")
    print("    pub end: u64,")
    print("    pub sha256: &'static str,")
    print("}")
    print()
    print("/// Kyutai's gated repository, the one with Mimi's encoder.")
    print(f'pub const GATED_REPO: &str = "{gated_repo}";')
    print(f'pub const GATED_REVISION: &str = "{gated_revision}";')
    print(f'pub const GATED_FILE: &str = "{gated_file}";')
    print()
    print(f"/// Mimi's encoder in `GATED_FILE`: {', '.join(f'`{p}`' for p in gated[0][5])}.")
    print("pub const ENCODER: &[Pin] = &[")
    for row in encoder:
        print(pin(row, 4) + ",")
    print("];")
    print()
    print("/// Kyutai's open repository, its encoder zeroed.")
    print(f'pub const OPEN_REPO: &str = "{open_repo}";')
    print(f'pub const OPEN_REVISION: &str = "{open_revision}";')
    print(f'pub const DOWNSAMPLE_FILE: &str = "{downsample[0]}";')
    print()
    print("/// Mimi's downsampling in `DOWNSAMPLE_FILE`, the same in every pack.")
    print("pub const DOWNSAMPLE: Pin = " + pin(downsample[1], 0).lstrip() + ";")
    print()
    print("/// Each pack's own, from `languages/<pack>/model.safetensors`:")
    print(f"/// {' then '.join(f'`{r[0]}`' for r in projection[0][1])}.")
    print("pub const PROJECTION: &[(&str, [Pin; 2])] = &[")
    for pack, rows in projection:
        print("    (")
        print(f'        "{pack}",')
        print("        [")
        for row in rows:
            print(pin(row, 12) + ",")
        print("        ],")
        print("    ),")
    print("];")


if __name__ == "__main__":
    main()
