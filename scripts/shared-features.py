#!/usr/bin/env python3
"""Check that cargo builds lumit-core the same way whichever package is asked for.

Cargo turns on only the features the chosen packages need, so without the pins in
lumit-core's Cargo.toml, `cargo test -p lumit-text` and `cargo build -p lumit_bridge`
each compile their own copy. Prints the dependencies whose features differ. Pin those
there, or in lumit-fx-macros if they only run while building.
"""
import collections
import os
import subprocess
import sys

PACKAGES = [
    "lumit_bridge", "lumit-audio", "lumit-eval", "lumit-gpu", "lumit-import", "lumit-lottie",
    "lumit-media", "lumit-ofx", "lumit-project", "lumit-render", "lumit-script", "lumit-share",
    "lumit-text", "lumit-track",
]
WITH_CORE_TESTS = ["lumit-core", "--workspace"]


def under_core(package):
    """Each dependency below lumit-core, with every set of features it is built with."""
    which = [package] if package.startswith("-") else ["-p", package]
    out = subprocess.run(
        ["cargo", "tree", "--locked", *which, "-e", "normal,build,dev", "--no-dedupe",
         "--prefix", "depth", "-f", " {p}|{f}"],
        check=True, stdout=subprocess.PIPE, text=True,
    ).stdout
    found, core = collections.defaultdict(set), None
    for line in out.splitlines():
        depth, _, rest = line.partition(" ")
        if not depth.isdigit():
            continue
        name, features = rest.split("|")
        if core is not None and int(depth) <= core:
            core = None
        if core is None and name.startswith("lumit-core "):
            core = int(depth)
        if core is not None:
            found[name].add(features)
    return found


def main():
    os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
    found = {package: under_core(package) for package in PACKAGES}
    shipped = set().union(*found.values())
    for package in WITH_CORE_TESTS:
        built = under_core(package)
        found[package] = collections.defaultdict(set, {name: built[name] for name in shipped})
    differ = []
    for name in sorted(set().union(*found.values())):
        ways = {frozenset(built[name]) for built in found.values()}
        if len(ways) > 1:
            each = [set(",".join(way).split(",")) for way in ways]
            varies = set().union(*each) - set.intersection(*each)
            differ.append(f"{name.split(' (')[0]}: {', '.join(sorted(varies - {''})) or 'its own copy'}")
    if differ:
        sys.exit("lumit-core is built more than one way:\n" + "\n".join(differ))
    print("lumit-core is built one way")


if __name__ == "__main__":
    main()
