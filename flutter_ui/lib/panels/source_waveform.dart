import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui';

import 'package:flutter/scheduler.dart';
import 'package:flutter/foundation.dart'
    show ValueNotifier, Listenable, listEquals;
import '../src/rust/api/layer.dart';
import 'waveform_reveal.dart';

const _rate = 48000;
const _block = 64;
const _cells = 2048;
const _group = 32;
typedef SourceWaveRead = Future<BridgeAudioPeaks> Function(
    int page, bool samples);

typedef SourceWaveViewRead = Future<Float32List> Function(Float64List samples);

typedef SourceWaveRestore = Future<(int, Uint8List)> Function(
    int page, int pages, bool background);

/// Composite and bus audio has a timeline clock of its own. Sample the same
/// fixed grid, padding the last partial page rather than stretching its peaks.
Future<BridgeAudioPeaks> mappedWavePage(int page, bool samples, double duration,
    Future<BridgeAudioPeaks> Function(double, double, int) read) async {
  final step = (samples ? 1 : _block) / _rate;
  final start = page * _cells * step;
  final stop = math.min(duration, start + _cells * step);
  final n = ((stop - start) / step).ceil().clamp(1, _cells);
  final data = await read(start, stop, n);
  if (data.buckets == _cells || data.buckets == 0) return data;
  final values = Float32List(_cells * data.channels * 3);
  for (var c = 0; c < data.channels; c++) {
    final at = c * data.buckets * 3;
    values.setRange(
        c * _cells * 3, (c * _cells + data.buckets) * 3, data.values, at);
  }
  return BridgeAudioPeaks(
      durationSeconds: duration,
      startSeconds: start,
      endSeconds: start + _cells * step,
      bands: 1,
      buckets: _cells,
      values: values,
      channels: data.channels);
}

typedef _Key = (Object, int, bool);

/// The session owns source data. A clip is only a mapping from horizontal
/// position to source time. Neither a placement nor a viewport owns any peaks.
class SourceWaveStore {
  static final _sessions = Expando<SourceWaveStore>();
  static SourceWaveStore of(Object owner) =>
      _sessions[owner] ??= SourceWaveStore();
  final _pages = <_Key, _Page>{};
  final _reads = <_Key, Future<_Page?>>{};
  final _silent = <Object>{};
  final _loaded = <Object, int>{};
  int _bytes = 0;
  static const _budget = 240 * 1024 * 1024;

  bool hasSound(Object source) => (_loaded[source] ?? 0) > 0;
  bool _has(_Key key) => _silent.contains(key.$1) || _pages.containsKey(key);

  void _insert(_Key key, _Page page) {
    if (_pages.containsKey(key)) return;
    _pages[key] = page;
    _bytes += page.bytes;
    _loaded.update(key.$1, (v) => v + 1, ifAbsent: () => 1);
    while (_bytes > _budget && _pages.length > 1) {
      final first = _pages.keys.first;
      _bytes -= _pages.remove(first)!.bytes;
      _loaded.update(first.$1, (v) => v - 1);
    }
  }

  Future<_Page?> _read(_Key key, SourceWaveRead read) {
    return _reads.putIfAbsent(key, () async {
      try {
        final peaks = await read(key.$2, key.$3);
        if (peaks.buckets != _cells || peaks.channels < 1) {
          if (peaks.buckets == 0) _silent.add(key.$1);
          return null;
        }
        final page = _Page(peaks);
        _insert(key, page);
        return page;
      } finally {
        _reads.remove(key);
      }
    });
  }
}

