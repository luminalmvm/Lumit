"""Reproduce the patched crates used by Lumit from their published archives."""
import argparse
import hashlib
import io
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / ".lumit-deps"
CRATES = (
    ("cpal", "0.15.3", "873dab07c8f743075e57f524c583985fbaf745602acbe916a01539364369a779"),
    ("gpu-alloc", "0.6.2", "45cf04b2726f02df5508c6de726acdc90cdf97ac771a9a0ffd8ba10a6e696bf9"),
    ("naga", "24.0.0", "e380993072e52eef724eddfcde0ed013b0c023c3f0417336ed041aa9f076994e"),
    ("wgpu", "24.0.5", "6b0b3436f0729f6cdf2e6e9201f3d39dc95813fad61d826c1ed07918b4539353"),
    ("wgpu-hal", "24.0.4", "f112f464674ca69f3533248508ee30cb84c67cf06c25ff6800685f5e0294e259"),
    ("rsmpeg", "0.18.0+ffmpeg.8.0", "523351495c9ff0bf4b99ed1f42f1415fc709526ddb63526cff85022b387c5811"),
)


def published_archive(name, version, checksum, offline):
    filename = f"{name}-{version}.crate"
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for cached in (cargo / "registry/cache").glob("*/" + filename):
        data = cached.read_bytes()
        if hashlib.sha256(data).hexdigest() == checksum:
            return data
    if offline:
        raise SystemExit(f"Missing Cargo cache archive {filename} in offline mode")
    url = f"https://static.crates.io/crates/{name}/{filename}"
    with urllib.request.urlopen(url, timeout=60) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != checksum:
        raise SystemExit(f"Checksum mismatch for {filename}")
    return data


def prepare(name, version, checksum, offline):
    patch = ROOT / "scripts/crate-patches" / f"{name}.patch"
    contents = patch.read_bytes().replace(b"\r\n", b"\n")
    revision = hashlib.sha256(contents).hexdigest()[:12]
    target = CACHE / f"{name}-{version}-{revision}"
    if target.is_dir():
        return
    data = published_archive(name, version, checksum, offline)
    with tempfile.TemporaryDirectory(dir=CACHE) as scratch:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
            archive.extractall(scratch, filter="data")
        source = Path(scratch) / f"{name}-{version}"
        # Published archives may use CRLF even on Unix. Normalize only files
        # named in our patch so the same hunks apply on every Git configuration.
        for line in contents.splitlines():
            if line.startswith(b"--- a/"):
                changed = source / line[6:].decode("utf-8")
                changed.write_bytes(changed.read_bytes().replace(b"\r\n", b"\n"))
        # This is a package archive, independent of the enclosing Git worktree.
        env = dict(os.environ, GIT_CEILING_DIRECTORIES=scratch)
        subprocess.run(["git", "apply", "--whitespace=nowarn", "-"], input=contents, cwd=source, env=env, check=True)
        try:
            source.rename(target)
        except OSError:
            if not target.is_dir():  # Another invocation may have published it first.
                raise


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--offline", action="store_true", help="use only the local Cargo cache")
    offline = args.parse_args().offline or os.environ.get("CARGO_NET_OFFLINE") == "true"
    CACHE.mkdir(exist_ok=True)
    for crate in CRATES:
        prepare(*crate, offline)
