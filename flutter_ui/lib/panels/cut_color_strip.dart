import 'dart:async';
import 'dart:collection';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui';

import 'package:flutter/foundation.dart' show mapEquals;
import 'package:flutter/scheduler.dart' show Ticker, TickerProvider;

import '../src/rust/api/effect.dart' show BridgeSideInterp_Linear;
import '../src/rust/api/footage.dart';
import '../src/rust/api/layer.dart';
import 'graph_maths.dart' show evaluateScalar, keysOf, rationalSeconds;

const _frames = 64;
typedef CutColorRead = Future<(Uint32List, bool)> Function(int page, int pages);
typedef CutColorLoad = ({int pages, bool built});
typedef _Range = ({int first, int last});

double _sourceTime(BridgeClip clip, double along) {
  final start = rationalSeconds(clip.sourceIn);
  if (!clip.retimed) return start + along;
  final end = rationalSeconds(clip.sourceOut);
  return evaluateScalar(clip.retime, along)
      .clamp(math.min(start, end), math.max(start, end));
}

class _ColorPage {
  final Uint32List frames;
  // Prefix sums give the exact mean for any interval within this page.
  late final Uint16List sums = _sums();
  _ColorPage(this.frames);

  Uint16List _sums() {
    final sums = Uint16List((frames.length + 1) * 4);
    for (var i = 0; i < frames.length; i++) {
      final color = frames[i];
      for (var c = 0; c < 4; c++) {
        sums[(i + 1) * 4 + c] = sums[i * 4 + c] + ((color >> (c * 8)) & 255);
      }
    }
    return sums;
  }
}

/// A single interpreted source frame sequence shared by all placements.
class CutFrameColors {
  final String key;
  final double fps;
  final int length;
  CutColorRead read;
  // Disjoint inclusive ranges in the single source index. Seeking into a gap
  // starts another run; filling the gap joins them without copying frames.
  final _runs = SplayTreeMap<int, int>();
  int evictions = 0;
  final _pages = SplayTreeMap<int, _ColorPage>();
  CutFrameColors(this.key, this.fps, this.length, this.read);

  int frame(double seconds) => (seconds * fps).floor().clamp(0, length - 1);
  bool has(int page) => _pages.containsKey(page);

  Iterable<_Range> _covered(int first, int last) sync* {
    var key = _runs.lastKeyBefore(first + 1);
    if (key == null || _runs[key]! < first) {
      key = _runs.firstKeyAfter(first - 1);
    }
    while (key != null && key <= last) {
      yield (first: math.max(first, key), last: math.min(last, _runs[key]!));
      key = _runs.firstKeyAfter(key);
    }
  }

  void _insert(int page, _ColorPage data) {
    _pages[page] = data;
    final before = _runs.lastKeyBefore(page);
    final start = before != null && _runs[before] == page - 1 ? before : page;
    _runs[start] = _runs.remove(page + 1) ?? page;
  }

  void _evict(int page) {
    _pages.remove(page);
    final start = _runs.lastKeyBefore(page + 1)!;
    final end = _runs.remove(start)!;
    if (start < page) _runs[start] = page - 1;
    if (page < end) _runs[page + 1] = end;
    evictions++;
  }

