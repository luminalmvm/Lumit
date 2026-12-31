import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui';

import 'package:flutter/scheduler.dart';
import 'package:flutter/foundation.dart'
    show ValueNotifier, Listenable, listEquals;
import '../src/rust/api/layer.dart';
import '../src/rust/api/footage/analysis.dart';
import '../theme/theme.dart' show WaveformColours;
import 'timeline_extras_frb.dart' show ShownTime;
import 'timeline_memory.dart';
import 'waveform_reveal.dart';
import 'waveform_frb.dart' show WaveformStyle, waveformAmplitude;

part 'source_wave_drawing.dart';

bool _validPlanes(int n) => n == 1 || n == 2 || n == 3 || n == 6;

const _rate = 48000;
const _block = 64;
const _cells = 2048;
const _group = 32;
const _indexPages = 8192;
typedef SourceWavePage = (BridgeAnalysisStatus, BridgeAudioPeaks?, bool);
typedef SourceWaveRead = Future<SourceWavePage> Function(
    int page, bool samples, bool background);

typedef SourceWaveQuery = Float32List Function(Float64List samples);
typedef SourceWaveIndex = ({int first, int last, SourceWaveQuery query});
typedef SourceWaveOpen = Future<SourceWaveIndex?> Function(int first, int last);
typedef _Extent = ({Object source, int first, int last, int bands});


extension on _Extent {
  int get pages => (last - first + 1) * bands;

  _Extent? union(_Extent next) {
    if (source != next.source || bands != next.bands ||
        first > next.last + 1 || last < next.first - 1) {
      return null;
    }
    return (source: source, bands: bands,
        first: math.min(first, next.first), last: math.max(last, next.last));
  }

  bool covers(_Extent other) =>
      source == other.source && bands == other.bands &&
      first <= other.first && last >= other.last;
}

typedef SourceWaveRestore = Future<(int, Uint8List)> Function(
    int page, int pages, bool background);

Future<SourceWavePage> mappedWavePage(int page, bool samples, double duration,
    Future<BridgeAudioPeaks> Function(double, double, int) read) async {
  final step = (samples ? 1 : _block) / _rate;
  final start = page * _cells * step;
  final stop = math.min(duration, start + _cells * step);
  final n = ((stop - start) / step).ceil().clamp(1, _cells);
  final data = await read(start, stop, n);
  if (data.buckets == 0) return (BridgeAnalysisStatus.pending, null, false);
  if (data.buckets == _cells) return (BridgeAnalysisStatus.ready, data, true);
  final planes = data.channels * data.bands;
  final values = Float32List(_cells * planes * 3);
  for (var c = 0; c < planes; c++) {
    final at = c * data.buckets * 3;
    values.setRange(
        c * _cells * 3, (c * _cells + data.buckets) * 3, data.values, at);
  }
  return (
    BridgeAnalysisStatus.ready,
    BridgeAudioPeaks(
        durationSeconds: duration,
        startSeconds: start,
        endSeconds: start + _cells * step,
        bands: data.bands,
        buckets: _cells,
        values: values,
        channels: data.channels),
    true
  );
}

typedef _Key = (Object, int, bool);

class SourceWaveStore implements TimelinePool {
  static final _sessions = Expando<SourceWaveStore>();
  static SourceWaveStore of(Object owner) =>
      _sessions[owner] ??= SourceWaveStore(TimelineMemory.of(owner));
  final TimelineMemory _memory;
  SourceWaveStore([TimelineMemory? memory])
      : _memory = memory ?? TimelineMemory() {
    _memory.add(this);
  }
  final _pages = <_Key, _Page>{};
  final _reads = <_Key, Future<(BridgeAnalysisStatus, bool)>>{};
  final _silent = <Object>{};
  final _loaded = <Object, (int, int)>{};
  final _indexes = <_Extent, SourceWaveQuery>{};
  final _opening = <_Extent, Future<SourceWaveQuery?>>{};

  SourceWaveQuery? _query(_Extent extent) {
    final hit = _indexes[extent];
    if (hit != null) return hit;
    for (final entry in _indexes.entries) {
      if (entry.key.covers(extent)) return entry.value;
    }
    return null;
  }

