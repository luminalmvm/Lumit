import 'dart:math' as math;
import 'dart:ui' show Offset;

import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'graph_maths.dart';
import 'viewer_gizmo.dart' show LayerBox, compToScreen;
import 'viewer_gizmo_3d.dart' show Vec3;

typedef PathKeys = List<BridgeMotionKey>;

double _seconds(BridgeMotionKey key) => rationalSeconds(key.time);

BridgeTransform withPath(
  BridgeTransform tf, {
  BridgeScalar? x,
  BridgeScalar? y,
  BridgeScalar? z,
  BridgeScalar? roll,
}) =>
    BridgeTransform(
      orient: tf.orient,
      curvedPath: tf.curvedPath,
      anchorX: tf.anchorX,
      anchorY: tf.anchorY,
      positionX: x ?? tf.positionX,
      positionY: y ?? tf.positionY,
      positionZ: z ?? tf.positionZ,
      scaleX: tf.scaleX,
      scaleY: tf.scaleY,
      rotation: tf.rotation,
      rotationX: roll ?? tf.rotationX,
      rotationY: tf.rotationY,
      opacity: tf.opacity,
      camera: tf.camera,
      light: tf.light,
      material: tf.material,
      depth: tf.depth,
      ownColour: tf.ownColour,
    );

BridgeKeyframe _keyWith(BridgeKeyframe key, double value) => BridgeKeyframe(
      time: key.time,
      value: value,
      interpIn: key.interpIn,
      interpOut: key.interpOut,
    );

BridgeScalar keyedAt(
    BridgeScalar was, PathKeys across, BridgeMotionKey key, double value,
    {BridgeSideInterp side = const BridgeSideInterp.linear()}) {
  switch (was) {
    case BridgeScalar_Static(:final field0):
      if ((field0 - value).abs() < 1e-6) return was;
      return BridgeScalar.keyframed([
        for (final k in across)
          BridgeKeyframe(
            time: k.time,
            value: k.time == key.time ? value : field0,
            interpIn: side,
            interpOut: side,
          ),
      ]);
    case BridgeScalar_Keyframed(:final field0):
      final at = _seconds(key);
      bool here(BridgeKeyframe k) => rationalSeconds(k.time) == at;
      final keys =
          field0.any(here) ? field0 : keysWithKeyOnCurve(field0, key.time);
      return BridgeScalar.keyframed(
          [for (final k in keys) here(k) ? _keyWith(k, value) : k]);
    default:
      return was;
  }
}

double rollAt(BridgeTransform tf, BridgeMotionKey key) =>
    evaluateScalar(tf.rotationX, _seconds(key));

Vec3 turnAt(BridgeTransform tf, BridgeMotionKey key, Vec3 now) {
  double at(BridgeScalar row, double shown) => row is BridgeScalar_Keyframed
      ? evaluateScalar(row, _seconds(key))
      : shown;
  return (
    at(tf.rotationX, now.$1),
    at(tf.rotationY, now.$2),
    at(tf.rotation, now.$3),
  );
}

BridgeTransform transformWithRoll(BridgeTransform tf, PathKeys across,
    BridgeMotionKey key, double degrees) {
  final end = otherEnd(across, across.indexWhere((k) => k.time == key.time));
  final turns = end == null
      ? 0
      : ((rollAt(tf, end) - rollAt(tf, key)) / 360).roundToDouble();
  var roll = keyedAt(tf.rotationX, across, key, degrees, side: easyEase);
  if (end != null) {
    roll = keyedAt(roll, across, end, degrees + turns * 360, side: easyEase);
  }
  return withPath(tf, roll: roll);
}

bool _keyedOnlyOn(PathKeys keys, List<BridgeKeyframe> scalar) {
  final times = {for (final key in keys) _seconds(key)};
  return scalar.every((k) => times.contains(rationalSeconds(k.time)));
}

bool endsJoined(PathKeys keys) =>
    keys.length > 3 && _apart(keys.first, keys.last) <= 1e-6;

double _apart(BridgeMotionKey a, BridgeMotionKey b) => math.sqrt(
    math.pow(a.x - b.x, 2) + math.pow(a.y - b.y, 2) + math.pow(a.z - b.z, 2));

BridgeMotionKey? otherEnd(PathKeys keys, int index) => !endsJoined(keys)
    ? null
    : index == 0
        ? keys.last
        : index == keys.length - 1
            ? keys.first
            : null;

