import 'dart:math' as math;
import 'dart:typed_data';

typedef SplashRamp = List<int>;

const double splashLoopSeconds = 15;

Uint8List splashField(int width, int height, double phase, SplashRamp ramp,
    {bool deepBelow = true, Uint8List? out}) {
  final bytes = out != null && out.length == width * height * 4
      ? out
      : Uint8List(width * height * 4);
  final turn = phase * 2 * math.pi;
  final aspect = width / height;
  final r = [for (final c in ramp) (c >> 16) & 0xff];
  final g = [for (final c in ramp) (c >> 8) & 0xff];
  final b = [for (final c in ramp) c & 0xff];
  final top = ramp.length - 1;

  final fold = Float64List(width), swellX = Float64List(width);
  final swellY = Float64List(height), swellX2 = Float64List(width);
  final crisp = Float64List(width), blend = Float64List(width);
  final tilt = 0.30 + 0.07 * math.sin(turn + 0.9);
  final lift = 0.60 + 0.045 * math.sin(turn + 2.4);
  final turnAt = 0.62 + 0.10 * math.sin(turn + 0.3);
  const edge = 2.0;
  for (var i = 0; i < width; i++) {
    final x = (i + 0.5) / width;
    fold[i] = lift -
        tilt * x +
        0.085 * math.sin(4.2 * x - turn + 0.4) +
        0.032 * math.sin(7.9 * x + 2 * turn + 1.1);
    swellX[i] = 2.2 * x * aspect - turn;
    swellX2[i] = 1.3 * x * aspect + turn + 1.7;
    var m = ((x - (turnAt - 0.55)) / 0.65).clamp(0.0, 1.0);
    m = m * m * (3 - 2 * m);
    crisp[i] = m;
    blend[i] = 0.30 * (1 - m) * (1 - m) + edge / height;
  }
  for (var j = 0; j < height; j++) {
    swellY[j] = 2.6 * (j + 0.5) / height;
  }

  final bloomX = 0.5 + 0.32 * math.sin(turn + 1.0);
  final bloomY = 0.38 + 0.22 * math.sin(2 * turn + 0.2);
  final breath = 0.04 * math.sin(turn + 3.0);
  var at = 0;
  for (var j = 0; j < height; j++) {
    final y = (j + 0.5) / height;
    final dy = y - bloomY;
    for (var i = 0; i < width; i++) {
      final x = (i + 0.5) / width;
      final d = deepBelow ? (1 - y) - fold[i] : y - (1 - fold[i]);
      final soft = blend[i];
      double t;
      if (d > soft) {
        t = _pale(d);
      } else {
        final away = math.min(-math.min(d, 0.0) * 1.4, 1.0);
        final deep = 0.16 +
            0.84 * math.pow(away, 1.15) -
            0.34 * crisp[i] * math.exp(-away * 9);
        if (d < -soft) {
          t = deep;
        } else {
          final k = (d + soft) / (2 * soft);
          final s = k * k * (3 - 2 * k);
          t = deep * (1 - s) + _pale(d) * s;
        }
      }
      final dx = (x - bloomX) * aspect;
      t += 0.09 * math.sin(swellX[i] + swellY[j]) +
          0.05 * math.sin(swellX2[i] - 1.8 * swellY[j]) +
          0.10 * (x - 0.45) +
          breath -
          0.15 * math.exp(-(dx * dx + dy * dy) / 0.07);
      t = t < 0 ? 0 : (t > 1 ? 1 : t);
      final p = (1 - t) * top;
      final k = p >= top ? top - 1 : p.floor();
      var s = p - k;
      s = s * s * (3 - 2 * s);
      bytes[at++] = (r[k] + (r[k + 1] - r[k]) * s).round();
      bytes[at++] = (g[k] + (g[k + 1] - g[k]) * s).round();
      bytes[at++] = (b[k] + (b[k + 1] - b[k]) * s).round();
      bytes[at++] = 255;
    }
  }
  return bytes;
}

double _pale(double d) =>
    0.20 + 0.40 * math.pow(math.max(math.min(d * 0.95, 1.0), 0.0), 1.05);
