"""Report request, image and presentation timing from a Lumit desktop trace."""

import argparse
from collections import Counter, defaultdict
from math import ceil
from pathlib import Path


def percentile(values, fraction):
    return values[max(0, ceil(len(values) * fraction) - 1)] / 1000


def report(path, fps):
    requests, kind, slot, submitted = {}, {}, {}, {}
    shown, useful, exact = set(), set(), set()
    acquired, previous, swap = {}, {}, set()
    counts, moved, reasons = Counter(), Counter(), Counter()
    measures = defaultdict(list)
    lost, skipped, intervals, previous_time = 0, 0, 0, 0
    transfers = {"flow_read", "flow_upload", "model_read", "model_upload",
                 "export_gpu", "export_recovery", "export_u8", "export_u16",
                 "export_float", "resolve_shared_buffer"}
    with path.open(encoding="utf-8") as source:
        for index, row in enumerate(source, 1):
            values = row.split()
            if len(values) != 6:
                raise ValueError(f"Incomplete event at line {index}")
            name = values[2]
            at, request, a, b, c = map(int, values[:2] + values[3:])
            key = a, b
            counts[name] += 1
            if name == "lost":
                lost += a
            elif name == "request":
                if request in requests and at < previous_time:
                    raise ValueError("This file contains multiple runs. Use a fresh trace path.")
                requests[request] = at
            elif name in ("play", "scrub"):
                kind[request] = name
                slot[request] = a, b
                if name == "scrub" and request in requests:
                    measures["scrub queue"].append(at - requests[request])
                requests.setdefault(request, at)
            elif name in ("stand_in", "blank", "requested_picture"):
                kind[request] = name
            elif name == "submit":
                submitted[key] = request, kind.get(request)
            elif name == "acquire":
                acquired.setdefault(key, at)
            elif name == "present" and key not in shown:
                shown.add(key)
                measures["present call"].append(c)
                if key in acquired:
                    measures["acquire to present"].append(at - acquired[key])
                owner, image = submitted.get(key, (0, None))
                if not owner or owner not in requests:
                    counts["unmatched"] += 1
                    continue
                elapsed = at - requests[owner]
                if image == "play":
                    measures["playback preparation to present"].append(elapsed)
                    frame, view = slot[owner]
                    last = previous.get((a, view))
                    previous[a, view] = at, frame
                    if last and frame > last[1]:
                        gap = at - last[0]
                        measures["forward playback interval"].append(gap)
                        skipped += frame - last[1] - 1
                        if fps and gap > 1_500_000 / fps:
                            intervals += 1
                elif image in ("stand_in", "requested_picture"):
                    if owner not in useful:
                        measures["first picture after scrub"].append(elapsed)
                        useful.add(owner)
                    if image == "requested_picture" and owner not in exact:
                        measures["requested picture after scrub"].append(elapsed)
                        exact.add(owner)
                else:
                    counts["other presentations"] += 1
            elif name == "swap_acquire" and key not in swap:
                measures[name].append(c)
                swap.add(key)
            elif name in ("image_wait_submit", "release_wait"):
                measures[name].append(c)
            elif name.startswith("host_"):
                reasons[name] += 1
            elif name in transfers:
                moved[name] += a
                measures[name].append(b)
            elif name == "upload_ram":
                moved[name] += a
            previous_time = at
    print(f"{counts['request']} scrub requests, {counts['scrub']} started, {len(exact)} requested pictures presented")
    print(f"{counts['play']} playback frames prepared, {len(shown)} distinct images presented in all modes")
    print(f"{counts['discard']} discarded, {counts['unmatched']} unmatched presentations, {lost} lost events")
    for label, series in measures.items():
        series.sort()
        stats = (percentile(series, q) for q in (0.50, 0.95, 0.99, 1.0))
        print(f"{label:34} n={len(series):5d}   p50 / p95 / p99 / max in ms   " +
              " / ".join(f"{n:.3f}" for n in stats))
    if fps:
        print(f"{intervals} intervals over 1.5 frames at {fps:g} fps, {skipped} forward frame numbers skipped")
    for label, amount in moved.items():
        print(f"{label:34} {amount:,} bytes")
    for label, n in reasons.items():
        print(f"{label:34} {n} source decisions")
    if lost:
        raise SystemExit("Trace incomplete")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("--fps", type=float)
    options = parser.parse_args()
    report(options.trace, options.fps)