  /// Integrate the frames covered by one screen column. A fine column moves
  /// continuously between its source frames. A wide column retains even a
  /// one-frame flash through its proportional contribution to the mean.
  Color? color(double a, double b) {
    if (_pages.isEmpty) return null;
    final lo = (math.min(a, b) * fps).clamp(0.0, length - 1.0);
    final hi = (math.max(a, b) * fps).clamp(lo, length.toDouble());
    if (hi - lo <= 1) {
      final at = ((lo + hi) * .5 - .5).clamp(0.0, length - 1.0);
      final first = at.floor();
      final left = _at(first), right = _at(math.min(length - 1, first + 1));
      if (!has(at.round() ~/ _frames)) return null;
      if (left == null || right == null || left == right) return left ?? right;
      return Color.lerp(left, right, at - first);
    }
    final acc = [0.0, 0.0, 0.0, 0.0];
    var weight = 0.0;
    final end = hi.ceil();
    var index = lo.floor();
    while (index < end) {
      final page = index ~/ _frames;
      final data = _pages[page];
      if (data == null) {
        final next = _pages.firstKeyAfter(page);
        if (next == null || next * _frames >= end) break;
        index = next * _frames;
        continue;
      }
      final start = page * _frames;
      final stop = math.min(end, start + data.frames.length);
      if (stop > index) {
        final left = math.max(lo, index.toDouble()) - index;
        final right = stop - math.min(hi, stop.toDouble());
        for (var c = 0; c < 4; c++) {
          final shift = c * 8;
          acc[c] += data.sums[(stop - start) * 4 + c] -
              data.sums[(index - start) * 4 + c] -
              left * ((data.frames[index - start] >> shift) & 255) -
              right * ((data.frames[stop - 1 - start] >> shift) & 255);
        }
        weight += stop - index - left - right;
      }
      index = start + _frames;
    }
    if (weight <= 0) return null;
    int channel(int i) => (acc[i] / weight).round().clamp(0, 255);
    return Color.fromARGB(channel(3), channel(2), channel(1), channel(0));
  }

  Color? _at(int n) {
    final p = n ~/ _frames, offset = n % _frames;
    final data = _pages[p];
    if (data != null) {
      return Color(data.frames[math.min(offset, data.frames.length - 1)]);
    }
    return null;
  }
}

class CutColorStore {
  static final _sessions = Expando<CutColorStore>();
  static CutColorStore of(Object session) =>
      _sessions[session] ??= CutColorStore();
  final _assets = <String, CutFrameColors>{};
  final _requests = <(CutFrameColors, int, int, bool), Future<CutColorLoad>>{};
  final _resident = <(CutFrameColors, int), int>{};
  int _bytes = 0;
  CutFrameColors source(String key, double fps, int frames, CutColorRead read) {
    final asset =
        _assets.putIfAbsent(key, () => CutFrameColors(key, fps, frames, read));
    // A relink or a new project can reach the same source through a different
    // footage handle. Keep the live handle for subsequent missing pages.
    asset.read = read;
    return asset;
  }

  Future<CutColorLoad> fill(CutFrameColors source, int page,
      [int pages = 1, bool retainCached = true]) {
    final key = (source, page, pages.sign, retainCached);
    if (source.has(page)) return Future.value((pages: 0, built: false));
    return _requests.putIfAbsent(key, () async {
      try {
        final (colors, built) = await source.read(page, pages);
        if (colors.length > (pages == 0 ? 256 : pages.abs()) * _frames) {
          return (pages: 0, built: false);
        }
        final length = (colors.length + _frames - 1) ~/ _frames;
        if (!retainCached && !built) return (pages: length, built: false);
        final first = pages < 0 ? page - length + 1 : page;
        var count = 0;
        for (var i = 0; i < colors.length; i += _frames) {
          final index = first + count++;
          if (source.has(index)) continue;
          final frames = Uint32List.sublistView(
              colors, i, math.min(i + _frames, colors.length));
          final data = _ColorPage(frames);
          source._insert(index, data);
          // Reserve the prefix-sum budget even if this page is only inspected
          // at frame zoom and never needs to allocate its sums.
          final size = (frames.length + 1) * 8 + frames.lengthInBytes;
          _bytes += size;
          _resident[(source, index)] = size;
        }
        while (_bytes > 96 * 1024 * 1024 && _resident.length > 1) {
          final first = _resident.keys.first;
          _bytes -= _resident.remove(first)!;
          first.$1._evict(first.$2);
        }
        return (pages: count, built: built);
      } finally {
        _requests.remove(key);
      }
    });
  }
}

typedef _Part = ({BridgeClip clip, double start, double end});
typedef _Angle = ({double offset, List<_Part> parts});
typedef _AngleMedia = ({
  int revision,
  _Angle angle,
  Map<String, CutFrameColors> sources
});

LayerReference _angleRow(LayerReference layer, BridgeClip clip) => LayerReference(
    internalprojectId: layer.internalprojectId,
    internalcompId: clip.source,
    internallayerId: clip.angle!.id);

typedef _Media = ({int revision, CutFrameColors? colors});
typedef _Span = ({CutFrameColors source, int first, int last});

