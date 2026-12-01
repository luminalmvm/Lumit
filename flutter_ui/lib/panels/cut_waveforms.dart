import 'dart:async';
import 'dart:math' as math;
import 'dart:ui';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'waveform_frb.dart' show waveMixRetry;
import 'waveform_reveal.dart';

const _rate = 48000.0;
const _overviewLevel = 11;

typedef WaveTileKey = ({int level, int index});
typedef WaveTileRead = Future<BridgeAudioPeaks> Function(
    double start, double end, int buckets);

double _columnSeconds(int level) => math.pow(2, level) / _rate;

// A tile stays wide enough to amortize a bridge call. At multi-hour fit
// zoom, subdivide again so a single obsolete read holds up the next viewport
// for at most a few dozen seconds of source audio on typical recordings.
int _tileColumns(int level) {
  if (level >= 19) return 8;
  if (level == 18) return 16;
  return 256 >> (level - _overviewLevel).clamp(0, 3);
}
double _tileSpan(int level) => _tileColumns(level) * _columnSeconds(level);

/// Tile coordinates stay fixed on the clip clock when the viewport moves.
class CutWaveView {
  final double duration;
  final double start;
  final double end;
  final double secondsPerPixel;
  final int level;
  final int first;
  final int last;

  CutWaveView._(this.duration, this.start, this.end, this.secondsPerPixel,
      this.level, this.first, this.last);

  factory CutWaveView(
      double start, double end, double secondsPerPixel, double duration) {
    final level =
        (math.log(secondsPerPixel * _rate) / math.ln2).floor().clamp(0, 40);
    final span = _tileSpan(level);
    return CutWaveView._(
        duration,
        start.clamp(0.0, duration),
        end.clamp(0.0, duration),
        secondsPerPixel,
        level,
        (start.clamp(0.0, duration) / span).floor(),
        (end.clamp(0.0, duration) / span).ceil() - 1);
  }

  Iterable<WaveTileKey> get tiles sync* {
    for (var index = first; index <= last; index++) {
      yield (level: level, index: index);
    }
  }

  (double, double, int) window(WaveTileKey key) {
    final column = _columnSeconds(key.level);
    final span = _tileSpan(key.level);
    final start = key.index * span;
    final end = math.min(duration, start + span);
    return (start, end, ((end - start) / column).ceil().clamp(1, _tileColumns(key.level)));
  }
}

typedef _WaveShapes = ({Path peaks, Path energy, Path? signal});

/// Trace the real peak and energy envelopes. A settled tile uses unit
/// coordinates. The moving edge only traces the columns it is passing.
_WaveShapes _traceChannel(BridgeAudioPeaks data, int channel, bool samples,
    int first, int end, double Function(int boundary) xAt,
    double Function(double x, double level) yAt) {
  final offset = channel * data.bands * data.buckets * 3;
  final peaks = Path();
  final energy = Path();
  final signal = samples ? Path() : null;
  // A fixed fourth-root scale keeps quiet sound readable at every zoom.
  double level(double v) => -v.sign * math.sqrt(math.sqrt(v.abs()));
  for (var i = first; i < end; i++) {
    final v = offset + i * 3;
    final left = xAt(i), right = xAt(i + 1);
    final lo = data.values[v], hi = data.values[v + 1];
    if (signal != null) {
      final mid = (left + right) * .5;
      final sample = level((lo + hi) * .5);
      if (i == first) {
        final x = i == 0 ? left : mid;
        signal.moveTo(x, yAt(x, sample));
      }
      signal.lineTo(mid, yAt(mid, sample));
      if (i == data.buckets - 1) signal.lineTo(right, yAt(right, sample));
      continue;
    }
    final y = level(hi);
    final rms = level(data.values[v + 2].clamp(lo, hi));
    if (i == first) {
      peaks.moveTo(left, yAt(left, y));
      energy.moveTo(left, yAt(left, rms));
    } else {
      peaks.lineTo(left, yAt(left, y));
      energy.lineTo(left, yAt(left, rms));
    }
    peaks.lineTo(right, yAt(right, y));
    energy.lineTo(right, yAt(right, rms));
  }
  if (signal == null) {
    for (var i = end - 1; i >= first; i--) {
      final v = offset + i * 3;
      final left = xAt(i), right = xAt(i + 1);
      final lo = data.values[v], hi = data.values[v + 1];
      final y = level(lo);
      final rms = level((-data.values[v + 2]).clamp(lo, hi));
      peaks.lineTo(right, yAt(right, y));
      peaks.lineTo(left, yAt(left, y));
      energy.lineTo(right, yAt(right, rms));
      energy.lineTo(left, yAt(left, rms));
    }
    peaks.close();
    energy.close();
  }
  return (peaks: peaks, energy: energy, signal: signal);
}

