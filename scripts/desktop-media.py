"""Build the Vulkan video format fix and install it with the matching desktop SDK."""

import argparse
import ctypes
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
KEY = hashlib.sha256(PATCH + json.dumps(PIN, sort_keys=True).encode()).hexdigest()[:16]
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
    with tempfile.TemporaryDirectory(prefix="lumit-media-") as tmp:
        base = Path(tmp)
        source = base / "source"
        unpack(args, "source", source)
        subprocess.run(["git", "apply", "-"], cwd=source, input=PATCH, check=True)
        unpack(args, "headers", base / "vk")
        headers = base / "vk/include"
        unpack(args, "amf", headers / "AMF", 4, "--wildcards", "*/amf/public/include/*")
        flags = [
            "--enable-shared", "--disable-static", "--disable-autodetect",
            "--enable-gpl", "--enable-version3", "--enable-pthreads", "--disable-programs",
            "--disable-doc", "--disable-debug", "--disable-avformat", "--disable-avcodec",
            "--disable-avdevice", "--disable-avfilter", "--disable-swresample", "--disable-swscale",
            "--enable-vulkan", "--enable-amf", f"--extra-version={VERSION}",
            "--extra-cflags=-I../vk/include",
        ]
        for target in args.target or [sys.platform]:
            dest = base / target
            dest.mkdir()
            env = os.environ.copy()
            options = []
            if target == "windows":
                unpack(args, "mingw", base / "mingw")
                env["PATH"] = str(base / "mingw/bin") + os.pathsep + env["PATH"]
                options = [
                    "--arch=x86_64", "--target-os=mingw32", "--enable-cross-compile",
                    "--cross-prefix=x86_64-w64-mingw32-", "--cc=x86_64-w64-mingw32-clang",
                    "--disable-w32threads", "--enable-dxva2", "--enable-d3d11va",
                    "--enable-d3d12va", "--extra-ldflags=-static",
                ]
            name = LIB[target]
            subprocess.run(["../source/configure", *flags, *options], env=env, cwd=dest, check=True)
            goal = name if target == "windows" else "libavutil.so"
            subprocess.run(["make", "-s", f"-j{args.jobs}", f"libavutil/{goal}"],
                           env=env, cwd=dest, check=True)
            args.patch_dir.mkdir(parents=True, exist_ok=True)
            binary = dest / "libavutil" / name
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
            shutil.copyfile(patch, shared)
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
    if windows:
        os.add_dll_directory(str(folder))
    library = folder / LIB[TARGET]
    check_patch(library)
    actual = ctypes.CDLL(str(library))
    version = actual.avutil_version()
    if [version >> 16, (version >> 8) & 255, version & 255] != list(map(int, PIN["avutil"].split("."))):
        raise SystemExit("Packaged libavutil has the wrong ABI")
    bridge = ctypes.CDLL(str(folder / ("lumit_bridge.dll" if windows else "liblumit_bridge.so")))
    for name in ("lumit_vulkan_acquire_frame", "lumit_vulkan_frame_event"):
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