  Future<SourceWaveQuery?> _open(_Extent extent, SourceWaveOpen open) =>
      _opening.putIfAbsent(extent, () async {
        try {
          final result = await open(extent.first, extent.last);
          if (result == null) return null;
          final loaded = (
            source: extent.source, bands: extent.bands,
            first: result.first, last: result.last,
          );
          if (_query(loaded) case final ready?) return ready;
          _indexes.removeWhere((key, _) => loaded.covers(key));
          _indexes[loaded] = result.query;
          var pages = _indexes.keys.fold(0, (n, key) => n + key.pages);
          while (_indexes.length > 1 && (_indexes.length > 8 || pages > _indexPages)) {
            final first = _indexes.keys.first;
            _indexes.remove(first);
            pages -= first.pages;
          }
          return result.query;
        } finally {
          _opening.remove(extent);
        }
      });

  @override
  int bytes = 0;

  bool hasSound(Object source) => _loaded.containsKey(source);
  bool _has(_Key key) => _silent.contains(key.$1) || _pages.containsKey(key);

  void _insert(_Key key, _Page page) {
    if (_pages.containsKey(key)) return;
    _pages[key] = page;
    bytes += page.bytes;
    _loaded[key.$1] = ((_loaded[key.$1]?.$1 ?? 0) + 1, page.planes);
    _memory.trim();
  }

  @override
  bool evict() {
    if (_pages.length < 2) return false;
    final first = _pages.keys.first;
    bytes -= _pages.remove(first)!.bytes;
    final (count, planes) = _loaded[first.$1]!;
    if (count == 1) {
      _loaded.remove(first.$1);
    } else {
      _loaded[first.$1] = (count - 1, planes);
    }
    return true;
  }

  Future<(BridgeAnalysisStatus, bool)> _read(
      _Key key, SourceWaveRead read, bool background) {
    return _reads.putIfAbsent(key, () async {
      try {
        final (status, peaks, built) = await read(key.$2, key.$3, background);
        if (status == BridgeAnalysisStatus.silent) _silent.add(key.$1);
        if (status != BridgeAnalysisStatus.ready) return (status, false);
        if (peaks == null ||
            peaks.buckets != _cells ||
            peaks.channels < 1 ||
            peaks.channels > 2 ||
            (peaks.bands != 1 && peaks.bands != 3) ||
            peaks.values.length != peaks.channels * peaks.bands * _cells * 3) {
          return (BridgeAnalysisStatus.failed, false);
        }
        _insert(key, _Page(peaks));
        return (status, built);
      } finally {
        _reads.remove(key);
      }
    });
  }
}

class _Page {
  late final Int16List values;
  late final Float64List groups, whole;
  final int planes;
  final double scale;
  int get bytes =>
      values.lengthInBytes + groups.lengthInBytes + whole.lengthInBytes;
  _Page(BridgeAudioPeaks peaks)
      : planes = peaks.channels * peaks.bands,
        scale = _scale(peaks.values) {
    values = Int16List(peaks.values.length);
    groups = Float64List(planes * (_cells ~/ _group) * 3);
    whole = Float64List(planes * 3);
    for (var c = 0; c < planes; c++) {
      final total = _Range();
      for (var g = 0; g < _cells ~/ _group; g++) {
        final group = _Range();
        for (var i = 0; i < _group; i++) {
          final at = ((c * _cells) + g * _group + i) * 3;
          for (var j = 0; j < 3; j++) {
            values[at + j] =
                (peaks.values[at + j] / scale).round().clamp(-32767, 32767);
          }
          _cell(group, at);
        }
        group.write(groups, (c * (_cells ~/ _group) + g) * 3);
        total.add(group.low, group.high, group.squares, _group);
      }
      total.write(whole, c * 3);
    }
  }

  _Page.cached(Uint8List bytes, int offset, this.planes, this.scale) {
    final groupsAt = offset + planes * _cells * 6;
    final wholeAt = groupsAt + planes * (_cells ~/ _group) * 24;
    values = Int16List.sublistView(bytes, offset, groupsAt);
    groups = Float64List.sublistView(bytes, groupsAt, wholeAt);
    whole = Float64List.sublistView(bytes, wholeAt, wholeAt + planes * 24);
  }

  static double _scale(Float32List values) {
    var peak = 1.0;
    for (final v in values) {
      if (v.abs() > peak) peak = v.abs();
    }
    return peak / 32767;
  }

  void _cell(_Range out, int at) {
    final rms = values[at + 2] * scale;
    out.add(values[at] * scale, values[at + 1] * scale, rms * rms, 1);
  }

