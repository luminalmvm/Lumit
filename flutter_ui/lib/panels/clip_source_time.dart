import 'dart:async';
import 'dart:math' as math;

import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/layer/editorial_clips.dart';
import 'graph_maths.dart' show evaluateScalar, keysOf, rationalSeconds;

const _flicksPerSecond = 705600000;

typedef _Range = ({double start, double end, int intervals});

class _Samples {
  final _Range range;
  final List<double> data;
  _Samples(this.range, this.data);

  double get _step => (range.end - range.start) / range.intervals;
  double time(double along) {
    final at = ((along - range.start) / _step).clamp(0, range.intervals);
    final index = at.floor();
    if (index >= range.intervals) return data.last;
    return data[index] + (data[index + 1] - data[index]) * (at - index);
  }

  late final List<double> turns = [
    for (var i = 1; i < data.length - 1; ++i)
      if ((data[i] - data[i - 1]).sign != (data[i + 1] - data[i]).sign)
        range.start + _step * i
  ];
}

class _Request {
  _Samples? ready;
  _Range? latest;
  bool running = false;
}

class ClipClocks {
  final _work = Expando<_Request>();
  final void Function() refresh;
  int version = 0;

  ClipClocks(this.refresh);

  ClipSourceTime? read(BridgeClip clip) {
    if (clip.retime is! BridgeScalar_Expression) {
      return ClipSourceTime._(clip, null);
    }
    final ready = _work[clip]?.ready;
    return ready == null ? null : ClipSourceTime._(clip, ready);
  }

  ClipSourceTime? visible(
      BridgeClip clip, double start, double end, double pixels) {
    if (clip.retime is! BridgeScalar_Expression) {
      return ClipSourceTime._(clip, null);
    }
    final map = clip.sourceMap;
    if (map == null || !start.isFinite || !end.isFinite || !pixels.isFinite) {
      return null;
    }
    final span = math.max(end - start, 1 / _flicksPerSecond);
    final pad = span * 0.25;
    final intervals = (pixels * 3).ceil().clamp(64, 8192);
    final range =
        (start: start - pad, end: start + span + pad, intervals: intervals);
    final request = _work[clip] ??= _Request();
    final ready = request.ready;
    final covers =
        ready != null && ready.range.start <= start && ready.range.end >= end;
    if (covers && ready._step <= (span + 2 * pad) / intervals * 1.1) {
      request.latest = null;
      return ClipSourceTime._(clip, ready);
    }
    request.latest = range;
    if (!request.running) unawaited(_load(request, map.clock));
    return covers ? ClipSourceTime._(clip, ready) : null;
  }

  Future<void> _load(_Request request, ClipClock clock) async {
    request.running = true;
    BridgeRational at(double t) => BridgeRational(
        num: (t * _flicksPerSecond).round(), den: _flicksPerSecond);
    try {
      while (request.latest != null) {
        final range = request.latest!;
        try {
          final data = await clock.sourceWindow(
              start: at(range.start),
              end: at(range.end),
              intervals: range.intervals);
          if (request.latest == range) {
            request.latest = null;
            request.ready = _Samples(range, data);
            version++;
            refresh();
          }
        } catch (_) {
          if (request.latest == range) request.latest = null;
        }
      }
    } finally {
      request.running = false;
    }
  }
}

class ClipSourceTime {
  final BridgeClip clip;
  final _Samples? _samples;
  ClipSourceTime._(this.clip, this._samples);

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