// A monotonic part of a placement. A reverse, freeze or multicam cut has the
// same source mapping for scheduling, sampling and the moving reveal edge.
class _Section {
  final CutFrameColors source;
  final double start, end;
  final double Function(double) time;
  final bool linear;
  late final double a = time(start), b = time(end);
  _Section(this.source, this.start, this.end, this.time, this.linear);

  double along(double seconds) =>
      _inverse(time, start, end, a, b, seconds, linear);

  _Span get span => (
        source: source,
        first: source.frame(a) ~/ _frames,
        last: source.frame(b) ~/ _frames
      );
}

double _inverse(double Function(double) time, double start, double end,
    double a, double b, double target, bool linear) {
  if (a == b) return start;
  final u = ((target - a) / (b - a)).clamp(0.0, 1.0);
  if (linear || u == 0 || u == 1) return start + (end - start) * u;
  var lo = start, hi = end;
  for (var i = 0; i < 40; i++) {
    final m = (lo + hi) * .5;
    if ((time(m) < target) == (a < b)) {
      lo = m;
    } else {
      hi = m;
    }
  }
  return (lo + hi) * .5;
}

Iterable<double> _turns(BridgeClip clip) sync* {
  if (clip.retimed) {
    for (final k in keysOf(clip.retime)) {
      yield rationalSeconds(k.time);
    }
  }
}

// A curved time-remap can reverse between keys. Find its visible turns at
// screen resolution, then refine each extremum before inverting either side.
Iterable<double> _curveTurns(BridgeClip clip, double from, double to,
    double pixels, double Function(double) time) sync* {
  if (!clip.retimed ||
      !keysOf(clip.retime).any((k) =>
          k.interpIn is! BridgeSideInterp_Linear ||
          k.interpOut is! BridgeSideInterp_Linear)) {
    return;
  }
  final n = pixels.ceil().clamp(2, 16384);
  final step = (to - from) / n;
  var old = time(from), direction = 0;
  for (var i = 1; i <= n; i++) {
    final value = time(from + i * step);
    final next = value.compareTo(old);
    if (next != 0 && direction != 0 && next != direction) {
      var l = from + (i - 2) * step, r = from + i * step;
      for (var k = 0; k < 18; k++) {
        final d = (r - l) / 3;
        if ((time(l + d) < time(r - d)) == (direction > 0)) {
          l += d;
        } else {
          r -= d;
        }
      }
      yield (l + r) * .5;
    }
    if (next != 0) direction = next;
    old = value;
  }
}

// A hold jumps at its next key. The strip interval ends immediately before
// that instant; the following section owns the new value.
double _interior(double t, double l, double r) =>
    t == r ? r - math.min((r - l) * .5, math.max(1.0, r.abs()) * 1e-14) : t;

class _View {
  final BridgeClip clip;
  final CutFrameColors? direct;
  final _Angle? angle;
  final Map<String, CutFrameColors> sources;
  _View(this.clip, this.direct, this.angle, this.sources);

  Iterable<_Section> sections(double from, double to, double width) sync* {
    if (direct case final file? when !clip.retimed) {
      if (to > from) {
        final origin = rationalSeconds(clip.sourceIn);
        yield _Section(file, from, to, (t) => origin + t, true);
      }
      return;
    }
    final stops = [
      from,
      ..._turns(clip).where((t) => t > from && t < to),
      ..._curveTurns(clip, from, to, width, (t) => _sourceTime(clip, t)),
      to
    ]..sort();
    for (var i = 1; i < stops.length; i++) {
      final l = stops[i - 1], r = stops[i];
      if (r <= l) continue;
      double outer(double t) =>
          _sourceTime(clip, clip.retimed ? _interior(t, l, r) : t);
      if (direct case final source?) {
        yield _Section(source, l, r, outer, !clip.retimed);
        continue;
      }
      final map = angle;
      if (map == null) continue;
      final a = outer(l) - map.offset, b = outer(r) - map.offset;
      double position(double t) => _inverse(outer, l, r, a + map.offset,
          b + map.offset, t + map.offset, !clip.retimed);
      for (final part in a <= b ? map.parts : map.parts.reversed) {
        final source = sources[part.clip.source.toString()];
        if (source == null) continue;
        if (math.max(a, b) < part.start || math.min(a, b) >= part.end) continue;
        double inner(double t) =>
            _sourceTime(part.clip, outer(t) - map.offset - part.start);
        if (a == b) {
          yield _Section(source, l, r, inner, true);
          continue;
        }
        final bounds = [
          part.start,
          ..._turns(part.clip)
              .map((t) => part.start + t)
              .where((t) => t > part.start && t < part.end),
          part.end
        ].map(position).toList()
          ..sort();
        for (var j = 1; j < bounds.length; j++) {
          final begin = bounds[j - 1], end = bounds[j];
          if (end <= begin) continue;
          double mapped(double t) =>
              inner(part.clip.retimed ? _interior(t, begin, end) : t);
          var previous = begin;
          for (final stop in [
            ..._curveTurns(part.clip, begin, end,
                width * (end - begin) / (to - from), mapped),
            end
          ]) {
            yield _Section(source, previous, stop, mapped,
                !clip.retimed && !part.clip.retimed);
            previous = stop;
          }
        }
      }
    }
  }
}