  void range(_Range out, int channel, int a, int b) {
    final c = math.min(channel, planes - 1);
    if (a == 0 && b == _cells) {
      out.merge(whole, c * 3, _cells);
      return;
    }
    while (a < b) {
      if (a % _group == 0 && a + _group <= b) {
        out.merge(groups, (c * (_cells ~/ _group) + a ~/ _group) * 3, _group);
        a += _group;
      } else {
        _cell(out, (c * _cells + a) * 3);
        a++;
      }
    }
  }
}

class _Range {
  double low = double.infinity, high = double.negativeInfinity, squares = 0;
  int count = 0;
  void add(double lo, double hi, double sum, int n) {
    low = math.min(low, lo);
    high = math.max(high, hi);
    squares += sum;
    count += n;
  }

  void merge(Float64List values, int at, int n) =>
      add(values[at], values[at + 1], values[at + 2], n);
  void write(Float64List dest, int at) {
    dest[at] = low;
    dest[at + 1] = high;
    dest[at + 2] = squares;
  }
}

class _Window {
  final Object source;
  final String row;
  final double Function(double) time;
  final SourceWaveRead read;
  final Object mapping;
  final ({double start, double end, double step}) viewport;
  final _Extent? extent;
  final SourceWaveOpen? open;
  SourceWaveQuery? query;
  final List<(int, int, bool)> spans;
  _Window(this.source, this.row, this.time, this.read, this.spans, this.mapping,
      this.viewport, this.extent, this.open, this.query);

  bool includes(_Key key) =>
      source == key.$1 &&
      spans.any((span) =>
          span.$3 == key.$3 && span.$1 <= key.$2 && key.$2 <= span.$2);
}

class SourceWaveViews {
  final SourceWaveStore store;
  final Map<String, _Window> _views = {};
  final _queue = <_Key, (SourceWaveRead, bool)>{};
  final _running = <_Key>{};
  final _opening = <_Extent, Set<String>>{};
  final _pending = <(_Extent, SourceWaveOpen)>[];
  final _unavailable = <_Extent>{};
  final _newPeaks = <Object>{};
  final _failed = <_Key, DateTime>{};
  final _arrived = <_Key, double>{};
  final _dirty = <String>{};
  final _pictures = <String, _WaveDrawing>{};
  final _rows = <String, ValueNotifier<int>>{};
  Listenable animationFor(String row) =>
      _rows.putIfAbsent(row, () => ValueNotifier(0));
  final _retry = <Object, Timer>{};
  final _warm = <Object, (int, int, SourceWaveRead)>{};
  final _restore = <Object, (SourceWaveRestore, int)>{};
  bool _restoring = false;
  final _missing = <_Key>{};
  bool _requestsChanged = false;
  bool _paused = false;
  set paused(bool value) {
    if (_paused == value) return;
    _paused = value;
    if (!value) _pump();
  }

  late final Ticker _ticker;
  final Stopwatch _clock = Stopwatch()..start();
  bool animate = true, _disposed = false;
  SourceWaveViews(this.store, TickerProvider vsync) {
    _ticker = vsync.createTicker((_) {
      final now = _clock.elapsedMicroseconds / 1000;
      final animated = _arrived.keys.toList(growable: false);
      _arrived.removeWhere((_, at) => !animate || now - at >= waveRiseMs * 1.6);
      final rows = {..._dirty};
      _dirty.clear();
      if (animated.isNotEmpty) {
        for (final view in _views.values) {
          if (animated.any(view.includes)) rows.add(view.row);
        }
      }
      for (final r in rows) {
        final n = _rows[r];
        if (n != null) n.value++;
      }
      if (_arrived.isEmpty && _dirty.isEmpty) _ticker.stop();
    });
  }

  bool get isEmpty => _views.isEmpty;
  bool contains(String id) => _views.containsKey(id);
  Object? previewOf(String id) {
    final view = _views[id];
    return view?.query == null ? null : view!.source;
  }

  bool hasSound(String id) =>
      _views[id]?.query != null || store.hasSound(_views[id]?.source ?? id);

