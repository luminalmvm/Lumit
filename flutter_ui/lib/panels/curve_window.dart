import 'dart:async';
import 'dart:math' as math;

import '../src/rust/api/effect.dart';

const _flicksPerSecond = 705600000;

BridgeRational curveTime(double seconds) {
  final ticks = (seconds * _flicksPerSecond).round();
  final divisor = ticks.gcd(_flicksPerSecond);
  return BridgeRational(
      num: ticks ~/ divisor, den: _flicksPerSecond ~/ divisor);
}

typedef CurveRange = ({double start, double end, int intervals});

class CurveSamples {
  final CurveRange range;
  final List<double> data;
  CurveSamples._(this.range, this.data);

  double get step => (range.end - range.start) / range.intervals;
  double time(double along) {
    final at = ((along - range.start) / step).clamp(0, range.intervals);
    final index = at.floor();
    if (index >= range.intervals) return data.last;
    return data[index] + (data[index + 1] - data[index]) * (at - index);
  }

  late final List<double> turns = [
    for (var i = 1; i < data.length - 1; ++i)
      if ((data[i] - data[i - 1]).sign != (data[i + 1] - data[i]).sign)
        range.start + step * i
  ];
}

typedef CurveReader = Future<List<double>> Function({
  required BridgeRational start,
  required BridgeRational end,
  required int intervals,
});

class CurveWindow {
  CurveWindow(this.refresh);
  final void Function() refresh;
  CurveSamples? ready;
  Object? _source;
  ({CurveRange range, Object source, CurveReader read})? _next;
  bool _scheduled = false;

  void clear() {
    _source = null;
    _next = null;
    ready = null;
  }

  CurveSamples? visible(Object source, double start, double end, int intervals,
      CurveReader read) {
    if (_source != source) {
      clear();
      _source = source;
    }
    if (!start.isFinite || !end.isFinite) return null;
    final span = math.max(end - start, 1 / _flicksPerSecond);
    final pad = span * 0.25;
    final range =
        (start: start - pad, end: start + span + pad, intervals: intervals);
    final previous = ready;
    final covered = previous != null &&
        previous.range.start <= start &&
        previous.range.end >= end;
    if (covered && previous.step <= (span + 2 * pad) / intervals * 1.1) {
      _next = null;
      return previous;
    }
    _next = (range: range, source: source, read: read);
    if (!_scheduled) {
      _scheduled = true;
      scheduleMicrotask(_load);
    }
    return covered ? previous : null;
  }

  Future<void> _load() async {
    try {
      while (_next != null) {
        final job = _next!;
        final range = job.range;
        List<double> data;
        try {
          data = await job.read(
              start: curveTime(range.start),
              end: curveTime(range.end),
              intervals: range.intervals);
        } catch (_) {
          if (_next?.range == range && job.source == _source) _next = null;
          continue;
        }
        if (_next?.range != range || job.source != _source) continue;
        _next = null;
        ready = CurveSamples._(
            range, data.length == range.intervals + 1 ? data : const []);
        refresh();
      }
    } finally {
      _scheduled = false;
    }
  }
}
