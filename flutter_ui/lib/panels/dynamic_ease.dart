import 'dart:math' as math;

import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';

const double backStrength = 1.70158;

final List<(BridgeDynamicKind, BridgeEaseDirection)> dynamicShapes = [
  for (final kind in const [
    BridgeDynamicKind.bounce,
    BridgeDynamicKind.elastic,
    BridgeDynamicKind.back,
  ])
    for (final direction in BridgeEaseDirection.values) (kind, direction),
];

BridgeDynamicSide defaultDynamicSide(
        BridgeDynamicKind kind, BridgeEaseDirection direction) =>
    BridgeDynamicSide(
        kind: kind, direction: direction, amplitude: 1, period: 0.3);

BridgeDynamicSide reversedDynamicSide(BridgeDynamicSide side) =>
    BridgeDynamicSide(
        kind: side.kind,
        direction: switch (side.direction) {
          BridgeEaseDirection.in_ => BridgeEaseDirection.out,
          BridgeEaseDirection.out => BridgeEaseDirection.in_,
          BridgeEaseDirection.inOut => BridgeEaseDirection.inOut,
        },
        amplitude: side.amplitude,
        period: side.period);

double dynamicShape(BridgeDynamicSide ease, double u) {
  if (u <= 0) return 0;
  if (u >= 1) return 1;
  return switch (ease.kind) {
    BridgeDynamicKind.back => _back(ease, u),
    BridgeDynamicKind.bounce => _bounce(ease, u),
    BridgeDynamicKind.elastic => _elastic(ease, u),
  };
}

double dynamicSlope(BridgeDynamicSide ease, double u) {
  const h = 1e-4;
  final lo = math.max(u - h, 0.0), hi = math.min(u + h, 1.0);
  return (dynamicShape(ease, hi) - dynamicShape(ease, lo)) / (hi - lo);
}

double _back(BridgeDynamicSide ease, double u) {
  final s = backStrength * math.max(ease.amplitude, 0.0);
  switch (ease.direction) {
    case BridgeEaseDirection.in_:
      return u * u * ((s + 1) * u - s);
    case BridgeEaseDirection.out:
      final w = u - 1;
      return w * w * ((s + 1) * w + s) + 1;
    case BridgeEaseDirection.inOut:
      final s2 = s * 1.525;
      if (u < 0.5) {
        final p = 2 * u;
        return 0.5 * p * p * ((s2 + 1) * p - s2);
      }
      final p = 2 * u - 2;
      return 0.5 * (p * p * ((s2 + 1) * p + s2) + 2);
  }
}

double _elastic(BridgeDynamicSide ease, double u) {
  final a = math.max(ease.amplitude, 1.0);
  final p = ease.period.clamp(0.02, 2.0).toDouble();
  const tau = 2 * math.pi;
  final floor = math.pow(2, -10).toDouble();
  double decay(double x) => (math.pow(2, -10 * x) - floor) / (1 - floor);
  double outE(double u, double p) {
    final s = p / tau * math.asin(1 / a);
    return a * decay(u) * math.sin((u - s) * tau / p) + 1;
  }

  double inE(double u, double p) => 1 - outE(1 - u, p);
  return switch (ease.direction) {
    BridgeEaseDirection.out => outE(u, p),
    BridgeEaseDirection.in_ => inE(u, p),
    BridgeEaseDirection.inOut when u < 0.5 => 0.5 * inE(2 * u, 2 * p),
    BridgeEaseDirection.inOut => 0.5 * outE(2 * u - 1, 2 * p) + 0.5,
  };
}

double _bounceFall(double e, int n) {
  var sum = 0.0;
  for (var k = 1; k <= n; k++) {
    sum += math.pow(e, k);
  }
  return 1 / (1 + 2 * sum);
}

double _bounceOut(double e, int n, double u) {
  final fall = _bounceFall(e, n);
  if (u < fall) return math.pow(u / fall, 2).toDouble();
  var start = fall;
  for (var k = 1; k <= n; k++) {
    final half = fall * math.pow(e, k);
    if (u < start + 2 * half || k == n) {
      final x = (u - start - half) / half;
      return 1 - math.pow(e, 2 * k) * (1 - x * x);
    }
    start += 2 * half;
  }
  return 1;
}

double _bounce(BridgeDynamicSide ease, double u) {
  final e = (0.5 * ease.amplitude).clamp(0.05, 0.95).toDouble();
  final n = (ease.period * 10).round().clamp(1, 12);
  double bounceIn(double u) => 1 - _bounceOut(e, n, 1 - u);
  return switch (ease.direction) {
    BridgeEaseDirection.out => _bounceOut(e, n, u),
    BridgeEaseDirection.in_ => bounceIn(u),
    BridgeEaseDirection.inOut when u < 0.5 => 0.5 * bounceIn(2 * u),
    BridgeEaseDirection.inOut => 0.5 * _bounceOut(e, n, 2 * u - 1) + 0.5,
  };
}