void _drawChannel(Canvas canvas, _WaveShapes shapes, Paint outline, Paint core) {
  if (shapes.signal case final signal?) {
    core.style = PaintingStyle.stroke;
    core.strokeWidth = 0;
    canvas.drawPath(signal, core);
    core.style = PaintingStyle.fill;
  } else {
    canvas.drawPath(shapes.peaks, outline);
    canvas.drawPath(shapes.energy, core);
  }
}

/// Finished paths are shared between the track and its picture strip.
class CutWaveTile {
  final double start;
  final double end;
  final channels = <_WaveShapes>[];
  final int cost;
  CutWaveTile(this.start, this.end, BridgeAudioPeaks data, {required bool samples})
      : cost = 32 + data.buckets * data.channels {
    final n = data.buckets;
    if (n <= 0 || data.bands < 1 ||
        data.values.length < data.channels * data.bands * n * 3) {
      return;
    }
    for (var c = 0; c < data.channels; c++) {
      channels.add(_traceChannel(data, c, samples, 0, n, (i) => i / n, (_, y) => y));
    }
  }
}

class _ClipTiles {
  final Object content;
  final ready = <WaveTileKey, CutWaveTile>{};
  _Read? overviewRead;
  int nextOverview = 0;
  int overviewLevel = _overviewLevel;
  bool hasData = false;
  final levels = <int>{};
  String row;
  CutWaveView? view;
  Set<WaveTileKey> missing = {};
  List<MapEntry<WaveTileKey, CutWaveTile>>? fallback;

  _ClipTiles(this.content, this.row);

  // Tiles at one level are consecutive, so full coverage can be checked with
  // indexed lookups. Skip a finer level when it cannot possibly span the view.
  List<MapEntry<WaveTileKey, CutWaveTile>>? covering(CutWaveView v) {
    final candidates = levels.where((level) => level != v.level).toList()
      ..sort((a, b) => (a - v.level).abs().compareTo((b - v.level).abs()));
    for (final level in candidates) {
      final span = _tileSpan(level);
      final first = (v.start / span).floor();
      final stop = (v.end / span).ceil();
      if (stop - first > ready.length) continue;
      final result = <MapEntry<WaveTileKey, CutWaveTile>>[];
      for (var i = first; i < stop; i++) {
        final key = (level: level, index: i);
        final tile = ready[key];
        if (tile == null || tile.channels.isEmpty) break;
        result.add(MapEntry(key, tile));
      }
      if (result.isNotEmpty && result.length == stop - first) return result;
    }
    return null;
  }

  bool contains(double start, double end) {
    final v = view;
    return v != null && start >= v.start - v.secondsPerPixel &&
        end <= v.end + v.secondsPerPixel;
  }

  Iterable<MapEntry<WaveTileKey, CutWaveTile>> drawing(double start, double end) {
    final v = view;
    if (v != null && contains(start, end)) {
      if (fallback case final held?) return held;
      if (missing.isEmpty) {
        return v.tiles.map((key) => MapEntry(key, ready[key]!));
      }
    }
    // While the initial overview is arriving, include partially covered
    // levels too. Give current detail first choice for each uncovered span.
    return ready.entries.where((e) => e.value.end > start && e.value.start < end)
        .toList()..sort((a, b) {
          final exactA = a.key.level == v?.level, exactB = b.key.level == v?.level;
          if (exactA != exactB) return exactA ? -1 : 1;
          final byLevel = a.key.level.compareTo(b.key.level);
          return byLevel != 0 ? byLevel : a.key.index.compareTo(b.key.index);
        });
  }

}

