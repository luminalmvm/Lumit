import 'package:flutter/widgets.dart';

import '../src/rust/api/layer.dart';
import '../theme/motion.dart';
import 'cut_timeline_tracks.dart';

class CutEditMotion {
  CutEditMotion(TickerProvider vsync)
      : clock = AnimationController(vsync: vsync, value: 1);

  final AnimationController clock;
  final _origins = <Object, (num, num)>{};
  final _entering = <Object>{};
  final _seams = <Object>{};
  final _rows = <String>{};
  MotionSpec _spec = MotionSpec.still;
  (int, int)? _head;
  int _serial = 0;

  double get _remaining => 1 - _spec.curve.transform(clock.value);
  bool affects(String row) => clock.isAnimating && _rows.contains(row);

  void finish() {
    if (clock.isAnimating) clock.value = 1;
  }

  void update(MotionSpec spec, Iterable<CutTrack> before, List<CutTrack> after,
      int from, int to, double width, (int, int, int) seek) {
    final (serial, start, end) = seek;
    final carry = clock.isAnimating && !spec.isStill;
    final previous = carry ? Map.of(_origins) : null;
    final remaining = carry ? _remaining : 0.0;
    _head = _serial != serial ? (head(start).round(), end) : null;
    _serial = serial;
    _spec = spec;
    _origins.clear();
    _entering.clear();
    _seams.clear();
    _rows.clear();
    if (spec.isStill || to <= from) {
      finish();
      return;
    }
    final rows = {for (final row in before) row.id: row};
    for (final row in after) {
      final old = rows[row.id];
      if (old == null || identical(old.clips, row.clips)) continue;
      final (lo, hi) = old.window(from, to);
      final (first, last) = row.window(from, to);
      if (last - first > width || hi - lo > width) continue;
      final visible = {
        for (var i = lo; i < hi; i++) old.clips[i].id: old.clips[i],
      };
      for (var i = first; i < last; i++) {
        final clip = row.clips[i];
        final was = visible[clip.id];
        if (was == null) {
          final (begin, end) = old.window(clip.startFrame, clip.startFrame + 1);
          BridgeClip? parent;
          for (var j = begin; j < end; j++) {
            final candidate = old.clips[j];
            if (candidate.source == clip.source &&
                candidate.startFrame <= clip.startFrame &&
                candidate.endFrame >= clip.endFrame &&
                (candidate.sourceIn != clip.sourceIn ||
                    candidate.sourceOut != clip.sourceOut)) {
              parent = candidate;
              break;
            }
          }
          if (parent != null) {
            final travel = parent.sourceOut == clip.sourceOut
                ? parent.endFrame - clip.endFrame
                : 0;
            if (travel > 0) {
              _origins[clip.id] = (clip.startFrame + travel, parent.endFrame);
            } else {
              _seams.add(clip.id);
            }
          } else {
            final next = i + 1 < last ? row.clips[i + 1] : null;
            final right = visible[next?.id];
            if (next != null &&
                next.startFrame == clip.endFrame &&
                right != null &&
                right.startFrame >= clip.startFrame &&
                right.startFrame < clip.endFrame) {
              _origins[clip.id] = (clip.startFrame, right.startFrame);
            } else {
              _entering.add(clip.id);
            }
          }
        } else if (was.startFrame != clip.startFrame ||
            was.endFrame != clip.endFrame ||
            previous?.containsKey(clip.id) == true) {
          final split = i + 1 < last &&
              row.clips[i + 1].startFrame == clip.endFrame &&
              !visible.containsKey(row.clips[i + 1].id) &&
              was.endFrame > clip.endFrame;
          final prior = previous?[clip.id];
          final left = was.startFrame == clip.startFrame &&
                  was.sourceIn != clip.sourceIn &&
                  was.sourceOut == clip.sourceOut
              ? was.endFrame - (clip.endFrame - clip.startFrame)
              : was.startFrame;
          final right = was.endFrame;
          _origins[clip.id] = (
            prior == null ? left : left + (prior.$1 - left) * remaining,
            split
                ? clip.endFrame
                : prior == null
                    ? right
                    : right + (prior.$2 - right) * remaining,
          );
        } else {
          continue;
        }
        _rows.add(row.id);
      }
    }
    if (_rows.isEmpty) {
      finish();
      return;
    }
    clock.duration = spec.duration;
    clock.forward(from: 0);
  }

  num head(int frame) {
    if (_head case (final from, final to)
        when clock.isAnimating && to == frame) {
      return frame + (from - frame) * _remaining;
    }
    return frame;
  }

  double seam(BridgeClip clip) => _seams.contains(clip.id) ? _remaining : 0;

  double inset(BridgeClip clip) =>
      clock.isAnimating && _entering.contains(clip.id) ? 3 * _remaining : 0;

  (num, num) span(BridgeClip clip) {
    final old = _origins[clip.id];
    final a = clip.startFrame;
    final b = clip.endFrame;
    if (old == null) return (a, b);
    final remaining = _remaining;
    return (a + (old.$1 - a) * remaining, b + (old.$2 - b) * remaining);
  }
}
