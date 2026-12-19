"""The English clips of Pipecat's Smart Turn v3.2 test set as WAV files, and
clips.tsv: each one's file, label, kind, and the likelihood Pipecat's
reference (`inference.py`: Hugging Face's features, its ONNX model) gives it.

    python turn-eval-data.py <work dir, with smart-turn.onnx> <out dir>

Run by scripts/turn-eval-data.sh, which makes its environment.
"""

import io
import sys
import urllib.request
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
import onnxruntime as ort
import pyarrow.parquet as pq
import soundfile as sf
from transformers import WhisperFeatureExtractor

SET = "https://huggingface.co/datasets/pipecat-ai/smart-turn-data-v3.2-test"
SHARDS = 10
RATE = 16000
LENGTH = 8 * RATE


def flag(value):
    return "" if value is None else str(int(value))


def shard(n, work, out):
    name = f"train-{n:05}-of-{SHARDS:05}.parquet"
    path = work / name
    urllib.request.urlretrieve(f"{SET}/resolve/main/data/{name}", path)
    options = ort.SessionOptions()
    options.intra_op_num_threads = 1
    model = ort.InferenceSession(work / "smart-turn.onnx", options)
    extract = WhisperFeatureExtractor(chunk_length=8)
    rows = []
    for batch in pq.ParquetFile(path).iter_batches(64):
        for row in batch.to_pylist():
            if row["language"] != "eng":
                continue
            audio, rate = sf.read(io.BytesIO(row["audio"]["bytes"]), dtype="float32")
            assert rate == RATE and audio.ndim == 1, row["id"]
            file = f"{n}-{len(rows):04}.wav"
            sf.write(out / file, audio, RATE, subtype="PCM_16")
            last = audio[-LENGTH:]
            last = np.pad(last, (LENGTH - len(last), 0))
            features = extract(
                last,
                sampling_rate=RATE,
                return_tensors="np",
                padding="max_length",
                max_length=LENGTH,
                truncation=True,
                do_normalize=True,
            ).input_features.astype(np.float32)
            score = float(np.ravel(model.run(None, {"input_features": features})[0])[0])
            rows.append(
                "\t".join(
                    [
                        file,
                        flag(row["endpoint_bool"]),
                        row["dataset"],
                        flag(row["synthetic"]),
                        flag(row["midfiller"]),
                        flag(row["endfiller"]),
                        f"{score:.6f}",
                    ]
                )
            )
    path.unlink()
    print(f"shard {n}: {len(rows)} clips", flush=True)
    return rows


if __name__ == "__main__":
    work, out = Path(sys.argv[1]), Path(sys.argv[2])
    with ProcessPoolExecutor(5) as pool:
        shards = list(pool.map(shard, range(SHARDS), [work] * SHARDS, [out] * SHARDS))
    rows = [row for rows in shards for row in rows]
    header = "file\tfinished\tdataset\tsynthetic\tmidfiller\tendfiller\treference"
    (out / "clips.tsv").write_text("\n".join([header, *rows]) + "\n")
    right = [(float(r.split("\t")[6]) > 0.5) == (r.split("\t")[1] == "1") for r in rows]
    print(f"{len(rows)} clips, Pipecat's reference right on {100 * np.mean(right):.2f}%")