typedef _Job = ({String id, _ClipTiles clip, WaveTileKey key});
typedef _Read = ({CutWaveView view, WaveTileRead fetch, bool retryEmpty});

/// Reads can finish out of order. Give each newly contiguous tile a place
/// along one sweep, and let its trailing edge finish while the next begins.
class _ClipBuild {
  final CutWaveView view;
  final String row;
  final starts = <WaveTileKey, double>{};
  final source = <WaveTileKey, BridgeAudioPeaks>{};
  late int next = view.first;
  late final double speed = wavePixelsPerMs * view.secondsPerPixel;
  late final double feather = waveFeatherPixels * view.secondsPerPixel;
  double scheduledUntil = 0;
  double lastFrame = 0;

  _ClipBuild(this.view, this.row);

  bool matches(CutWaveView other) =>
      view.level == other.level && view.first == other.first && view.last == other.last &&
      (view.start - other.start).abs() < .5 * view.secondsPerPixel &&
      (view.end - other.end).abs() < .5 * view.secondsPerPixel &&
      (view.secondsPerPixel / other.secondsPerPixel - 1).abs() < .0005;

  void advance(_ClipTiles clip, double now) {
    while (next <= view.last) {
      final key = (level: view.level, index: next);
      final tile = clip.ready[key];
      if (tile == null) break;
      next++;
      if (tile.channels.isEmpty) continue;
      final lo = math.max(view.start, tile.start);
      final hi = math.min(view.end, tile.end);
      final begin = math.max(now, scheduledUntil);
      starts[key] = begin;
      scheduledUntil = begin + (hi - lo) / speed;
      lastFrame = scheduledUntil + feather / speed;
    }
  }
}

class _WaveRow extends ChangeNotifier {
  bool get attached => hasListeners;
  void repaint() => notifyListeners();
}

class CutWaveforms extends ChangeNotifier {
  final _builds = <String, _ClipBuild>{};
  final _rowTicks = <String, _WaveRow>{};
  Ticker? _ticker;
  double _clock = 0;
  double _previousElapsed = 0;
  bool _animate = true;

  CutWaveforms({TickerProvider? vsync}) {
    _ticker = vsync?.createTicker(_tick);
  }

  Listenable animationFor(String row) => _rowTicks.putIfAbsent(row, _WaveRow.new);

  set animate(bool value) {
    _animate = value;
    if (value || _builds.isEmpty) return;
    final rows = _builds.values.map((b) => b.row).toSet();
    _builds.clear();
    _ticker?.stop();
    for (final row in rows) {
      _rowTicks[row]?.repaint();
    }
    notifyListeners();
  }

  void _tick(Duration elapsed) {
    final rows = {for (final b in _builds.values) if (b.lastFrame > _clock) b.row};
    final now = elapsed.inMicroseconds / 1000;
    // A delayed UI frame must not consume the entire vertical rise at once.
    _clock += (now - _previousElapsed).clamp(0.0, 40.0);
    _previousElapsed = now;
    _builds.removeWhere((_, b) => b.next > b.view.last && _clock >= b.lastFrame);
    if (!_builds.values.any((b) => b.lastFrame > _clock)) _ticker?.stop();
    for (final row in rows) {
      _rowTicks[row]?.repaint();
    }
  }

  final _clips = <String, _ClipTiles>{};
  final _pending = <_Job, _Read>{};
  final _running = <_Job>{};
  final _warmQueue = <String>{};
  bool _playing = false;
  set playing(bool value) {
    if (_playing == value) return;
    _playing = value;
    if (!value) _pump();
  }
  _Job? _warming;
  final _retries = <_Job, int>{};
  final _timers = <_Job, Timer>{};
  final _lru = <_Job>{};
  final _visible = <String, Set<WaveTileKey>>{};
  int _cost = 0;
  static const _budget = 384 * (32 + 2 * 256);
  bool _disposed = false;

