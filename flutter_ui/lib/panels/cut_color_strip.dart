import 'dart:async';
import 'dart:collection';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui';

import '../src/rust/api/footage.dart';
import '../src/rust/api/layer.dart';
import 'graph_maths.dart' show evaluateScalar, keysOf, rationalSeconds;

const _frames = 64;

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
  final Uint16List sums;
  _ColorPage(this.frames) : sums = Uint16List((frames.length + 1) * 4) {
    for (var i = 0; i < frames.length; i++) {
      final color = frames[i];
      for (var c = 0; c < 4; c++) {
        sums[(i + 1) * 4 + c] = sums[i * 4 + c] + ((color >> (c * 8)) & 255);
      }
    }
  }
}

/// A single interpreted source frame sequence shared by all placements.
class CutFrameColors {
  final String key;
  final double fps;
  final int length;
  Future<Uint32List> Function(int) read;
  final _pages = SplayTreeMap<int, _ColorPage>();
  CutFrameColors(this.key, this.fps, this.length, this.read);

  int frame(double seconds) => (seconds * fps).floor().clamp(0, length - 1);
  bool has(int page) => _pages.containsKey(page);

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
      if (left == right) return left;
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
    if (weight <= 0) return _at(((lo + hi) * .5).floor());
    int channel(int i) => (acc[i] / weight).round().clamp(0, 255);
    return Color.fromARGB(channel(3), channel(2), channel(1), channel(0));
  }

  Color? _at(int n) {
    final p = n ~/ _frames, offset = n % _frames;
    final data = _pages[p];
    if (data != null) {
      return Color(data.frames[math.min(offset, data.frames.length - 1)]);
    }
    final before = _pages.lastKeyBefore(p), after = _pages.firstKeyAfter(p);
    if (before == null) {
      return after == null ? null : Color(_pages[after]!.frames.first);
    }
    final left = _pages[before]!.frames;
    if (after == null) return Color(left.last);
    final x = before * _frames + left.length - 1;
    return Color.lerp(Color(left.last), Color(_pages[after]!.frames.first),
        (n - x) / (after * _frames - x));
  }
}

class CutColorStore {
  static final _sessions = Expando<CutColorStore>();
  static CutColorStore of(Object session) =>
      _sessions[session] ??= CutColorStore();
  final _assets = <String, CutFrameColors>{};
  final _requests = <(CutFrameColors, int), Future<bool>>{};
  final _resident = <(CutFrameColors, int), int>{};
  int _bytes = 0;
  CutFrameColors source(String key, double fps, int frames,
      Future<Uint32List> Function(int) read) {
    final asset =
        _assets.putIfAbsent(key, () => CutFrameColors(key, fps, frames, read));
    // A relink or a new project can reach the same source through a different
    // footage handle. Keep the live handle for subsequent missing pages.
    asset.read = read;
    return asset;
  }

  Future<bool> fill(CutFrameColors source, int page) {
    final key = (source, page);
    if (source.has(page)) return Future.value(false);
    return _requests.putIfAbsent(key, () async {
      try {
        final frames = await source.read(page);
        if (frames.isEmpty || frames.length > _frames) return false;
        final data = _ColorPage(frames);
        source._pages[page] = data;
        final size = data.sums.lengthInBytes + frames.lengthInBytes;
        _bytes += size;
        _resident[key] = size;
        while (_bytes > 96 * 1024 * 1024 && _resident.length > 1) {
          final first = _resident.keys.first;
          _bytes -= _resident.remove(first)!;
          first.$1._pages.remove(first.$2);
        }
        return true;
      } finally {
        _requests.remove(key);
      }
    });
  }
}

typedef _Part = ({BridgeClip clip, double start, double end});
typedef _Angle = ({double offset, List<_Part> parts});
typedef _Media = ({int revision, CutFrameColors? colors});
typedef _Span = ({CutFrameColors source, int first, int last});
typedef _Sample = (CutFrameColors, double);

class _View {
  final BridgeClip clip;
  final CutFrameColors? direct;
  final _Angle? angle;
  final Map<String, CutFrameColors> sources;
  _View(this.clip, this.direct, this.angle, this.sources);

  _Sample? at(double along) {
    final time = _sourceTime(clip, along);
    if (direct case final source?) return (source, time);
    final map = angle;
    if (map == null) return null;
    final t = time - map.offset;
    var lo = 0, hi = map.parts.length;
    while (lo < hi) {
      final m = (lo + hi) ~/ 2;
      if (map.parts[m].start <= t) {
        lo = m + 1;
      } else {
        hi = m;
      }
    }
    if (lo == 0) return null;
    final part = map.parts[lo - 1];
    if (t >= part.end) return null;
    final source = sources[part.clip.source.toString()];
    return source == null
        ? null
        : (source, _sourceTime(part.clip, t - part.start));
  }
}

