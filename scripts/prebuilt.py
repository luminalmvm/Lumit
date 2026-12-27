"""Download the ready-made FFmpeg and Flutter shell libraries, so a build needs neither
Docker nor a Flutter engine checkout.

Each file is named for a hash of everything it is built from, and desktop-prebuilt.json
holds its checksum. A change to those sources gives a new name, which isn't listed until
the desktop-libraries workflow has built it and its files are uploaded."""

import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import sys

LIST = Path(__file__).with_name("desktop-prebuilt.json")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def fetch(dest, name):
    """Put the library called `name` at `dest`. False when there is none to download."""
    listed = json.loads(LIST.read_text())
    wanted = listed["files"].get(name)
    if not wanted:
        return False
    if dest.is_file() and digest(dest) == wanted:
        return True
    dest.parent.mkdir(parents=True, exist_ok=True)
    part = dest.with_suffix(".part")
    subprocess.run(["curl", "-fsSL", "--retry", "4", f"{listed['url']}/{name}", "-o", str(part)], check=True)
    if digest(part) != wanted:
        part.unlink()
        raise SystemExit(f"Checksum mismatch for {name}")
    part.replace(dest)
    return True


def module(path):
    spec = importlib.util.spec_from_file_location(path.stem.replace("-", "_"), path)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


def gather(built, out):
    """Copy a workflow run's artifacts into `out` under the names a build asks for, and list them."""
    root = LIST.parents[1]
    sys.path.insert(0, str(root / "flutter_ui/native/vulkan"))
    media, shell = module(root / "scripts/desktop-media.py"), module(root / "flutter_ui/native/vulkan/desktop_shell.py")
    listed = {"url": json.loads(LIST.read_text())["url"], "files": {}}
    out.mkdir(parents=True, exist_ok=True)
    for file in sorted(path for path in built.rglob("*") if path.is_file()):
        if file.name in shell.LIBRARIES:
            name = shell.asset(file.parent.name.rpartition("-")[2], file.name)
        else:
            name = f"{media.VERSION}-{file.name}"
        shutil.copyfile(file, out / name)
        listed["files"][name] = digest(file)
    (out / LIST.name).write_text(json.dumps(listed, indent=2) + "\n")


if __name__ == "__main__":
    gather(Path(sys.argv[1]), Path(sys.argv[2]))