  bool hasSound(String id) =>
      _clips[id]?.ready.values.any((tile) => tile.channels.isNotEmpty) ?? false;

  void want(String id, Object content, CutWaveView view, WaveTileRead fetch,
      {String? row, bool retryEmpty = false, bool warmOverview = false, bool navigating = false}) {
    var clip = _clips[id];
    if (clip == null || clip.content != content) {
      final newClip = clip == null;
      _forget(id);
      clip = _clips[id] = _ClipTiles(content, row ?? id);
      if (newClip && _animate && _ticker != null && view.end > view.start) {
        _builds[id] = _ClipBuild(view, row ?? id);
      }
    } else if (_builds[id] case final build? when !build.matches(view)) {
      if (clip.ready.isEmpty && !navigating && view.end > view.start) {
        _builds[id] = _ClipBuild(view, row ?? id);
      } else {
        _builds.remove(id);
      }
    }
    clip.row = row ?? id;
    final previous = clip.view;
    final changed = previous == null || previous.level != view.level ||
        previous.first != view.first || previous.last != view.last ||
        previous.start != view.start || previous.end != view.end;
    clip.view = view;
    final keys = view.tiles.toSet();
    if (changed) {
      clip.missing = {for (final key in keys) if (clip.ready[key]?.channels.isEmpty ?? true) key};
      clip.fallback = clip.missing.isEmpty ? null : clip.covering(view);
    }
    final defer = navigating && clip.fallback != null;
    _visible[id] = keys;
    _pending.removeWhere((job, _) => job.id == id && (defer || !keys.contains(job.key)));
    for (final key in keys) {
      final job = (id: id, clip: clip, key: key);
      if (clip.ready.containsKey(key)) {
        _lru.remove(job);
        _lru.add(job);
      } else if (!defer && !_running.contains(job) && !_timers.containsKey(job)) {
        _pending[job] = (view: view, fetch: fetch, retryEmpty: retryEmpty);
      }
    }
    // Once the viewport is served, walk the clip once in short, low-priority
    // reads. The decoder indexes each source page at its full peak resolution.
    // These small drawings also give a distant pan immediate coverage.
    if (!warmOverview || navigating || keys.isEmpty) {
      clip.overviewRead = null;
      _warmQueue.remove(id);
      return;
    }
    clip.overviewLevel = (math.log(view.duration * _rate / 1400) / math.ln2)
        .floor().clamp(_overviewLevel, 19);
    clip.overviewRead = (view: view, fetch: fetch, retryEmpty: false);
    if (clip.hasData) _warmQueue.add(id);
  }

  void keep(Set<String> visible) {
    _builds.removeWhere((id, _) => !visible.contains(id));
    _rowTicks.removeWhere((_, row) => !row.attached);
    if (_builds.isEmpty) _ticker?.stop();
    _visible.removeWhere((id, _) {
      if (visible.contains(id)) return false;
      _clips[id]?.overviewRead = null;
      _clips[id]?.view = null;
      _clips[id]?.fallback = null;
      return true;
    });
    _warmQueue.removeWhere((id) => !visible.contains(id));
    _pending.removeWhere((job, _) => !visible.contains(job.id));
    _clips
        .removeWhere((id, clip) => !visible.contains(id) && clip.ready.isEmpty);
    _trim();
    _pump();
  }

  void _forget(String id) {
    _builds.remove(id);
    _clips.remove(id);
    _warmQueue.remove(id);
    _pending.removeWhere((job, _) => job.id == id);
    _lru.removeWhere((job) {
      if (job.id != id) return false;
      _cost -= job.clip.ready[job.key]!.cost;
      return true;
    });
  }

  void _trim() {
    if (_cost <= _budget) return;
    for (final job in _lru.toList()) {
      if (_visible[job.id]?.contains(job.key) ?? false) continue;
      _cost -= job.clip.ready.remove(job.key)!.cost;
      _lru.remove(job);
      if (job.clip.ready.isEmpty && !_visible.containsKey(job.id)) {
        _clips.remove(job.id);
      }
      if (_cost <= _budget) break;
    }
  }