// Groups accelerate range queries. Each stores exactly the min, max and
// sum of squares of its children. Only complete groups may answer a query.
class _Page {
  late final Int16List values;
  late final Float64List groups, whole;
  final int channels;
  final double scale;
  int get bytes =>
      values.lengthInBytes + groups.lengthInBytes + whole.lengthInBytes;
  _Page(BridgeAudioPeaks peaks)
      : channels = peaks.channels,
        scale = _scale(peaks.values) {
    values = Int16List(peaks.values.length);
    groups = Float64List(channels * (_cells ~/ _group) * 3);
    whole = Float64List(channels * 3);
    for (var c = 0; c < channels; c++) {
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

  // The native reader returns the quantized disk cells and their exact range
  // sums. A restored page can be painted directly from these typed views.
  _Page.cached(Uint8List bytes, int offset, this.channels, this.scale) {
    final groupsAt = offset + channels * _cells * 6;
    final wholeAt = groupsAt + channels * (_cells ~/ _group) * 24;
    values = Int16List.sublistView(bytes, offset, groupsAt);
    groups = Float64List.sublistView(bytes, groupsAt, wholeAt);
    whole = Float64List.sublistView(bytes, wholeAt, wholeAt + channels * 24);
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
    final c = math.min(channel, channels - 1);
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
  final SourceWaveViewRead? readView;
  final List<(int, int, bool)> spans;
  _Window(this.source, this.row, this.time, this.read, this.spans, this.mapping,
      this.viewport, this.readView);

  bool includes(_Key key) =>
      source == key.$1 &&
      spans.any((span) =>
          span.$3 == key.$3 && span.$1 <= key.$2 && key.$2 <= span.$2);
}

// Clip-local time keeps a restored window aligned as the lane scrolls, moves
// or zooms. The last column may cover only a fraction of a pixel.
typedef _Grid = ({double start, double end, double step, int width});

class _WideWave {
  final _Grid grid;
  Float32List? columns;
  bool pending = true, retryWhenComplete = false;
  _WideWave(this.grid);

  int get channels => columns!.length ~/ (3 * grid.width);

  int columnAt(double time) =>
      ((time - grid.start) / grid.step).floor().clamp(0, grid.width - 1);
}

class _WaveHistory {
  // Keep the broadest window for zooming back out and the three most recent
  // windows for detail. A pending or partial response never replaces one.
  _WideWave? overview;
  final recent = <_WideWave>[];

  void remember(_WideWave wave) {
    final old = overview;
    if (old == null ||
        wave.grid.end - wave.grid.start >= old.grid.end - old.grid.start) {
      overview = wave;
    }
    recent.removeWhere((w) => w.grid == wave.grid);
    recent.insert(0, wave);
    if (recent.length > 3) recent.removeLast();
  }

  _WideWave? exact(_Grid grid) {
    if (overview?.grid == grid) return overview;
    for (final wave in recent) {
      if (wave.grid == grid) return wave;
    }
    return null;
  }

  _WideWave? covering(double time) {
    var best = overview;
    if (best != null && (time < best.grid.start || time >= best.grid.end)) {
      best = null;
    }
    for (final wave in recent) {
      if (time >= wave.grid.start &&
          time < wave.grid.end &&
          (best == null || wave.grid.step < best.grid.step)) {
        best = wave;
      }
    }
    return best;
  }
}

/// Only the small scheduler and animation belong to the visible panel.
class SourceWaveViews {
  final SourceWaveStore store;
  final Map<String, _Window> _views = {};
  final _queue = <_Key, SourceWaveRead>{};
  final _running = <_Key>{};
  final _wide = <String, _WideWave>{};
  final _history = <String, _WaveHistory>{};
  bool _readingView = false;
  final _failed = <_Key, DateTime>{};
  final _arrived = <_Key, double>{};
  final _dirty = <String>{};
  final _pictures = <String, (Object, Picture)>{};
  final _rows = <String, ValueNotifier<int>>{};
  Listenable animationFor(String row) =>
      _rows.putIfAbsent(row, () => ValueNotifier(0));
  final _retry = <Object, Timer>{};
  final _transient = <Object>{};
  final _warm = <Object, (int, int, SourceWaveRead)>{};
  final _restore = <Object, SourceWaveRestore>{};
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

  bool contains(String id) => _views.containsKey(id);
  bool hasSound(String id) =>
      _history.containsKey(id) || store.hasSound(_views[id]?.source ?? id);

  void want(String id, String row, Object source, double Function(double) time,
      double start, double end, double secondsPerPixel, SourceWaveRead read,
      {Iterable<double> turns = const [],
      Object? mapping,
      SourceWaveRestore? restore,
      SourceWaveViewRead? readView,
      bool retryEmpty = false,
      (double, double)? warm}) {
    if (restore != null) _restore[source] = restore;
    if (retryEmpty) _transient.add(source);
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
    if (remapped) _history.remove(id);
    if (remapped || old?.viewport != viewport) {
      if (_wide.remove(id) != null) _requestsChanged = true;
      // The panel publishes its requested range after the lane paints. A
      // wheel event can therefore cross the wide/detail boundary in either
      // order. Paint the new request even when all its data is in memory.
      _dirty.add(row);
      if (!_ticker.isActive) _ticker.start();
    }
    final wide = (end - start) <= 32768 * secondsPerPixel &&
        spans.any((s) => !s.$3 && s.$2 - s.$1 >= 64) &&
        !spans.any((s) => s.$3);
    final visibleRead = wide ? readView : null;
    if ((old?.readView == null) != (visibleRead == null)) {
      _requestsChanged = true;
    }
    _views[id] =
        _Window(source, row, time, read, spans, map, viewport, visibleRead);
  }

  void keep(Set<String> visible) {
    final before = _views.length;
    _views.removeWhere((id, _) => !visible.contains(id));
    _wide.removeWhere((id, _) => !visible.contains(id));
    _history.removeWhere((id, _) => !visible.contains(id));
    if (!_requestsChanged && before == _views.length) return;
    _requestsChanged = false;
    _pictures.removeWhere((id, cached) {
      if (visible.contains(id)) return false;
      cached.$2.dispose();
      return true;
    });
    final sources = {for (final v in _views.values) v.source};
    _warm.removeWhere((source, _) => !sources.contains(source));
    _restore.removeWhere((source, _) => !sources.contains(source));
    _missing.removeWhere((key) => !sources.contains(key.$1));
    _queue.clear();
    for (final entry in _views.entries) {
      final v = entry.value;
      final wide = _wide[entry.key];
      if (wide != null && (wide.pending || wide.columns != null)) continue;
      if (store._silent.contains(v.source)) continue;
      if (v.readView != null && wide == null) {
        // A picture clip uses the presence of sound to lay out its band.
        // One page can establish that while the first paint requests columns.
        if (!hasSound(entry.key)) {
          final key = (v.source, v.spans.first.$1, false);
          if (!_running.contains(key)) _queue[key] = v.read;
        }
        continue;
      }
      for (final (first, last, samples) in v.spans) {
        for (var i = first; i <= last; i++) {
          final key = (v.source, i, samples);
          if (!store._has(key) && !_running.contains(key)) _queue[key] = v.read;
        }
      }
    }
    _pump();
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
          final channels = header.getUint32(offset, Endian.little);
          if (channels != 1 && channels != 2) throw const FormatException();
          final page = _Page.cached(bytes, offset + 8, channels,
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
              _pictures.remove(entry.key)?.$2.dispose();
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

  void _pump() {
    if (_restoring) return;
    if (!_disposed &&
        !_paused &&
        !_readingView &&
        _queue.isEmpty &&
        _running.isEmpty) {
      for (final source in _warm.keys) {
        if (store._silent.contains(source)) continue;
        final (next, last, read) = _warm[source]!;
        var i = next;
        while (i <= last && store._has((source, i, false))) {
          i++;
        }
        final restore = _restore[source];
        final key = (source, i, false);
        if (i <= last && restore != null && !_missing.contains(key)) {
          _warm[source] = (i, last, read);
          _restoreRun(key, math.min(256, last - i + 1), true, restore);
          return;
        }
        _warm[source] = (i + 1, last, read);
        if (i <= last) {
          _queue[(source, i, false)] = read;
          break;
        }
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
        while (count < 256 &&
            _queue.containsKey((key.$1, key.$2 + count, false))) {
          count++;
        }
        _restoreRun(key, count, false, restore);
        return;
      }
      final fetch = _queue.remove(key)!;
      if (store._has(key) || (_failed[key]?.isAfter(DateTime.now()) ?? false)) {
        continue;
      }
      _running.add(key);
      store._read(key, fetch).then((p) {
        if (_disposed) return;
        if (p == null) {
          if (_transient.contains(key.$1)) {
            _retry.putIfAbsent(
                key.$1,
                () => Timer(const Duration(milliseconds: 400), () {
                      _retry.remove(key.$1);
                      store._silent.remove(key.$1);
                      _requestsChanged = true;
                      keep(_views.keys.toSet());
                    }));
          }
          return;
        }
        var visible = false;
        for (final entry in _views.entries) {
          final v = entry.value;
          if (v.includes(key)) {
            visible = true;
            _pictures.remove(entry.key)?.$2.dispose();
            _dirty.add(v.row);
          }
        }
        if (!visible) return;
        if (animate && !key.$3) {
          _arrived[key] = _clock.elapsedMicroseconds / 1000;
        }
        if (!_ticker.isActive) _ticker.start();
      }, onError: (Object _) {
        _failed[key] = DateTime.now().add(const Duration(seconds: 2));
        _requestsChanged = true;
      }).whenComplete(() {
        _running.remove(key);
        _pump();
      });
    }
  }

  Float32List? _wideColumns(String id, _Window v, _Grid grid,
      double Function(double x) sample, double left, double right) {
    final read = v.readView;
    final width = grid.width;
    if (read == null || width > 32768 || grid.step != v.viewport.step) {
      return null;
    }
    final saved = _history[id]?.exact(grid);
    if (saved != null) return saved.columns;
    final old = _wide[id];
    if (old != null && old.grid == grid) {
      if (!old.retryWhenComplete ||
          _queue.isNotEmpty ||
          _running.isNotEmpty ||
          !v.spans.every((s) {
            for (var i = s.$1; i <= s.$2; i++) {
              if (!store._pages.containsKey((v.source, i, s.$3))) return false;
            }
            return true;
          })) {
        return old.columns;
      }
      old.retryWhenComplete = false;
    }
    if (_readingView) return null;
    final view = _wide[id] = _WideWave(grid);
    _readingView = true;
    final edges = Float64List(width + 1);
    for (var x = 0; x <= width; x++) {
      edges[x] = sample(math.min(left + x, right));
    }
    read(edges).then((values) {
      if (values.length == width * 3 || values.length == width * 6) {
        view.columns = values;
        final current = _views[id];
        if (!_disposed &&
            current?.source == v.source &&
            current?.mapping == v.mapping) {
          (_history[id] ??= _WaveHistory()).remember(view);
        }
      } else {
        // A new import can finish while this exact view stays on screen.
        // Remember its completed result for the next launch, once.
        view.retryWhenComplete = old?.grid != grid;
      }
    }, onError: (Object _) {}).whenComplete(() {
      if (_disposed) return;
      view.pending = false;
      _readingView = false;
      _requestsChanged = true;
      keep(_views.keys.toSet());
      // A second wide row may have waited while this query was in flight.
      for (final entry in _views.entries) {
        if (entry.key == id || entry.value.readView != null) {
          _pictures.remove(entry.key)?.$2.dispose();
          _dirty.add(entry.value.row);
        }
      }
      if (_dirty.isNotEmpty && !_ticker.isActive) _ticker.start();
    });
    return null;
  }

  // Query the actual source interval of each screen column. At sample zoom
  // descend into PCM when available. Every intermediate zoom uses this same
  // query, and a full-page accelerator gives the same result as its cells.
  void paint(Canvas canvas, String id, Rect box, double left, double right,
      double spp, double slip, double gainDb, Color ink) {
    final v = _views[id];
    if (v == null || right <= left || box.height <= 1) return;
    final width = (right - left).ceil();
    double sample(double x) =>
        math.max(0.0, v.time((x - box.left) * spp + slip) * _rate);
    final grid = (
      start: (left - box.left) * spp + slip,
      end: (right - box.left) * spp + slip,
      step: spp,
      width: width
    );
    final columns = _wideColumns(id, v, grid, sample, left, right);
    final history = _history[id];
    if (columns == null && history == null && !store.hasSound(v.source)) return;
    // Skia's path vertices are floats. At the far end of a long zoomed lane
    // adjacent columns can round to the same coordinate. Keep the path near
    // zero and position its picture with an exactly representable origin.
    final origin = (left / 256).floorToDouble() * 256;
    final destination = canvas;
    void draw(Picture picture) {
      destination.save();
      destination.translate(origin, 0);
      destination.drawPicture(picture);
      destination.restore();
    }

    final awaitingWide = v.readView != null &&
        grid.step == v.viewport.step &&
        _wide[id]?.pending != false;
    final geometry = (
      v.source,
      v.mapping,
      box,
      left,
      right,
      spp,
      slip,
      gainDb,
      ink,
      columns,
      awaitingWide
    );
    final moving = columns == null && animate && _arrived.keys.any(v.includes);
    if (_pictures[id] case final cached?
        when !moving && cached.$1 == geometry) {
      draw(cached.$2);
      return;
    }
    final recorder = PictureRecorder();
    canvas = Canvas(recorder);
    final now = _clock.elapsedMicroseconds / 1000;
    final gain = math.pow(10, gainDb / 80).toDouble();
    final outlines = [<Offset>[], <Offset>[]],
        bottoms = [<Offset>[], <Offset>[]];
    final cores = [<Offset>[], <Offset>[]], bases = [<Offset>[], <Offset>[]];
    final outer = Path(), inner = Path();

    void close(int c) {
      if (outlines[c].isEmpty) return;
      outer.addPolygon([...outlines[c], ...bottoms[c].reversed], true);
      inner.addPolygon([...cores[c], ...bases[c].reversed], true);
      outlines[c].clear();
      bottoms[c].clear();
      cores[c].clear();
      bases[c].clear();
    }

    double display(double value) =>
        value.sign * math.sqrt(math.sqrt(value.abs()));
    var a = sample(left);
    for (var x = 0; x < width; x++) {
      final l = left + x, r = math.min(right, l + 1), b = sample(r);
      final from = math.min(a, b), to = math.max(a, b);
      final pageIndex = (from / (_cells * _block)).floor();
      final summary = store._pages[(v.source, pageIndex, false)];
      // Draw the same clip time from a completed window until the new exact
      // data arrives. Never extend a preview past the range it represents.
      final time = grid.start + (x + (r - l) * .5) * spp;
      final preview = columns == null && (summary == null || awaitingWide)
          ? history?.covering(time)
          : null;
      final data = columns ?? preview?.columns;
      final column = preview?.columnAt(time) ?? x;
      final channels = data != null
          ? (preview?.channels ?? data.length ~/ (3 * width))
          : summary?.channels ?? 2;
      final separate = box.height >= 36;
      final h = separate ? box.height / channels : box.height;
      final arrival = _arrived[(v.source, pageIndex, false)];
      var growth = 1.0;
      if (moving && arrival != null) {
        final unit = (a / (_cells * _block)) % 1;
        final phase =
            (now - arrival) / (waveRiseMs) - (b >= a ? unit : 1 - unit) * .55;
        final t = phase.clamp(0.0, 1.0);
        growth = t * t * (3 - 2 * t);
      }
      for (var c = 0; c < channels; c++) {
        final e = _Range();
        if (data == null) {
          _interval(v.source, c, from, to, e);
        } else {
          final i = (column * channels + c) * 3;
          final rms = data[i + 2];
          e.add(data[i], data[i + 1], rms * rms, 1);
        }
        if (e.count == 0) {
          close(c);
          continue;
        }
        final top = box.top + (separate ? c * h : 0);
        double y(double val) =>
            top + h * (.86 + growth * (-.36 - .47 * display(val) * gain));
        final rms = math.sqrt(e.squares / e.count);
        final mid = ((l - origin) + (r - origin)) * .5;
        final peak = y(e.high), floor = y(e.low);
        outlines[c].add(Offset(mid, peak));
        bottoms[c].add(Offset(mid, floor));
        cores[c].add(Offset(mid, y(rms.clamp(e.low, e.high))));
        bases[c].add(Offset(mid, y((-rms).clamp(e.low, e.high))));
      }
      a = b;
    }
    for (var c = 0; c < 2; c++) {
      close(c);
    }
    canvas.save();
    canvas.clipRect(
        Rect.fromLTRB(left - origin, box.top, right - origin, box.bottom));
    canvas.drawPath(outer, Paint()..color = ink.withValues(alpha: ink.a * .58));
    canvas.drawPath(inner, Paint()..color = ink);
    // The same perimeter remains visible when the envelope narrows to a single sample.
    canvas.drawPath(
        outer,
        Paint()
          ..color = ink
          ..style = PaintingStyle.stroke
          ..strokeWidth = .7);
    canvas.restore();
    final picture = recorder.endRecording();
    draw(picture);
    _pictures.remove(id)?.$2.dispose();
    if (moving) {
      picture.dispose();
    } else {
      _pictures[id] = (geometry, picture);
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
      cached.$2.dispose();
    }
    _pictures.clear();
    _disposed = true;
    _ticker.dispose();
    _queue.clear();
    _wide.clear();
    _history.clear();
    _views.clear();
  }
}