/// The panel owns scheduling and view mappings. Source data outlives it.
class CutColorStrips {
  final CutColorStore store;
  final VoidCallback refresh, repaint;
  final _media = <FootageReference, _Media>{};
  final _angles = <LayerReference, (int, _Angle)>{};
  final _views = <String, _View>{};
  final _visible = <String>{};
  final _priority = <(CutFrameColors, int)>{};
  final _spans = <_Span>[];
  final _warm = <_Span>{};
  final _cursor = <_Span, int>{};
  final _clipSpans = <String, List<_Span>>{};
  final _pictures = <String, (Object, Picture)>{};
  final _failures = <(CutFrameColors, int), DateTime>{};
  bool _busy = false, _paused = false, _disposed = false;

  CutColorStrips(this.store, this.refresh, this.repaint);
  set paused(bool value) {
    _paused = value;
    if (!value) _pump();
  }

  void begin() {
    _visible.clear();
    _warm.clear();
    _spans.clear();
    _priority.clear();
    _clipSpans.clear();
  }

  CutFrameColors? _source(FootageReference file, int revision) {
    final former = _media[file];
    if (former?.revision == revision) return former?.colors;
    _media[file] = (revision: revision, colors: former?.colors);
    file.colorStripInfo().then((info) {
      if (_disposed || _media[file]?.revision != revision) return;
      final asset = info == null
          ? null
          : store.source(info.$1, info.$2, info.$3,
              (page) async => (await file.colorStripRun(key: info.$1, page: page, pages: 1)).$1);
      _media[file] = (revision: revision, colors: asset);
      refresh();
      if (former?.colors != asset) {
        for (final entry in _views.entries) {
          if (entry.value.angle != null) _pictures.remove(entry.key)?.$2.dispose();
        }
        repaint();
      }
    }, onError: (Object _) {
      if (!_disposed && _media[file]?.revision == revision) _media.remove(file);
    });
    return former?.colors;
  }

  void want(LayerReference layer, BridgeClip clip, int mediaRevision,
      int editRevision, double from, double to, double width) {
    if (clip.sourceIsSolid || to <= from || width <= 0) return;
    final id = clip.id.toString();
    CutFrameColors? direct;
    _Angle? angle;
    final sources = <String, CutFrameColors>{};
    FootageReference footage(BridgeClip c) => FootageReference(
        internalproject: layer.internalprojectId, internalid: c.source);
    if (!clip.sourceIsComp) {
      direct = _source(footage(clip), mediaRevision);
    } else if (clip.angle case final picked? when !picked.sound) {
      final row = LayerReference(
          internalprojectId: layer.internalprojectId,
          internalcompId: clip.source,
          internallayerId: picked.id);
      if (_angles[row]?.$1 != editRevision) {
        final info = row.getInfo();
        final parts = [
          for (final c in info.clips)
            if (!c.sourceIsSolid && !c.sourceIsComp)
              (
                clip: c,
                start: rationalSeconds(c.placeStart),
                end: rationalSeconds(c.placeStart) +
                    rationalSeconds(c.placeDuration)
              )
        ]..sort((a, b) => a.start.compareTo(b.start));
        _angles[row] = (
          editRevision,
          (offset: rationalSeconds(info.span.startOffset), parts: parts)
        );
      }
      angle = _angles[row]!.$2;
      for (final part in angle.parts) {
        final source = _source(footage(part.clip), mediaRevision);
        if (source != null) sources[part.clip.source.toString()] = source;
      }
    } else {
      return;
    }
    final view = _View(clip, direct, angle, sources);
    _views[id] = view;
    _visible.add(id);
    void warm(CutFrameColors src, BridgeClip placement) {
      final a = src.frame(rationalSeconds(placement.sourceIn)) ~/ _frames;
      final b =
          src.frame(rationalSeconds(placement.sourceOut) - 1e-9) ~/ _frames;
      _warm.add((source: src, first: math.min(a, b), last: math.max(a, b)));
    }

    if (direct != null) warm(direct, clip);
    if (angle != null) {
      for (final part in angle.parts) {
        final src = sources[part.clip.source.toString()];
        if (src != null) warm(src, part.clip);
      }
    }
    // Seed the two ends and successively bisect the visible time range. These
    // are addresses into the same source index at every zoom.
    final divisions = (width / 24).ceil().clamp(1, 128);
    void request(double t) {
      if (view.at(t) case (final src, final seconds)) {
        final page = src.frame(seconds) ~/ _frames;
        if (!src.has(page)) _priority.add((src, page));
      }
    }

    request(from);
    request(to);
    for (var div = 2; div < 2 * divisions; div *= 2) {
      for (var i = 1; i < div; i += 2) {
        request(from + (to - from) * i / div);
      }
    }
    final stops = [
      from,
      if (clip.retimed)
        ...keysOf(clip.retime)
            .map((k) => rationalSeconds(k.time))
            .where((t) => t > from && t < to),
      to
    ]..sort();
    for (var i = 1; i < stops.length; i++) {
      final a = view.at(stops[i - 1]), b = view.at(stops[i]);
      if (a != null && b != null && a.$1 == b.$1) {
        final x = a.$1.frame(a.$2) ~/ _frames, y = b.$1.frame(b.$2) ~/ _frames;
        final span =
            (source: a.$1, first: math.min(x, y), last: math.max(x, y));
        _spans.add(span);
        (_clipSpans[id] ??= []).add(span);
      }
    }
  }