typedef _Arrival = ({CutFrameColors source, int first, int last, double time});
const _tileWidth = 128.0;
const _riseMs = 160.0;

class _StripDrawing {
  final Object geometry;
  final List<_Section> sections;
  final Map<CutFrameColors, int> epochs;
  final double from, scale, width, height;
  final tiles = <int, (Picture, bool)>{};
  _StripDrawing(this.geometry, this.sections, this.from, this.scale, this.width,
      this.height)
      : epochs = {for (final s in sections) s.source: s.source.evictions};

  bool get valid => epochs.entries.every((e) => e.value == e.key.evictions);
  double x(double along) => (along - from) * scale;

  // Project a source interval into the viewport, including fractional pixels
  // at fit-to-timeline zoom. A freeze shows its single real frame.
  (double, double)? _bounds(_Section s, double lo, double hi) {
    // A held still, or a placement beyond the source, holds the edge frame.
    if (lo <= 0) lo = double.negativeInfinity;
    if (hi >= s.source.length / s.source.fps) hi = double.infinity;
    if (s.a == s.b) {
      if (s.a >= lo && s.a < hi) return (x(s.start), x(s.end));
      return null;
    }
    if (math.max(s.a, s.b) <= lo || math.min(s.a, s.b) >= hi) return null;
    final u = x(s.along(lo)), v = x(s.along(hi));
    return (math.min(u, v), math.max(u, v));
  }

  Iterable<(double, double)> _affected(CutFrameColors src, int first, int last,
      {int padding = 0}) sync* {
    for (final s in sections) {
      if (src != s.source) continue;
      final bounds = _bounds(s, (first * _frames - padding) / src.fps,
          ((last + 1) * _frames + padding) / src.fps);
      if (bounds != null) yield bounds;
    }
  }

  void invalidate(CutFrameColors src, int first, int last) {
    for (final (l, r) in _affected(src, first, last, padding: 1)) {
      for (var i = (l / _tileWidth).floor(); i < (r / _tileWidth).ceil(); i++) {
        tiles.remove(i)?.$1.dispose();
      }
    }
  }

  Iterable<(_Section, double, double, bool)> _ink(
      double left, double right) sync* {
    for (final s in sections) {
      final l = math.max(left, x(s.start)), r = math.min(right, x(s.end));
      if (l >= r) continue;
      final src = s.source;
      double time(double px) => s.time(from + px / scale);
      final a = src.frame(time(l)) ~/ _frames,
          b = src.frame(time(r)) ~/ _frames;
      for (final run in src._covered(math.min(a, b), math.max(a, b))) {
        final bounds = _bounds(s, run.first * _frames / src.fps,
            (run.last + 1) * _frames / src.fps);
        if (bounds == null) continue;
        final lo = math.max(l, bounds.$1), hi = math.min(r, bounds.$2);
        if (hi <= lo) continue;
        yield (s, lo, hi, lo > l || hi < r);
      }
    }
  }

