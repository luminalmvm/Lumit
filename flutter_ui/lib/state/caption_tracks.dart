// The captions of every caption layer in the fronted comp, held between
// edits.
//
// The engine decides where every caption is. They are read once per change of
// their layer and kept here, never in a build: a two-hour layer holds about
// 3,000 of them, and reading them is not free.

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/state.dart' show ScopedChange;
import 'package:lumit_flutter/state/ui_state.dart';

double _seconds(BridgeRational r) => r.den == 0 ? 0 : r.num / r.den;

double _edge(BridgeRational time, double fps) =>
    (_seconds(time) * fps - 1e-7).ceilToDouble();

typedef CaptionSegment = ({
  int at,
  int? word,
  double start,
  double end,
  double low,
  double high,
});

/// A caption layer's captions as the Timeline draws them: only those in the
/// edit, in the order they start, with their ends in comp frames.
class CaptionTrack {
  CaptionTrack._(this.captions, this.cues, this.starts, this.ends,
      this.fps, this.revision) {
    for (final (at, cue) in cues.indexed) {
      _places[cue.index] = at;
      if (at > 0) {
        final left = cues[at - 1];
        if (left.index + 1 == cue.index && left.canGroupNext &&
            left.end == cue.start && cue.words.firstOrNull?.start != null) {
          boundaries.add((at: at - 1, frame: starts[at]));
        }
      }
      for (final (i, w) in cue.words.indexed) {
        if (w.start == null || w.end == null) continue;
        final start = _seconds(w.start!) * fps;
        final end = _seconds(w.end!) * fps;
        if (end <= start) continue;
        speech.add((at: at, word: i, start: start, end: end, low: 0.0, high: double.infinity));
      }
    }
    speech.sort((a, b) => a.start.compareTo(b.start));
    for (var i = 0; i < speech.length; i++) {
      final s = speech[i];
      speech[i] = (at: s.at, word: s.word, start: s.start, end: s.end,
        low: i == 0 ? 0.0 : speech[i - 1].end,
        high: i + 1 == speech.length ? double.infinity : speech[i + 1].start);
    }
  }

  final _places = <int,int>{};
  final speech = <CaptionSegment>[];
  final boundaries = <({int at, double frame})>[];
  BridgeCueWord wordAt(int i) => cues[speech[i].at].words[speech[i].word!];

  int _lower(double frame, int length, double Function(int) time) {
    var lo = 0, hi = length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      if (time(mid) < frame) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return lo;
  }

  double get speechTick => fps / 16000;

  bool sharedEdge(int i) {
    if (i < 0 || i + 1 >= speech.length) return false;
    final left = speech[i], right = speech[i + 1];
    if (left.end != right.start || right.end - left.start <= 2 * speechTick) return false;
    if (left.at == right.at) return left.word! + 1 == right.word;
    final cue = cues[left.at];
    return cue.canGroupNext && cue.index + 1 == cues[right.at].index &&
        left.word == cue.words.length - 1 && right.word == 0;
  }

  int speechBefore(double frame) => _lower(frame, speech.length, (i) => speech[i].start);
  int boundaryBefore(double frame) => _lower(frame, boundaries.length, (i) => boundaries[i].frame);
  int? speechAt(double frame) {
    var i = speechBefore(frame);
    if (i < speech.length && speech[i].start == frame) return i;
    if (--i >= 0 && speech[i].end > frame) return i;
    return null;
  }

  factory CaptionTrack.of(BridgeCaptions captions, double fps, int? revision) {
    final shown = [
      for (final c in captions.cues)
        if (c.start != null && c.end != null && _edge(c.start!, fps) < _edge(c.end!, fps)) c
    ]..sort((a, b) => _seconds(a.start!).compareTo(_seconds(b.start!)));
    final starts = Float64List(shown.length);
    final ends = Float64List(shown.length);
    for (var i = 0; i < shown.length; i++) {
      starts[i] = _edge(shown[i].start!, fps);
      ends[i] = _edge(shown[i].end!, fps);
    }
    return CaptionTrack._(captions, shown, starts, ends, fps, revision);
  }

  final BridgeCaptions captions;
  final List<BridgeCue> cues;
  final Float64List starts;
  final Float64List ends;

  final double fps;

  final int? revision;

  int get length => cues.length;

  CaptionSegment segment(int at) => (
    at: at, word: null, start: starts[at], end: ends[at],
    low: at == 0 ? 0.0 : ends[at - 1],
    high: at + 1 == length ? double.infinity : starts[at + 1],
  );

  int before(double frame) => _lower(frame, starts.length, (i) => starts[i]);

  /// The first caption that may still show at [frame]: the one before the
  /// first to start there, which may not have ended yet.
  int firstFrom(double frame) => math.max(0, before(frame) - 1);

  int? at(double frame) {
    var i = before(frame);
    // One starting exactly here shows here.
    if (i < starts.length && starts[i] == frame) return i;
    i -= 1;
    return i >= 0 && ends[i] > frame ? i : null;
  }

  bool raised(int i) => cues[i].offsetX != 0 || cues[i].offsetY != 0;

  /// Where caption [i] is by its place in the layer's own list.
  int? placeOf(int index) => _places[index];

