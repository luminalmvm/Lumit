"""Prepare a separate, pinned Flutter source checkout for the desktop Vulkan shells."""

import argparse
from pathlib import Path
import shutil
import subprocess


REVISION = "6655482ec06e547f90abf8ae7590466f4415978d"
HERE = Path(__file__).resolve().parent


def prepare(checkout):
    git = ["git", "-C", str(checkout)]
    revision = subprocess.check_output([*git, "rev-parse", "HEAD"], text=True).strip()
    if revision != REVISION:
        raise SystemExit(f"Expected Flutter {REVISION}, found {revision}")

    patch = str(HERE / "flutter-desktop.patch")
    applied = subprocess.run(
        [*git, "apply", "--reverse", "--check", patch], capture_output=True
    )
    if applied.returncode:
        subprocess.run([*git, "apply", "--check", patch], check=True)
        subprocess.run([*git, "apply", patch], check=True)

    platform = checkout / "engine/src/flutter/shell/platform"
    for folder, sources in {
        "embedder": ("embedder_external_texture_vk.h", "embedder_external_texture_vk.cc", "ui_queue.h"),
        "linux": ("desktop_device.h", "dispatch.h", "swapchain.h", "swapchain.cc",
                  "viewer_image.h", "gtk_surface.cc", "gtk_surface.h",
                  "gtk_compositor.cc", "gtk_compositor.h"),
        "windows": ("desktop_device.h", "dispatch.h", "swapchain.h", "swapchain.cc",
                    "windows_compositor.h", "windows_compositor.cc", "viewer_image.h"),
    }.items():
        for source in sources:
            target = platform / folder / source
            if not target.is_file() or target.read_bytes() != (HERE / source).read_bytes():
                shutil.copyfile(HERE / source, target)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    prepare(parser.parse_args().checkout.resolve())
