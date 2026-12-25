import 'dart:math';

import '../src/rust/api/cut/selection.dart';
import 'comp_model.dart';
import 'group_clock.dart';

class TimelineSplice {
  final List<(int, int)> _edges = [];

  TimelineSplice(Iterable<(int, int)> spans) {
    var removed = 0;
    for (final (start, end) in spans) {
      final edge = start - removed;
      removed += end - start;
      _edges.add((edge, removed));
    }
  }

  int original(int frame) {
    var lo = 0, hi = _edges.length;
    while (lo < hi) {
      final mid = (lo + hi) ~/ 2;
      if (_edges[mid].$1 <= frame) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return frame + (lo == 0 ? 0 : _edges[lo - 1].$2);
  }
}

int afterRemovals(int frame, Iterable<(int, int)> intervals) {
  final sorted = intervals.toList()..sort((a, b) => a.$1.compareTo(b.$1));
  var through = 0;
  var removed = 0;
  for (final (start, end) in sorted) {
    if (start >= frame) break;
    removed += max(0, min(frame, end) - max(start, through));
    through = max(through, end);
  }
  return frame - removed;
}

int rippleFrame(int frame, int edge, int delta) =>
    frame >= edge ? frame + delta : min(frame, edge + delta);

int Function()? followRipple(
    BridgeSelectionEdit action, CompModel model, int frame) {
  final lead = switch (action) {
    BridgeSelectionEdit_Delete(:final clips) => clips.firstOrNull,
    BridgeSelectionEdit_Move(:final clips) => clips.firstOrNull,
    BridgeSelectionEdit_Stretch(:final clips) => clips.firstOrNull,
    BridgeSelectionEdit_Trim(:final clip) => clip,
    _ => null,
  };
  final layer =
      lead == null ? null : model.placements[lead.toString()]?.entry.layer;
  final clock = layer == null ? null : clockOf(layer);
  if (clock == null) return _follow(action, model, frame);
  final next =
      _follow(action, model, clock.ownAt(frame.toDouble()).floorNear);
  if (next == null) return null;
  return () => clock
      .compAt(next().toDouble(), near: frame.toDouble())
      .floorNear;
}

int Function()? _follow(
    BridgeSelectionEdit action, CompModel model, int frame) {
  Iterable<String> targets(Iterable<Object> clips, bool linked) {
    final ids = clips.map((id) => id.toString());
    return linked ? model.placements.links.expand(ids) : ids;
  }

  switch (action) {
    case BridgeSelectionEdit_Delete(ripple: true, :final clips, :final linked):
      final next = afterRemovals(frame, [
        for (final id in targets(clips, linked))
          if (model.placements[id]?.clip case final c?)
            (c.startFrame, c.endFrame),
      ]);
      return () => next;
    case BridgeSelectionEdit_Trim(
        ripple: true,
        :final clip,
        :final startFrame,
        :final endFrame
      ):
      final old = model.placements[clip.toString()]?.clip;
      if (old == null || frame < old.startFrame) return null;
      final next = rippleFrame(frame, old.endFrame, endFrame - old.endFrame);
      return () => max(old.startFrame, next + old.startFrame - startFrame);
    case BridgeSelectionEdit_Move(
          copy: false,
          :final clips,
          :final linked,
          :final how,
          :final byFrames
        )
        when how.ripple:
      int? first;
      for (final id in targets(clips, linked)) {
        final start = model.placements[id]?.clip.startFrame;
        if (start != null && (first == null || start < first)) first = start;
      }
      if (first == null) return null;
      final next = rippleFrame(frame, first, byFrames);
      return () => next;
    case BridgeSelectionEdit_Stretch(ripple: true, :final clips):
      final spans = [
        for (final id in clips)
          if (model.placements[id.toString()]?.clip case final c?) c,
      ]..sort((a, b) => b.startFrame.compareTo(a.startFrame));
      for (final old in spans) {
        if (frame < old.startFrame) continue;
        return () {
          final c = model.placements[old.id.toString()]?.clip;
          if (c == null) return frame;
          if (frame >= old.endFrame) return frame + c.endFrame - old.endFrame;
          return c.startFrame +
              (frame - old.startFrame) *
                  (c.endFrame - c.startFrame) ~/
                  (old.endFrame - old.startFrame);
        };
      }
      return null;
    default:
      return null;
  }
}
