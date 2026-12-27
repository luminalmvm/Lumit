#!/usr/bin/env python3
"""Decide which CI jobs a run needs.

Each job lists the paths it reads. The git hashes of those paths make its key,
so two commits with the same key would give that job the same answer. A job is
left out when:

  - a pull request changes nothing the job reads, or
  - the same key has already passed in this repository. A job that passes
    uploads an empty artifact named `proven-<job>-<key>`, and this looks for it.

Tiers: `pr` runs on every pull request, `merge` adds the slower platform jobs
on a push to main or nightly, `full` adds the measurements once a day, on
release pull requests and by hand, and repeats the `pr` jobs even if they have
passed. `early` brings a later job into a pull request that touches the paths it
names, and `code` into one that touches a file there with that kind of code in
CODE. A test job is slow, so only a change to the Windows code itself brings it.

    plan.py                 write the plan for this run to GITHUB_OUTPUT
    plan.py --explain REF   print what a pull request from REF's parent would run
"""
import hashlib
import json
import os
import re
import subprocess
import sys
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor


class Area:
    """Every file under `within` that isn't under `without`, plus `extra`."""

    def __init__(self, within=(), without=(), extra=()):
        self.within, self.without, self.extra = within, without, extra

    def __contains__(self, path):
        def under(roots):
            return any(path == r or path.startswith(r + "/") or r == "" for r in roots)

        return under(self.extra) or (under(self.within) and not under(self.without))

    def __add__(self, other):
        return Either(self, other)


class Either(Area):
    def __init__(self, *areas):
        self.areas = areas

    def __contains__(self, path):
        return any(path in area for area in self.areas)


def only(*paths):
    return Area(within=paths)


CI = Area([".github/workflows/ci.yml", ".github/actions", "scripts/ci"], ["scripts/ci/report.sh"])
# The whole repository but for what the engine never reads, so a new folder
# counts until someone says otherwise. `check_reads` holds this to the code.
ENGINE = Area(
    within=[""],
    without=[
        ".gitattributes", ".github", ".gitignore", ".vscode", "AGENTS.md", "DESIGN.md",
        "LICENSE", "README.md", "README.zh-CN.md", "assets/audio", "assets/brand",
        "assets/readme", "deny.toml", "docs", "flutter_ui", "mise.toml", "ofx",
        "packaging", "scripts", "web", "web-docs",
    ],
    extra=[
        "flutter_ui/assets/fonts",
        "web-docs/src/content/docs/reference/scripting.md",
        "web/public/projects",
        "web/src/assets/projects",
        "web-docs/src/assets/effect-plate.jpg",
        ".github/workflows/desktop-media.yml",
        "scripts/crate-patches",
        "scripts/desktop-media.py",
        "scripts/desktop-prebuilt.json",
        "scripts/desktop-runtime.json",
        "scripts/prebuilt.py",
        "scripts/prepare-crates.py",
    ],
)
LINUX_BUILD = only(
    ".github/actions/bridge-linux", ".github/actions/linux", "scripts/ci/cargo-profile.sh"
)
APP = only("flutter_ui")
# The Dart tests that hold the interface to the engine's own strings.
LABELS = only(
    "crates/lumit-bridge/src/api/effect.rs",
    "crates/lumit-colour/src/error.rs",
    "crates/lumit-core/fx-labels.txt",
    "crates/lumit-core/src/ops.rs",
    "crates/lumit-core/src/solid_name.rs",
    "crates/lumit-import/src/report.rs",
    "crates/lumit-keymap/src/lib.rs",
    "crates/lumit-ml/src/manifest.rs",
    "crates/lumit-render/src/colour.rs",
)
MAC_NATIVE = only(
    ".github/actions/ffmpeg8-macos",
    "assets/brand",
    "flutter_ui/macos",
    "flutter_ui/rust_builder",
)
OFX = only(
    "crates/lumit-bench/src/ofx.rs",
    "crates/lumit-ofx",
    "crates/lumit-ofx-broker",
    "crates/lumit-ofx-testplug",
)
NOTHING = only()
# `cfg(windows)` is as false on a Mac as on Linux, so only Windows needs a look.
CODE = {
    "windows": r"cfg[!(].*windows",
    "differs on windows": r"cfg[!(].*(windows|unix|linux|msvc)",
    "differs on macos": r"cfg[!(].*(macos|apple|linux|aarch64|x86)",
}