  void want(String id, String row, Object source, double Function(double) time,
      double start, double end, double secondsPerPixel, SourceWaveRead read,
      {Iterable<double> turns = const [],
      Object? mapping,
      int bands = 1,
      SourceWaveRestore? restore,
      SourceWaveOpen? open,
      (double, double)? sourceBounds,
      (double, double)? warm}) {
    if (restore != null) _restore[source] = (restore, 256 ~/ bands);
    if (warm != null && !_warm.containsKey(source)) {
      final (a, b) = warm;
      final lo = (math.min(a, b) * _rate / (_cells * _block))
          .floor()
          .clamp(0, 0x7fffffff);
      final hi = (math.max(a, b) * _rate / (_cells * _block)).ceil() - 1;
      _warm[source] = (lo, hi, read);
    }
    final points = [start, ...turns.where((v) => start < v && v < end), end]
      ..sort();
    final spans = <(int, int, bool)>[];
    for (var i = 1; i < points.length; i++) {
      final a = time(points[i - 1]) * _rate, b = time(points[i]) * _rate;
      if (!a.isFinite || !b.isFinite) continue;
      final lo = math.max(0.0, math.min(a, b)),
          hi = math.max(lo + 1, math.max(a, b));
      void add(int width, bool samples) =>
          spans.add(((lo / width).floor(), (hi / width).ceil() - 1, samples));
      add(_cells * _block, false);
      if ((b - a).abs() * secondsPerPixel <
          _block * (points[i] - points[i - 1])) {
        add(_cells, true);
      }
    }
    final old = _views[id];
    if (old == null || old.source != source || !listEquals(old.spans, spans)) {
      _requestsChanged = true;
    }
    final map = mapping ?? time(0);
    final viewport = (start: start, end: end, step: secondsPerPixel);
    final remapped = old?.source != source || old?.mapping != map;
    _Extent? extent;
    if (open != null && spans.isNotEmpty) {
      final bounds = sourceBounds ?? warm;
      final peaks = spans.where((s) => !s.$3);
      final lo = bounds == null
          ? peaks.map((s) => s.$1).reduce(math.min)
          : (math.min(bounds.$1, bounds.$2) * _rate / (_block * _cells))
              .floor();
      final hi = bounds == null
          ? peaks.map((s) => s.$2).reduce(math.max)
          : (math.max(bounds.$1, bounds.$2) * _rate / (_block * _cells))
                  .ceil() -
              1;
      if (hi >= lo && hi >= 0) {
        extent = (source: source, first: math.max(0, lo), last: hi, bands: bands);
      }
    }
    final query = extent == null
        ? null
        : (old?.extent == extent ? old?.query : null) ?? store._query(extent);
    if (remapped || old?.viewport != viewport || old?.query != query) {
      _dirty.add(row);
      if (!_ticker.isActive) _ticker.start();
    }
    final view = _views[id] = _Window(
        source, row, time, read, spans, map, viewport, extent, open, query);
    if (old?.extent != extent || old?.query != query) _requestsChanged = true;
    _prepare(id, view);
  }

  void _prepare(String id, _Window view) {
    final extent = view.extent, open = view.open;
    if (extent == null || open == null || view.query != null ||
        _unavailable.contains(extent)) {
      return;
    }
    final waiting = _opening[extent];
    if (waiting != null) {
      waiting.add(id);
      return;
    }
    _opening[extent] = {id};
    _pending.add((extent, open));
  }

  void _openPending() {
    var start = 0;
    while (start < _pending.length) {
      final (first, open) = _pending[start];
      var range = first;
      var end = start + 1;
      while (end < _pending.length) {
        final joined = range.union(_pending[end].$1);
        if (joined == null || joined.pages > _indexPages) break;
        range = joined;
        end++;
      }
      final parts = end == start + 1 ? null : _pending.sublist(start, end);
      _openRange(range, open, parts);
      start = end;
    }
    _pending.clear();
  }

  Future<void> _openRange(_Extent range, SourceWaveOpen open,
      [List<(_Extent, SourceWaveOpen)>? parts]) async {
    final query = await store._open(range, open)
        .onError((Object _, StackTrace __) => null);
    if (_disposed) return;
    if (parts == null) {
      _opened(range, query);
      return;
    }
    for (final (extent, read) in parts) {
      if (query == null && extent != range) {
        _openRange(extent, read);
      } else {
        _opened(extent, query);
      }
    }
  }

  void _opened(_Extent extent, SourceWaveQuery? query) {
    final waiting = _opening.remove(extent);
    if (_disposed || waiting == null) return;
    for (final id in waiting) {
      final view = _views[id];
      if (view == null || view.extent != extent || view.query != null) continue;
      if (query == null) {
        _unavailable.add(extent);
        _queuePages(view);
        continue;
      }
      view.query = query;
      _pictures.remove(id)?.clearPictures();
      _dirty.add(view.row);
    }
    if (query == null) _pump();
    if (_dirty.isNotEmpty && !_ticker.isActive) _ticker.start();
  }

