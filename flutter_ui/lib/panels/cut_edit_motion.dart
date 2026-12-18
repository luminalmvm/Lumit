import 'dart:math';

import 'package:flutter/widgets.dart';

import '../src/rust/api/layer.dart';
import '../src/rust/api/cut/selection.dart';
import '../theme/motion.dart';
import '../state/ripple_playhead.dart';
import 'cut_timeline_tracks.dart';

class ClipSelectionMotion extends ValueNotifier<int> {
  ClipSelectionMotion(TickerProvider vsync)
      : _clock = AnimationController(vsync: vsync, value: 1),
        super(0) {
    _clock.addListener(notifyListeners);
    _clock.addStatusListener((status) {
      if (status == AnimationStatus.completed) _from.clear();
    });
  }

  AnimationController? _handles;
  Set<String> _previousOver = const {};
  Set<String> _over = const {};

  void hover(TickerProvider vsync, Set<String> ids, MotionSpec spec) {
    if (_over.length == ids.length && _over.containsAll(ids)) {
      notifyListeners();
      return;
    }
    _previousOver = _over;
    _over = ids;
    if (spec.isStill) {
      _handles?.value = 1;
      notifyListeners();
      return;
    }
    final clock = _handles ??= AnimationController(vsync: vsync)..addListener(notifyListeners);
    clock.duration = spec.duration;
    _hoverCurve = spec.curve;
    clock.forward(from: 0);
  }

  Curve _hoverCurve = Curves.linear;

  double handle(String id, bool picked) {
    final over = _over.contains(id);
    final t = _hoverCurve.transform(_handles?.value ?? 1);
    final hot = over == _previousOver.contains(id) ? (over ? 1.0 : 0.0) : over ? t : 1 - t;
    final selected = amount(id, picked);
    return hot > selected ? hot : selected;
  }

  final AnimationController _clock;
  final _from = <String, double>{};
  bool get changing => _from.isNotEmpty;
  Curve _curve = Curves.linear;

  void change(Set<String> old, Set<String> changed, MotionSpec spec) {
    if (spec.isStill) {
      _from.clear();
      _clock.value = 1;
      notifyListeners();
      return;
    }
    final values = <String, double>{
      for (final id in {..._from.keys, ...changed})
        id: amount(id, old.contains(id)),
    };
    _from
      ..clear()
      ..addAll(values);
    _curve = spec.curve;
    _clock.duration = spec.duration;
    _clock.forward(from: 0);
  }

  double amount(String id, bool picked) {
    final end = picked ? 1.0 : 0.0;
    final start = _from[id];
    if (start == null) return end;
    return start + (end - start) * _curve.transform(_clock.value);
  }

  @override
  void dispose() {
    _handles?.dispose();
    _clock.dispose();
    super.dispose();
  }
}

class CutDragMotion {
  CutDragMotion(TickerProvider vsync, void Function(int, int) repaint)
      : clock = AnimationController(vsync: vsync, value: 1) {
    clock.addStatusListener((status) {
      if (status != AnimationStatus.completed) return;
      for (final row in _paths.keys) {
        repaint(row, _paths[row]!.$2);
      }
      if (_released) _clear();
    });
  }

  final AnimationController clock;
  final _paths = <int, (double, int)>{};
  final _clips = <String, (int, BridgeClip)>{};
  Curve _curve = Curves.linear;
  CutDrag? _held;
  bool _returning = false;
  bool _released = false;
  double get progress => _curve.transform(clock.value);
  CutDrag? get held => clock.isAnimating ? _held : null;
  bool carries(BridgeClip clip) => held != null && _clips.containsKey(clip.id.toString());
  Iterable<(int, BridgeClip)> get clips => _clips.values;
  double position(int row) {
    final path = _paths[row];
    if (path == null) return row.toDouble();
    return path.$1 + (path.$2 - path.$1) * progress;
  }

  double get horizontal => _returning ? 1 - progress : 1;

