// A keyed layer's motion path, as the engine samples it (docs/07 §2.4).
//
// In plain terms: once a layer's Position is animated, the line it travels
// along is worth seeing on the picture, with a dot at every key. The engine
// samples that line once per frame across the keyed range, so what is drawn is
// the curve the render follows and not a second guess at it.
//
// **Why this is a cache and not a call in the paint path.** The Viewer rebuilds
// on every movement of the pointer, and a bridge call per rebuild is what the
// rebuild budget exists to stop. A path changes only when the document does,
// and is drawn only for the outlined layers, so it is asked for once per
// outlined layer per document revision and held.

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/lib.dart';
import 'package:uuid/uuid.dart';

class MotionPaths {
  /// By layer id. A null value is an answer too: the layer's Position is
  /// still, so there is no path to draw and nothing to ask again.
  final Map<UuidValue, BridgeMotionPath?> _byLayer = {};

  int? _revision;

  /// The path [layer] is following, or null when its Position is still.
  ///
  /// [revision] is the document revision the caller is drawing; a move of it
  /// empties everything held, and the first ask after it goes to the engine.
  BridgeMotionPath? pathOf(LayerReference layer, {required int? revision}) {
    if (revision != _revision) {
      _revision = revision;
      _byLayer.clear();
    }
    final id = layer.internallayerId;
    if (_byLayer.containsKey(id)) return _byLayer[id];
    BridgeMotionPath? path;
    try {
      path = layer.motionPath();
    } catch (_) {
    }
    _byLayer[id] = path;
    return path;
  }
}

(double, double, double?)? motionPointAt(BridgeMotionPath path, double own) {
  final at = own - path.firstFrame;
  final last = path.samples.length ~/ 2 - 1;
  if (at < 0 || at > last) return null;
  final (i, j, part) = (at.floor(), at.ceil(), at - at.floor());
  double mix(double a, double b) => a + (b - a) * part;
  return (
    mix(path.samples[2 * i], path.samples[2 * j]),
    mix(path.samples[2 * i + 1], path.samples[2 * j + 1]),
    j < path.depths.length ? mix(path.depths[i], path.depths[j]) : null,
  );
}

/// How far one axis' handle sits from key [i] on one side, in that axis' own
/// units, or null where that side has no span to draw one across — the
/// engine's `reach` in `motion_path.rs`, ported so a drag can redraw it.
double? _reach(List<BridgeKeyframe> keys, int i, {required bool out}) {
  final j = out ? i + 1 : i - 1;
  if (j < 0 || j >= keys.length) return null;
  final dt =
      (rationalSeconds(keys[j].time) - rationalSeconds(keys[i].time)).abs();
  return switch (resolvedSide(keys, i, isOut: out)) {
    BridgeSideInterp_Bezier(:final field0) => (out ? 1 : -1) *
        field0.speed *
        field0.influence.clamp(minTangentReach, maxInfluence) *
        dt,
    BridgeSideInterp_Linear() => (keys[j].value - keys[i].value) / 3,
    _ => null,
  };
}

typedef _Point = List<double>;

_Point _mix(_Point a, double s, _Point b, double u) =>
    [for (var i = 0; i < 3; i++) a[i] * s + b[i] * u];

