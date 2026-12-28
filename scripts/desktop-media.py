"""Build the Vulkan video format fix and install it with the matching desktop SDK.

libavcodec is built too, against the 13.0 NVIDIA headers. The published build has
the 13.1 ones, which refuse any driver before 610, and GTX 900 and 10 series cards
never get one."""

import argparse
import ctypes
from contextlib import nullcontext
import filecmp
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

import prebuilt

ROOT = Path(__file__).resolve().parents[1]
DEPS = ROOT / ".lumit-deps"
PIN = json.loads((ROOT / "scripts/desktop-runtime.json").read_text())["media"]
PATCH = (ROOT / PIN["patch"]).read_bytes().replace(b"\r\n", b"\n")
RECIPE = r"""
cd /ffbuild/source
grep -q "NVENCAPI_MINOR_VERSION 0\b" "$FFBUILD_PREFIX/include/ffnvcodec/nvEncodeAPI.h"
# The newest Vulkan headers no longer name this extension.
sed -i 's/VK_KHR_PORTABILITY_SUBSET_EXTENSION_NAME/"VK_KHR_portability_subset"/' libavutil/hwcontext_vulkan.c
./configure --prefix=/ffbuild/prefix --pkg-config-flags=--static \
    $FFBUILD_TARGET_FLAGS $FF_CONFIGURE --extra-version="$STAMP" \
    --extra-libs="$FF_LIBS" --extra-ldflags="$FF_LDFLAGS" \
    --extra-cflags="$FF_CFLAGS" --extra-cxxflags="$FF_CXXFLAGS" \
    --extra-ldexeflags="$FF_LDEXEFLAGS" --cc="$CC" --cxx="$CXX" \
    --ar="$AR" --ranlib="$RANLIB" --nm="$NM"
make -s -j"$JOBS" $GOALS
"""
# The publisher deletes a build image within days of the next one, so it can't be pinned. The
# libraries it makes are, by their checksums in desktop-prebuilt.json.
SOURCES = {key: value for key, value in PIN.items() if key != "builders"}
KEY = hashlib.sha256(PATCH + RECIPE.encode() + json.dumps(SOURCES, sort_keys=True).encode()).hexdigest()[:16]
VERSION = "lumit-" + KEY
ABI = {**PIN["abi"], "avutil": int(PIN["avutil"].split(".")[0])}


def library(target, component):
    return f"{component}-{ABI[component]}.dll" if target == "windows" else f"lib{component}.so.{ABI[component]}"


BUILT = ("avutil", "avcodec")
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


def ready(args, target):
    names = [library(target, part) for part in BUILT]
    return all([prebuilt.fetch(args.patch_dir / name, f"{VERSION}-{name}") for name in names])


def build(args):
    if sys.platform != "linux":
        raise SystemExit("Build on Linux or in WSL. Use install on the target OS.")
    for target in args.target or [TARGET]:
        if ready(args, target):
            continue
        with tempfile.TemporaryDirectory(prefix="lumit-media-") as tmp:
            source, nvidia = Path(tmp) / "source", Path(tmp) / "nvidia"
            unpack(args, "source", source)
            subprocess.run(["git", "apply", "-"], cwd=source, input=PATCH, check=True)
            unpack(args, "nvidia", nvidia)
            pc = (nvidia / "ffnvcodec.pc.in").read_text().replace("@@PREFIX@@", "/opt/ffbuild")
            (nvidia / "ffnvcodec.pc").write_text(pc)
            goals = [f"lib{part}/" + (library(target, part) if target == "windows" else f"lib{part}.so")
                     for part in BUILT]
            cmd = ["docker", "run", "--rm", "--network=none", "--platform=linux/amd64",
                   "--volume", f"{tmp}:/ffbuild",
                   "--volume", f"{nvidia}/include/ffnvcodec:/opt/ffbuild/include/ffnvcodec:ro",
                   "--volume", f"{nvidia}/ffnvcodec.pc:/opt/ffbuild/lib/pkgconfig/ffnvcodec.pc:ro",
                   "--env", f"STAMP={VERSION}", "--env", f"JOBS={args.jobs}",
                   "--env", f"GOALS={' '.join(goals)}", "--env", "HOME=/tmp"]
            if args.offline:
                cmd.append("--pull=never")
            if os.name == "posix":
                cmd.extend(["--user", f"{os.getuid()}:{os.getgid()}"])
            subprocess.run([*cmd, PIN["builders"][target], "bash", "-ec", RECIPE], check=True)
            args.patch_dir.mkdir(parents=True, exist_ok=True)
            check_patch(source / "libavutil" / library(target, "avutil"))
            for part in BUILT:
                name = library(target, part)
                shutil.copyfile(source / f"lib{part}" / name, args.patch_dir / name)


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
    runtime = Path("bin" if target == "windows" else "lib")
    names = [library(target, part) for part in BUILT]
    if not dest.is_dir():
        ready(args, target)
        check_patch(args.patch_dir / names[0])
        dest.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
            if target == "windows":
                with zipfile.ZipFile(archive(args, target)) as sdk:
                    sdk.extractall(tmp)
                folder, = Path(tmp).iterdir()
            else:
                folder = Path(tmp) / "sdk"
                unpack(args, target, folder)
            expected = capabilities(folder)
            for name in names:
                shared = (folder / runtime / name).resolve(strict=True)
                if not shared.is_relative_to(folder):
                    raise SystemExit(f"Unexpected library path: {shared}")
                shutil.copyfile(args.patch_dir / name, shared)
            missing = expected - capabilities(folder)
            if missing:
                raise SystemExit(f"Missing hardware contexts: {sorted(missing)}")
            folder.rename(dest)
    check_patch(dest / runtime / names[0])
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
    for component, abi in ABI.items():
        path = folder / library(TARGET, component)
        pattern = f"{component}-*.dll" if windows else f"lib{component}.so.*"
        found = list(folder.glob(pattern))
        # packaging/linux/drop-unused-libs.sh takes this one out.
        if component == "avdevice" and not found:
            continue
        if not path.is_file() or any(not item.samefile(path) for item in found):
            raise SystemExit(f"Missing or mixed FFmpeg libraries for {component} in {folder}")
        paths[component] = (path, abi)
    avutil = folder / library(TARGET, "avutil")
    check_patch(avutil)
    sdk = args.sdk / ("bin" if windows else "lib") / library(TARGET, "avcodec")
    if sdk.is_file() and not filecmp.cmp(sdk, folder / sdk.name, shallow=False):
        raise SystemExit(f"{sdk.name} in {folder} is not the one built for Lumit")
    with os.add_dll_directory(str(folder)) if windows else nullcontext():
        bridge = ctypes.CDLL(str(folder / ("lumit_bridge.dll" if windows else "liblumit_bridge.so")))
        for component, (path, abi) in paths.items():
            handle = ctypes.CDLL(str(path))
            if getattr(handle, component + "_version")() >> 16 != abi:
                raise SystemExit(f"Wrong ABI for {component} in {folder}")
        version = ctypes.CDLL(str(avutil)).avutil_version()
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
    parser.add_argument("--target", choices=("windows", "linux"), action="append")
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