  void move(CutDrag drag, Set<int> rows, CutMoveRows moveRows, CutTrackIndex index, MotionSpec spec) {
    final target = drag.destination;
    if (_held?.destination == target && !_returning) {
      if (_held != null) _held = drag;
      return;
    }
    if (spec.isStill || target != null && target.track == null) {
      stop();
      return;
    }
    final tracks = moveRows.tracks;
    final next = <int, (double, int)>{};
    for (final row in rows) {
      final to = target == null ? row : moveRows.moved(target, row);
      final from = position(row);
      if (to != null && from != to) next[row] = (from, to);
    }
    _clear();
    if (next.isEmpty) return;
    _paths.addAll(next);
    for (final id in drag.clips) {
      final row = index[id];
      if (row == null || !next.containsKey(row)) continue;
      if (tracks[row].clip(id) case final clip?) _clips[id] = (row, clip);
    }
    _held = drag;
    _curve = spec.curve;
    clock.duration = spec.duration;
    clock.forward(from: 0);
  }

  void release(bool commit) {
    final drag = _held;
    if (drag == null || _released) return;
    _released = true;
    if (drag.copy || commit && !clock.isAnimating) {
      stop();
    } else if (!commit) {
      for (final row in _paths.keys.toList()) {
        _paths[row] = (position(row), row);
      }
      _returning = true;
      clock.forward(from: 0);
    }
  }

  void stop() {
    clock.stop();
    _clear();
  }

  void _clear() {
    _held = null;
    _returning = false;
    _released = false;
    _paths.clear();
    _clips.clear();
  }
}

class CutEditMotion {
  CutEditMotion(TickerProvider vsync)
      : clock = AnimationController(vsync: vsync, value: 1);

  final AnimationController clock;
  final _origins = <Object, (num, num)>{};
  final _crossings = <Object, ((double, double), int, BridgeClip)>{};
  Iterable<((double, double), int, BridgeClip)> get crossings => _crossings.values;
  bool travels(BridgeClip clip) => _crossings.containsKey(clip.id);
  final _removed = <String, List<BridgeClip>>{};
  final _changed = <Object, BridgeClip>{};
  final _entering = <Object>{};
  final _parents = <Object, BridgeClip>{};
  final _cuts = <(Object, int), (double, double)>{};
  final _closing = <Object, int>{};
  final _trailing = <Object, int>{};
  final _restoredStart = <Object, int>{};
  final _keptPrefix = <Object, int>{};
  final _until = <Object, (num, num)>{};
  final _revealFrom = <Object, double>{};
  int _history = 0;
  void syncHistory(int value) => _history = value;
  final _rows = <String>{};
  MotionSpec _spec = MotionSpec.still;
  (int, int)? _head;
  int _serial = 0;

  double get progress => 1 - _remaining;
  Iterable<BridgeClip> removed(String row) =>
      affects(row) ? _removed[row] ?? const [] : const [];
  BridgeClip? prior(BridgeClip clip) =>
      clock.isAnimating ? _changed[clip.id] : null;
  double slip(BridgeClip clip) {
    final old = prior(clip);
    if (old == null || clip.retimed || old.retimed) return 0;
    return (old.sourceIn.num / old.sourceIn.den -
            clip.sourceIn.num / clip.sourceIn.den) *
        _remaining;
  }

  double get _remaining => 1 - _spec.curve.transform(clock.value);
  bool affects(String row) => clock.isAnimating && _rows.contains(row);

  void finish() {
    if (clock.isAnimating) clock.value = 1;
  }