  (Picture, bool) _record(double left, double right) {
    final recorder = PictureRecorder(), ink = Paint();
    final canvas = Canvas(recorder);
    var drawn = false;
    for (final (s, lo, hi, exposed) in _ink(left, right)) {
      double time(double px) => s.time(from + px / scale);
      final src = s.source;
      final colors = <Color>[];
      final count = (hi - lo).ceil();
      final step = (hi - lo) / count;
      var t = time(lo);
      for (var i = 1; i <= count; i++) {
        final next = time(lo + i * step);
        colors.add(src.color(t, next) ?? const Color(0x00000000));
        t = next;
      }
      final rect = Rect.fromLTRB(lo, 0, hi, height);
      if (colors.length == 1) {
        ink.shader = null;
        ink.color = colors.first;
      } else {
        ink.color = const Color(0xffffffff);
        ink.shader = Gradient.linear(rect.centerLeft, rect.centerRight, colors,
            [for (var i = 0; i < count; i++) (i + .5) / count]);
      }
      // A whole source page can be a fraction of a pixel on a long VOD.
      // Antialias its exposed edge as real frames accumulate in that pixel.
      ink.isAntiAlias = exposed;
      canvas.drawRect(rect, ink);
      drawn = true;
    }
    return (recorder.endRecording(), drawn);
  }

  bool draw(Canvas canvas, Iterable<_Arrival> arrivals, double now) {
    // Clip the cached colors to a moving edge. Only the clip path changes on
    // animation ticks. Finished sections keep their original pictures.
    final active = <({double left, double right, double revealed})>[];
    for (final a in arrivals) {
      for (final (l, r) in _affected(a.source, a.first, a.last)) {
        final w = r - l;
        if (w <= 0) continue;
        final duration = _riseMs + math.min(240.0, w / 1.8);
        final t = ((now - a.time) / duration).clamp(0.0, 1.0);
        active.add((left: l, right: r, revealed: w * t * t * (3 - 2 * t)));
      }
    }
    final feathers = <Rect>[];
    active.sort((a, b) => a.left.compareTo(b.left));
    for (var i = 0; i < active.length; i++) {
      final left = active[i].left;
      var right = active[i].right, amount = active[i].revealed;
      // Faster decoders can deliver several adjacent pages between vsyncs.
      // Their contributions move one continuous front; a new arrival starts
      // at zero and cannot jump the edge over unfinished frames.
      while (
          i + 1 < active.length && (active[i + 1].left - right).abs() < 1e-6) {
        final next = active[++i];
        right = next.right;
        amount += next.revealed;
      }
      final remaining = right - left - amount;
      if (remaining <= 0) continue;
      final center = left + amount;
      final radius = math.min(36.0, math.min(amount, remaining));
      if (radius > 0) {
        feathers
            .add(Rect.fromLTRB(center - radius, 0, center + radius, height));
      }
      // Two antialiased boundaries on the same fractional column would
      // leave a colored pinprick ahead of the reveal. Extend the mask into
      // empty space only, stopping at any already-indexed neighbor.
      final end = _ink(right, right + 1)
          .fold(right + 1, (x, part) => math.min(x, part.$2));
      final hidden = Path();
      if (radius <= 0) {
        hidden.addRect(Rect.fromLTRB(center, 0, end, height));
      } else {
        hidden
          ..moveTo(center - radius, 0)
          ..cubicTo(center + radius * .15, 0, center - radius * .35, height,
              center + radius, height)
          ..lineTo(end, height)
          ..lineTo(end, 0)
          ..close();
      }
      final mask = Path()
        ..fillType = PathFillType.evenOdd
        ..addRect(Rect.fromLTWH(0, 0, width, height))
        ..addPath(hidden, Offset.zero);
      canvas.clipPath(mask);
    }
    var drawn = false;
    for (var i = 0; i * _tileWidth < width; i++) {
      final tile = tiles.putIfAbsent(i,
          () => _record(i * _tileWidth, math.min((i + 1) * _tileWidth, width)));
      if (!tile.$2) continue;
      drawn = true;
      if (feathers.isEmpty) {
        canvas.drawPicture(tile.$1);
        continue;
      }
      final bounds = Rect.fromLTRB(
          i * _tileWidth, 0, math.min((i + 1) * _tileWidth, width), height);
      final moving = feathers.where(bounds.overlaps);
      if (moving.isEmpty) {
        canvas.drawPicture(tile.$1);
        continue;
      }
      // Feather only the advancing tip. A finished tile draws its original
      // picture directly, including while another part of the strip arrives.
      canvas.saveLayer(bounds, Paint());
      canvas.drawPicture(tile.$1);
      for (final feather in moving) {
        final area = feather.intersect(bounds);
        // A little light along the rising shoulder gives dark footage a
        // readable edge too. Source-atop preserves the footage's alpha.
        final ink = Paint()
          ..blendMode = BlendMode.srcATop
          ..shader = Gradient.linear(
              feather.topLeft,
              feather.bottomRight,
              const [Color(0x00ffffff), Color(0x1affffff), Color(0x00ffffff)],
              const [0, .56, 1]);
        canvas.drawRect(area, ink);
        ink
          ..blendMode = BlendMode.dstIn
          ..shader =
              Gradient.linear(feather.centerLeft, feather.centerRight, const [
            Color(0xffffffff),
            Color(0xffffffff),
            Color(0xceffffff),
            Color(0x56ffffff),
            Color(0x00ffffff)
          ], const [
            0,
            .16,
            .43,
            .76,
            1
          ]);
        canvas.drawRect(area, ink);
      }
      canvas.restore();
    }
    return drawn;
  }