  (_Job, _Read)? _nextOverview() {
    while (_warmQueue.isNotEmpty) {
      final id = _warmQueue.first;
      _warmQueue.remove(id);
      final clip = _clips[id];
      final read = clip?.overviewRead;
      if (clip == null || read == null) continue;
      final count = (read.view.duration / _tileSpan(clip.overviewLevel)).ceil();
      while (clip.nextOverview < count) {
        final key = (level: clip.overviewLevel, index: clip.nextOverview++);
        final job = (id: id, clip: clip, key: key);
        if (clip.ready.containsKey(key) || _running.contains(job)) continue;
        if (clip.nextOverview < count) _warmQueue.add(id);
        return (job, read);
      }
    }
    return null;
  }

  void _pump() {
    while (!_disposed && _running.length < 2) {
      final _Job job;
      final _Read read;
      if (_pending.isNotEmpty) {
        job = _pending.keys.first;
        read = _pending.remove(job)!;
      } else {
        if (_warming != null || _playing) return;
        final next = _nextOverview();
        if (next == null) return;
        (job, read) = next;
        _warming = job;
      }
      _running.add(job);
      _load(job, read);
    }
  }

  Future<void> _load(_Job job, _Read read) async {
    try {
      final (start, end, buckets) = read.view.window(job.key);
      final data = await read.fetch(start, end, buckets);
      if (_disposed || !identical(_clips[job.id], job.clip)) return;
      if (read.retryEmpty &&
          data.buckets == 0 &&
          (_retries[job] ?? 0) < 12 &&
          (_visible[job.id]?.contains(job.key) ?? false)) {
        _retries[job] = (_retries[job] ?? 0) + 1;
        _timers[job] = Timer(waveMixRetry(_retries[job]!), () {
          _timers.remove(job);
          if (!identical(_clips[job.id], job.clip) ||
              !(_visible[job.id]?.contains(job.key) ?? false)) {
            _retries.remove(job);
            return;
          }
          _pending[job] = read;
          _pump();
        });
        return;
      }
      _retries.remove(job);
      final tile = CutWaveTile(start, end, data, samples: job.key.level == 0);
      if (!job.clip.hasData && tile.channels.isNotEmpty) {
        job.clip.hasData = true;
        if (job.clip.overviewRead != null) _warmQueue.add(job.id);
      }
      job.clip.ready[job.key] = tile;
      job.clip.levels.add(job.key.level);
      _cost += tile.cost;
      final current = tile.channels.isNotEmpty && job.clip.missing.remove(job.key);
      if (job.clip.missing.isEmpty) job.clip.fallback = null;
      _lru.add(job);
      _trim();
      final build = _builds[job.id];
      if (build != null && job.key.level == build.view.level) {
        build.source[job.key] = data;
        build.advance(job.clip, _clock);
        if (build.next > build.view.last && build.lastFrame <= _clock) {
          _builds.remove(job.id);
        } else if (build.lastFrame > _clock && !_ticker!.isActive) {
          _previousElapsed = 0;
          _ticker!.start();
        }
      }
      final view = job.clip.view;
      if (view != null && job.clip.fallback == null &&
          (current || (job.clip.missing.isNotEmpty && start < view.end && end > view.start))) {
        _rowTicks[job.clip.row]?.repaint();
        notifyListeners();
      }
    } catch (_) {
      if (!_disposed && identical(_clips[job.id], job.clip) && _builds.remove(job.id) != null) {
        _rowTicks[job.clip.row]?.repaint();
        notifyListeners();
      }
      // A relink or a later viewport request can retry a failed read.
    } finally {
      _running.remove(job);
      if (_warming == job) _warming = null;
      _pump();
    }
  }

