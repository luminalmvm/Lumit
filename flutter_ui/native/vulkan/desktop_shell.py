"""Build the pinned desktop shell and check the native viewer ABI before packaging."""
import argparse
import hashlib
import json
import mmap
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from prepare_engine import PINS, REVISION, prepare

WINDOWS = sys.platform == "win32"
LIBRARIES = ("flutter_windows.dll", "libflutter_linux_gtk.so")
LIBRARY = LIBRARIES[0 if WINDOWS else 1]
TARGET = "flutter_windows" if WINDOWS else "flutter_linux_gtk"
EXPORT = b"FlutterDesktopVulkanViewerRegister" if WINDOWS else b"fl_desktop_vulkan_viewer"
ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts"))
import prebuilt  # noqa: E402

DEPOT_REVISION = PINS["depot"]


def key(library):
    """What the shell is built from, so a cached or downloaded one is known to match.
    What only the other system's shell is built from is left out."""
    here = Path(__file__).parent
    other, prefix = ("linux", "gtk_") if library == LIBRARIES[0] else ("windows", "windows_")
    parts = hashlib.sha256(json.dumps(PINS, sort_keys=True).encode())
    for path in sorted(p for p in here.iterdir() if p.suffix in (".cc", ".h", ".patch") or p.name == "prepare_engine.py"):
        if path.name.startswith(prefix):
            continue
        files = re.split(rb"(?m)^(?=diff --git )", path.read_bytes().replace(b"\r\n", b"\n"))
        ours = [file for file in files if not file.startswith(f"diff --git a/engine/src/flutter/shell/platform/{other}/".encode())]
        parts.update(path.name.encode() + b"\0" + b"".join(ours))
    return parts.hexdigest()[:16]


def asset(mode, library=LIBRARY):
    return f"shell-{key(library)}-{mode}-{library}"


def checked(path):
    if not path.is_file():
        raise SystemExit(f"Missing Vulkan Flutter shell at {path}. Run desktop_shell.py build for this configuration.")
    with path.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as image:
        required = (EXPORT, b"lumit_vulkan_frame_event_v1", b"lumit_vulkan_acquire_after_v1")
        if any(image.find(symbol + b"\0") == -1 for symbol in required):
            raise SystemExit(f"{path} lacks the native Vulkan viewer API")
    return path


def checkout_at(url, revision, dest):
    if not (dest / ".git").exists():
        dest.mkdir(parents=True, exist_ok=True)
        subprocess.run(["git", "init", "-q", str(dest)], check=True)
        subprocess.run(["git", "-C", str(dest), "config", "core.longpaths", "true"], check=True)
        subprocess.run(["git", "-C", str(dest), "fetch", "--depth=1", url, revision], check=True)
        subprocess.run(["git", "-C", str(dest), "checkout", "--detach", revision], check=True)
    actual = subprocess.check_output(["git", "-C", str(dest), "rev-parse", "HEAD"], text=True).strip()
    if revision != actual:
        raise SystemExit(f"Expected {revision} in {dest}, found {actual}")
    return dest


def build(args, cache):
    env = os.environ.copy()
    if args.checkout:
        checkout = args.checkout.resolve()
    else:
        workspace = args.work.resolve()
        depot = checkout_at("https://chromium.googlesource.com/chromium/tools/depot_tools.git", DEPOT_REVISION, workspace / "depot_tools")
        checkout = checkout_at("https://github.com/flutter/flutter.git", REVISION, workspace / "flutter")
        env.update(PATH=str(depot) + os.pathsep + env["PATH"], DEPOT_TOOLS_UPDATE="0", DEPOT_TOOLS_WIN_TOOLCHAIN="0")
        subprocess.run([str(depot / ("bootstrap/win_tools.bat" if WINDOWS else "ensure_bootstrap"))], env=env, check=True)
        shutil.copyfile(checkout / "engine/scripts/standard.gclient", checkout / ".gclient")
        subprocess.run([str(depot / ("gclient.bat" if WINDOWS else "gclient")), "sync", "--no-history"], cwd=checkout, env=env, check=True)
    prepare(checkout)
    src = checkout / "engine/src"
    subprocess.run([sys.executable, "flutter/tools/gn", "--runtime-mode", args.mode, "--no-lto", "--enable-vulkan", "--embedder-for-target"], cwd=src, env=env, check=True)
    out = src / "out" / ("host_" + args.mode)
    subprocess.run(["ninja", "-C", str(out), TARGET], env=env, check=True)
    cache.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(checked(out / LIBRARY), cache.with_suffix(".tmp"))
    cache.with_suffix(".tmp").replace(cache)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["build", "locate", "name"])
    parser.add_argument("--mode", type=str.lower, choices=["release", "profile", "debug"], default="release")
    parser.add_argument("--checkout", type=Path, help="existing synced Flutter engine checkout")
    parser.add_argument("--work", type=Path, default=ROOT / ".lumit-deps" / "engine-src")
    parser.add_argument("--engine", type=Path, help="explicit prebuilt Vulkan engine")
    args = parser.parse_args()
    cache = ROOT / ".lumit-deps" / "flutter-shell" / sys.platform / args.mode / LIBRARY
    if args.command == "name":
        print(asset(args.mode))
        raise SystemExit
    ready = not args.engine and prebuilt.fetch(cache, asset(args.mode))
    if args.command == "build" and not ready:
        build(args, cache)
    print(checked(args.engine or cache))