  void dispose() {
    for (final tile in tiles.values) {
      tile.$1.dispose();
    }
  }
}

/// The panel owns scheduling and view mappings. Source data outlives it.
class CutColorStrips {
  final CutColorStore store;
  final VoidCallback refresh, repaint;
  final _media = <FootageReference, _Media>{};
  final _angles = <LayerReference, _AngleMedia>{};
  bool _angleChanged = false;
  final _visible = <String>{};
  final _spans = <_Span>[];
  final _warm = <_Span>{};
  final _cursor = <_Span, int>{};
  final _frontier = <CutFrameColors, int>{};
  final _pictures = <String, _StripDrawing>{};
  final _arrivals = <_Arrival>[];
  late final Ticker _ticker;
  double _now = 0, _started = 0;
  bool _animate = false;
  Timer? _retry;
  Timer? _seekTimer;
  final _failures = <(CutFrameColors, int), DateTime>{};
  bool _busy = false, _paused = false, _disposed = false;

  CutColorStrips(this.store, this.refresh, this.repaint, TickerProvider vsync) {
    _ticker = vsync.createTicker((elapsed) {
      _now = _started + elapsed.inMicroseconds / 1000;
      _arrivals.removeWhere((a) => _now - a.time >= _riseMs + 240);
      if (_arrivals.isEmpty) _ticker.stop();
      repaint();
    });
  }

  set animate(bool enabled) {
    _animate = enabled;
    if (!enabled && _arrivals.isNotEmpty) {
      _arrivals.clear();
      _ticker.stop();
      repaint();
    }
  }

  set paused(bool value) {
    _paused = value;
    if (!value) _pump();
  }

  // Give the viewer the video decoder while the playhead is moving. One
  // outstanding page can finish. Repeated seeks extend the same quiet period.
  void deferForSeek() {
    _seekTimer?.cancel();
    _seekTimer = Timer(const Duration(milliseconds: 180), () {
      _seekTimer = null;
      _pump();
    });
  }

  void begin() {
    _visible.clear();
    _warm.clear();
    _spans.clear();
  }

  CutFrameColors? _source(FootageReference file, int revision) {
    final former = _media[file];
    if (former?.revision == revision) return former?.colors;
    _media[file] = (revision: revision, colors: former?.colors);
    file.colorStripInfo().then((info) {
      if (_disposed || _media[file]?.revision != revision) return;
      final asset = info == null
          ? null
          : store.source(
              info.$1,
              info.$2,
              info.$3,
              (page, pages) =>
                  file.colorStripRun(key: info.$1, page: page, pages: pages));
      _media[file] = (revision: revision, colors: asset);
      refresh();
      if (former?.colors != asset) repaint();
    }, onError: (Object _) {
      if (!_disposed && _media[file]?.revision == revision) _media.remove(file);
    });
    return former?.colors;
  }