JOBS = {
    "linux": {"tier": "pr", "reads": ENGINE},
    "linux-render": {"tier": "pr", "reads": ENGINE},
    "windows-lint": {
        "tier": "merge",
        "reads": ENGINE,
        "early": only("Cargo.lock", "scripts/crate-patches", "vendor"),
        "code": ("differs on windows", ENGINE),
    },
    "windows": {
        "tier": "merge",
        "reads": ENGINE,
        "early": only("scripts/crate-patches", "vendor"),
        "code": ("changed on windows", only("crates")),
    },
    "windows-render": {
        "tier": "merge",
        "reads": ENGINE,
        "early": only("scripts/crate-patches", "vendor"),
        "code": ("changed on windows", only("crates/lumit-gpu", "crates/lumit-render")),
    },
    "macos-lint": {
        "tier": "merge",
        "reads": ENGINE,
        "early": only("Cargo.lock", "scripts/crate-patches", "vendor"),
        "code": ("differs on macos", ENGINE),
    },
    "checks": {"tier": "pr", "reads": ENGINE + only("scripts/shared-features.py")},
    "codegen": {
        "tier": "pr",
        "reads": only(
            "Cargo.lock",
            "crates/lumit-bridge",
            "flutter_ui/flutter_rust_bridge.yaml",
            "flutter_ui/lib/src/rust",
            "flutter_ui/pubspec.lock",
            "flutter_ui/pubspec.yaml",
            "rust-toolchain.toml",
        ),
    },
    "dart": {"tier": "pr", "reads": APP + LABELS},
    "frb": {"tier": "pr", "reads": ENGINE + APP},
    "app-linux": {"tier": "pr", "reads": ENGINE + APP},
    "deps": {
        "tier": "full",
        "reads": only("Cargo.lock", "deny.toml"),
        "early": only("Cargo.lock", "deny.toml"),
    },
    "macos": {"tier": "merge", "reads": ENGINE + APP + MAC_NATIVE, "early": MAC_NATIVE},
    "web": {
        "tier": "merge",
        "reads": ENGINE + APP + only("scripts/build-web.ps1"),
        "early": only("flutter_ui/web", "flutter_ui/worker", "scripts/build-web.ps1"),
    },
    "coverage": {"tier": "full", "reads": ENGINE},
    "performance": {"tier": "full", "reads": ENGINE, "early": only("crates/lumit-bench")},
    "ui-budget": {"tier": "full", "reads": ENGINE + APP},
    "no-media": {"tier": "full", "reads": ENGINE},
    "ofx": {"tier": "full", "reads": ENGINE, "early": OFX},
    "ofx-fuzz": {"tier": "full", "reads": ENGINE, "early": OFX},
}
# The jobs that build the engine for Windows or Linux, and so need Lumit's FFmpeg.
DESKTOP = set(JOBS) - {"macos", "macos-lint", "dart", "deps", "web", "coverage", "ofx-fuzz"}
TIERS = ["pr", "merge", "full"]
# A platform's own job runs the same clippy, so its lint job stands aside.
COVERED = {"windows-lint": "windows", "macos-lint": "macos"}
# A quoted path that climbs out of its own folder, from the folder it lands in.
ESCAPES = re.compile(r"""["'](?:\.{0,2}/)*\.\./((?:[A-Za-z_][\w.-]*/)[^"'$]*)["']""")


def tree(ref):
    out = subprocess.run(
        ["git", "ls-tree", "-r", "-z", "--full-tree", ref],
        check=True, capture_output=True,
    ).stdout.decode("utf-8", "surrogateescape")
    return sorted(
        (path, meta)
        for meta, path in (line.split("\t", 1) for line in out.split("\0") if line)
    )