  void forget(String id) {
    final old = _views.remove(id);
    if (old == null) return;
    _pictures.remove(id)?.clearPictures();
    _requestsChanged = true;
    _dirty.add(old.row);
    if (!_ticker.isActive) _ticker.start();
  }

  void keep(Set<String> visible) {
    _openPending();
    final before = _views.length;
    _views.removeWhere((id, _) => !visible.contains(id));
    if (_unavailable.isNotEmpty) {
      final visibleExtents = {for (final view in _views.values) view.extent};
      _unavailable.removeWhere((extent) => !visibleExtents.contains(extent));
    }
    if (!_requestsChanged && before == _views.length) return;
    _requestsChanged = false;
    _pictures.removeWhere((id, cached) {
      if (visible.contains(id)) return false;
      cached.clearPictures();
      return true;
    });
    final sources = {for (final v in _views.values) v.source};
    _warm.removeWhere((source, _) => !sources.contains(source));
    _newPeaks.removeWhere((source) => !sources.contains(source));
    _restore.removeWhere((source, _) => !sources.contains(source));
    _missing.removeWhere((key) => !sources.contains(key.$1));
    _failed.removeWhere((key, _) => !sources.contains(key.$1));
    _queue.clear();
    for (final view in _views.values) {
      _queuePages(view);
    }
    _pump();
  }

  void _queuePages(_Window v) {
    if (store._silent.contains(v.source)) return;
    for (final (first, last, samples) in v.spans) {
      if (!samples && (v.query != null || _opening.containsKey(v.extent))) {
        continue;
      }
      for (var i = first; i <= last; i++) {
        final key = (v.source, i, samples);
        if (!store._has(key) && !_running.contains(key)) {
          _queue[key] = (v.read, false);
        }
      }
    }
  }

  void keepRow(String row, Set<String> visible) {
    if (_disposed) return;
    keep({
      ...visible,
      for (final entry in _views.entries)
        if (entry.value.row != row) entry.key,
    });
  }

  Future<void> _restoreRun(
      _Key key, int pages, bool background, SourceWaveRestore read) async {
    _restoring = true;
    final (source, first, _) = key;
    try {
      final (count, bytes) = await read(first, pages, background);
      if (_disposed) return;
      if (count < 0 || count > pages) throw const FormatException();
      if (background) {
        final warm = _warm[source];
        if (warm != null && warm.$1 == first) {
          _warm[source] = (first + count, warm.$2, warm.$3);
        }
      } else {
        final header = ByteData.sublistView(bytes);
        var offset = 0;
        for (var i = 0; i < count; i++) {
          final planes = header.getUint32(offset, Endian.little);
          if (!_validPlanes(planes)) throw const FormatException();
          final page = _Page.cached(bytes, offset + 8, planes,
              header.getFloat32(offset + 4, Endian.little) / 32767);
          final at = (source, first + i, false);
          store._insert(at, page);
          _queue.remove(at);
          offset += 8 + page.bytes;
        }
        if (count > 0) {
          for (final entry in _views.entries) {
            final view = entry.value;
            if (view.source == source &&
                view.spans.any(
                    (s) => !s.$3 && s.$1 < first + count && s.$2 >= first)) {
              _pictures[entry.key]?.invalidate(first, count, false);
              _dirty.add(view.row);
            }
          }
          if (_dirty.isNotEmpty && !_ticker.isActive) _ticker.start();
        }
      }
      if (count < pages) _missing.add((source, first + count, false));
    } catch (_) {
      if (!_disposed) _missing.add(key);
    } finally {
      _restoring = false;
      if (!_disposed) _pump();
    }
  }

  void _again(_Key key, bool pending) {
    final source = key.$1;
    if (!_views.values.any((v) => v.source == source)) return;
    final wait = pending
        ? const Duration(milliseconds: 120)
        : const Duration(seconds: 2);
    _failed[key] = DateTime.now().add(wait);
    _retry.putIfAbsent(
        source,
        () => Timer(wait, () {
              _retry.remove(source);
              if (_disposed) return;
              var from = 0x7fffffff;
              _failed.removeWhere((key, _) {
                if (key.$1 != source) return false;
                if (!key.$3) from = math.min(from, key.$2);
                return true;
              });
              if (_warm[source] case final warm? when from < warm.$1) {
                _warm[source] = (from, warm.$2, warm.$3);
              }
              _requestsChanged = true;
              keep(_views.keys.toSet());
            }));
  }

