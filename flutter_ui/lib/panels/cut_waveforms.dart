import 'dart:async';
import 'dart:math' as math;
import 'dart:ui';

import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'waveform_frb.dart' show waveMixRetry;

const _columns = 256;
const _rate = 48000.0;

typedef WaveTileKey = ({int level, int index});
typedef WaveTileRead = Future<BridgeAudioPeaks> Function(
    double start, double end, int buckets);

double _columnSeconds(int level) => math.pow(2, level) / _rate;

/// Tile coordinates stay fixed on the clip clock when the viewport moves.
class CutWaveView {
  final double duration;
  final int level;
  final int first;
  final int last;

  CutWaveView._(this.duration, this.level, this.first, this.last);

  factory CutWaveView(
      double start, double end, double secondsPerPixel, double duration) {
    final level =
        (math.log(secondsPerPixel * _rate) / math.ln2).floor().clamp(0, 40);
    final span = _columns * _columnSeconds(level);
    return CutWaveView._(
        duration,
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
    final start = key.index * _columns * column;
    final end = math.min(duration, start + _columns * column);
    return (start, end, ((end - start) / column).ceil().clamp(1, _columns));
  }
}

/// Geometry is made once when a tile arrives. Both tracks and picture strips
/// can repaint it at a different scale or gain without walking its samples.
class CutWaveTile {
  final double start;
  final double end;
  final List<({Path peaks, Path energy, Path? signal})> channels;
  CutWaveTile(this.start, this.end, BridgeAudioPeaks data,
      {required bool samples})
      : channels = [] {
    final n = data.buckets;
    if (n <= 0 ||
        data.bands < 1 ||
        data.values.length < data.channels * data.bands * n * 3) {
      return;
    }
    // A fourth-root amplitude scale reserves twelve percent of each side for
    // a -72 dBFS signal. The scale is fixed across tiles and clips, so scroll
    // and zoom never change the apparent level of a quiet recording.
    double level(double v) => v.sign * math.sqrt(math.sqrt(v.abs()));
    for (var ch = 0; ch < data.channels; ch++) {
      final offset = ch * data.bands * n * 3;
      final peaks = Path();
      final energy = Path();
      final signal = samples ? Path() : null;
      // A column holds the extrema of its whole interval, including impulses.
      // Step boundaries meet the next tile exactly.
      for (var i = 0; i < n; i++) {
        final v = offset + i * 3;
        final y = -level(data.values[v + 1]);
        final rms = -level(
            data.values[v + 2].clamp(data.values[v], data.values[v + 1]));
        if (signal != null) {
          final sample = -level((data.values[v] + data.values[v + 1]) / 2);
          if (i == 0) signal.moveTo(0, sample);
          signal.lineTo((i + 0.5) / n, sample);
          if (i == n - 1) signal.lineTo(1, sample);
        }
        if (i == 0) {
          peaks.moveTo(0, y);
          energy.moveTo(0, rms);
        } else {
          peaks.lineTo(i / n, y);
          energy.lineTo(i / n, rms);
        }
        peaks.lineTo((i + 1) / n, y);
        energy.lineTo((i + 1) / n, rms);
      }
      for (var i = n - 1; i >= 0; i--) {
        final v = offset + i * 3;
        final y = -level(data.values[v]);
        final rms = -level(
            (-data.values[v + 2]).clamp(data.values[v], data.values[v + 1]));
        peaks.lineTo((i + 1) / n, y);
        peaks.lineTo(i / n, y);
        energy.lineTo((i + 1) / n, rms);
        energy.lineTo(i / n, rms);
      }
      channels.add(
          (peaks: peaks..close(), energy: energy..close(), signal: signal));
    }
  }
}

class _ClipTiles {
  final Object content;
  final ready = <WaveTileKey, CutWaveTile>{};
  final overview = <WaveTileKey>{};
  _ClipTiles(this.content);
}

typedef _Job = ({String id, _ClipTiles clip, WaveTileKey key});
typedef _Read = ({CutWaveView view, WaveTileRead fetch, bool retryEmpty});

class CutWaveforms extends ChangeNotifier {
  final _clips = <String, _ClipTiles>{};
  final _pending = <_Job, _Read>{};
  final _running = <_Job>{};
  final _ahead = <_Job, _Read>{};
  _Job? _warming;
  final _retries = <_Job, int>{};
  final _timers = <_Job, Timer>{};
  final _lru = <_Job>{};
  final _visible = <String, Set<WaveTileKey>>{};
  bool _disposed = false;

  bool hasSound(String id) =>
      _clips[id]?.ready.values.any((tile) => tile.channels.isNotEmpty) ?? false;

