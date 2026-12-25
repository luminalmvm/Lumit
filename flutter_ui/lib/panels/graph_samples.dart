import 'dart:math' as math;

import '../src/rust/api/effect.dart';
import '../src/rust/api/effect/samples.dart';
import '../state/group_clock.dart';
import 'curve_window.dart';
import 'graph_channels.dart';
import 'graph_maths.dart';

typedef DrawnCurve = double Function(double);

(double, double) ownSecondsOf(
    GraphChannel channel, double start, double end, double fps) {
  final clock = clockIn(channel.on);
  if (clock == null || fps <= 0) return (start, end);
  final (from, to) = clock.ownWindow(start * fps, end * fps);
  return (from / fps, to / fps);
}

class GraphSamples {
  final void Function() refresh;
  final _windows = <String, CurveWindow>{};

  GraphSamples(this.refresh);

  void clear() {
    for (final window in _windows.values) {
      window.clear();
    }
    _windows.clear();
  }

  GraphSamples visible(List<GraphChannel> channels, int? revision,
      double start, double end, double width, double fps) {
    final active = <String>{};
    for (final channel in channels) {
      if (!channel.needsSamples) continue;
      active.add(channel.id);
      final window = _windows[channel.id] ??= CurveWindow(refresh);
      final artwork = channel.artwork;
      final source = artwork?.source ?? channel;
      final layer = source.entry.layer;
      final scalar = source.scalar;
      final row = source.expressionRow;
      final placement = artwork == null
          ? null
          : (artwork.target.owner.layer, artwork.target.clip.id);
      final (from, to) = ownSecondsOf(channel, start, end, fps);
      window.visible(
          (revision, layer, scalar, row, placement),
          from,
          to,
          (width * 0.75).ceil().clamp(64, 4096),
          ({
            required start,
            required end,
            required intervals,
          }) =>
              sampleGraphCurve(
                  scalar: scalar,
                  layer: layer,
                  row: row,
                  placement: placement,
                  start: start,
                  end: end,
                  intervals: intervals));
    }
    _windows.removeWhere((id, window) {
      if (active.contains(id)) return false;
      window.clear();
      return true;
    });
    return this;
  }

  DrawnCurve? curve(
      GraphChannel channel, List<BridgeKeyframe> keys, GraphLens lens,
      {bool envelope = false}) {
    if (!channel.needsSamples) {
      if (envelope) return (t) => envelopeSpeedAt(keys, t);
      return channel.curve(keys, lens);
    }
    final slice = _windows[channel.id]?.ready;
    if (slice == null || slice.data.isEmpty) return null;
    final step = slice.step;
    if (lens == GraphLens.value) {
      return (t) => channel.clampToBounds(slice.time(t));
    }
    if (lens == GraphLens.speed) {
      final scale = (envelope ? 100 : 1) / (2 * step);
      return (t) => (slice.time(t + step) - slice.time(t - step)) * scale;
    }
    return (t) =>
        (slice.time(t + step) + slice.time(t - step) - 2 * slice.time(t)) /
        (step * step);
  }

  Iterable<double> values(GraphChannel channel, GraphLens lens,
      (double, double)? visible) sync* {
    if (channel.isStatic) return;
    if (!channel.needsSamples && !channel.followsRetime) {
      final keys = channel.keys;
      if (lens != GraphLens.value || visible == null || keys.length < 2) return;
      final read = channel.curve(keys, lens);
      final (a, b) = visible;
      for (var i = 0; i <= 64; ++i) {
        yield read(a + (b - a) * i / 64);
      }
      return;
    }
    final read = curve(channel, channel.keys, lens);
    if (read == null) return;
    final clock = channel.artwork?.target.clock;
    final samples = _windows[channel.id]?.ready;
    final range = samples?.range;
    final start = range?.start ?? clock!.first;
    final end = range?.end ?? (clock!.first + clock.duration);
    final a = visible == null ? start : math.max(start, visible.$1);
    final b = visible == null ? end : math.min(end, visible.$2);
    if (b < a) {
      yield read(a);
      return;
    }
    if (samples != null) {
      for (final t in samples.turns) {
        if (t > a && t < b) yield read(t);
      }
    } else if (clock != null && clock.display != null) {
      for (final along in clock.display!.turns) {
        final t = clock.first + along;
        if (t > a && t < b) yield read(t);
      }
    }
    for (var i = 0; i <= 64; ++i) {
      yield read(a + (b - a) * i / 64);
    }
  }
}