  int? follow(CaptionTrack before, int index) {
    if (identical(this, before)) return index;
    final old = before.captions.cues, now = captions.cues;
    final was = old.elementAtOrNull(index);
    if (was == null) return null;
    int? only(bool Function(BridgeCue) same) {
      final at = now.indexWhere(same);
      return at < 0 || now.indexWhere(same, at + 1) >= 0 ? null : at;
    }

    if (was.clip != null) return only((c) => c.clip == was.clip);
    final words = wordsOf(was);
    bool said(BridgeCue c) => wordsOf(c) == words;
    bool starts(BridgeCue c) => c.start == was.start;
    bool stays(int at) =>
        at < 0 || at >= now.length || wordsOf(old[at]) == wordsOf(now[at]);
    if (now.length == old.length &&
        stays(index) &&
        (starts(now[index]) || stays(index - 1) && stays(index + 1))) {
      return index;
    }
    return only((c) => starts(c) && said(c)) ??
        (old.where(said).length == 1 ? only(said) : null) ??
        only(starts);
  }

  int? unchanged(CaptionTrack before, int index) {
    final at = follow(before, index);
    return at != null &&
            wordsOf(captions.cues[at]) ==
                wordsOf(before.captions.cues[index])
        ? at
        : null;
  }
}

String wordsOf(BridgeCue cue) => cue.original ?? cue.text;

/// Every caption layer in the fronted comp, read when its layer changes and
/// kept for the Timeline and the Viewer to draw from, so neither asks the
/// engine while it draws.
class CaptionTracks extends ChangeNotifier {
  CaptionTracks(this._ui, Stream<ScopedChange> changes) {
    _changes = changes.listen(_onChange);
    _ui.model.addListener(_sync);
    // Not now: the first to ask may be in the middle of a build.
    scheduleMicrotask(() {
      if (!_gone) _sync();
    });
  }

  bool _gone = false;

  final LumitUiState _ui;
  late final StreamSubscription<ScopedChange> _changes;
  final Map<String, CaptionTrack> _tracks = {};
  (String, CaptionTrack)? _left;

  final _placements = <String, Object>{};
  final _owners = <String, Set<String>>{};
  String? _comp;

  CaptionTrack? track(String id) => _tracks[id];
  bool owns(String comp) => _owners.containsKey(comp);
  bool has(String id) => _tracks.containsKey(id);
  Set<String> get ids => _tracks.keys.toSet();

  @override
  void dispose() {
    _gone = true;
    _changes.cancel();
    _ui.model.removeListener(_sync);
    super.dispose();
  }

  void reread(LayerReference layer) {
    if (_read(layer)) notifyListeners();
  }

  bool _read(LayerReference layer) {
    final id = layer.internallayerId.toString();
    final comp = _ui.selectedComp;
    BridgeCaptions? captions;
    int? revision;
    try {
      revision = comp?.documentRevision();
      final held = _tracks[id];
      if (held != null &&
          revision != null &&
          held.revision == revision &&
          held.fps == _ui.model.heldFps) {
        return false;
      }
      captions = layer.captions();
    } catch (_) {
      captions = null;
    }
    if (captions == null) {
      return _tracks.remove(id) != null;
    }
    final before = _tracks[id] ?? (_left?.$1 == id ? _left!.$2 : null);
    final now = CaptionTrack.of(captions, _ui.model.heldFps, revision);
    _tracks[id] = now;
    if (_left?.$1 == id) _left = (id, now);
    final picked = _ui.captionSelection;
    if (picked.layer == layer.internallayerId) {
      picked.choose(picked.layer, {
        if (before != null)
          for (final cue in picked.cues)
            if (now.follow(before, cue) case final at?) at,
      });
    }
    return true;
  }

  void _sync() {
    final comp = _ui.selectedComp?.internalid.toString();
    var moved = false;
    if (comp != _comp) {
      _comp = comp;
      moved = _tracks.isNotEmpty;
      final picked = _ui.captionSelection.layer.toString();
      if (_tracks[picked] case final track?) _left = (picked, track);
      _tracks.clear();
      _placements.clear();
      _owners.clear();
    }
    final rows = <String>{};
    _owners.clear();
    for (final entry in _ui.model.heldLayers) {
      if (!entry.info.captionRow) continue;
      final id = entry.layer.internallayerId.toString();
      rows.add(id);
      if (!identical(_placements[id], entry.info.clips) ||
          _tracks[id]?.fps != _ui.model.heldFps) {
        _placements[id] = entry.info.clips;
        moved |= _read(entry.layer);
      }
      final timed = _tracks[id]?.cues.map((cue) => cue.clip).toSet();
      for (final clip in entry.info.clips) {
        if (timed?.contains(clip.id) == true) {
          (_owners[clip.source.toString()] ??= {}).add(id);
        }
      }
    }
    final before = _tracks.length;
    _tracks.removeWhere((id, _) => !rows.contains(id));
    _placements.removeWhere((id, _) => !rows.contains(id));
    moved |= _tracks.length != before;
    if (moved) notifyListeners();
  }

  void _onChange(ScopedChange change) {
    final layer = change.layer;
    var moved = false;
    if (layer == null) {
      for (final e in _ui.model.heldLayers) {
        if (e.info.captionRow) moved |= _read(e.layer);
      }
    } else if (layer.internalcompId.toString() == _comp) {
      if (has(layer.internallayerId.toString())) moved = _read(layer);
    } else {
      final rows = _owners[layer.internalcompId.toString()];
      if (rows != null) {
        for (final e in _ui.model.heldLayers) {
          if (rows.contains(e.layer.internallayerId.toString())) moved |= _read(e.layer);
        }
      }
    }
    if (moved) notifyListeners();
  }
}