  void _retryOpen(Object source, {int? last}) {
    if (_unavailable.isEmpty) return;
    for (final entry in _views.entries) {
      final view = entry.value;
      if (view.source == source && (last == null || view.extent?.last == last) &&
          (_unavailable.remove(view.extent) || _opening.containsKey(view.extent))) {
        _prepare(entry.key, view);
      }
    }
    _openPending();
  }

  void _pump() {
    if (_restoring) return;
    if (!_disposed && !_paused && _queue.isEmpty && _running.isEmpty) {
      for (final source in _warm.keys) {
        if (store._silent.contains(source) || _retry.containsKey(source)) {
          continue;
        }
        final (next, last, read) = _warm[source]!;
        if (_views.values.any((v) =>
            v.source == source &&
            (v.query != null || _opening.containsKey(v.extent)) &&
            v.extent!.first <= next &&
            v.extent!.last >= last)) {
          continue;
        }
        var i = next;
        while (i <= last && store._has((source, i, false))) {
          i++;
        }
        if (i > last) {
          _warm[source] = (i, last, read);
          if (_newPeaks.remove(source)) {
            _retryOpen(source);
          }
          continue;
        }
        final restore = _restore[source];
        final key = (source, i, false);
        if (restore != null && !_missing.contains(key)) {
          _warm[source] = (i, last, read);
          _restoreRun(key, math.min(256, last - i + 1), true, restore.$1);
          return;
        }
        _warm[source] = (i + 1, last, read);
        _queue[(source, i, false)] = (read, true);
        break;
      }
    }
    while (!_disposed && _running.length < 2 && _queue.isNotEmpty) {
      final key = _queue.keys.first;
      final restore = _restore[key.$1];
      if (!key.$3 &&
          restore != null &&
          !store._has(key) &&
          !_missing.remove(key)) {
        var count = 1;
        while (count < restore.$2 &&
            _queue.containsKey((key.$1, key.$2 + count, false))) {
          count++;
        }
        _restoreRun(key, count, false, restore.$1);
        return;
      }
      final (fetch, background) = _queue.remove(key)!;
      if (store._has(key) ||
          _retry.containsKey(key.$1) ||
          (_failed[key]?.isAfter(DateTime.now()) ?? false)) {
        continue;
      }
      _running.add(key);
      store._read(key, fetch, background).then((result) {
        if (_disposed) return;
        final (status, built) = result;
        if (status != BridgeAnalysisStatus.ready) {
          if (status == BridgeAnalysisStatus.pending ||
              status == BridgeAnalysisStatus.failed) {
            _again(key, status == BridgeAnalysisStatus.pending);
          }
          return;
        }
        _failed.remove(key);
        if (!key.$3 && _warm.containsKey(key.$1)) _newPeaks.add(key.$1);
        var visible = false;
        for (final entry in _views.entries) {
          final v = entry.value;
          if (v.includes(key)) {
            visible = true;
            _pictures[entry.key]?.invalidate(key.$2, 1, key.$3);
            _dirty.add(v.row);
          }
        }
        if (!key.$3) _retryOpen(key.$1, last: key.$2);
        if (!visible) return;
        if (built && animate && !key.$3) {
          _arrived[key] = _clock.elapsedMicroseconds / 1000;
        }
        if (!_ticker.isActive) _ticker.start();
      }, onError: (Object _) {
        if (!_disposed) _again(key, false);
      }).whenComplete(() {
        _running.remove(key);
        _pump();
      });
    }
  }