BridgeTransform? transformWithEndsJoined(BridgeTransform tf, PathKeys keys,
    BridgeRational Function(int frame) timeOf) {
  if (keys.length < 3 || endsJoined(keys)) return null;
  final (first, last) = (keys.first.frame, keys.last.frame);
  if (last - first < keys.length) return null;
  var long = 0.0;
  for (var i = 1; i < keys.length; i++) {
    long += _apart(keys[i - 1], keys[i]);
  }
  if (long == 0) return null;
  final fits = long / (long + _apart(keys.last, keys.first));
  final shift = <double, BridgeRational>{};
  var least = first;
  for (final (i, key) in keys.indexed) {
    final to = (first + (key.frame - first) * fits).round();
    final frame = math.min(math.max(to, least), last - (keys.length - i));
    shift[_seconds(key)] = timeOf(frame);
    least = frame + 1;
  }
  BridgeSideInterp quicker(BridgeSideInterp side) => switch (side) {
        BridgeSideInterp_Bezier(:final field0) => BridgeSideInterp.bezier(
            BridgeBezierSide(
                speed: field0.speed / fits, influence: field0.influence)),
        _ => side,
      };
  BridgeScalar joined(BridgeScalar was) {
    if (was is! BridgeScalar_Keyframed ||
        was.field0.isEmpty ||
        !_keyedOnlyOn(keys, was.field0)) {
      return was;
    }
    final kept = [
      for (final k in was.field0)
        BridgeKeyframe(
          time: shift[rationalSeconds(k.time)]!,
          value: k.value,
          interpIn: quicker(k.interpIn),
          interpOut: quicker(k.interpOut),
        ),
    ];
    return BridgeScalar.keyframed([
      ...kept,
      BridgeKeyframe(
        time: keys.last.time,
        value: evaluateScalar(was, _seconds(keys.first)),
        interpIn: kept.first.interpOut,
        interpOut: kept.first.interpOut,
      ),
    ]);
  }

  return withPath(tf,
      x: joined(tf.positionX),
      y: joined(tf.positionY),
      z: joined(tf.positionZ),
      roll: joined(tf.rotationX));
}

BridgeTransform transformWithoutKey(
    BridgeTransform tf, PathKeys across, BridgeMotionKey key) {
  final at = _seconds(key);
  BridgeScalar without(BridgeScalar was) {
    if (was is! BridgeScalar_Keyframed || !_keyedOnlyOn(across, was.field0)) {
      return was;
    }
    final kept = [
      for (final k in was.field0)
        if (rationalSeconds(k.time) != at) k,
    ];
    if (kept.length == was.field0.length) return was;
    return kept.isEmpty
        ? BridgeScalar.static_(evaluateScalar(was, at))
        : BridgeScalar.keyframed(kept);
  }

  return withPath(tf,
      x: without(tf.positionX),
      y: without(tf.positionY),
      z: without(tf.positionZ),
      roll: without(tf.rotationX));
}

BridgeMotionPath pathWithKey(BridgeMotionPath path, BridgeMotionKey key) =>
    BridgeMotionPath(
      firstFrame: path.firstFrame,
      samples: path.samples,
      depths: path.depths,
      keys: [...path.keys, key]..sort((a, b) => a.frame.compareTo(b.frame)),
    );

typedef PathSpot = ({LayerBox box, int frame, Offset at});

PathSpot? motionLineAt(List<LayerBox> boxes, Offset point, double reach) {
  PathSpot? best;
  var nearest = reach;
  for (final box in boxes) {
    final path = box.motionPath;
    if (path == null) continue;
    final keyed = {for (final key in path.keys) key.frame};
    Offset? seen(int i) {
      final (x, y, z) = sampleOf(path, i);
      final deep = box.map.projected ? z : null;
      return box.map.parentInFront(x, y, deep)
          ? compToScreen(box, x, y, deep)
          : null;
    }

    Offset? from;
    for (var i = 0; i < path.samples.length ~/ 2; i++) {
      final to = seen(i);
      if (to == null || from == null) {
        from = to;
        continue;
      }
      final run = to - from;
      final off = point - from;
      final long = run.distanceSquared;
      final part = long < 1e-12
          ? 0.0
          : ((off.dx * run.dx + off.dy * run.dy) / long).clamp(0.0, 1.0);
      final away = (from + run * part - point).distance;
      if (away < nearest) {
        final near = part < 0.5 ? [i - 1, i] : [i, i - 1];
        for (final k in near) {
          if (keyed.contains(path.firstFrame + k)) continue;
          nearest = away;
          best = (box: box, frame: path.firstFrame + k, at: seen(k)!);
          break;
        }
      }
      from = to;
    }
  }
  return best;
}

Vec3 sampleOf(BridgeMotionPath path, int i) => (
      path.samples[2 * i],
      path.samples[2 * i + 1],
      i < path.depths.length ? path.depths[i] : 0,
    );

Vec3? headingAt(BridgeMotionPath path, int frame) {
  final (at, end) = (frame - path.firstFrame, path.samples.length ~/ 2 - 1);
  final (a, b) = (
    sampleOf(path, math.max(at - 1, 0)),
    sampleOf(path, math.min(at + 1, end)),
  );
  final way = (b.$1 - a.$1, b.$2 - a.$2, b.$3 - a.$3);
  return way == (0.0, 0.0, 0.0) ? null : way;
}

BridgeMotionKey keyOnPath(BridgeMotionPath path, int frame, BridgeRational time) {
  final (x, y, z) = sampleOf(path, frame - path.firstFrame);
  return BridgeMotionKey(time: time, frame: frame, x: x, y: y, z: z);
}
