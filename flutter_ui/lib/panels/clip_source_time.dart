import 'dart:math' as math;

import '../src/rust/api/layer.dart';
import 'graph_maths.dart' show evaluateScalar, keysOf, rationalSeconds;

extension ClipSourceTime on BridgeClip {
  double sourceTime(double along) {
    final first = rationalSeconds(sourceIn);
    if (!retimed) return first + along;
    final value = evaluateScalar(retime, along);
    if (sourceMap?.unclamped == true) return value;
    final last = rationalSeconds(sourceOut);
    return value.clamp(math.min(first, last), math.max(first, last));
  }

  Iterable<double> get sourceTurns {
    if (!retimed) return const [];
    return sourceMap?.turns.map(rationalSeconds) ??
        keysOf(retime).map((k) => rationalSeconds(k.time));
  }

  (double, double) get sourceBounds {
    final first = rationalSeconds(sourceIn);
    final last = rationalSeconds(sourceOut);
    if (sourceMap?.unclamped != true) return (first, last);
    var lo = math.min(first, last), hi = math.max(first, last);
    for (final t in sourceTurns) {
      final s = sourceTime(t);
      lo = math.min(lo, s);
      hi = math.max(hi, s);
    }
    return (lo, hi);
  }
}
