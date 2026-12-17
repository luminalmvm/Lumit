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
      if (status == AnimationStatus.completed) _old = const {};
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
  Set<String> _old = const {};

  void change(Set<String> old, MotionSpec spec) {
    if (spec.isStill) {
      _clock.value = 1;
      notifyListeners();
      return;
    }
    _old = old;
    _clock.duration = spec.duration;
    _clock.forward(from: 0);
  }

  double amount(String id, bool picked) {
    final end = picked ? 1.0 : 0.0;
    if (!_clock.isAnimating || _old.contains(id) == picked) return end;
    final t = Curves.easeOut.transform(_clock.value);
    return picked ? t : 1 - t;
  }

  @override
  void dispose() {
    _handles?.dispose();
    _clock.dispose();
    super.dispose();
  }
}

class CutEditMotion {
  CutEditMotion(TickerProvider vsync)
      : clock = AnimationController(vsync: vsync, value: 1);

  final AnimationController clock;
  final _origins = <Object, (num, num)>{};
  final _crossings = <Object, (int, int, BridgeClip)>{};
  Iterable<(int, int, BridgeClip)> get crossings => _crossings.values;
  bool travels(BridgeClip clip) => _crossings.containsKey(clip.id);
  final _removed = <String, List<BridgeClip>>{};
  final _changed = <Object, BridgeClip>{};
  final _entering = <Object>{};
  final _parents = <Object, BridgeClip>{};
  final _cuts = <(Object, int), (double, double)>{};
  final _closing = <Object, int>{};
  final _restored = <Object>{};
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
      (BridgeSelectionEdit?, Map<Object, Object>, TimelineSplice?, bool) edit) {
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
    _restored.clear();
    _rows.clear();
    if (spec.isStill || to <= from) {
      finish();
      return;
    }
    final rows = {for (final row in before) row.id: row};
    final places = <Object, (int, BridgeClip)>{};
    if (restoring || action is BridgeSelectionEdit_Move) {
      for (final (i, row) in after.indexed) {
        final old = rows[row.id];
        if (old == null || identical(old.clips, row.clips)) continue;
        final (first, last) = old.window(from, to);
        if (last - first > width) continue;
        for (var j = first; j < last; j++) {
          final clip = old.clips[j];
          places[clip.id] = (i, clip);
        }
      }
    }
    for (final (index, row) in after.indexed) {
      final old = rows[row.id];
      if (old == null || identical(old.clips, row.clips)) continue;
      final (lo, hi) = old.window(from, to);
      final (first, last) = row.window(from, to);
      if (last - first > width || hi - lo > width) continue;
      final visible = {
        for (var i = lo; i < hi; i++) old.clips[i].id: old.clips[i],
      };
      if (action is BridgeSelectionEdit_Delete || restoring || folding) {
        final kept = {for (var i = first; i < last; i++) row.clips[i].id};
        for (final gone in visible.values) {
          if (kept.contains(gone.id)) continue;
          final (start, end) = row.window(gone.startFrame, gone.startFrame + 1);
          if (restoring &&
              row.clips.getRange(start, end).any((c) =>
                  c.source == gone.source &&
                      c.placeStart == gone.placeStart &&
                      c.sourceIn == gone.sourceIn ||
                  c.source == gone.source &&
                      c.endFrame == gone.endFrame &&
                      c.sourceOut == gone.sourceOut)) {
            continue;
          }
          (_removed[row.id] ??= []).add(gone);
          _rows.add(row.id);
        }
      }
      for (var i = first; i < last; i++) {
        final clip = row.clips[i];
        final origin = places[clip.id] ?? places[originals[clip.id]];
        if (origin != null &&
            origin.$1 != index &&
            row.below == after[origin.$1].below) {
          final (source, original) = origin;
          _crossings[clip.id] = (source, index, clip);
          _origins[clip.id] = (original.startFrame, original.endFrame);
          _rows.add(row.id);
          continue;
        }
        var was = visible[clip.id];
        if (was == null && folding && clip.sourceIsComp) {
          final middle = (clip.startFrame + clip.endFrame) / 2;
          _origins[clip.id] = (middle, middle);
          _rows.add(row.id);
          continue;
        }
        if (was == null && splice != null && !restoring) {
          final original = splice.original(clip.startFrame);
          _origins[clip.id] =
              (original, original + clip.endFrame - clip.startFrame);
          _rows.add(row.id);
          continue;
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
