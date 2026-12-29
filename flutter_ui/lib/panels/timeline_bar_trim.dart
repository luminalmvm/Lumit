import 'dart:math';

import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart' show BridgeRational;
import '../src/rust/api/layer.dart';
import '../state/group_clock.dart';
import 'timeline_bar_frb.dart';

typedef HeldEnd = ({BarGrab grab, ShownSpan held});

typedef TrimMate = ({BridgeLayerEntry entry, HeldEnd end, BarBounds bounds});

double edgeOf(HeldEnd end) => (end.grab == BarGrab.trimIn) != end.held.backwards
    ? end.held.from
    : end.held.to;

HeldEnd? endOn(BridgeLayerEntry entry, double fps, {required bool left}) {
  final all = shownSpans(entry, fps);
  final held = left ? all.first : all.last;
  final atIn = left != held.backwards;
  if (atIn ? !held.atIn : !held.atOut) return null;
  return (grab: atIn ? BarGrab.trimIn : BarGrab.trimOut, held: held);
}

List<TrimMate> trimMates(SelectionMove picked, LayerReference grabbed,
        double fps, HeldEnd end) =>
    [
      for (final (i, entry) in picked.entries.indexed)
        if (entry.layer.internallayerId != grabbed.internallayerId)
          if (endOn(entry, fps, left: edgeOf(end) == end.held.from)
              case final own?)
            (entry: entry, end: own, bounds: picked.bounds[i]),
    ];

(double, double) trimmedEnds(BridgeLayerEntry entry, double fps, HeldEnd end,
    int delta, BarBounds bounds) {
  final atIn = end.grab == BarGrab.trimIn;
  final clock = clockOf(entry.layer);
  if (clock == null) {
    final (inFrame, outFrame) = (entry.info.inFrame, entry.info.outFrame);
    final by = clampBarDelta(
        grab: end.grab,
        delta: delta,
        inFrame: inFrame,
        outFrame: outFrame,
        bounds: bounds);
    return (
      (atIn ? inFrame + by : inFrame).toDouble(),
      (atIn ? outFrame : outFrame + by).toDouble()
    );
  }
  final (from, to) = ownSpan(entry, fps);
  if (delta == 0) return (from, to);
  final want = clock.ownAt(edgeOf(end) + delta);
  if (atIn) {
    final least = bounds.minIn?.toDouble() ?? double.negativeInfinity;
    return (min(max(want, min(least, from)), to - 1), to);
  }
  final most = bounds.maxOut?.toDouble() ?? double.infinity;
  return (from, max(min(want, max(most, to)), from + 1));
}

BridgeSpan? trimmedSpan(CompositionReference comp, BridgeLayerEntry entry,
    double fps, HeldEnd end, int delta, BarBounds bounds) {
  final atIn = end.grab == BarGrab.trimIn;
  final (from, to) = trimmedEnds(entry, fps, end, delta, bounds);
  if (to <= from) return null;
  final now = atIn ? from : to;
  final span = entry.info.span;
  final on = onClock(comp, entry.layer);
  final BridgeRational time;
  if (on is ClockedComp) {
    if (delta == 0) return null;
    final dropped = edgeOf(end) + delta;
    time = (on.clock.ownAt(dropped) - now).abs() < 1e-9
        ? on.timeOfSubframe(dropped)
        : on.timeOfOwn(now);
  } else {
    if (now == (atIn ? entry.info.inFrame : entry.info.outFrame)) return null;
    time = comp.timeOfFrame(frame: now.round());
  }
  return BridgeSpan(
    inPoint: atIn ? time : span.inPoint,
    outPoint: atIn ? span.outPoint : time,
    startOffset: span.startOffset,
  );
}

void trimLayers(CompositionReference comp, double fps, int delta,
    BridgeLayerEntry grabbed, BridgeSpan? span, List<TrimMate> mates) {
  final all = [
    (grabbed, span),
    for (final m in mates)
      (m.entry, trimmedSpan(comp, m.entry, fps, m.end, delta, m.bounds)),
  ];
  final changed = [
    for (final (entry, span) in all)
      if (span != null) (entry.layer.internallayerId, span),
  ];
  comp.setLayerSpans(
      layerIds: [for (final (id, _) in changed) id],
      spans: [for (final (_, span) in changed) span]);
}