  /// Paint the most detailed available coverage behind missing tiles. Exact
  /// target tiles win; each piece of the viewport is painted once.
  void paint(Canvas canvas, String id, Rect box, double left, double right,
      double secondsPerPixel, double slip, double gainDb, Color ink) {
    final clip = _clips[id];
    if (clip == null ||
        clip.ready.isEmpty ||
        right <= left ||
        box.height <= 1) {
      return;
    }
    final start = (left - box.left) * secondsPerPixel + slip;
    final end = (right - box.left) * secondsPerPixel + slip;
    final visible = clip.drawing(start, end);
    final singleLevel = clip.levels.length == 1 || (clip.contains(start, end) &&
        (clip.fallback != null || clip.missing.isEmpty));
    final build = _builds[id];
    final gain = math.pow(10, gainDb / 80).toDouble();
    var gaps = [(start, end)];
    final outline = Paint()..color = ink.withValues(alpha: 0.65);
    final core = Paint()..color = ink;
    for (final entry in visible) {
      final tile = entry.value;
      if (tile.channels.isEmpty) continue;
      final begin = build?.starts[entry.key];
      if (build != null && (begin == null || begin > _clock)) continue;
      final remaining = <(double, double)>[];
      for (final (lo, hi) in gaps) {
        final a = math.max(lo, tile.start);
        final b = math.min(hi, tile.end);
        if (a >= b) {
          remaining.add((lo, hi));
          continue;
        }
        if (!singleLevel) {
          if (a > lo) remaining.add((lo, a));
          if (b < hi) remaining.add((b, hi));
        }
        double x(double t) => box.left + (t - slip) / secondsPerPixel;
        // A picture strip often has fewer than ten pixels per channel. Let
        // both sides draw into one envelope there, preserving a peak on either.
        final separate = box.height >= 36;
        final h = separate ? box.height / tile.channels.length : box.height;
        final left = x(a), right = x(b);
        final tileLeft = x(tile.start);
        final tileWidth = (tile.end - tile.start) / secondsPerPixel;
        Wavefront? front;
        if (build != null) {
          final head = x(math.max(tile.start, build.view.start) +
              (_clock - begin!) * build.speed);
          if (head <= left) continue;
          final feather = build.feather / secondsPerPixel;
          if (head - feather < right) front = Wavefront(head, feather);
        }
        final settled = front == null ? right : math.min(right, front.tail);
        for (var c = 0; c < tile.channels.length; c++) {
          final top = box.top + (separate ? c * h : 0);
          final centre = top + h / 2;
          final amplitude = gain * h * .47;
          if (settled > left) {
            canvas.save();
            canvas.clipRect(Rect.fromLTRB(left, top, settled, top + h),
                doAntiAlias: front == null);
            canvas.translate(tileLeft, centre);
            canvas.scale(tileWidth, amplitude);
            _drawChannel(canvas, tile.channels[c], outline, core);
            canvas.restore();
          }
          final edge = front;
          if (edge == null) continue;
          final data = build!.source[entry.key]!;
          final lo = math.max(left, edge.tail), hi = math.min(right, edge.head);
          final step = tileWidth / data.buckets;
          final samples = tile.channels[c].signal != null;
          // A sample line interpolates between adjacent bucket centres.
          final pad = samples ? 1 : 0;
          final first = (((lo - tileLeft) / step).floor() - pad).clamp(0, data.buckets - 1);
          final end = (((hi - tileLeft) / step).ceil() + pad).clamp(first + 1, data.buckets);
          final anchor = top + h * .86;
          final shapes = _traceChannel(data, c, samples, first, end,
              (i) => tileLeft + i * step,
              (x, y) => anchor + (centre + amplitude * y - anchor) * edge.growthAt(x));
          canvas.save();
          canvas.clipRect(Rect.fromLTRB(lo, top, hi, top + h), doAntiAlias: false);
          _drawChannel(canvas, shapes, edge.ink(outline.color), edge.ink(ink));
          canvas.restore();
        }
      }
      if (!singleLevel) {
        gaps = remaining;
        if (gaps.isEmpty) break;
      }
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _ticker?.dispose();
    _builds.clear();
    for (final row in _rowTicks.values) {
      row.dispose();
    }
    _rowTicks.clear();
    for (final timer in _timers.values) {
      timer.cancel();
    }
    _timers.clear();
    _retries.clear();
    _clips.clear();
    _pending.clear();
    _warmQueue.clear();
    _visible.clear();
    _lru.clear();
    super.dispose();
  }
}