  void finish() {
    _views.removeWhere((id, _) => !_visible.contains(id));
    _pictures.removeWhere((id, cached) {
      if (_visible.contains(id)) return false;
      cached.$2.dispose();
      return true;
    });
    final live = {..._spans, ..._warm};
    _cursor.removeWhere((span, _) => !live.contains(span));
    _pump();
  }

  void _pump() {
    if (_busy || _paused || _disposed) return;
    (CutFrameColors, int)? request;
    while (_priority.isNotEmpty && request == null) {
      final key = _priority.first;
      _priority.remove(key);
      if (!key.$1.has(key.$2) &&
          !(_failures[key]?.isAfter(DateTime.now()) ?? false)) {
        request = key;
      }
    }
    if (request == null) {
      for (final span in _spans.followedBy(_warm)) {
        var page = _cursor[span] ?? span.first;
        while (page <= span.last &&
            (span.source.has(page) ||
                (_failures[(span.source, page)]?.isAfter(DateTime.now()) ??
                    false))) {
          page++;
        }
        _cursor[span] = page + 1;
        if (page <= span.last) {
          request = (span.source, page);
          break;
        }
      }
    }
    if (request == null) return;
    final (src, page) = request;
    _busy = true;
    store.fill(src, page).then((loaded) {
      if (_disposed) return;
      if (!loaded && !src.has(page)) {
        _failures[(src, page)] = DateTime.now().add(const Duration(seconds: 5));
      } else {
        var dirty = false;
        for (final entry in _views.entries) {
          if ((_clipSpans[entry.key]?.any((s) =>
                      s.source == src && s.first <= page && page <= s.last) ??
                  false) ||
              entry.value.sources.containsValue(src)) {
            _pictures.remove(entry.key)?.$2.dispose();
            dirty = true;
          }
        }
        if (dirty) repaint();
      }
    }, onError: (Object _) {
      _failures[(src, page)] = DateTime.now().add(const Duration(seconds: 5));
    }).whenComplete(() {
      _busy = false;
      _pump();
    });
  }

  bool paint(
      Canvas canvas, BridgeClip clip, Rect box, Rect view, double pxPerSecond,
      {double slip = 0}) {
    final row = _views[clip.id.toString()];
    if (row == null || pxPerSecond <= 0 || view.isEmpty) return false;
    final anchor = (view.left / 256).floorToDouble() * 256;
    final id = clip.id.toString();
    final geometry = (
      row.direct,
      row.angle,
      clip.sourceIn,
      clip.sourceOut,
      clip.retime,
      view,
      box.left,
      pxPerSecond,
      slip
    );
    final destination = canvas;
    void draw(Picture picture) {
      destination.save();
      destination.translate(anchor, 0);
      destination.drawPicture(picture);
      destination.restore();
    }

    if (_pictures[id] case final cached? when cached.$1 == geometry) {
      draw(cached.$2);
      return true;
    }
    final recorder = PictureRecorder();
    canvas = Canvas(recorder);
    final width = view.width.ceil().clamp(1, 16384);
    final step = view.width / width;
    final colors = <Color>[];
    var drawn = false;
    var left = view.left - anchor;
    _Sample? sample(double x) => row.at((x - box.left) / pxPerSecond + slip);
    var a = sample(view.left);

    void flush(double end) {
      if (colors.isEmpty) return;
      final rect = Rect.fromLTRB(left, view.top, end, view.bottom);
      final paint = Paint();
      if (colors.length == 1) {
        paint.color = colors.first;
      } else {
        paint.shader = Gradient.linear(
            rect.centerLeft,
            rect.centerRight,
            colors,
            [for (var i = 0; i < colors.length; i++) (i + .5) / colors.length]);
      }
      canvas.drawRect(rect, paint);
      colors.clear();
      drawn = true;
    }

    for (var i = 0; i < width; i++) {
      final x = view.left + i * step;
      final b = sample(x + step);
      final color = a?.$1.color(a.$2, b?.$1 == a.$1 ? b!.$2 : a.$2);
      if (color != null) {
        if (colors.isEmpty) left = x - anchor;
        colors.add(color);
      } else {
        flush(x - anchor);
      }
      a = b;
    }
    flush(view.right - anchor);
    final picture = recorder.endRecording();
    _pictures.remove(id)?.$2.dispose();
    if (drawn) {
      draw(picture);
      _pictures[id] = (geometry, picture);
    } else {
      picture.dispose();
    }
    return drawn;
  }

  void dispose() {
    _disposed = true;
    for (final cached in _pictures.values) {
      cached.$2.dispose();
    }
    _pictures.clear();
    _priority.clear();
    _views.clear();
  }
}