  void paint(
    Canvas canvas,
    String id,
    Rect box,
    double left,
    double right,
    double spp,
    double slip,
    double gainDb,
    Color ink, {
    WaveformStyle style = const WaveformStyle(),
    WaveformColours? colours,
    Color? full,
    SourceWaveQuery? columnsOf,
    double destinationLeft = 0,
    double reveal = 1,
    (String, double)? splitFrom,
    ShownTime? on,
  }) {
    var v = _views[id];
    if (v == null && splitFrom != null) {
      v = _views[splitFrom.$1];
      slip += splitFrom.$2;
    }
    if ((v == null && columnsOf == null) || right <= left || box.height <= 1) {
      return;
    }
    final extent = right - left;
    final pixels = extent.ceil();
    final edge = spp * _rate >= _block ? math.min(4, pixels ~/ 2) : 0;
    final head = left == box.left ? edge : 0;
    final tail = right == box.right ? edge : 0;
    final width = pixels + 3 * (head + tail);
    double position(int x) {
      if (x == width) return extent;
      if (x < head * 4) return x * .25;
      if (x > width - tail * 4) {
        final start = pixels - tail;
        return extent - (width - x) * (extent - start) / (tail * 4);
      }
      return (x - 3 * head).toDouble();
    }
    final offset = left - box.left;
    double sample(double x) {
      final shown = (offset + x) * spp;
      final time = (on == null ? shown : on.own(shown)) + slip;
      return math.max(0.0, (v?.time(time) ?? time) * _rate);
    }
    final query = columnsOf ?? v?.query;
    final source = v?.source ?? id;
    if (query == null && !store.hasSound(source)) return;
    final destination = canvas;
    void draw(Picture picture) {
      destination.save();
      destination.translate(left - destinationLeft, box.top);
      destination.drawPicture(picture);
      destination.restore();
    }
    final geometry = (
      source, v?.mapping, offset, extent, head, tail, spp, slip, query, on?.key
    );
    final appearance = (box.height, gainDb, ink, colours, style, full);
    final front = reveal < 1
        ? Wavefront((extent + waveFeatherPixels) * reveal,
            waveFeatherPixels)
        : null;
    var drawing = _pictures[id];
    final changing = drawing != null &&
        (drawing.geometry != geometry || drawing.appearance != appearance);
    if (drawing == null || drawing.geometry != geometry) {
      drawing?.clearPictures();
      final edges = Float64List(width + 1);
      for (var x = 0; x <= width; x++) {
        edges[x] = sample(position(x));
      }
      drawing = _pictures[id] = _WaveDrawing(
          geometry, appearance, edges, query,
          v?.spans.any((span) => span.$3) ?? false);
    } else if (changing) {
      drawing.clearPictures();
      drawing.appearance = appearance;
    }
    final edges = drawing.edges;
    final columns = drawing.columns;
    final now = _clock.elapsedMicroseconds / 1000;
    final gain = math.pow(10, gainDb / 20).toDouble();
    final planes = columns != null
        ? columns.length ~/ (3 * width)
        : store._loaded[source]?.$2 ?? 1;
    final bands = planes > 2 ? 3 : 1;
    final channels = planes ~/ bands;
    final rows = box.height >= 36 ? style.rows(channels) : 1;
    final h = box.height / rows;
    for (final part in drawing.bands) {
      final growing = animate &&
          columns == null &&
          _arrived.keys.any(
              (key) => key.$1 == source && part.overlaps(key.$2, 1, false));
      final moving = front != null || growing;
      if (!moving && part.picture != null) {
        draw(part.picture!);
        continue;
      }
      final start = math.max(0, part.start - 2);
      final end = math.min(width, part.end + 2);
      final recorder = moving || changing ? null : PictureRecorder();
      if (recorder == null) {
        canvas = destination;
        canvas.save();
        canvas.translate(left - destinationLeft, box.top);
      } else {
        canvas = Canvas(recorder);
      }
      final paths = List.generate(bands, (b) => _WavePath(
          bands == 1 || colours == null ? ink : switch (b) {
            0 => colours.low,
            1 => colours.mid,
            _ => colours.high,
          }, end - start, rows));
      final overload = full == null || bands > 1 ? null : Path();

      for (var x = start; x < end; x++) {
        final l = position(x), r = position(x + 1);
        final a = edges[x], b = edges[x + 1];
        final from = math.min(a, b), to = math.max(a, b);
        final pageIndex = (from / (_cells * _block)).floor();
        final rawPage = from.floor() ~/ _cells;
        final raw = v != null && to - from < _block
            ? store._pages[(source, rawPage, true)]
            : null;
        final stop = math.max(from.floor() + 1, (to - 1e-8).ceil());
        final crosses = (stop - 1) ~/ _cells != rawPage;
        final next = raw != null && crosses
            ? store._pages[(source, rawPage + 1, true)]
            : null;
        final arrival = growing ? _arrived[(source, pageIndex, false)] : null;
        var growth = front?.growthAt((l + r) * .5) ?? 1.0;
        if (arrival != null) {
          final unit = (a / (_cells * _block)) % 1;
          final phase =
              (now - arrival) / (waveRiseMs) - (b >= a ? unit : 1 - unit) * .55;
          final t = phase.clamp(0.0, 1.0);
          growth = t * t * (3 - 2 * t);
        }
        for (var plane = 0; plane < rows * bands; plane++) {
          final e = _Range();
          for (var c = plane; c < planes; c += rows * bands) {
            if (raw != null && (!crosses || next != null)) {
              raw.range(e, c, from.floor() % _cells,
                  crosses ? _cells : (stop - 1) % _cells + 1);
              if (next != null) next.range(e, c, 0, (stop - 1) % _cells + 1);
            } else if (columns == null) {
              _interval(source, c, from, to, e);
            } else {
              final i = (x * planes + c) * 3;
              final rms = columns[i + 2];
              if (rms.isFinite) e.add(columns[i], columns[i + 1], rms * rms, 1);
            }
          }
          final channel = plane ~/ bands;
          final path = paths[plane % bands];
          if (e.count == 0) {
            path.close(channel);
            continue;
          }
          final top = channel * h;
          final rectified = style.fromBottom;
          double y(double val) {
            final level = waveformAmplitude(
                (val * gain).clamp(-1, 1), style.scale);
            return top + h * (rectified
                ? 1 - growth * .94 * level.abs()
                : .5 - growth * .47 * level);
          }
          final rms = math.sqrt(e.squares / e.count);
          final mid = (l + r) * .5;
          final peak =
              y(rectified ? math.max(e.low.abs(), e.high.abs()) : e.high);
          final floor = y(rectified ? 0 : e.low);
          if (overload != null &&
              math.max(e.low.abs(), e.high.abs()) * gain >= 1) {
            overload.moveTo(mid, peak);
            overload.lineTo(mid, floor);
          }
          path.add(channel, mid, peak, floor,
              y(rectified ? rms : rms.clamp(e.low, e.high)),
              y(rectified ? 0 : (-rms).clamp(e.low, e.high)));
        }
      }
      canvas.save();
      canvas.clipRect(
          Rect.fromLTWH(0, 0, extent, box.height));
      if (start != part.start || end != part.end) {
        canvas.clipRect(
            Rect.fromLTRB(position(part.start), -1,
                position(part.end), box.height + 1),
            doAntiAlias: false);
      }
      for (final path in paths.reversed) {
        path.paint(canvas);
      }
      if (full != null && overload != null) {
        canvas.drawPath(
            overload,
            Paint()
              ..color = full
              ..style = PaintingStyle.stroke);
      }
      canvas.restore();
      if (recorder == null) {
        canvas.restore();
      } else {
        final picture = recorder.endRecording();
        draw(picture);
        part.picture = picture;
      }
    }
  }