  void want(String id, Object content, CutWaveView view, WaveTileRead fetch,
      {bool retryEmpty = false, bool warmOverview = false}) {
    var clip = _clips[id];
    if (clip == null || clip.content != content) {
      _forget(id);
      clip = _clips[id] = _ClipTiles(content);
    }
    final keys = view.tiles.toSet();
    _visible[id] = keys;
    _pending.removeWhere((job, _) => job.id == id && !keys.contains(job.key));
    for (final key in keys) {
      final job = (id: id, clip: clip, key: key);
      _ahead.remove(job);
      if (clip.ready.containsKey(key)) {
        _lru.remove(job);
        _lru.add(job);
      } else if (!_running.contains(job) && !_timers.containsKey(job)) {
        _pending[job] = (view: view, fetch: fetch, retryEmpty: retryEmpty);
      }
    }
    if (!warmOverview || keys.isEmpty) return;
    // For ordinary clips fill a low-resolution overview in short reads so a
    // jump to another part can immediately reuse its shape. On long media
    // speculate only beside the viewport, with the same bound on each read.
    const overviewLevel = 11;
    final span = _columns * _columnSeconds(overviewLevel);
    final count = (view.duration / span).ceil();
    final indices = count <= 32
        ? Iterable<int>.generate(count)
        : [
            (view.first * _columns * _columnSeconds(view.level) / span).floor() - 1,
            ((view.last + 1) * _columns * _columnSeconds(view.level) / span).ceil(),
          ];
    final wanted = <WaveTileKey>{
      for (final index in indices)
        if (index >= 0 && index < count) (level: overviewLevel, index: index),
    };
    _ahead.removeWhere((job, _) => job.id == id && !wanted.contains(job.key));
    for (final key in wanted) {
      final job = (id: id, clip: clip, key: key);
      if (!clip.overview.contains(key) && !clip.ready.containsKey(key) && !_running.contains(job) &&
          !_pending.containsKey(job)) {
        _ahead[job] = (view: view, fetch: fetch, retryEmpty: false);
      }
    }

  }

  void keep(Set<String> visible) {
    _visible.removeWhere((id, _) => !visible.contains(id));
    _ahead.removeWhere((job, _) => !visible.contains(job.id));
    _pending.removeWhere((job, _) => !visible.contains(job.id));
    _clips
        .removeWhere((id, clip) => !visible.contains(id) && clip.ready.isEmpty);
    _trim();
    _pump();
  }

  void _forget(String id) {
    _clips.remove(id);
    _ahead.removeWhere((job, _) => job.id == id);
    _pending.removeWhere((job, _) => job.id == id);
    _lru.removeWhere((job) => job.id == id);
  }

  void _trim() {
    if (_lru.length <= 384) return;
    for (final job in _lru.toList()) {
      if (_visible[job.id]?.contains(job.key) ?? false) continue;
      job.clip.ready.remove(job.key);
      _lru.remove(job);
      if (job.clip.ready.isEmpty && !_visible.containsKey(job.id)) {
        _clips.remove(job.id);
      }
      if (_lru.length <= 384) break;
    }
  }

  void _pump() {
    while (!_disposed && _running.length < 2) {
      final background = _pending.isEmpty;
      if (background && (_warming != null || _ahead.isEmpty)) return;
      final queue = background ? _ahead : _pending;
      final job = queue.keys.first;
      final read = queue.remove(job)!;
      if (background) _warming = job;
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
      if (_warming == job && read.view.duration <= 32 * _columns * _columnSeconds(11)) {
        job.clip.overview.add(job.key);
      }
      job.clip.ready[job.key] =
          CutWaveTile(start, end, data, samples: job.key.level == 0);
      _lru.add(job);
      _trim();
      final visible = _visible[job.id];
      if (visible != null && visible.any((key) {
        final span = _columns * _columnSeconds(key.level);
        return start < (key.index + 1) * span && end > key.index * span;
      })) {
        notifyListeners();
      }
    } catch (_) {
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
    final visible = clip.ready.entries
        .where((e) => e.value.end > start && e.value.start < end)
        .toList();
    final wanted = _visible[id];
    visible.sort((a, b) {
      final exactA = wanted?.contains(a.key) ?? false;
      final exactB = wanted?.contains(b.key) ?? false;
      if (exactA != exactB) return exactA ? -1 : 1;
      return a.key.level.compareTo(b.key.level);
    });
    final gain = math.pow(10, gainDb / 80).toDouble();
    var gaps = [(start, end)];
    final outline = Paint()..color = ink.withValues(alpha: 0.65);
    final core = Paint()..color = ink;
    for (final entry in visible) {
      final tile = entry.value;
      if (tile.channels.isEmpty) continue;
      final remaining = <(double, double)>[];
      for (final (lo, hi) in gaps) {
        final a = math.max(lo, tile.start);
        final b = math.min(hi, tile.end);
        if (a >= b) {
          remaining.add((lo, hi));
          continue;
        }
        if (a > lo) remaining.add((lo, a));
        if (b < hi) remaining.add((b, hi));
        double x(double t) => box.left + (t - slip) / secondsPerPixel;
        // A picture strip often has fewer than ten pixels per channel. Let
        // both sides draw into one envelope there, preserving a peak on either.
        final separate = box.height >= 36;
        final h = separate ? box.height / tile.channels.length : box.height;
        for (var c = 0; c < tile.channels.length; c++) {
          final top = box.top + (separate ? c * h : 0);
          canvas.save();
          canvas.clipRect(Rect.fromLTRB(x(a), top, x(b), top + h));
          canvas.translate(x(tile.start), top + h / 2);
          canvas.scale(
              (tile.end - tile.start) / secondsPerPixel, gain * h * 0.47);
          final channel = tile.channels[c];
          if (channel.signal case final signal?) {
            canvas.drawPath(
                signal,
                Paint()
                  ..color = ink
                  ..style = PaintingStyle.stroke
                  ..strokeWidth = 0);
          } else {
            canvas.drawPath(channel.peaks, outline);
            canvas.drawPath(channel.energy, core);
          }
          canvas.restore();
        }
      }
      gaps = remaining;
      if (gaps.isEmpty) break;
    }
  }

  @override
  void dispose() {
    _disposed = true;
    for (final timer in _timers.values) {
      timer.cancel();
    }
    _timers.clear();
    _retries.clear();
    _clips.clear();
    _pending.clear();
    _ahead.clear();
    _visible.clear();
    _lru.clear();
    super.dispose();
  }
}
