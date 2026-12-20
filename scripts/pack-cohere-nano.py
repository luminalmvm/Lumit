import argparse
import hashlib
import json
import shutil
import urllib.request
from pathlib import Path

import numpy as np
import onnx


ROOT = Path(__file__).resolve().parents[1]
REVISION = "772ddbc4c50b683b944afd58dc48e1bbc9040797"
SOURCE = f"https://huggingface.co/onnx-community/cohere-transcribe-2.0-nano-ONNX/resolve/{REVISION}/"
GRAPHS = {
    "decoder_model_merged.onnx": "552be5e31f910f9b3e1390a51d8ba2725270d1929bbd0309a8056bcf911f620d",
    "decoder_model_merged.onnx_data": "fd946804c6e097b9d5119455544b58a571d1257e6307b285312d681aedf1675f",
    "decoder_model_merged_q4.onnx": "4cfefda868de8c21a6dc61f1b02866fa9a6a2a6adc665f3fa2ed7d7d4aae2a87",
    "encoder_model.onnx": "99b875185eef5dc87231d0d365df1fb34f01464c570cce2be6acf1f42ce09473",
    "encoder_model.onnx_data": "60038eec8de25deb10b23caab71c2fc2a209011dae3aa0d41fb8f566b96c6ffd",
    "encoder_model.onnx_data_1": "6b8484764106c1011cd2c5a9aa05c0ed0282d308fbb87e71e612de60dd3870a3",
    "encoder_model_q4.onnx": "785079b9d128be0c60875457f9d532d54a3877f9872a508618951c5806341030",
}


def verify(path, sha):
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != sha:
            raise ValueError(f"Unexpected digest for {path.name}")


def source(path, url, sha):
    if not path.exists():
        temporary = path.with_suffix(path.suffix + ".partial")
        print(f"Downloading {path.name}", flush=True)
        with urllib.request.urlopen(url, timeout=120) as response, temporary.open("wb") as stream:
            shutil.copyfileobj(response, stream)
        verify(temporary, sha)
        temporary.replace(path)
    else:
        verify(path, sha)


def write_tensor(graph, stream, name, data):
    data = np.ascontiguousarray(data)
    offset = (stream.tell() + 63) // 64 * 64
    stream.seek(offset)
    stream.write(memoryview(data).cast("B"))
    tensor = graph.initializer.add()
    tensor.name = name
    tensor.dims.extend(data.shape)
    tensor.data_type = onnx.helper.np_dtype_to_tensor_dtype(data.dtype)
    tensor.data_location = onnx.TensorProto.EXTERNAL
    for key, value in (("location", Path(stream.name).name), ("offset", offset), ("length", data.nbytes)):
        tensor.external_data.add(key=key, value=str(value))


def convert(name, cache, out):
    original = onnx.load(cache / f"{name}.onnx", load_external_data=False)
    model = onnx.load(cache / f"{name}_q4.onnx", load_external_data=False)
    graph = model.graph
    keep = {t.name for t in graph.initializer}
    del graph.initializer[:]
    scales = {}
    for node in graph.node:
        if node.op_type == "MatMulNBits":
            weight = node.input[1].removesuffix("_Q4")
            scales[weight] = node.input[2]
            node.input[1] = weight + "_Q8"
            for attr in node.attribute:
                if attr.name == "bits":
                    attr.i = 8
    target = out / f"{name}_int8.onnx"
    with target.with_suffix(".onnx_data").open("wb") as stream:
        for tensor in original.graph.initializer:
            key = tensor.name
            if key not in scales and key not in keep:
                continue
            if tensor.data_location == onnx.TensorProto.EXTERNAL:
                fields = {e.key: e.value for e in tensor.external_data}
                data = np.memmap(cache / fields["location"], mode="r", dtype="<f4",
                                 offset=int(fields.get("offset", 0)), shape=tuple(tensor.dims))
            else:
                data = onnx.numpy_helper.to_array(tensor)
            if key not in scales:
                write_tensor(graph, stream, key, data)
                continue
            blocks = data.T.copy().reshape(data.shape[1], -1, 32)
            scale = np.abs(blocks).max(axis=-1) / 127
            scale[scale == 0] = 1
            blocks /= scale[:, :, None]
            np.rint(blocks, out=blocks)
            blocks += 128
            write_tensor(graph, stream, key + "_Q8", blocks.astype(np.uint8))
            write_tensor(graph, stream, scales[key], scale.astype("<f4"))
    onnx.save_model(model, target)
    onnx.checker.check_model(str(target))


def main():
    parser = argparse.ArgumentParser(description="Prepare the pinned Nano INT8 add-on with Python 3.11+, numpy and onnx.")
    parser.add_argument("cache", type=Path, help="Directory for verified upstream inputs")
    parser.add_argument("output", type=Path, help="Directory for the standalone add-on")
    parser.add_argument("--bundle", type=Path, help="Also stage the verified files beside the desktop executable")
    args = parser.parse_args()
    catalog = json.loads((ROOT / "flutter_ui/assets/speech.json").read_bytes())
    pack = next(a for a in catalog["addons"] if a["id"] == "cohere-transcribe-2-nano")
    files = pack["platforms"]["any"]["downloads"]
    args.cache.mkdir(parents=True, exist_ok=True)
    args.output.mkdir(parents=True, exist_ok=True)
    for name, digest in GRAPHS.items():
        source(args.cache / name, SOURCE + "onnx/" + name, digest)
    for name in ("encoder_model", "decoder_model_merged"):
        convert(name, args.cache, args.output)
    for item in files:
        name = item["dest"]
        path = args.output / name
        if "_int8." not in name:
            if name.endswith(".onnx"):
                url = "https://github.com/luminalmvm/lumit-addons/releases/download/eres2net-2024-10-14/" + name
            else:
                url = SOURCE + ("alignment_tokenizer/tokenizer.json" if name == "alignment_tokenizer.json" else name)
            source(args.cache / name, url, item["sha256"])
            shutil.copyfile(args.cache / name, path)
        verify(path, item["sha256"])
        if args.bundle:
            folder = args.bundle / "data/addons"
            folder.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, folder / (item["sha256"] + ".bin"))
    (args.output / "addon.json").write_text(json.dumps(pack, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