  void _interval(
      Object source, int channel, double from, double to, _Range out) {
    var sample = from.floor();
    final end = math.max(sample + 1, (to - 1e-8).ceil());
    while (sample < end) {
      final cell = sample ~/ _block;
      final cellStart = cell * _block;
      final partial = sample != cellStart || end - sample < _block;
      if (partial) {
        final stop = math.min(end, cellStart + _block);
        final raw = store._pages[(source, sample ~/ _cells, true)];
        if (raw != null) {
          raw.range(out, channel, sample % _cells, (stop - 1) % _cells + 1);
        } else {
          final page = store._pages[(source, cell ~/ _cells, false)];
          if (page != null) {
            final part = _Range();
            page.range(part, channel, cell % _cells, cell % _cells + 1);
            out.add(part.low, part.high, part.squares * (stop - sample),
                stop - sample);
          }
        }
        sample = stop;
      } else {
        final first = cell % _cells;
        final count = math.min(_cells - first, (end - sample) ~/ _block);
        final page = store._pages[(source, cell ~/ _cells, false)];
        if (page != null) {
          final group = _Range();
          page.range(group, channel, first, first + count);
          out.add(group.low, group.high, group.squares * _block,
              group.count * _block);
        }
        sample += count * _block;
      }
    }
  }

  void dispose() {
    for (final row in _rows.values) {
      row.dispose();
    }
    for (final timer in _retry.values) {
      timer.cancel();
    }
    for (final cached in _pictures.values) {
      cached.clearPictures();
    }
    _pictures.clear();
    _disposed = true;
    _ticker.dispose();
    _queue.clear();
    _pending.clear();
    _views.clear();
  }
}