  void update(
      MotionSpec spec,
      Iterable<CutTrack> before,
      List<CutTrack> after,
      int from,
      int to,
      double width,
      (int, int, int) seek,
      int history,
      (BridgeSelectionEdit?, Map<Object, Object>, TimelineSplice?, bool) edit,
      {Map<String, (double, double)> origins = const {}}) {
    final (action, originals, splice, folding) = edit;
    final restoring = history != _history;
    _history = history;
    final (serial, start, end) = seek;
    final carry = clock.isAnimating && !spec.isStill;
    final previous = carry ? Map.of(_origins) : null;
    final remaining = carry ? _remaining : 0.0;
    _head = _serial != serial ? (head(start).round(), end) : null;
    _serial = serial;
    _spec = spec;
    _crossings.clear();
    final reveals = <Object, double>{
      if (carry)
        for (final clips in _removed.values)
          for (final c in clips) c.id: reveal(c, leaving: true),
      if (carry)
        for (final id in _entering) id: 1 - (1 - (_revealFrom[id] ?? 0)) * remaining,
    };
    _revealFrom.clear();
    _revealFrom.addAll(reveals);
    _removed.clear();
    _changed.clear();
    _origins.clear();
    _entering.clear();
    final interrupted = {
      if (carry && restoring)
        for (final entry in _cuts.entries) entry.key: _progress(entry.value),
    };
    _cuts.clear();
    _parents.clear();
    _closing.clear();
    _trailing.clear();
    _restoredStart.clear();
    _keptPrefix.clear();
    final edges = {
      if (carry && restoring)
        for (final e in _until.entries)
          e.key: e.value.$2 + (e.value.$1 - e.value.$2) * remaining,
    };
    _until.clear();
    _rows.clear();
    if (spec.isStill || to <= from) {
      finish();
      return;
    }
    final rows = {for (final row in before) row.id: row};
    final places = <Object, (CutTrack, BridgeClip)>{};
    if (origins.isNotEmpty && (restoring || action is BridgeSelectionEdit_Move)) {
      final current = {for (final row in after) row.id: row};
      for (final old in rows.values) {
        if (identical(old.clips, current[old.id]?.clips)) continue;
        final (first, last) = old.window(from, to);
        if (last - first > width) continue;
        for (var j = first; j < last; j++) {
          final clip = old.clips[j];
          places[clip.id] = (old, clip);
        }
      }
    }
    bool transfer(BridgeClip clip, CutTrack row, int index) {
      final origin = places[clip.id] ?? places[originals[clip.id]];
      if (origin == null || origin.$1.id == row.id || row.below != origin.$1.below) return false;
      final (source, original) = origin;
      final geometry = origins[source.id];
      if (geometry == null) return false;
      _crossings[clip.id] = (geometry, index, clip);
      _origins[clip.id] = (original.startFrame, original.endFrame);
      _rows.add(row.id);
      return true;
    }

    for (final (index, row) in after.indexed) {
      final old = rows[row.id];
      if (identical(old?.clips, row.clips)) continue;
      final (first, last) = row.window(from, to);
      if (last - first > width) continue;
      if (old == null) {
        if (places.isNotEmpty) {
          for (var i = first; i < last; i++) {
            transfer(row.clips[i], row, index);
          }
        }
        continue;
      }
      final (lo, hi) = old.window(from, to);
      if (hi - lo > width) continue;
      final visible = {
        for (var i = lo; i < hi; i++) old.clips[i].id: old.clips[i],
      };
      final replacing = action is BridgeSelectionEdit_Delete || splice != null ||
          restoring || folding;
      final kept = {if (replacing) for (var i = first; i < last; i++) row.clips[i].id};
      final ends = <(Object, Object), BridgeClip?>{};
      if (replacing) {
        for (var j = lo; j < hi; j++) {
          final gone = old.clips[j];
          if (kept.contains(gone.id)) continue;
          final key = (gone.source, gone.sourceOut);
          final (start, end) = row.window(gone.startFrame, gone.startFrame + 1);
          if (j > 0 && old.clips[j - 1].endFrame == gone.startFrame &&
              old.clips[j - 1].sourceOut == gone.sourceIn &&
              row.clips.getRange(start, end).any((c) =>
              c.source == gone.source &&
              c.startFrame < gone.startFrame &&
              c.endFrame == gone.endFrame && c.sourceOut == gone.sourceOut)) {
            continue;
          }
          ends[key] = ends.containsKey(key) ? null : gone;
          (_removed[row.id] ??= []).add(gone);
          _rows.add(row.id);
        }
      }
      final starts = {
        if (replacing && !old.hasOverlaps && !row.hasOverlaps)
          for (final c in visible.values) c.startFrame: c,
      };
      final matched = <Object>{};
      final fragments = <Object, (int, int)>{};
      for (var i = first; i < last; i++) {
        final clip = row.clips[i];
        if (transfer(clip, row, index)) continue;
        var was = visible[clip.id];
        final head = starts[clip.startFrame];
        final sameHead = head != null && head.source == clip.source &&
            head.sourceIn == clip.sourceIn && head.id != clip.id;
        if (sameHead && head.endFrame != clip.endFrame) {
          _parents[clip.id] = head;
          if (head.endFrame > clip.endFrame) {
            _keptPrefix[head.id] = clip.endFrame - head.startFrame;
          }
        }
        if (replacing && was == null) {
          final tail = ends[(clip.source, clip.sourceOut)];
          if (tail != null && tail.sourceIn != clip.sourceIn &&
              tail.endFrame - tail.startFrame < clip.endFrame - clip.startFrame &&
              tail.endFrame <= clip.endFrame && restoring &&
              !matched.contains(tail.id)) {
            was = tail;
            matched.add(tail.id);
          }
        }
        if (replacing && was != null && was.sourceOut == clip.sourceOut &&
            was.sourceIn != clip.sourceIn &&
            was.endFrame - was.startFrame < clip.endFrame - clip.startFrame) {
          final prior = previous?[was.id];
          final start = was.startFrame;
          final end = was.endFrame;
          _origins[clip.id] = (
            prior == null ? start : start + (prior.$1 - start) * remaining,
            prior == null ? end : end + (prior.$2 - end) * remaining,
          );
          _trailing[clip.id] = end - start;
          _parents[clip.id] = was;
          if (sameHead && head.endFrame <= start && head.id != was.id) {
            _restoredStart[clip.id] = head.endFrame;
            _until[head.id] = (head.endFrame, head.endFrame);
          }
          _rows.add(row.id);
          continue;
        }
        if (was == null && splice != null && !restoring) {
          final original = splice.original(clip.startFrame);
          final tail = ends[(clip.source, clip.sourceOut)];
          if (tail != null && original >= tail.startFrame &&
              original + clip.endFrame - clip.startFrame == tail.endFrame) {
            _parents[clip.id] = tail;
          }
          _origins[clip.id] = (original, original + clip.endFrame - clip.startFrame);
          _rows.add(row.id);
          continue;
        }
        if (replacing && was == null && restoring) {
          final tail = ends[(clip.source, clip.sourceOut)];
          final length = clip.endFrame - clip.startFrame;
          if (tail != null && tail.endFrame > clip.endFrame &&
              tail.endFrame - tail.startFrame > length) {
            _parents[clip.id] = tail;
            _origins[clip.id] = (tail.endFrame - length, tail.endFrame);
            _rows.add(row.id);
            continue;
          }
        }
        if (was != null &&
            (was.sourceIn != clip.sourceIn ||
                was.link != clip.link ||
                was.fadeIn != clip.fadeIn ||
                was.fadeOut != clip.fadeOut ||
                was.label != clip.label)) {
          _changed[clip.id] = was;
          _rows.add(row.id);
        }
        if (was == null && action is BridgeSelectionEdit_Move && action.copy) {
          final original = visible[originals[clip.id]];
          if (original != null) {
            _origins[clip.id] = (original.startFrame, original.endFrame);
            _rows.add(row.id);
            continue;
          }
        }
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
              matched.add(candidate.id);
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
                (candidate.sourceIn == clip.sourceIn || candidate.sourceOut == clip.sourceOut ||
                    !restoring) &&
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
              final covered = fragments[parent.id];
              if (covered == null || covered.$2 == clip.startFrame) {
                fragments[parent.id] = (covered?.$1 ?? clip.startFrame, clip.endFrame);
              }
              if (parent.startFrame < clip.startFrame) {
                final key = (parent.id, clip.startFrame);
                _cuts[key] = (interrupted[key] ?? 0, 1);
              }
            }
          } else {
            _entering.add(clip.id);
          }
        } else if (was.startFrame != clip.startFrame ||
            was.endFrame != clip.endFrame ||
            previous?.containsKey(clip.id) == true) {
          if (was.startFrame == clip.startFrame &&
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
      if (replacing && !row.hasOverlaps) {
        (num, num)? front;
        for (var i = last - 1; i >= first; i--) {
          final c = row.clips[i];
          final origin = _origins[c.id];
          if (front != null && _entering.contains(c.id) && c.endFrame > front.$1) {
            _until[c.id] = front;
          }
          if (origin == null) continue;
          if (origin.$1 == c.startFrame && origin.$2 < c.endFrame &&
              !_trailing.containsKey(c.id)) {
            _until[c.id] = front != null && front.$1 == origin.$2
                ? front : (origin.$2, c.endFrame);
            _origins.remove(c.id);
            continue;
          }
          final length = _trailing[c.id];
          final start = length == null ? c.startFrame : c.endFrame - length;
          if (origin.$1 < start) {
            front = (origin.$1, start);
          }
        }
      }
      if (restoring && !row.hasOverlaps && !old.hasOverlaps) {
        for (var i = first; i < last;) {
          final begin = i++;
          final head = row.clips[begin];
          final edge = _until[head.id];
          if (edge != null && edge.$2 != head.endFrame ||
              edge == null && !_entering.contains(head.id)) {
            continue;
          }
          while (i < last && row.clips[i - 1].endFrame == row.clips[i].startFrame &&
              _entering.contains(row.clips[i].id) && !_until.containsKey(row.clips[i].id)) {
            i++;
          }
          if (i == begin + 1) continue;
          final sweep = ((edge?.$1 ?? head.startFrame).clamp(from, to),
              row.clips[i - 1].endFrame.clamp(from, to));
          for (var j = begin; j < i; j++) {
            _until[row.clips[j].id] = sweep;
          }
        }
      }
      final removed = _removed[row.id];
      if (removed == null) continue;
      removed.removeWhere((c) {
        final span = fragments[c.id];
        return matched.contains(c.id) || span != null &&
            span.$1 <= max(from, c.startFrame) && span.$2 >= min(to, c.endFrame);
      });
      if (!replacing || row.hasOverlaps || old.hasOverlaps) continue;
      var next = 0;
      for (var i = first; i < last && next < removed.length; i++) {
        final clip = row.clips[i];
        final origin = _origins[clip.id];
        if (origin == null || origin.$1 <= clip.startFrame) continue;
        while (next < removed.length && removed[next].startFrame < origin.$1) {
          final gone = removed[next++];
          if (gone.endFrame > clip.startFrame && !_until.containsKey(gone.id)) {
            _until[gone.id] = (origin.$1, clip.startFrame);
          }
        }
      }
      for (var i = 0; i < removed.length;) {
        final begin = i++;
        if (_until.containsKey(removed[begin].id)) continue;
        while (i < removed.length && removed[i - 1].endFrame == removed[i].startFrame &&
            !_until.containsKey(removed[i].id)) {
          i++;
        }
        final head = removed[begin], tail = removed[i - 1];
        final start = head.startFrame + keptPrefix(head);
        var end = tail.endFrame;
        final (a, b) = row.window(end - 1, end);
        for (var k = a; k < b; k++) {
          final rest = row.clips[k];
          if (rest.endFrame == end && rest.startFrame > tail.startFrame &&
              rest.source == tail.source && rest.sourceOut == tail.sourceOut) {
            end = rest.startFrame;
          }
        }
        if (end <= start || i - begin == 1 && start == head.startFrame && end == tail.endFrame) continue;
        final edge = (end.clamp(from, to), start.clamp(from, to));
        for (var j = begin; j < i; j++) {
          _until[removed[j].id] = edge;
        }
      }
    }
    for (final entry in edges.entries) {
      final edge = _until[entry.key];
      if (edge != null) _until[entry.key] = (entry.value, edge.$2);
    }
    if (_crossings.isNotEmpty) {
      for (final row in before) {
        _rows.add(row.id);
        _removed[row.id]?.removeWhere(travels);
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

  (String, double)? waveOrigin(BridgeClip clip, double fps) {
    final parent = splitParent(clip);
    if (parent == null || fps <= 0) return null;
    final offset = parent.sourceIn == clip.sourceIn ? 0.0 :
        parent.sourceOut == clip.sourceOut
            ? parent.endExact - parent.startExact - (clip.endExact - clip.startExact)
            : clip.startExact - parent.startExact;
    return (parent.id.toString(), offset / fps);
  }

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

  double reveal(BridgeClip clip, {bool leaving = false}) {
    if (!clock.isAnimating) return leaving ? 0 : 1;
    if (leaving) return (_revealFrom[clip.id] ?? 1) * _remaining;
    if (!_entering.contains(clip.id)) return 1;
    return 1 - (1 - (_revealFrom[clip.id] ?? 0)) * _remaining;
  }

  int keptPrefix(BridgeClip clip) => _keptPrefix[clip.id] ?? 0;

  double hiddenEnd(BridgeClip clip, double perFrame, double left, double width,
      double viewStart, double viewEnd, {bool leaving = false}) {
    if (_until.containsKey(clip.id)) return endCrop(clip) * perFrame;
    final shown = reveal(clip, leaving: leaving);
    if (shown >= 1) return 0;
    final from = (viewStart - left).clamp(0.0, width);
    final to = (viewEnd - left).clamp(from, width);
    return width - (from + (to - from) * shown);
  }

  bool partlyShown(BridgeClip clip) => clock.isAnimating &&
      (_until.containsKey(clip.id) ? endCrop(clip) > 0 : reveal(clip) < 1);

  bool transientJoin(BridgeClip left, BridgeClip right) {
    if (!clock.isAnimating) return false;
    final hidden = _until.containsKey(right.id)
        ? endCrop(right) >= right.endFrame - right.startFrame
        : reveal(right) <= 0;
    return partlyShown(left) || hidden ||
        right.startFrame >= left.endFrame && span(right).$1 < span(left).$2;
  }

  double endCrop(BridgeClip clip) {
    final edge = _until[clip.id];
    if (edge == null || !clock.isAnimating) return 0;
    final limit = edge.$2 + (edge.$1 - edge.$2) * _remaining;
    return (clip.endFrame - limit).clamp(0, clip.endFrame - clip.startFrame).toDouble();
  }

  double leadingCrop(BridgeClip clip) {
    final length = _trailing[clip.id];
    if (length == null || !clock.isAnimating) return 0;
    final origin = _origins[clip.id]!;
    if (_restoredStart.containsKey(clip.id)) {
      return (span(clip).$1 - clip.startFrame + clip.endFrame - span(clip).$2).toDouble();
    }
    if (origin.$1 > clip.startFrame) {
      return (origin.$1 - clip.startFrame) * _remaining;
    }
    final end = span(clip).$2;
    return (clip.endFrame - end).clamp(0, clip.endFrame - clip.startFrame - length).toDouble();
  }

  (num, num) span(BridgeClip clip) {
    final old = _origins[clip.id];
    final a = clip.startFrame;
    final b = clip.endFrame;
    if (old == null) return (a, b);
    final remaining = _remaining;
    final end = b + (old.$2 - b) * remaining;
    final length = _trailing[clip.id];
    final fixed = _restoredStart[clip.id];
    if (fixed != null) return (fixed + (old.$1 - fixed) * remaining, end);
    if (length != null && a >= old.$1) {
      final left = (end - length).clamp(old.$1, a);
      return (left, end);
    }
    return (a + (old.$1 - a) * remaining, end);
  }
}
