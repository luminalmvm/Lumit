part of 'cut_waveforms.dart';

typedef _WaveShapes = ({
  Path peaks,
  Path energy,
  Path? signal,
  double lineWeight
});

/// Heights are shared by the immutable drawing and the moving build front.
/// The last source group can be shorter than the rest at a clip's trim.
class _WaveProjection {
  final Float32List heights;
  final Float32List? samples;
  final int buckets, stride, channelCount;
  final double lineWeight;
  late final int count = (buckets + stride - 1) ~/ stride;
  double boundary(int i) => math.min(i * stride, buckets) / buckets;

  _WaveProjection(this.heights, this.buckets, this.stride, this.channelCount,
      this.samples, this.lineWeight);

  late final channels = [
    for (var c = 0; c < channelCount; c++)
      trace(c, 0, count, boundary, (_, y) => y),
  ];

  _WaveShapes trace(int channel, int first, int stop, double Function(int) xAt,
      double Function(double, double) yAt) {
    final base = channel * count * 4;
    final outline = lineWeight < 1
        ? List<Offset>.filled((stop - first) * 4, Offset.zero)
        : null;
    final body = outline == null
        ? null
        : List<Offset>.filled(outline.length, Offset.zero);
    final points = samples == null ? null : <Offset>[];
    for (var i = first; i < stop; i++) {
      final l = xAt(i), r = xAt(i + 1), mid = (l + r) * .5;
      if (points != null) {
        final y = samples![base + i * 4];
        if (i == 0) points.add(Offset(l, yAt(l, y)));
        points.add(Offset(mid, yAt(mid, y)));
        if (i == count - 1) points.add(Offset(r, yAt(r, y)));
      }
      if (outline == null || body == null) continue;
      final left = i == 0 ? l : l + (mid - l) * lineWeight;
      final right = i == count - 1 ? r : r + (mid - r) * lineWeight;
      final at = base + i * 4;
      final top = (i - first) * 2, bottom = outline.length - top - 1;
      outline[top] = Offset(left, yAt(left, heights[at]));
      outline[top + 1] = Offset(right, yAt(right, heights[at]));
      outline[bottom] = Offset(left, yAt(left, heights[at + 1]));
      outline[bottom - 1] = Offset(right, yAt(right, heights[at + 1]));
      body[top] = Offset(left, yAt(left, heights[at + 2]));
      body[top + 1] = Offset(right, yAt(right, heights[at + 2]));
      body[bottom] = Offset(left, yAt(left, heights[at + 3]));
      body[bottom - 1] = Offset(right, yAt(right, heights[at + 3]));
    }
    final peaks = Path(), energy = Path();
    if (outline != null && body != null) {
      peaks.addPolygon(outline, true);
      energy.addPolygon(body, true);
    }
    final signal = points == null ? null : (Path()..addPolygon(points, false));
    return (
      peaks: peaks,
      energy: energy,
      signal: signal,
      lineWeight: lineWeight
    );
  }
}

void _drawChannel(
    Canvas canvas, _WaveShapes shapes, Paint outline, Paint core) {
  if (shapes.lineWeight < 1) {
    canvas.drawPath(shapes.peaks, outline);
    canvas.drawPath(shapes.energy, core);
  }
  if (shapes.signal case final signal?) {
    final color = core.color;
    core.color = color.withValues(alpha: color.a * shapes.lineWeight);
    core.style = PaintingStyle.stroke;
    core.strokeWidth = 0;
    canvas.drawPath(signal, core);
    core.style = PaintingStyle.fill;
    core.color = color;
  }
}

/// Fixed source buckets are the inputs to the drawing. Between two zoom
/// thresholds each child envelope moves toward its parent's extrema and energy.
class CutWaveTile {
  final double start;
  final double end;
  final BridgeAudioPeaks data;
  final bool samples;
  late final int cost = 32 + 2 * data.buckets * data.channels;
  final _levels = <int, Float32List>{};
  late final _base = _WaveProjection(_heights(1), data.buckets, 1,
      data.channels, samples ? _heights(1) : null, samples ? 1 : 0);
  final channels = <_WaveShapes>[];
  double? _lastScale;
  _WaveProjection? _lastProjection;

  CutWaveTile(this.start, this.end, this.data, {required this.samples}) {
    final n = data.buckets;
    if (n <= 0 ||
        data.bands < 1 ||
        data.values.length < data.channels * data.bands * n * 3) {
      return;
    }
    channels.addAll(_base.channels);
  }

  // Four displayed heights per cell. Group on the source clock so a transient
  // stays in its original column as its neighbours taper toward it.
  Float32List _heights(int stride) => _levels.putIfAbsent(stride, () {
        final n = data.buckets, count = (n + stride - 1) ~/ stride;
        final result = Float32List(count * data.channels * 4);
        double y(double v) => -v.sign * math.sqrt(math.sqrt(v.abs()));
        for (var c = 0; c < data.channels; c++) {
          final base = c * data.bands * n * 3;
          for (var j = 0; j < count; j++) {
            final first = j * stride, stop = math.min(n, first + stride);
            var low = double.infinity,
                high = double.negativeInfinity,
                power = 0.0;
            for (var i = first; i < stop; i++) {
              final at = base + i * 3;
              low = math.min(low, data.values[at]);
              high = math.max(high, data.values[at + 1]);
              final rms = data.values[at + 2];
              power += rms * rms;
            }
            final rms = math.sqrt(power / (stop - first));
            final at = (c * count + j) * 4;
            if (samples && stride == 1) {
              final point = y((low + high) * .5);
              result.fillRange(at, at + 4, point);
              continue;
            }
            result[at] = y(high);
            result[at + 1] = y(low);
            result[at + 2] = y(rms.clamp(low, high));
            result[at + 3] = y((-rms).clamp(low, high));
          }
        }
        return result;
      });

  _WaveProjection _atScale(double secondsPerPixel) {
    final n = data.buckets;
    final ratio = secondsPerPixel * n / (end - start);
    if (ratio <= 1 || n < 2) return _base;
    if (_lastScale == secondsPerPixel) return _lastProjection!;
    final octave =
        (math.log(ratio) / math.ln2).clamp(0.0, (n - 1).bitLength.toDouble());
    final stride = 1 << octave.floor();
    final fraction = octave - octave.floor();
    final mix = fraction * fraction * (3 - 2 * fraction);
    final count = (n + stride - 1) ~/ stride, parents = (count + 1) ~/ 2;
    final fine = _heights(stride);
    var heights = fine;
    if (mix > 0 && count > 1) {
      final coarse = _heights(stride * 2);
      heights = Float32List(fine.length);
      for (var c = 0; c < data.channels; c++) {
        for (var i = 0; i < count; i++) {
          final child = (c * count + i) * 4,
              parent = (c * parents + i ~/ 2) * 4;
          for (var edge = 0; edge < 4; edge++) {
            final a = fine[child + edge], b = coarse[parent + edge];
            heights[child + edge] = a + (b - a) * mix;
          }
        }
      }
    }
    final line = samples && stride == 1;
    _lastScale = secondsPerPixel;
    return _lastProjection = _WaveProjection(heights, n, stride, data.channels,
        line ? fine : null, line ? 1 - mix : 0);
  }
}