  void want(LayerReference layer, BridgeClip clip, int mediaRevision,
      int editRevision, double from, double to, double width) {
    if (clip.sourceIsSolid || clip.sourceIsAdjustment || to <= from || width <= 0) return;
    final id = clip.id.toString();
    CutFrameColors? direct;
    _Angle? angle;
    var sources = const <String, CutFrameColors>{};
    FootageReference footage(BridgeClip c) => FootageReference(
        internalproject: layer.internalprojectId, internalid: c.source);
    if (!clip.sourceIsComp) {
      direct = _source(footage(clip), mediaRevision);
    } else if (clip.angle case final picked? when !picked.sound) {
      sources = {};
      final row = _angleRow(layer, clip);
      final previous = _angles[row];
      if (previous == null || previous.revision != editRevision) {
        final info = row.getInfo();
        final parts = [
          for (final c in info.clips)
            if (!c.sourceIsSolid && !c.sourceIsComp && !c.sourceIsAdjustment)
              (
                clip: c,
                start: rationalSeconds(c.placeStart),
                end: rationalSeconds(c.placeStart) +
                    rationalSeconds(c.placeDuration)
              )
        ]..sort((a, b) => a.start.compareTo(b.start));
        angle = (offset: rationalSeconds(info.span.startOffset), parts: parts);
      } else {
        angle = previous.angle;
      }
      for (final part in angle.parts) {
        final source = _source(footage(part.clip), mediaRevision);
        if (source != null) sources[part.clip.source.toString()] = source;
      }
      if (previous?.revision != editRevision ||
          !mapEquals(previous?.sources, sources)) {
        _angles[row] = (revision: editRevision, angle: angle, sources: sources);
        _angleChanged = true;
      }
    } else {
      return;
    }
    _visible.add(id);
    void warm(CutFrameColors src) {
      _warm.add((source: src, first: 0, last: (src.length - 1) ~/ _frames));
    }

    if (direct != null) {
      warm(direct);
      if (!clip.retimed) {
        final origin = rationalSeconds(clip.sourceIn);
        _spans.add((source: direct, first: direct.frame(origin + from) ~/ _frames,
            last: direct.frame(origin + to) ~/ _frames));
        return;
      }
    }
    if (angle != null) {
      for (final part in angle.parts) {
        final src = sources[part.clip.source.toString()];
        if (src != null) warm(src);
      }
    }
    final view = _View(clip, direct, angle, sources);
    _spans.addAll(view.sections(from, to, width).map((s) => s.span));
  }

  void finish() {
    if (_angleChanged) {
      _angleChanged = false;
      repaint();
    }
    _pictures.removeWhere((id, cached) {
      if (_visible.contains(id)) return false;
      cached.dispose();
      return true;
    });
    _cursor.removeWhere((span, _) => !_spans.contains(span));
    final sources = _warm.map((s) => s.source).toSet();
    _frontier.removeWhere((src, _) => !sources.contains(src));
    _pump();
  }

  void _pump() {
    if (_busy || _paused || _disposed) return;
    // Disk hits may be shown immediately anywhere. Only the source-wide
    // forward pass is allowed to decode a missing page.
    for (final span in _spans) {
      final first = math.min(span.first, span.last);
      final last = math.max(span.first, span.last);
      var page = _cursor[span] ?? first;
      while (page <= last && span.source.has(page)) {
        page = span.source._runs[span.source._runs.lastKeyBefore(page + 1)!]! + 1;
      }
      if (page > last ||
          (_seekTimer == null && page == (_frontier[span.source] ?? 0))) {
        continue;
      }
      _cursor[span] = last + 1;
      _load(span, page, 0, false);
      return;
    }
    // Restoring saved colors above uses no video decoder. Only new analysis
    // competes with the viewer during the quiet period after a seek.
    if (_seekTimer != null) return;
    for (final span in _warm) {
      var page = _frontier[span.source] ?? 0;
      while (page <= span.last && span.source.has(page)) {
        page = span.source._runs[span.source._runs.lastKeyBefore(page + 1)!]! + 1;
      }
      _frontier[span.source] = page;
      if (page > span.last || _failures.containsKey((span.source, page))) continue;
      var visible = false;
      var count = span.last - page + 1;
      for (final view in _spans.where((s) => s.source == span.source)) {
        final first = math.min(view.first, view.last);
        final last = math.max(view.first, view.last);
        if (first > page) count = math.min(count, first - page);
        if (page >= first && page <= last) {
          visible = true;
          count = math.min(count, last - page + 1);
        }
      }
      _load(span, page, math.min(visible ? 32768 : 256, count), !visible);
      return;
    }
  }

