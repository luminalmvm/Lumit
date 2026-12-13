"""Build the Vulkan video format fix and install it with the matching desktop SDK."""

import argparse
import ctypes
from contextlib import nullcontext
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
DEPS = ROOT / ".lumit-deps"
PIN = json.loads((ROOT / "scripts/desktop-runtime.json").read_text())["media"]
PATCH = (ROOT / PIN["patch"]).read_bytes().replace(b"\r\n", b"\n")
RECIPE = r"""
cd /ffbuild/source
./configure --prefix=/ffbuild/prefix --pkg-config-flags=--static \
    $FFBUILD_TARGET_FLAGS $FF_CONFIGURE --extra-version="$STAMP" \
    --extra-libs="$FF_LIBS" --extra-ldflags="$FF_LDFLAGS" \
    --extra-cflags="$FF_CFLAGS" --extra-cxxflags="$FF_CXXFLAGS" \
    --extra-ldexeflags="$FF_LDEXEFLAGS" --cc="$CC" --cxx="$CXX" \
    --ar="$AR" --ranlib="$RANLIB" --nm="$NM"
make -s -j"$JOBS" "libavutil/$GOAL"
"""
KEY = hashlib.sha256(PATCH + RECIPE.encode() + json.dumps(PIN, sort_keys=True).encode()).hexdigest()[:16]
VERSION = "lumit-" + KEY
MAJOR = PIN["avutil"].split(".")[0]
LIB = {"windows": f"avutil-{MAJOR}.dll", "linux": f"libavutil.so.{MAJOR}"}
TARGET = "windows" if os.name == "nt" else "linux"


def archive(args, key):
    pin = PIN["archives"][key]
    args.cache.mkdir(parents=True, exist_ok=True)
    file = args.cache / pin["sha256"]
    with tempfile.TemporaryDirectory(dir=args.cache) as temp:
        path = file if file.is_file() else Path(temp) / key
        if not file.is_file():
            if args.offline:
                raise SystemExit(f"Offline and missing {key} at {file}")
            subprocess.run(["curl", "-fsSL", "--retry", "4", pin["url"], "-o", str(path)], check=True)
        digest = hashlib.sha256()
        with path.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(chunk)
        if digest.hexdigest() != pin["sha256"]:
            raise SystemExit(f"Checksum mismatch for {key} at {path}")
        if path != file:
            path.replace(file)
    return file


def unpack(args, key, folder, components=1, *members):
    folder.mkdir(parents=True, exist_ok=True)
    subprocess.run(["tar", "-xf", archive(args, key), "-C", folder,
                    f"--strip-components={components}", *members], check=True)


def build(args):
    if sys.platform != "linux":
        raise SystemExit("Build on Linux or in WSL. Use install on the target OS.")
    for target in args.target or [TARGET]:
        name = LIB[target]
        with tempfile.TemporaryDirectory(prefix="lumit-media-") as tmp:
            source = Path(tmp) / "source"
            unpack(args, "source", source)
            subprocess.run(["git", "apply", "-"], cwd=source, input=PATCH, check=True)
            goal = name if target == "windows" else "libavutil.so"
            cmd = ["docker", "run", "--rm", "--network=none", "--platform=linux/amd64",
                   "--volume", f"{tmp}:/ffbuild", "--env", f"STAMP={VERSION}",
                   "--env", f"JOBS={args.jobs}", "--env", f"GOAL={goal}", "--env", "HOME=/tmp"]
            if args.offline:
                cmd.append("--pull=never")
            if os.name == "posix":
                cmd.extend(["--user", f"{os.getuid()}:{os.getgid()}"])
            subprocess.run([*cmd, PIN["builders"][target], "bash", "-ec", RECIPE], check=True)
            args.patch_dir.mkdir(parents=True, exist_ok=True)
            binary = source / "libavutil" / name
            check_patch(binary)
            shutil.copyfile(binary, args.patch_dir / name)


def check_patch(binary):
    if not binary.is_file() or VERSION.encode() not in binary.read_bytes():
        raise SystemExit(f"Missing Vulkan video fix {VERSION} in {binary}. Run the build step first.")


def environment(folder):
    lib = folder / "lib"
    values = dict(FFMPEG_ROOT=folder, FFMPEG_LINK_MODE="dynamic", FFMPEG_LIBS_DIR=lib,
                  FFMPEG_INCLUDE_DIR=folder / "include", LUMIT_FFMPEG_DIR=folder)
    if os.name != "nt":
        for key, directory in [("PKG_CONFIG_PATH", lib / "pkgconfig"), ("LD_LIBRARY_PATH", lib)]:
            extra = os.environ.get(key)
            values[key] = str(directory) + (os.pathsep + extra if extra else "")
    return {key: str(value) for key, value in values.items()}


