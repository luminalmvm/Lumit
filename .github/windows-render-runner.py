import os
from pathlib import Path
import subprocess
import sys


binary = Path(sys.argv[1])
suite = binary.stem.rsplit("-", 1)[0]
if suite in {"sim_end_to_end", "sim_reference", "smoke_end_to_end"}:
    if not (binary.parent / "WARP" / "d3d10warp.dll").is_file():
        sys.exit(f"Missing standalone WARP for {suite}")
    os.environ["LUMIT_USE_LOCAL_WARP"] = "1"
    os.environ["LUMIT_REQUIRE_GPU"] = "1"
    print(f"Running {suite} with standalone WARP", flush=True)

subprocess.run(sys.argv[1:], check=True)
