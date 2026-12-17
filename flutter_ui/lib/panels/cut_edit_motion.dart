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
  final _parents = <Object, BridgeClip>{};
  final _cuts = <(Object, int), (double, double)>{};
  final _closing = <Object, int>{};
  final _restored = <Object>{};
  int _history = 0;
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
      int from, int to, double width, (int, int, int) seek, int history) {
    final restoring = history != _history;
    _history = history;
    final (serial, start, end) = seek;
    final carry = clock.isAnimating && !spec.isStill;
    final previous = carry ? Map.of(_origins) : null;
    final remaining = carry ? _remaining : 0.0;
    _head = _serial != serial ? (head(start).round(), end) : null;
    _serial = serial;
    _spec = spec;
    _origins.clear();
    _entering.clear();
    final interrupted = {
      if (carry && restoring)
        for (final entry in _cuts.entries) entry.key: _progress(entry.value),
    };
    _cuts.clear();
    _parents.clear();
    _closing.clear();
    _restored.clear();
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
        var was = visible[clip.id];
        if (restoring && was == null) {
          final (begin, end) = old.window(clip.startFrame, clip.startFrame + 1);
          for (var j = begin; j < end; j++) {
            final candidate = old.clips[j];
            if (candidate.source == clip.source &&
                candidate.startFrame == clip.startFrame &&
                candidate.endFrame < clip.endFrame &&
                (candidate.sourceIn == clip.sourceIn ||
                    candidate.sourceOut == clip.sourceOut)) {
              was = candidate;
              break;
            }
          }
        }
        if (was == null) {
          final (begin, end) = old.window(clip.startFrame, clip.startFrame + 1);
          BridgeClip? parent;
          for (var j = begin; j < end; j++) {
            final candidate = old.clips[j];
            if (candidate.source == clip.source &&
                candidate.startFrame <= clip.startFrame &&
                candidate.endFrame >= clip.endFrame &&
                (candidate.startFrame < clip.startFrame ||
                    candidate.sourceIn != clip.sourceIn ||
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
              _parents[clip.id] = parent;
              if (parent.startFrame < clip.startFrame) {
                final key = (parent.id, clip.startFrame);
                _cuts[key] = (interrupted[key] ?? 0, 1);
              }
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
              (restoring ? _restored : _entering).add(clip.id);
            }
          }
        } else if (was.startFrame != clip.startFrame ||
            was.endFrame != clip.endFrame ||
            previous?.containsKey(clip.id) == true) {
          if (restoring &&
              was.startFrame == clip.startFrame &&
              was.endFrame < clip.endFrame) {
            final boundary = was.endFrame;
            final (begin, end) = old.window(boundary, boundary + 1);
            final joined = old.clips.getRange(begin, end).any((right) =>
                right.startFrame == boundary &&
                right.endFrame == clip.endFrame &&
                right.source == clip.source &&
                right.sourceOut == clip.sourceOut);
            if (joined) {
              final key = (clip.id, boundary);
              _cuts[key] = (interrupted[key] ?? 1, 0);
              _closing[clip.id] = boundary;
              _parents[clip.id] = was;
              _rows.add(row.id);
              continue;
            }
          }
          final split = i + 1 < last &&
              row.clips[i + 1].startFrame == clip.endFrame &&
              !visible.containsKey(row.clips[i + 1].id) &&
              was.endFrame > clip.endFrame;
          final prior = previous?[was.id];
          final left = was.endFrame > clip.endFrame &&
                  was.startFrame == clip.startFrame &&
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

  double _progress((double, double) cut) =>
      cut.$1 + (cut.$2 - cut.$1) * Curves.easeInOut.transform(clock.value);

  BridgeClip? splitParent(BridgeClip clip) =>
      clock.isAnimating ? _parents[clip.id] : null;

  double seam(BridgeClip clip) {
    final parent = splitParent(clip);
    if (parent == null || parent.startFrame == clip.startFrame) return 1;
    final cut = _cuts[(parent.id, clip.startFrame)];
    return cut == null ? 1 : _progress(cut);
  }

  (int, double)? closing(BridgeClip clip) {
    final frame = _closing[clip.id];
    if (frame == null) return null;
    return (frame, _progress(_cuts[(clip.id, frame)]!));
  }

  double reveal(BridgeClip clip) =>
      _restored.contains(clip.id) ? 1 - _remaining : 1;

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