def capabilities(folder):
    env = {**os.environ, **environment(folder)}
    output = subprocess.check_output([folder / "bin/ffmpeg", "-hide_banner", "-hwaccels"], env=env, text=True)
    return set(output.splitlines()[1:]) - {""}


def install(args):
    target = TARGET
    dest = args.sdk.resolve()
    name = LIB[target]
    runtime = Path("bin" if target == "windows" else "lib") / name
    if not dest.is_dir():
        patch = args.patch_dir / name
        check_patch(patch)
        dest.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
            if target == "windows":
                with zipfile.ZipFile(archive(args, target)) as sdk:
                    sdk.extractall(tmp)
                folder, = Path(tmp).iterdir()
            else:
                folder = Path(tmp) / "sdk"
                unpack(args, target, folder)
            shared = (folder / runtime).resolve(strict=True)
            if not shared.is_relative_to(folder):
                raise SystemExit(f"Unexpected library path: {shared}")
            expected = capabilities(folder)
            shutil.copyfile(patch, shared)
            missing = expected - capabilities(folder)
            if missing:
                raise SystemExit(f"Missing hardware contexts: {sorted(missing)}")
            folder.rename(dest)
    check_patch(dest / runtime)
    env = environment(dest)
    version = subprocess.check_output([dest / "bin/ffmpeg", "-version"],
                                      env={**os.environ, **env}, text=True)
    print(version.splitlines()[0])
    if PIN["ffmpeg"] not in version.splitlines()[0] or PIN["avutil"] not in version.replace(" ", ""):
        raise SystemExit(f"Unexpected runtime in {dest}")
    if args.github:
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as out:
            for key, value in env.items():
                print(f"{key}={value}", file=out)
        with open(os.environ["GITHUB_PATH"], "a", encoding="utf-8") as out:
            print(dest / "bin", file=out)
    print(dest)


def verify(args):
    folder = args.bundle.resolve() / "lib"
    windows = TARGET == "windows"
    paths = {}
    for component, abi in {**PIN["abi"], "avutil": int(MAJOR)}.items():
        name = f"{component}-{abi}.dll" if windows else f"lib{component}.so.{abi}"
        path = folder / name
        pattern = f"{component}-*.dll" if windows else f"lib{component}.so.*"
        if not path.is_file() or any(not item.samefile(path) for item in folder.glob(pattern)):
            raise SystemExit(f"Missing or mixed FFmpeg libraries for {component} in {folder}")
        paths[component] = (path, abi)
    library = folder / LIB[TARGET]
    check_patch(library)
    with os.add_dll_directory(str(folder)) if windows else nullcontext():
        bridge = ctypes.CDLL(str(folder / ("lumit_bridge.dll" if windows else "liblumit_bridge.so")))
        for component, (path, abi) in paths.items():
            handle = ctypes.CDLL(str(path))
            if getattr(handle, component + "_version")() >> 16 != abi:
                raise SystemExit(f"Wrong ABI for {component} in {folder}")
        version = ctypes.CDLL(str(library)).avutil_version()
        if [version >> 16, (version >> 8) & 255, version & 255] != list(map(int, PIN["avutil"].split("."))):
            raise SystemExit("Packaged libavutil has the wrong ABI")
    for name in ("lumit_vulkan_acquire_after_v1", "lumit_vulkan_frame_event_v1"):
        if not hasattr(bridge, name):
            raise SystemExit(f"Missing Vulkan bridge function {name}")
    shell = folder / ("flutter_windows.dll" if windows else "libflutter_linux_gtk.so")
    subprocess.run([sys.executable, ROOT / "flutter_ui/native/vulkan/desktop_shell.py",
                    "locate", "--engine", shell], check=True)
    print(f"Verified the Vulkan bridge, shell and FFmpeg {PIN['ffmpeg']} in {folder}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["build", "install", "locate", "verify"])
    parser.add_argument("--target", choices=LIB.keys(), action="append")
    parser.add_argument("--bundle", type=Path)
    parser.add_argument("--patch-dir", type=Path, default=DEPS / "video")
    parser.add_argument("--cache", type=Path, default=DEPS / "downloads")
    parser.add_argument("--sdk", type=Path, default=DEPS / "ffmpeg" / TARGET / KEY)
    parser.add_argument("--jobs", type=int, default=min(6, os.cpu_count() or 1))
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--github", action="store_true")
    options = parser.parse_args()
    if options.command == "locate":
        print(options.sdk.resolve())
    elif options.command == "verify":
        if not options.bundle:
            parser.error("verify needs --bundle")
        verify(options)
    else:
        (build if options.command == "build" else install)(options)
