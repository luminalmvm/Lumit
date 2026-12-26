import 'dart:math' as math;

import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import 'curve_window.dart';
import 'graph_maths.dart'
    show
        evaluateKeysAcceleration,
        evaluateKeysSpeed,
        evaluateScalar,
        keysOf,
        rationalSeconds;

class ClipClocks {
  final _work = Expando<CurveWindow>();
  final void Function() refresh;
  int version = 0;

  ClipClocks(this.refresh);

  ClipSourceTime? read(BridgeClip clip) {
    if (ClipSourceTime.keyed(clip) case final clock?) return clock;
    final ready = _work[clip]?.ready;
    return ready == null || ready.data.isEmpty
        ? null
        : ClipSourceTime._(clip, ready);
  }

  ClipSourceTime? visible(
      BridgeClip clip, double start, double end, double pixels) {
    if (ClipSourceTime.keyed(clip) case final clock?) return clock;
    final map = clip.sourceMap;
    if (map == null || !start.isFinite || !end.isFinite || !pixels.isFinite) {
      return null;
    }
    final request = _work[clip] ??= CurveWindow(() {
      version++;
      refresh();
    });
    final data = request.visible(map.clock, start, end,
        (pixels * 3).ceil().clamp(64, 8192), map.clock.sourceWindow);
    return data == null || data.data.isEmpty
        ? null
        : ClipSourceTime._(clip, data);
  }
}

class ClipSourceTime {
  final BridgeClip clip;
  final CurveSamples? _samples;
  ClipSourceTime._(this.clip, this._samples);

  static ClipSourceTime? keyed(BridgeClip clip) =>
      clip.retime is BridgeScalar_Expression
          ? null
          : ClipSourceTime._(clip, null);

  Object get identity =>
      _samples ??
      (clip.retime, clip.sourceMap?.unclamped, clip.sourceIn, clip.sourceOut);

  double time(double along) {
    if (_samples case final samples?) return samples.time(along);
    final first = rationalSeconds(clip.sourceIn);
    if (!clip.retimed) return first + along;
    final value = evaluateScalar(clip.retime!, along);
    if (clip.sourceMap?.unclamped == true) return value;
    final last = rationalSeconds(clip.sourceOut);
    return value.clamp(math.min(first, last), math.max(first, last));
  }

  (double, double) derivatives(double along) {
    if (!clip.retimed) return (1.0, 0.0);
    if (clip.sourceMap?.unclamped != true &&
        time(along) != evaluateScalar(clip.retime!, along)) {
      return (0.0, 0.0);
    }
    final keys = keysOf(clip.retime!);
    return (
      evaluateKeysSpeed(keys, along),
      evaluateKeysAcceleration(keys, along)
    );
  }

  Iterable<double> get turns {
    if (!clip.retimed) return const [];
    return _samples?.turns ??
        clip.sourceMap?.turns.map(rationalSeconds) ??
        keysOf(clip.retime!).map((k) => rationalSeconds(k.time));
  }

  (double, double) bounds(double start, double end) {
    final first = time(start), last = time(end);
    var lo = math.min(first, last), hi = math.max(first, last);
    for (final t in turns) {
      if (t <= start || t >= end) continue;
      final s = time(t);
      lo = math.min(lo, s);
      hi = math.max(hi, s);
    }
    return (lo, hi);
  }

  (double, double) get sourceBounds {
    if (_samples case final samples?) {
      return samples.data.fold((samples.data.first, samples.data.first),
          (r, v) => (math.min(r.$1, v), math.max(r.$2, v)));
    }
    if (clip.sourceMap?.unclamped != true) {
      return (rationalSeconds(clip.sourceIn), rationalSeconds(clip.sourceOut));
    }
    return bounds(0, rationalSeconds(clip.placeDuration));
  }
}
