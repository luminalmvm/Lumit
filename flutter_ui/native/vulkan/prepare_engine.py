"""Prepare a separate, pinned Flutter source checkout for the desktop Vulkan shells."""

import argparse
import json
from pathlib import Path
import shutil
import sys
import subprocess


HERE = Path(__file__).resolve().parent
PINS = json.loads((HERE.parents[2] / "scripts/desktop-runtime.json").read_text())["flutter"]
REVISION = PINS["revision"]


def prepare(checkout):
    git = ["git", "-C", str(checkout)]
    revision = subprocess.check_output([*git, "rev-parse", "HEAD"], text=True).strip()
    if (checkout / "bin/internal/engine.version").read_text().strip() != PINS["engine"]:
        raise SystemExit("Flutter SDK and shell engine revisions differ")
    if revision != REVISION:
        raise SystemExit(f"Expected Flutter {REVISION}, found {revision}")

    other = "linux" if sys.platform == "win32" else "windows"
    apply = [*git, "apply", f"--exclude=engine/src/flutter/shell/platform/{other}/*"]
    for name in ("flutter-desktop.patch", "recording.patch"):
        patch = str(HERE / name)
        applied = subprocess.run([*apply, "--reverse", "--check", patch], capture_output=True)
        if applied.returncode:
            subprocess.run([*apply, "--check", patch], check=True)
            subprocess.run([*apply, patch], check=True)

    platform = checkout / "engine/src/flutter/shell/platform"
    for folder, sources in {
        "embedder": ("embedder_external_texture_vk.h", "embedder_external_texture_vk.cc", "ui_queue.h", "viewer_draws.h"),
        "linux": ("desktop_device.h", "dispatch.h", "swapchain.h", "swapchain.cc",
                  "viewer_image.h", "gtk_surface.cc", "gtk_surface.h",
                  "gtk_compositor.cc", "gtk_compositor.h"),
        "windows": ("desktop_device.h", "dispatch.h", "swapchain.h", "swapchain.cc",
                    "windows_compositor.h", "windows_compositor.cc", "viewer_image.h"),
    }.items():
        if folder == other:
            continue
        for source in sources:
            target = platform / folder / source
            if not target.is_file() or target.read_bytes() != (HERE / source).read_bytes():
                shutil.copyfile(HERE / source, target)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    prepare(parser.parse_args().checkout.resolve())