  void _failed(CutFrameColors src, int page) {
    _failures[(src, page)] = DateTime.now().add(const Duration(seconds: 5));
    _retry ??= Timer.periodic(const Duration(seconds: 5), (timer) {
      _failures.removeWhere((_, until) => !until.isAfter(DateTime.now()));
      if (_failures.isEmpty) {
        timer.cancel();
        _retry = null;
      }
      _cursor.clear();
      _pump();
    });
  }

  void _load(_Span span, int page, int pages, bool background) {
    final src = span.source;
    _busy = true;
    store.fill(src, page, pages, !background).then((loaded) {
      if (_disposed) return;
      if (pages == 0) {
        if (loaded.pages == 0) return;
        _cursor[span] = page + loaded.pages;
      } else {
        if (loaded.pages == 0 && !src.has(page)) {
          _failed(src, page);
          return;
        }
        _frontier[src] = page + math.max(1, loaded.pages);
        if (background && !loaded.built) return;
      }
      final extra = math.max<int>(0, loaded.pages - 1);
      final first = pages < 0 ? page - extra : page;
      final last = pages < 0 ? page : page + extra;
      final visible = _spans.any((s) =>
          s.source == src &&
          math.max(s.first, s.last) >= first &&
          math.min(s.first, s.last) <= last);
      if (!visible) return;
      for (final drawing in _pictures.values) {
        drawing.invalidate(src, first, last);
      }
      if (_animate && loaded.built) {
        _arrivals.add((source: src, first: first, last: last, time: _now));
        if (!_ticker.isActive) {
          _started = _now;
          _ticker.start();
        }
      }
      repaint();
    }, onError: (Object _) {
      if (!_disposed) _failed(src, page);
    }).whenComplete(() {
      _busy = false;
      _pump();
    });
  }

  bool paint(
      Canvas canvas, LayerReference layer, BridgeClip clip, Rect box, Rect view, double pxPerSecond,
      {double slip = 0}) {
    if (clip.sourceIsSolid || clip.sourceIsAdjustment || pxPerSecond <= 0 || view.isEmpty) return false;
    final id = clip.id.toString();
    // An edit paints before the post-frame scheduler sees the new placement.
    // Look up resident colors by footage and map them using this paint's clip.
    CutFrameColors? direct;
    _AngleMedia? nested;
    if (clip.sourceIsComp) {
      if (clip.angle == null || clip.angle!.sound) return false;
      nested = _angles[_angleRow(layer, clip)];
      if (nested == null) return false;
    } else {
      final file = FootageReference(
          internalproject: layer.internalprojectId, internalid: clip.source);
      direct = _media[file]?.colors;
      if (direct == null) return false;
    }
    final from = (view.left - box.left) / pxPerSecond + slip;
    final geometry = (
      direct,
      nested,
      clip.sourceIn,
      clip.retimed ? clip.sourceOut : null,
      clip.retimed ? clip.retime : null,
      from,
      view.size,
      pxPerSecond
    );
    var drawing = _pictures[id];
    if (drawing == null || drawing.geometry != geometry || !drawing.valid) {
      drawing?.dispose();
      final row = _View(clip, direct, nested?.angle, nested?.sources ?? const {});
      drawing = _pictures[id] = _StripDrawing(
          geometry,
          row
              .sections(from, from + view.width / pxPerSecond, view.width)
              .toList(),
          from,
          pxPerSecond,
          view.width,
          view.height);
    }
    canvas.save();
    canvas.translate(view.left, view.top);
    final drawn = drawing.draw(canvas, _arrivals, _now);
    canvas.restore();
    return drawn;
  }

  void dispose() {
    _disposed = true;
    for (final cached in _pictures.values) {
      cached.dispose();
    }
    _pictures.clear();
    _retry?.cancel();
    _seekTimer?.cancel();
    _ticker.dispose();
    _angles.clear();
  }
}