double _dot(_Point a, _Point b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

double _away(_Point a, _Point b) {
  final d = _mix(b, 1, a, -1);
  return math.sqrt(_dot(d, d));
}

class _Curve {
  static const _steps = 32;

  final List<BridgeScalar> axes;
  final List<double> times;
  late final List<_Point> keys = [for (final t in times) _straight(t)];
  final Map<int, (List<_Point>, List<_Point>, List<double>)> _spans = {};

  _Curve._(this.axes, this.times);

  static _Curve? of(List<BridgeScalar> axes) {
    final keys = [for (final axis in axes) ...keysOf(axis)];
    if (axes.any((a) => a is BridgeScalar_Expression) ||
        keys.any((k) => k.interpOut is BridgeSideInterp_Hold)) {
      return null;
    }
    final times = {for (final k in keys) rationalSeconds(k.time)}.toList()
      ..sort();
    return times.length < 3 ? null : _Curve._(axes, times);
  }

  _Point _straight(double t) => [
        for (var i = 0; i < 3; i++)
          i < axes.length ? evaluateScalar(axes[i], t) : 0
      ];

  _Point? at(double t) {
    final i = times.lastIndexWhere((k) => k <= t);
    if (i < 0 || i + 1 >= times.length) return null;
    final (a, b) = (keys[i], keys[i + 1]);
    final chord = _mix(b, 1, a, -1);
    final length = _dot(chord, chord);
    if (length <= 1e-18) return a;
    final share = _dot(_mix(_straight(t), 1, a, -1), chord) / length;
    final (cubic, points, lengths) = _spans.putIfAbsent(i, () => _measured(i));
    final total = lengths.last;
    if (total <= 1e-12) return a;
    if (share <= 0 || share >= 1) {
      final (end, from, past) = share <= 0
          ? (a, points[1], -share)
          : (b, points[_steps - 1], share - 1);
      final way = _away(end, from);
      if (way <= 1e-12) return end;
      final on = past * total / way;
      return _mix(end, 1 + on, from, -on);
    }
    final wanted = share * total;
    final k = lengths.indexWhere((l) => l >= wanted).clamp(1, _steps);
    final piece = lengths[k] - lengths[k - 1];
    final into = piece > 0 ? (wanted - lengths[k - 1]) / piece : 0;
    return _bezier(cubic, (k - 1 + into) / _steps);
  }

  (List<_Point>, List<_Point>, List<double>) _measured(int i) {
    final cubic = _cubic(i);
    final points = [
      for (var k = 0; k <= _steps; k++) _bezier(cubic, k / _steps)
    ];
    final lengths = [0.0];
    for (var k = 1; k <= _steps; k++) {
      lengths.add(lengths.last + _away(points[k - 1], points[k]));
    }
    return (cubic, points, lengths);
  }

  List<_Point> _cubic(int i) {
    final last = keys.length - 1;
    final (a, b) = (keys[i], keys[i + 1]);
    final closed = _away(keys.first, keys[last]) <= 1e-6;
    final before = i > 0 ? keys[i - 1] : (closed ? keys[last - 1] : null);
    final after = i + 1 < last ? keys[i + 2] : (closed ? keys[1] : null);
    var out = _handle(before, a, b, out: true);
    var back = _handle(a, b, after, out: false);
    if (before == null) out = _mix(a, .5, back, .5);
    if (after == null) back = _mix(b, .5, out, .5);
    return [a, out, back, b];
  }

  static _Point _handle(_Point? before, _Point key, _Point? after,
      {required bool out}) {
    if (before == null || after == null) return key;
    final aim = _mix(after, 1, before, -1);
    final side = out ? _mix(after, 1, key, -1) : _mix(key, 1, before, -1);
    final aimed = math.sqrt(_dot(aim, aim));
    final long = math.sqrt(_dot(side, side));
    if (aimed <= 1e-9 || long <= 1e-9) return key;
    final turn = math.max(0, _dot(aim, side) / (aimed * long));
    final reach = 2 * long / (3 * (1 + turn)) / aimed;
    return _mix(key, 1, aim, out ? reach : -reach);
  }

  static _Point _bezier(List<_Point> c, double u) {
    final v = 1 - u;
    return _mix(_mix(c[0], v * v * v, c[1], 3 * v * v * u), 1,
        _mix(c[2], 3 * v * u * u, c[3], u * u * u), 1);
  }
}

/// [path] as it is with Position set to [tf]'s: the line a drag in flight is
/// making, sampled here at the engine's own frames because the engine's path
/// only catches up when the document does. [fps] is the comp's rate. An axis an
/// expression drives keeps the engine's samples, since only the engine can run
/// one.
BridgeMotionPath motionPathWith(
    BridgeMotionPath path, BridgeTransform tf, double fps) {
  final (x, y) = (tf.positionX, tf.positionY);
  final deep = path.depths.isNotEmpty;
  final curve = tf.curvedPath && fps > 0
      ? _Curve.of([x, y, if (deep) tf.positionZ])
      : null;
  final ownX = x is! BridgeScalar_Expression && fps > 0;
  final ownY = y is! BridgeScalar_Expression && fps > 0;
  final ownZ = deep && tf.positionZ is! BridgeScalar_Expression && fps > 0;
  final samples = Float64List.fromList(path.samples);
  final depths = Float64List.fromList(path.depths);
  for (var i = 0; i + 1 < samples.length; i += 2) {
    final t = (path.firstFrame + i ~/ 2) / fps;
    if (curve?.at(t) case final p?) {
      samples.setRange(i, i + 2, p);
      if (deep) depths[i ~/ 2] = p[2];
      continue;
    }
    if (ownX) samples[i] = evaluateScalar(x, t);
    if (ownY) samples[i + 1] = evaluateScalar(y, t);
    if (ownZ) depths[i ~/ 2] = evaluateScalar(tf.positionZ, t);
  }
  final (kx, ky) = (keysOf(x), keysOf(y));
  BridgeMotionKey moved(BridgeMotionKey key) {
    final t = rationalSeconds(key.time);
    final at = (
      ownX ? evaluateScalar(x, t) : key.x,
      ownY ? evaluateScalar(y, t) : key.y,
    );
    F64Array2? handle(F64Array2? was, {required bool out}) {
      if (was == null) return was;
      bool here(BridgeKeyframe k) => rationalSeconds(k.time) == t;
      final (ix, iy) = (kx.indexWhere(here), ky.indexWhere(here));
      if (ix < 0 || iy < 0) return was;
      final (rx, ry) = (_reach(kx, ix, out: out), _reach(ky, iy, out: out));
      if (rx == null || ry == null) return was;
      return F64Array2(Float64List.fromList([at.$1 + rx, at.$2 + ry]));
    }

    return BridgeMotionKey(
      time: key.time,
      frame: key.frame,
      x: at.$1,
      y: at.$2,
      z: ownZ ? evaluateScalar(tf.positionZ, t) : key.z,
      xIndex: key.xIndex,
      yIndex: key.yIndex,
      handleIn: handle(key.handleIn, out: false),
      handleOut: handle(key.handleOut, out: true),
    );
  }

  return BridgeMotionPath(
    firstFrame: path.firstFrame,
    samples: samples,
    depths: depths,
    keys: [for (final key in path.keys) moved(key)],
  );
}
