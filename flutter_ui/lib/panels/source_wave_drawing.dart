part of 'source_waveform.dart';

class _WaveBand {
  final int start, end;
  final int lowest, highest;
  Picture? picture;

  _WaveBand(this.start, this.end, this.lowest, this.highest);

  bool overlaps(int first, int count, bool samples) {
    final stride = samples ? _cells : _cells * _block;
    return highest >= first * stride && lowest < (first + count) * stride;
  }

  void clear() {
    picture?.dispose();
    picture = null;
  }
}

class _WaveDrawing {
  final Object geometry;
  final Float64List edges;
  final bands = <_WaveBand>[];
  final Float32List? columns;

  _WaveDrawing(this.geometry, this.edges, SourceWaveQuery? query, bool detailed)
      : columns = query == null ? null : _read(query, edges) {
    final width = edges.length - 1;
    final stride = columns == null || detailed ? 128 : width;
    for (var i = 0; i < width; i += stride) {
      final j = math.min(width, i + stride);
      final start = math.max(0, i - 2);
      final end = math.min(width, j + 2);
      var lo = edges[start], hi = lo;
      for (var x = start + 1; x <= end; x++) {
        lo = math.min(lo, edges[x]);
        hi = math.max(hi, edges[x]);
      }
      bands.add(_WaveBand(i, j, lo.floor(), hi.floor()));
    }
  }

  static Float32List? _read(SourceWaveQuery query, Float64List edges) {
    final width = edges.length - 1;
    Float32List? columns;
    for (var start = 0; start < width; start += 32768) {
      final count = math.min(32768, width - start);
      final values = query(count == width
          ? edges
          : Float64List.sublistView(edges, start, start + count + 1));
      if (values.length % (count * 3) != 0 ||
          !_validPlanes(values.length ~/ (count * 3))) {
        return null;
      }
      if (count == width) return values;
      final stride = values.length ~/ count;
      columns ??= Float32List(width * stride);
      if (columns.length != width * stride) return null;
      columns.setRange(start * stride, (start + count) * stride, values);
    }
    return columns;
  }

  void invalidate(int first, int count, bool samples) {
    if (!samples && columns != null) return;
    for (final part in bands) {
      if (part.overlaps(first, count, samples)) part.clear();
    }
  }

  void dispose() {
    for (final part in bands) {
      part.clear();
    }
  }
}

class _WavePath {
  _WavePath(this.ink);

  final Color ink;
  final _outer = Path(), _inner = Path();
  final _high = [<Offset>[], <Offset>[]], _low = [<Offset>[], <Offset>[]];
  final _core = [<Offset>[], <Offset>[]], _base = [<Offset>[], <Offset>[]];

  void add(int c, double x, double high, double low, double core, double base) {
    _high[c].add(Offset(x, high));
    _low[c].add(Offset(x, low));
    _core[c].add(Offset(x, core));
    _base[c].add(Offset(x, base));
  }

  void close(int c) {
    if (_high[c].isEmpty) return;
    _outer.addPolygon([..._high[c], ..._low[c].reversed], true);
    _inner.addPolygon([..._core[c], ..._base[c].reversed], true);
    _high[c].clear();
    _low[c].clear();
    _core[c].clear();
    _base[c].clear();
  }

  void paint(Canvas canvas) {
    close(0);
    close(1);
    canvas.drawPath(
        _outer, Paint()..color = ink.withValues(alpha: ink.a * .58));
    canvas.drawPath(_inner, Paint()..color = ink);
    canvas.drawPath(
        _outer,
        Paint()
          ..color = ink
          ..style = PaintingStyle.stroke
          ..strokeWidth = .7);
  }
}

class WaveformWindow {
  WaveformWindow(BridgeAudioPeaks peaks)
      : start = peaks.startSeconds,
        end = peaks.endSeconds,
        step = (peaks.endSeconds - peaks.startSeconds) / peaks.buckets,
        planes = peaks.channels * peaks.bands,
        count = peaks.buckets,
        values = peaks.values;

  final double start, end, step;
  final int count, planes;
  final Float32List values;

  bool covers(double a, double b) => a >= start - 1e-8 && b <= end + 1e-8;

  bool aligned(double a, double width) {
    if ((width - step).abs() > 1e-6 * step) return false;
    final i = (a - start) / step;
    return (i - i.round()).abs() < 1e-5;
  }

  Float32List columns(Float64List samples) {
    final result = Float32List((samples.length - 1) * 3 * planes);
    for (var x = 0; x + 1 < samples.length; x++) {
      final a = samples[x] / _rate, b = samples[x + 1] / _rate;
      for (var p = 0; p < planes; p++) {
        column(a, b, result, (x * planes + p) * 3, p);
      }
    }
    return result;
  }

  void column(double a, double b, Float32List out, int at, [int plane = 0]) {
    final offset = plane * count;
    if (a >= end || b <= start) {
      out[at + 2] = double.nan;
      return;
    }
    final cell = ((a - start) / step).round();
    if (cell >= 0 && cell < count && aligned(a, b - a)) {
      out.setRange(at, at + 3, values, (offset + cell) * 3);
      return;
    }
    final lo = math.max(a, start);
    final hi = math.min(b, end);
    final first = ((lo - start) / step + 1e-8).floor().clamp(0, count - 1);
    final last = ((hi - start) / step - 1e-8).ceil().clamp(first + 1, count);
    var low = double.infinity, high = double.negativeInfinity, energy = 0.0;
    for (var i = first; i < last; i++) {
      final j = (offset + i) * 3;
      final rms = values[j + 2];
      low = math.min(low, values[j]);
      high = math.max(high, values[j + 1]);
      energy += rms * rms;
    }
    if (!low.isFinite) {
      out[at + 2] = double.nan;
      return;
    }
    out[at] = low;
    out[at + 1] = high;
    out[at + 2] = math.sqrt(energy / (last - first));
  }
}