def platform_code(base, ref):
    """The files that hold each kind of code in CODE. For `changed on windows` they
    are the files whose change from `base` to `ref` is in or beside it."""
    def git(*args):
        done = subprocess.run(["git", *args, "--", "crates"], stdout=subprocess.PIPE)
        if done.returncode > 1:  # grep's 1 is only "nothing found"
            raise SystemExit(f"git {args[0]} failed")
        return done.stdout.decode("utf-8", "surrogateescape")

    found = {}
    for kind, pattern in CODE.items():
        out = git("grep", "-lzE", pattern, ref)
        found[kind] = {line.split(":", 1)[1] for line in out.split("\0") if line}
    # `--function-context` widens a change to the whole item around it. A module
    # or file that is only there on Windows says so elsewhere.
    pattern = CODE["windows"]
    diff = git("diff", "--no-ext-diff", "--no-renames", "--function-context", "--no-prefix", base, ref)
    changes = {
        change.split("\n", 1)[0].rsplit(" ", 1)[-1]: change
        for change in re.split(r"^diff --git ", diff, flags=re.M)[1:]
    }
    whole = []
    for near in git("grep", "-A3", "-E", r"^\s*#!?\[cfg", ref).split("\n--\n"):
        lines = [re.split(r"(?<=\.rs)[:-]", line, maxsplit=1) for line in near.splitlines()]
        for i, (name, text) in enumerate(line for line in lines if len(line) == 2):
            path = name.split(":", 1)[1]
            if not re.search(pattern, text):
                continue
            if "#![cfg(" in text:
                whole.append(path)
            below = [t for _, t in lines[i + 1:] if not t.lstrip().startswith("#")][:1]
            if module := re.match(r"\s*(?:pub(?:\([^)]*\))? )?mod (\w+);", "".join(below)):
                folder, file = os.path.split(path)
                if file not in ("lib.rs", "main.rs", "mod.rs"):
                    folder = path.removesuffix(".rs")
                whole.append(f"{folder}/{module[1]}")
    found["changed on windows"] = {
        path for path, change in changes.items()
        if re.search(pattern, change)
        or any(path in (at, at + ".rs") or path.startswith(at + "/") for at in whole)
    }
    return found


def digest(files, area, salt=""):
    h = hashlib.sha256(salt.encode())
    for path, meta in files:
        if path in area:
            h.update(f"{path}\0{meta}\n".encode("utf-8", "surrogateescape"))
    return h.hexdigest()[:20]


def proven(job, key):
    """Whether this repository, never a fork of it, has already passed `key`."""
    name = urllib.parse.quote(f"proven-{job}-{key}")
    url = (
        f"{os.environ['GITHUB_API_URL']}/repos/{os.environ['GITHUB_REPOSITORY']}"
        f"/actions/artifacts?per_page=20&name={name}"
    )
    request = urllib.request.Request(url, headers={
        "Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}",
        "Accept": "application/vnd.github+json",
    })
    try:
        with urllib.request.urlopen(request, timeout=20) as reply:
            found = json.load(reply)["artifacts"]
    except (OSError, ValueError, KeyError) as why:
        print(f"::notice::Could not look up {job}, so it runs: {why}")
        return False
    return any(
        not a["expired"]
        and a["workflow_run"]["head_repository_id"] == a["workflow_run"]["repository_id"]
        for a in found
        if a["workflow_run"]
    )


def plan(tier, files, base, always=(), seen=proven, code=None):
    """Every job's (key or None, reason)."""
    rank = TIERS.index(tier)
    ci_changed = base is not None and digest(files, CI) != digest(base, CI)

    def changed(area):
        return base is None or ci_changed or digest(files, area) != digest(base, area)

    touched = {path for path, _ in set(files) - set(base or files)}

    def comes_early(spec):
        kind, area = spec.get("code", ("windows", NOTHING))
        return changed(spec.get("early", NOTHING)) or any(
            path in area for path in touched & (code or {}).get(kind, set())
        )

    wanted, verdict = {}, {}
    for job, spec in JOBS.items():
        key = digest(files, spec["reads"] + CI, job)
        due = TIERS.index(spec["tier"]) <= rank
        early = base is not None and not due and not ci_changed and comes_early(spec)
        if job in always:
            verdict[job] = (key, "always runs here")
        elif job in COVERED and rank >= TIERS.index("merge"):
            verdict[job] = (None, f"the {COVERED[job]} job covers it")
        elif not due and not early:
            verdict[job] = (None, f"runs at the {spec['tier']} tier")
        elif not changed(spec["reads"]):
            verdict[job] = (None, "nothing it reads has changed")
        else:
            wanted[job] = key
    for lint, whole in COVERED.items():
        if whole in wanted and wanted.pop(lint, None):
            verdict[lint] = (None, f"the {whole} job covers it")
    with ThreadPoolExecutor(8) as pool:
        done = dict(zip(wanted, pool.map(lambda j: seen(j, wanted[j]), wanted)))
    for job, key in wanted.items():
        verdict[job] = (None, "already passed on these files") if done[job] else (key, "to run")
    return {job: verdict[job] for job in JOBS}


