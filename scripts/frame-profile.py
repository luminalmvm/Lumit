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
    runs, started, published, edits = {}, {}, {}, {}
    shown_plays = 0
    latest, replaced = {}, {}
    cadence, skipped, intervals = Counter(), Counter(), Counter()
    counts, moved, reasons = Counter(), Counter(), Counter()
    headroom, limits = [], []
    measures = defaultdict(list)
    lost, previous_time = 0, 0
    transfers = {"flow_read", "flow_upload", "model_read", "model_upload",
                 "export_gpu", "export_recovery", "export_u8", "export_u16",
                 "export_float", "resolve_shared_buffer", "upload_ram",
                 "cache_backup", "cache_evict", "disk_read", "disk_store"}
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
            elif name == "play_start":
                runs[request] = at, c
            elif name == "play_edit":
                edits[a] = at
            elif name == "request":
                if request in requests and at < previous_time:
                    raise ValueError("This file contains multiple runs. Use a fresh trace path.")
                requests[request] = at
            elif name in ("play", "scrub"):
                kind[request] = name
                slot[request] = a, b, c
                if name == "scrub" and request in requests:
                    measures["scrub queue"].append(at - requests[request])
                requests.setdefault(request, at)
            elif name in ("stand_in", "blank", "requested_picture"):
                kind[request] = name
            elif name == "submit":
                submitted[key] = request, kind.get(request), at
            elif name == "publish":
                published[key] = at
                old = latest.get(a)
                latest[a] = key
                if old in submitted and old not in shown and key in submitted:
                    earlier, before, _ = submitted[old]
                    later, after, _ = submitted[key]
                    if (before == "play" and after == "requested_picture"
                            and slot.get(earlier, ())[:2] == slot.get(later, ())[:2]):
                        replaced[old] = key
            elif name == "acquire":
                acquired.setdefault(key, at)
            elif name == "present" and key not in shown:
                shown.add(key)
                measures["present call"].append(c)
                if key in acquired:
                    measures["acquire to present"].append(at - acquired[key])
                owner, image, staged = submitted.get(key, (0, None, 0))
                if key in published and staged:
                    measures["submit to publish"].append(published[key] - staged)
                    if key in acquired:
                        measures["publish to first acquire"].append(acquired[key] - published[key])
                if not owner or owner not in requests:
                    counts["unmatched"] += 1
                    continue
                elapsed = at - requests[owner]
                if image == "play":
                    measures["playback preparation to present"].append(elapsed)
                    shown_plays += 1
                    frame, view, run = slot[owner]
                    if run in edits and requests[owner] >= edits[run]:
                        measures["observed edit to present"].append(at - edits.pop(run))
                    previous_key = run, view
                    if run and run in runs and run not in started:
                        measures["play command to first present"].append(at - runs[run][0])
                        started[run] = frame
                    last = previous.get(previous_key)
                    previous[previous_key] = at, frame
                    if last and frame != last[1] and runs.get(run, (0, 1))[1] == 1:
                        step = frame - last[1]
                        if abs(step) > 1 and frame == started.get(run):
                            continue
                        gap = at - last[0]
                        direction = "forward" if step > 0 else "reverse"
                        cadence[direction] += gap
                        measures[f"{direction} playback interval"].append(gap)
                        skipped[direction] += abs(step) - 1
                        if fps and gap > 1_500_000 / fps:
                            intervals[direction] += 1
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
            elif name in ("image_wait_submit", "release_wait", "viewer_wait"):
                measures[name].append(c)
            elif name == "card_memory":
                headroom.append(b)
            elif name == "cache_limit" and a:
                limits.append(b)
            elif name == "journal_write":
                measures["journal lock"].append(b)
                measures["journal append"].append(c - b)
                if a:
                    counts["failed journal writes"] += 1
            elif name == "reader_warm" and b:
                counts["reader_reused"] += 1
            elif name == "reader_ready":
                if c:
                    counts["reader_cancelled"] += 1
                elif not b:
                    counts["reader_failed"] += 1
            elif name.startswith("host_"):
                reasons[name] += 1
            elif name == "cache_name":
                measures["cache key computation"].append(b)
            elif name in transfers:
                moved[name] += a
                measures[name].append(b)
            elif name == "disk_arrival":
                measures["disk request to collection"].append(b)
            elif name == "cache_copy":
                measures["cache copy to RAM"].append(b)
            previous_time = at
    print(f"{counts['request']} scrub requests, {counts['scrub']} started, {len(exact)} requested pictures presented")
    print(f"{len(started)} of {len(runs)} playback starts reached presentation")
    print(f"{counts['play']} playback frames begun, {shown_plays} shown, {len(shown)} distinct images shown in all modes")
    if counts["play"]:
        unseen = {key for key in published if key not in shown and key in submitted
                  and submitted[key][1] == "play"}
        missed = sum(key not in acquired for key in unseen)
        still = sum(replaced.get(key) in shown for key in unseen)
        print(f"{len(unseen)} published playback images never shown, {missed} never acquired, "
              f"{still} replaced by a still at the same frame")
    for direction, elapsed in cadence.items():
        if elapsed > 0:
            n = len(measures[f"{direction} playback interval"])
            print(f"{n * 1_000_000 / elapsed:.2f} presentations per second within {direction} playback runs")
    print(f"{counts['discard']} discarded, {counts['unmatched']} unmatched presentations, {lost} lost events")
    if counts["reader_open"] or counts["reader_warm"] or counts["reader_used"]:
        print(f"Vulkan readers opened on demand {counts['reader_open']}, prepared readers used {counts['reader_used']}")
        print(f"Preparation started {counts['reader_warm']}, reused {counts['reader_reused']}, " +
              f"cancelled {counts['reader_cancelled']}, failed {counts['reader_failed']}")
    if headroom and limits:
        print(f"Least graphics memory free {min(headroom) >> 20} MiB, " +
              f"cache allowance {min(limits) >> 20} to {max(limits) >> 20} MiB")
    for label, series in measures.items():
        series.sort()
        stats = (percentile(series, q) for q in (0.50, 0.95, 0.99, 1.0))
        print(f"{label:34} n={len(series):5d}   p50 / p95 / p99 / max in ms   " +
              " / ".join(f"{n:.3f}" for n in stats))
    if fps:
        for direction in cadence:
            print(f"{intervals[direction]} intervals over 1.5 frames at {fps:g} fps, "
                  f"{skipped[direction]} {direction} frame numbers skipped")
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