def check_reads():
    """Fail on code that reads a file its job's area leaves out."""
    missed = []
    for root, suffix in (("crates", ".rs"), ("flutter_ui/test", ".dart")):
        for folder, _, names in os.walk(root):
            area = ENGINE if root == "crates" else APP + (ENGINE if "frb" in folder else LABELS)
            for name in names:
                if not name.endswith(suffix):
                    continue
                source = os.path.join(folder, name).replace(os.sep, "/")
                with open(source, encoding="utf-8") as f:
                    for line in f:
                        if line.lstrip().startswith("//"):
                            continue
                        for quoted in ESCAPES.findall(line):
                            target = quoted.rstrip("/")
                            if os.path.exists(target) and not covers(area, target):
                                missed.append(f"{source} reads {target}")
    return missed


def check_test_programs(files):
    """Fail on a GPU or render test outside the one program each crate builds, and on
    a program whose name CI's two patterns for the rest would miss."""
    missed = []
    for path, _ in files:
        program = re.match(r"crates/[^/]+/tests/(\w+)", path)
        if program and re.fullmatch("al?|al(?!l$).+", program[1]):
            missed.append(f"{path} needs a name that ci.yml's --test patterns match")
    for tests in ("crates/lumit-gpu/tests/", "crates/lumit-render/tests/"):
        with open(f"{tests}all/main.rs", encoding="utf-8") as f:
            listed = set(re.findall(r"^mod (\w+);", f.read(), re.M))
        for path, _ in files:
            if not path.startswith(tests):
                continue
            folder, _, name = path[len(tests):].partition("/")
            if folder != "all":
                missed.append(f"{path} goes in {tests}all/")
            elif "/" not in name and name.removesuffix(".rs") not in listed | {"main"}:
                missed.append(f"{tests}all/main.rs needs `mod {name.removesuffix('.rs')};`")
    return missed


def covers(area, target):
    if os.path.isfile(target):
        return target in area
    return target + "/_" in area


def report(verdict):
    lines = ["| Job | |", "|---|---|"]
    for job, (key, why) in verdict.items():
        lines.append(f"| {'**' + job + '**' if key else job} | {why} |")
    return "\n".join(lines) + "\n"


def main():
    if sys.argv[1:2] == ["--explain"]:
        ref = sys.argv[2]
        print(report(plan(
            "pr", tree(ref), tree(ref + "^1"), seen=lambda *_: False,
            code=platform_code(ref + "^1", ref),
        )))
        return
    missed = check_reads()
    if missed:
        sys.exit("Add these to the job's area in scripts/ci/plan.py:\n" + "\n".join(missed))
    event = os.environ["GITHUB_EVENT_NAME"]
    tier = os.environ.get("TIER") or {"push": "merge"}.get(event, "pr")
    files = tree("HEAD")
    missed = check_test_programs(files)
    if missed:
        sys.exit("\n".join(missed))
    base = tree("HEAD^1") if event == "pull_request" and tier == "pr" else None
    always = []
    if event == "push" and os.environ["GITHUB_REF"] == "refs/heads/main":
        always.append("web")
    if tier == "full":
        always += ["deps", *(job for job, spec in JOBS.items() if spec["tier"] == "pr")]
    verdict = plan(tier, files, base, always, code=platform_code("HEAD^1", "HEAD") if base else None)
    text = f"### What this run needs ({tier})\n\n{report(verdict)}"
    print(text)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
        out.write(text)
    jobs = {job: key for job, (key, _) in verdict.items() if key}
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        out.write(f"jobs={json.dumps(jobs)}\n")
        out.write(f"engine={digest(files, ENGINE + LINUX_BUILD)}\n")
        out.write(f"desktop={str(bool(DESKTOP & jobs.keys())).lower()}\n")


if __name__ == "__main__":
    main()
