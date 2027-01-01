import 'animation_lanes.dart';
// The graph editor's maths, all pure so it unit-tests without a widget tree
// and never crosses the bridge from a build or a paint.
//
// Curves are read the exact way the engine does
// (`crates/lumit-core/src/anim.rs`, ported line for line from the binding
// algorithm in docs/impl/keyframe-eval.md).
//
// **Why a Dart copy of the engine's evaluator exists at all.** The painter
// samples the curve at every few pixels; asking the engine per sample would be
// hundreds of bridge calls per paint (forbidden — see
// bridge_call_budget_test.dart). The maths is ~50 flops, the algorithm is
// pinned by the impl note on both sides, and the golden tests hold the two
// implementations together.

import 'dart:collection' show SplayTreeMap;
import 'dart:math' as math;
import 'dart:ui' show Offset;

import 'package:flutter/foundation.dart' show immutable;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';

import 'dynamic_ease.dart';

/// A rational time as plain seconds — the evaluation domain (docs/14 §2:
/// authoritative times stay rational; evaluation converts once).
double rationalSeconds(BridgeRational r) => r.num / r.den.toDouble();

const BridgeSideInterp easyEase = BridgeSideInterp.bezier(
  BridgeBezierSide(speed: 0, influence: 1 / 3),
);

BridgeSideInterp? Function() newKeySide = () => null;

/// `keys` in time order — what [evaluateKeys] and [evaluateKeysSpeed] both
/// require, and what a drag in flight can break.
///
/// **Why a list of keys is ever out of order.** A key drag holds its index for
/// the length of the gesture: the selection, the glyph loop and the tangent
/// handles are all indexed into the shown list, and re-sorting under them
/// mid-drag would re-aim them at each other's keys. The evaluator walks spans
/// assuming time order. The *drawing* wants time order and has no indices to
/// protect, so it sorts here.
///
/// The list is returned untouched when it is already in order, which is every
/// paint but the ones during such a crossing.
List<BridgeKeyframe> keysInTimeOrder(List<BridgeKeyframe> keys) {
  for (var i = 1; i < keys.length; i++) {
    if (rationalSeconds(keys[i - 1].time) <= rationalSeconds(keys[i].time)) {
      continue;
    }
    return [...keys]..sort(
        (a, b) => rationalSeconds(a.time).compareTo(rationalSeconds(b.time)));
  }
  return keys;
}

List<BridgeKeyframe>? keysApartInOrder(List<BridgeKeyframe> keys) {
  final sorted = keysInTimeOrder(keys);
  for (var i = 1; i < sorted.length; i++) {
    if (rationalSeconds(sorted[i].time) <=
        rationalSeconds(sorted[i - 1].time)) {
      return null;
    }
  }
  return sorted;
}

Map<String, String> keyIdsAfter(String rowId, List<BridgeKeyframe> rowKeys,
    Map<int, BridgeRational> times) {
  final now = [
    for (final (i, key) in rowKeys.indexed)
      rationalSeconds(times[i] ?? key.time),
  ];
  final order = now.toSet().toList()..sort();
  return {
    for (final i in times.keys) '$rowId#$i': '$rowId#${order.indexOf(now[i])}',
  };
}

List<BridgeKeyframe> keysOf(BridgeScalar scalar) => switch (scalar) {
      BridgeScalar_Layered(:final field0) => keysOf(field0),
      BridgeScalar_Keyframed(:final field0) => field0,
      BridgeScalar_Static() => const [],
      BridgeScalar_Expression() => const [],
    };

// ---------------------------------------------------------------------------
// The engine's evaluator, ported (anim.rs — keep the two in step).
// ---------------------------------------------------------------------------

/// One span's cubic, built from AE parameters (docs/impl/keyframe-eval.md §1):
/// P0=(t1,v1)  P1=(t1+b1·Δt, v1+s1·b1·Δt)  P2=(t2−b2·Δt, v2−s2·b2·Δt)  P3=(t2,v2)
class CubicSpan {
  final List<double> x;
  final List<double> y;

  CubicSpan.fromAe(
    double t1,
    double v1,
    double t2,
    double v2, {
    required double speedOut,
    required double inflOut,
    required double speedIn,
    required double inflIn,
  })  : x = [t1, t1 + inflOut * (t2 - t1), t2 - inflIn * (t2 - t1), t2],
        y = [
          v1,
          v1 + speedOut * inflOut * (t2 - t1),
          v2 - speedIn * inflIn * (t2 - t1),
          v2,
        ];

  static double _bezier(List<double> p, double u) {
    final w = 1.0 - u;
    return w * w * w * p[0] +
        3.0 * w * w * u * p[1] +
        3.0 * w * u * u * p[2] +
        u * u * u * p[3];
  }

  static double _bezierDeriv(List<double> p, double u) {
    final w = 1.0 - u;
    return 3.0 * w * w * (p[1] - p[0]) +
        6.0 * w * u * (p[2] - p[1]) +
        3.0 * u * u * (p[3] - p[2]);
  }

  /// Solve x(u) = t by Newton inside a shrinking bracket
  /// (docs/impl/keyframe-eval.md §2 — binding; do not substitute).
  double solveU(double t) {
    final x0 = x[0], x3 = x[3];
    if (x3 <= x0) return 0;
    var lo = 0.0, hi = 1.0;
    var u = ((t - x0) / (x3 - x0)).clamp(0.0, 1.0);
    for (var i = 0; i < 16; i++) {
      final xu = _bezier(x, u);
      if ((xu - t).abs() < 1e-12) break;
      if (xu < t) {
        lo = u;
      } else {
        hi = u;
      }
      final dxu = _bezierDeriv(x, u);
      final newton = u - (xu - t) / dxu;
      u = (dxu > 1e-12 && newton > lo && newton < hi)
          ? newton
          : 0.5 * (lo + hi);
    }
    return u;
  }

  double valueAt(double t) => _bezier(y, solveU(t));

  /// dv/dt at `t` — y′(u)/x′(u), floored so a 100%-influence handle reads as
  /// "very fast" rather than infinite.
  double speedAt(double t) {
    final u = solveU(t);
    final dx = _bezierDeriv(x, u);
    return _bezierDeriv(y, u) / (dx < 1e-12 ? 1e-12 : dx);
  }

  static double _bezierDeriv2(List<double> p, double u) =>
      6.0 * (1.0 - u) * (p[2] - 2.0 * p[1] + p[0]) +
      6.0 * u * (p[3] - 2.0 * p[2] + p[1]);

  /// How fast the speed is changing at curve parameter `u`: the derivative
  /// of y′/x′, floored the way [speedAt] is.
  double accelerationAtU(double u) {
    final dx = _bezierDeriv(x, u);
    final d = dx < 1e-12 ? 1e-12 : dx;
    return (_bezierDeriv2(y, u) * d - _bezierDeriv(y, u) * _bezierDeriv2(x, u)) /
        (d * d * d);
  }
}

/// A side's effective (speed, influence): a bezier side carries its own; an
/// automatic one is pointed by its neighbours ([autoSpeedAt], passed in as
/// [autoSpeed] by the caller that knows where the key sits); a linear (or
/// hold-in) side lies on the chord with influence ⅓ (anim.rs `side_params`
/// and `resolved_side`).
(double, double) sideParams(BridgeSideInterp side, double chordSlope,
        [double? autoSpeed]) =>
    switch (side) {
      BridgeSideInterp_Bezier(:final field0) => (
          field0.speed,
          field0.influence.clamp(minTangentReach, maxInfluence)
        ),
      BridgeSideInterp_Auto(:final field0) => (
          autoSpeed ?? chordSlope,
          field0.influence.clamp(minTangentReach, maxInfluence)
        ),
      _ => (chordSlope, 1.0 / 3.0),
    };

/// The three tangent modes a keyframe side can be in — the graph strip's
/// buttons. Mirrors `lumit_core::anim::TangentMode`.
enum TangentMode { auto, clamp, free }

/// [side] put into [mode] — the engine's `SideInterp::with_tangent_mode`,
/// ported.
///
/// The ease survives the switch: going automatic files the side's speed and
/// influence inside the automatic side, and coming back to free hands them
/// out again, so Free → Auto → Free returns the custom ease. A straight or
/// held side has no ease of its own, so it files the easy-ease pair.
BridgeSideInterp withTangentMode(BridgeSideInterp side, TangentMode mode) {
  final (speed, influence) = switch (side) {
    BridgeSideInterp_Bezier(:final field0) => (field0.speed, field0.influence),
    BridgeSideInterp_Auto(:final field0) => (field0.speed, field0.influence),
    _ => (0.0, 1.0 / 3.0),
  };
  return switch (mode) {
    TangentMode.auto => BridgeSideInterp.auto(
        BridgeAutoSide(clamped: false, speed: speed, influence: influence)),
    TangentMode.clamp => BridgeSideInterp.auto(
        BridgeAutoSide(clamped: true, speed: speed, influence: influence)),
    TangentMode.free => side is BridgeSideInterp_Auto
        ? BridgeSideInterp.bezier(
            BridgeBezierSide(speed: speed, influence: influence))
        : side,
  };
}

/// The speed an automatic side takes at `keys[index]` — anim.rs `auto_speed`,
/// ported.
///
/// In plain terms: an automatic tangent points the way the curve is already
/// going. The plain one aims straight from the key before to the key after;
/// the clamped one lies flat where the key is a peak or a trough (any tilt
/// would overshoot a neighbour) and is otherwise held to three times the
/// gentler of the two chords. An end key has no pair to aim between, so its
/// automatic tangent is flat.
double autoSpeedAt(List<BridgeKeyframe> keys, int index,
    {required bool clamped}) {
  if (index <= 0 || index + 1 >= keys.length) return 0;
  final p = keys[index - 1], k = keys[index], n = keys[index + 1];
  final tp = rationalSeconds(p.time),
      tk = rationalSeconds(k.time),
      tn = rationalSeconds(n.time);
  if (tn - tp <= 0) return 0;
  final smooth = (n.value - p.value) / (tn - tp);
  if (!clamped) return smooth;
  if (tk - tp <= 0 || tn - tk <= 0) return 0;
  final before = (k.value - p.value) / (tk - tp);
  final after = (n.value - k.value) / (tn - tk);
  if (before * after <= 0) return 0;
  final limit = 3 * (before.abs() < after.abs() ? before.abs() : after.abs());
  return smooth.clamp(-limit, limit).toDouble();
}

/// One side of `keys[index]` as every reader should see it — anim.rs
/// `resolved_side`: an automatic side becomes the bezier its neighbours
/// dictate, keeping its own influence; everything else is itself.
BridgeSideInterp resolvedSide(List<BridgeKeyframe> keys, int index,
    {required bool isOut}) {
  final side = isOut ? keys[index].interpOut : keys[index].interpIn;
  return switch (side) {
    BridgeSideInterp_Auto(:final field0) => BridgeSideInterp.bezier(
        BridgeBezierSide(
            speed: autoSpeedAt(keys, index, clamped: field0.clamped),
            influence: field0.influence)),
    _ => side,
  };
}

int keyIndexAt(List<BridgeKeyframe> keys, double time, {bool after = false}) {
  var lo = 0, hi = keys.length;
  while (lo < hi) {
    final mid = lo + ((hi - lo) >> 1);
    final at = rationalSeconds(keys[mid].time);
    if (at < time || (after && at == time)) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  return lo;
}

/// The span of a sorted key list holding `t` — the index of its first key, its
/// two keys and their times. Callers have already handled `t` outside the
/// keys, so a span always exists.
(int, BridgeKeyframe, BridgeKeyframe, double, double) _spanAt(
    List<BridgeKeyframe> keys, double t) {
  final idx = (keyIndexAt(keys, t, after: true) - 1).clamp(0, keys.length - 2);
  final a = keys[idx], b = keys[idx + 1];
  return (idx, a, b, rationalSeconds(a.time), rationalSeconds(b.time));
}

/// The cubic across the span leaving `keys[i]`, its sides read through
/// [sideParams] with an automatic one resolved against its neighbours
/// (anim.rs `span_cubic`).
CubicSpan _cubicOf(List<BridgeKeyframe> keys, int i) {
  final a = keys[i], b = keys[i + 1];
  final t1 = rationalSeconds(a.time), t2 = rationalSeconds(b.time);
  final chord = (b.value - a.value) / (t2 - t1);
  final (s1, r1) =
      sideParams(a.interpOut, chord, _autoOf(keys, i, isOut: true));
  final (s2, r2) =
      sideParams(b.interpIn, chord, _autoOf(keys, i + 1, isOut: false));
  final (b1, b2) = spanInfluences(r1, r2);
  return CubicSpan.fromAe(t1, a.value, t2, b.value,
      speedOut: s1, inflOut: b1, speedIn: s2, inflIn: b2);
}

/// The automatic speed for one side, or null where the side is not automatic
/// — so an ordinary curve pays nothing for the feature.
double? _autoOf(List<BridgeKeyframe> keys, int index, {required bool isOut}) {
  final side = isOut ? keys[index].interpOut : keys[index].interpIn;
  return side is BridgeSideInterp_Auto
      ? autoSpeedAt(keys, index, clamped: side.field0.clamped)
      : null;
}

/// Evaluate a sorted key list at `t` seconds — the engine's `evaluate`,
/// clamped past the ends, hold-out winning its span.
double evaluateKeys(List<BridgeKeyframe> keys, double t) {
  if (keys.isEmpty) return 0;
  if (t <= rationalSeconds(keys.first.time)) return keys.first.value;
  if (t >= rationalSeconds(keys.last.time)) return keys.last.value;
  final (i, a, b, t1, t2) = _spanAt(keys, t);
  final dt = t2 - t1;
  if (dt <= 0) return a.value;
  if (a.interpOut is BridgeSideInterp_Hold) return a.value;
  if (a.interpOut case BridgeSideInterp_Dynamic(:final field0)) {
    return a.value + (b.value - a.value) * dynamicShape(field0, (t - t1) / dt);
  }
  if (a.interpOut is BridgeSideInterp_Linear &&
      b.interpIn is BridgeSideInterp_Linear) {
    return a.value + (b.value - a.value) * ((t - t1) / dt);
  }
  return _cubicOf(keys, i).valueAt(t);
}

double evaluateScalar(BridgeScalar scalar, double t) => switch (scalar) {
      final BridgeScalar_Layered stack => evaluateStack(stack,t),
      BridgeScalar_Static(:final field0) => field0,
      BridgeScalar_Keyframed(:final field0) => evaluateKeys(field0, t),
      // An expression has no curve to draw here: only the engine can run it,
      // and this evaluator exists precisely because a paint may not cross the
      // bridge. The graph shows an expression-driven scalar as flat zero.
      BridgeScalar_Expression() => 0.0,
    };

bool dynamicAt(BridgeScalar scalar, double t) {
  final keys = keysOf(scalar);
  if (keys.length < 2 ||
      t <= rationalSeconds(keys.first.time) ||
      t >= rationalSeconds(keys.last.time)) {
    return false;
  }
  final (_, a, _, _, _) = _spanAt(keys, t);
  return a.interpOut is BridgeSideInterp_Dynamic;
}

/// dv/dt at `t` seconds, the slope of [evaluateKeys]: 0 outside the keys
/// and across a hold span, the chord on a straight span, the exact derivative
/// on a bezier one.
double evaluateKeysSpeed(List<BridgeKeyframe> keys, double t) {
  if (keys.isEmpty) return 0;
  if (t <= rationalSeconds(keys.first.time) ||
      t >= rationalSeconds(keys.last.time)) {
    return 0;
  }
  final (i, _, _, _, _) = _spanAt(keys, t);
  return speedInSpan(keys, i, t);
}

/// [evaluateKeysSpeed] inside the span leaving `keys[i]`, with no search for
/// the span: a caller walking the spans would otherwise cost the square of the
/// keys, and a baked camera is thousands of them.
double speedInSpan(List<BridgeKeyframe> keys, int i, double t) {
  final a = keys[i], b = keys[i + 1];
  final dt = rationalSeconds(b.time) - rationalSeconds(a.time);
  if (dt <= 0) return 0;
  if (a.interpOut is BridgeSideInterp_Hold) return 0;
  if (a.interpOut case BridgeSideInterp_Dynamic(:final field0)) {
    final u = (t - rationalSeconds(a.time)) / dt;
    return (b.value - a.value) / dt * dynamicSlope(field0, u);
  }
  if (a.interpOut is BridgeSideInterp_Linear &&
      b.interpIn is BridgeSideInterp_Linear) {
    return (b.value - a.value) / dt;
  }
  return _cubicOf(keys, i).speedAt(t);
}

/// d²v/dt² at `t` seconds, the acceleration graph's line: 0 wherever the speed
/// is flat (outside the keys, a hold, a straight span), the exact second
/// derivative on a bezier span.
double evaluateKeysAcceleration(List<BridgeKeyframe> keys, double t) {
  if (keys.isEmpty) return 0;
  if (t <= rationalSeconds(keys.first.time) ||
      t >= rationalSeconds(keys.last.time)) {
    return 0;
  }
  final (i, _, _, _, _) = _spanAt(keys, t);
  return accelerationInSpan(keys, i, t);
}

double accelerationInSpan(List<BridgeKeyframe> keys, int i, double t) {
  final cubic = _shapedSpan(keys, i);
  return cubic == null ? 0 : cubic.accelerationAtU(cubic.solveU(t));
}

/// The acceleration one side of a key reads *at the key*, where the
/// acceleration graph draws its dot. The in side ends the span before the
/// key and the out side starts the one after, so the two usually differ.
double sideAccelerationAtKey(List<BridgeKeyframe> keys, int index,
    {required bool isOut}) {
  final span = isOut ? index : index - 1;
  if (span < 0 || span + 1 >= keys.length) return 0;
  final cubic = _shapedSpan(keys, span);
  return cubic == null ? 0 : cubic.accelerationAtU(isOut ? 0 : 1);
}

/// The cubic of the span leaving `keys[i]`, or null where the span has no
/// curve to it: no length, a hold, or straight on both sides.
CubicSpan? _shapedSpan(List<BridgeKeyframe> keys, int i) {
  final a = keys[i], b = keys[i + 1];
  if (rationalSeconds(b.time) <= rationalSeconds(a.time)) return null;
  if (a.interpOut is BridgeSideInterp_Hold ||
      a.interpOut is BridgeSideInterp_Dynamic) {
    return null;
  }
  if (a.interpOut is BridgeSideInterp_Linear &&
      b.interpIn is BridgeSideInterp_Linear) {
    return null;
  }
  return _cubicOf(keys, i);
}

/// The influence that gives one side of `keys[index]` the acceleration
/// [target] at the key, keeping its speed, or null where the side has no
/// curve to shape.
///
/// At the key a side's acceleration is 2k / (3 · b² · Δt), with b its
/// influence and k fixed by the two speeds and the far side's influence. So
/// the influence reaches any acceleration with the sign of k, down to the
/// one full influence gives. Asked for the other sign, it stops at full.
double? influenceForAcceleration(List<BridgeKeyframe> keys, int index,
    {required bool isOut, required double target}) {
  final span = isOut ? index : index - 1;
  if (span < 0 || span + 1 >= keys.length) return null;
  final a = keys[span], b = keys[span + 1];
  final dt = rationalSeconds(b.time) - rationalSeconds(a.time);
  if (dt <= 0 ||
      a.interpOut is BridgeSideInterp_Hold ||
      a.interpOut is BridgeSideInterp_Dynamic) {
    return null;
  }
  final chord = (b.value - a.value) / dt;
  final (s1, r1) =
      sideParams(a.interpOut, chord, _autoOf(keys, span, isOut: true));
  final (s2, r2) =
      sideParams(b.interpIn, chord, _autoOf(keys, span + 1, isOut: false));
  double at(double n) => isOut
      ? _keyAcceleration(chord, dt, s1, n, s2, r2, isOut: true)
      : _keyAcceleration(chord, dt, s1, r1, s2, n, isOut: false);
  final full = at(1);
  if ((full * dt).abs() < 1e-6 * math.max(1, chord.abs())) return null;
  if ((isOut ? r2 : r1) > 1) return _influenceReaching(at, target);
  final squared = full / target;
  if (!(squared > 0)) return 1.0;
  return math.sqrt(squared).clamp(1e-3, 1.0).toDouble();
}

double _keyAcceleration(
    double chord, double dt, double s1, double r1, double s2, double r2,
    {required bool isOut}) {
  final (b1, b2) = spanInfluences(r1, r2);
  final k = isOut ? chord - s1 - b2 * (s2 - s1) : s2 - chord + b1 * (s1 - s2);
  final b = isOut ? b1 : b2;
  return 2 * k / (3 * b * b * dt);
}

double _influenceReaching(double Function(double) at, double target) {
  double miss(double n) => at(n) - target;
  double n(int i) => math.pow(1e-3, 1 - i / 64).toDouble();
  var best = 1.0;
  for (var i = 64; i > 0; i--) {
    var (lo, hi) = (n(i - 1), n(i));
    if (miss(lo).abs() < miss(best).abs()) best = lo;
    if (miss(lo).sign == miss(hi).sign) continue;
    for (var j = 0; j < 48; j++) {
      final mid = (lo + hi) / 2;
      if (miss(mid).sign == miss(lo).sign) {
        lo = mid;
      } else {
        hi = mid;
      }
    }
    return (lo + hi) / 2;
  }
  return best;
}

/// One side of `keys[index]` shaped so the curve has the acceleration
/// [target] at the key, or null where the side has no curve to shape (no
/// neighbour that way, a hold, keys on one moment).
///
/// The influence moves first, keeping the side's speed
/// ([influenceForAcceleration]). Where the influence alone cannot get there —
/// the other sign, or more gently than full influence allows — the influence
/// stays where it ended and the side's **speed** is solved instead: at the key
/// the acceleration is linear in that speed. Null too where the far side's
/// influence is full, as the side's speed then has no say in the acceleration.
BridgeSideInterp? sideForAcceleration(List<BridgeKeyframe> keys, int index,
    {required bool isOut, required double target}) {
  final span = isOut ? index : index - 1;
  if (span < 0 || span + 1 >= keys.length) return null;
  final a = keys[span], b = keys[span + 1];
  final dt = rationalSeconds(b.time) - rationalSeconds(a.time);
  if (dt <= 0 ||
      a.interpOut is BridgeSideInterp_Hold ||
      a.interpOut is BridgeSideInterp_Dynamic) {
    return null;
  }
  final chord = (b.value - a.value) / dt;
  final (s1, r1) =
      sideParams(a.interpOut, chord, _autoOf(keys, span, isOut: true));
  final (s2, r2) =
      sideParams(b.interpIn, chord, _autoOf(keys, span + 1, isOut: false));
  final speed = isOut ? s1 : s2;
  // Held to full before the speed is solved, as [side] writes it so.
  final influence =
      (influenceForAcceleration(keys, index, isOut: isOut, target: target) ??
              (isOut ? r1 : r2))
          .clamp(minTangentReach, 1.0)
          .toDouble();
  final (b1, b2) =
      isOut ? spanInfluences(influence, r2) : spanInfluences(r1, influence);
  BridgeSideInterp side(double s, double b) => BridgeSideInterp.bezier(
      BridgeBezierSide(speed: s, influence: b.clamp(1e-3, 1.0).toDouble()));
  // At the key: acceleration = 2k / (3 · b² · Δt), k as in
  // [influenceForAcceleration]. Met with the speed kept?
  final reached = isOut
      ? _keyAcceleration(chord, dt, speed, influence, s2, r2, isOut: true)
      : _keyAcceleration(chord, dt, s1, r1, speed, influence, isOut: false);

  if ((reached - target).abs() <= 1e-6 * (target.abs() + 1)) {
    return side(speed, influence);
  }
  final near = isOut ? b1 : b2;
  final k = 3 * target * near * near * dt / 2;
  if (isOut) {
    // k = chord − s − b2·(s2 − s) = chord − b2·s2 − s·(1 − b2)
    if ((1 - b2).abs() < 1e-9) return null;
    return side((chord - b2 * s2 - k) / (1 - b2), influence);
  }
  // k = s2 − chord + b1·(s1 − s2) = s2·(1 − b1) − chord + b1·s1
  if ((1 - b1).abs() < 1e-9) return null;
  return side((k + chord - b1 * s1) / (1 - b1), influence);
}

/// `keys` with a stretch of **constant acceleration** from `keys[index]`: the
/// value leaves there at [startSpeed] and its speed changes by [acceleration]
/// every second, `value(t) = start + startSpeed · t + ½ · acceleration · t²`,
/// until [endTime], where it reaches [endValue]. The caller works the numbers
/// out together ([constantAcceleration]) so they agree.
///
/// A cubic span holds that parabola exactly: [startSpeed] leaving the start,
/// `startSpeed + acceleration · T` reaching the end, both influences a third
/// (so time runs evenly along the span). The key after `index` becomes the end
/// — moved there — or one is added where there is none. Null when the end is
/// not after the start, or would land on or past the key after that one.
List<BridgeKeyframe>? keysWithConstantAcceleration(
  List<BridgeKeyframe> keys,
  int index, {
  double startSpeed = 0,
  required double acceleration,
  required BridgeRational endTime,
  required double endValue,
}) {
  if (index < 0 || index >= keys.length) return null;
  final start = keys[index];
  final t0 = rationalSeconds(start.time);
  final duration = rationalSeconds(endTime) - t0;
  if (duration <= 1e-9) return null;
  if (index + 2 < keys.length &&
      rationalSeconds(endTime) >= rationalSeconds(keys[index + 2].time) - 1e-9) {
    return null;
  }
  const third = 1 / 3;
  final leave = BridgeSideInterp.bezier(
      BridgeBezierSide(speed: startSpeed, influence: third));
  final arrive = BridgeSideInterp.bezier(BridgeBezierSide(
      speed: startSpeed + acceleration * duration, influence: third));
  final next = index + 1 < keys.length ? keys[index + 1] : null;
  return [
    for (var i = 0; i < index; i++) keys[i],
    BridgeKeyframe(
        time: start.time,
        value: start.value,
        interpIn: start.interpIn,
        interpOut: leave),
    BridgeKeyframe(
        time: endTime,
        value: endValue,
        interpIn: arrive,
        interpOut: next?.interpOut ?? const BridgeSideInterp.linear()),
    for (var i = index + 2; i < keys.length; i++) keys[i],
  ];
}

/// A stretch of constant acceleration from the start value and [startSpeed]
/// (0 is at rest), ending at [endValue] or after [seconds], exactly one of
/// them. The other is worked out from
/// `endValue − start = startSpeed · t + ½ · acceleration · t²`.
///
/// Null where the time comes out at nought or before it: an end value never
/// reached, or nothing to go on.
({double endValue, double seconds})? constantAcceleration(
  double startValue, {
  double startSpeed = 0,
  required double acceleration,
  double? endValue,
  double? seconds,
}) {
  if ((endValue == null) == (seconds == null)) return null;
  final v0 = startSpeed;
  final double t;
  if (seconds != null) {
    t = seconds;
  } else {
    final d = endValue! - startValue;
    if (acceleration.abs() < 1e-12) {
      if (v0 == 0) return null;
      t = d / v0;
    } else {
      // ½·a·t² + v0·t − d = 0: the first moment it gets there.
      final disc = v0 * v0 + 2 * acceleration * d;
      if (disc < 0) return null;
      final r = math.sqrt(disc);
      final roots = [(-v0 + r) / acceleration, (-v0 - r) / acceleration]
          .where((x) => x > 1e-9)
          .toList()
        ..sort();
      if (roots.isEmpty) return null;
      t = roots.first;
    }
  }
  if (!(t > 1e-9)) return null;
  return (
    endValue: startValue + v0 * t + acceleration * t * t / 2,
    seconds: t,
  );
}

/// A **speed profile**: from rest, speed up by [acceleration] to
/// [cruiseSpeed], hold it, then slow by [deceleration] to rest again — over
/// [distance], or in [seconds] (one of the two). All are sizes (the way is
/// the caller's). Where the distance or the time is too short to reach the
/// cruise speed, it speeds up and at once slows down, to the highest speed
/// that fits ([peakSpeed] below the cruise, no time at it).
///
/// Null where a number is not above nought, or neither or both of distance
/// and seconds are given.
({
  double peakSpeed,
  double accelSeconds,
  double cruiseSeconds,
  double decelSeconds,
  double distance
})? speedProfile({
  required double acceleration,
  required double cruiseSpeed,
  required double deceleration,
  double? distance,
  double? seconds,
}) {
  final a1 = acceleration, v = cruiseSpeed, a2 = deceleration;
  if (!(a1 > 0) || !(v > 0) || !(a2 > 0)) return null;
  if ((distance == null) == (seconds == null)) return null;
  if (distance != null) {
    if (!(distance > 0)) return null;
    final ramps = v * v / (2 * a1) + v * v / (2 * a2);
    if (ramps <= distance) {
      return (
        peakSpeed: v,
        accelSeconds: v / a1,
        cruiseSeconds: (distance - ramps) / v,
        decelSeconds: v / a2,
        distance: distance,
      );
    }
    final peak = math.sqrt(2 * distance * a1 * a2 / (a1 + a2));
    return (
      peakSpeed: peak,
      accelSeconds: peak / a1,
      cruiseSeconds: 0,
      decelSeconds: peak / a2,
      distance: distance,
    );
  }
  final t = seconds!;
  if (!(t > 0)) return null;
  final t1 = v / a1, t3 = v / a2;
  if (t1 + t3 <= t) {
    final cruise = t - t1 - t3;
    return (
      peakSpeed: v,
      accelSeconds: t1,
      cruiseSeconds: cruise,
      decelSeconds: t3,
      distance: v * (t1 / 2 + cruise + t3 / 2),
    );
  }
  final peak = t / (1 / a1 + 1 / a2);
  return (
    peakSpeed: peak,
    accelSeconds: peak / a1,
    cruiseSeconds: 0,
    decelSeconds: peak / a2,
    distance: peak * t / 2,
  );
}

/// `keys` with a speed profile from `keys[index]`: at rest there, up to
/// [peakSpeed] (signed: the way the value goes) by [accelEnd], held to
/// [cruiseEnd], down to rest at [end]. Each stretch is exact — a parabola,
/// a straight line, a parabola — as cubics with a third of influence a side.
/// Keys are added where the speeding up ends and the slowing down starts (one
/// only when there is no time at the cruise speed); the key after `index`
/// becomes the end, or one is added. The values follow from the times, so they
/// agree however the times were rounded.
///
/// Null when the times are not in order, or the end would land on or past the
/// key after the next.
List<BridgeKeyframe>? keysWithSpeedProfile(
  List<BridgeKeyframe> keys,
  int index, {
  required double peakSpeed,
  required BridgeRational accelEnd,
  required BridgeRational cruiseEnd,
  required BridgeRational end,
}) {
  if (index < 0 || index >= keys.length) return null;
  final start = keys[index];
  final t0 = rationalSeconds(start.time);
  final ta = rationalSeconds(accelEnd);
  final tb = rationalSeconds(cruiseEnd);
  final te = rationalSeconds(end);
  if (!(ta > t0 + 1e-9) || tb < ta - 1e-9 || !(te > tb + 1e-9)) return null;
  if (index + 2 < keys.length &&
      te >= rationalSeconds(keys[index + 2].time) - 1e-9) {
    return null;
  }
  const third = 1 / 3;
  BridgeSideInterp side(double speed) =>
      BridgeSideInterp.bezier(BridgeBezierSide(speed: speed, influence: third));
  final v = peakSpeed;
  final ya = start.value + v * (ta - t0) / 2;
  final yb = ya + v * (tb - ta);
  final ye = yb + v * (te - tb) / 2;
  final cruise = tb - ta > 1e-9;
  final next = index + 1 < keys.length ? keys[index + 1] : null;
  return [
    for (var i = 0; i < index; i++) keys[i],
    BridgeKeyframe(
        time: start.time,
        value: start.value,
        interpIn: start.interpIn,
        interpOut: side(0)),
    BridgeKeyframe(
        time: accelEnd, value: ya, interpIn: side(v), interpOut: side(v)),
    if (cruise)
      BridgeKeyframe(
          time: cruiseEnd, value: yb, interpIn: side(v), interpOut: side(v)),
    BridgeKeyframe(
        time: end,
        value: ye,
        interpIn: side(0),
        interpOut: next?.interpOut ?? const BridgeSideInterp.linear()),
    for (var i = index + 2; i < keys.length; i++) keys[i],
  ];
}

/// The speed a key's chosen side reads *at the key* — what the speed graph's
/// dot sits at. At u=0 (and u=1) the cubic's slope is exactly the side's own
/// speed parameter, so this is closed-form: a bezier side is its speed, a
/// linear side is the chord to that neighbour, a hold side (or no neighbour)
/// is 0.
double sideSpeedAtKey(List<BridgeKeyframe> keys, int index,
    {required bool isOut}) {
  final key = keys[index];
  final neighbour = isOut
      ? (index + 1 < keys.length ? keys[index + 1] : null)
      : (index > 0 ? keys[index - 1] : null);
  if (neighbour == null) return 0;
  final a = isOut ? key : neighbour;
  final b = isOut ? neighbour : key;
  final dt = rationalSeconds(b.time) - rationalSeconds(a.time);
  if (dt <= 0) return 0;
  if (a.interpOut is BridgeSideInterp_Hold) return 0;
  final chord = (b.value - a.value) / dt;
  if (a.interpOut case BridgeSideInterp_Dynamic(:final field0)) {
    return chord * dynamicSlope(field0, isOut ? 0 : 1);
  }
  final side = isOut ? key.interpOut : key.interpIn;
  return switch (side) {
    BridgeSideInterp_Bezier(:final field0) => field0.speed,
    // Automatic: the neighbours decide, not the remembered ease.
    BridgeSideInterp_Auto(:final field0) =>
      autoSpeedAt(keys, index, clamped: field0.clamped),
    BridgeSideInterp_Hold() => 0,
    _ => chord,
  };
}

bool sameSpeed(double a, double b) =>
    (a - b).abs() < math.max(1e-9, a.abs() * 1e-9);

/// Far enough apart to draw as two points, so the key keeps the choice.
double _nudged(double speed, [double by = 1e-8]) =>
    speed + by * math.max(1, speed.abs());

/// The speed's own rounding, as the acceleration it comes to at the key.
double _accelerationSlack(List<BridgeKeyframe> keys, int index,
    {required bool isOut}) {
  final span = isOut ? index : index - 1;
  if (!spanShapes(keys, span)) return 0;
  final dt =
      rationalSeconds(keys[span + 1].time) - rationalSeconds(keys[span].time);
  final (b1, b2) = spanInfluences(sideInfluence(keys[span].interpOut),
      sideInfluence(keys[span + 1].interpIn));
  final b = isOut ? b1 : b2;
  final speed = sideSpeedAtKey(keys, index, isOut: isOut).abs();
  return dt <= 0 ? 0 : 1e-10 * math.max(1, speed) / (b * b * dt);
}

bool spanShapes(List<BridgeKeyframe> keys, int span) =>
    span >= 0 &&
    span + 1 < keys.length &&
    keys[span].interpOut is! BridgeSideInterp_Hold &&
    keys[span].interpOut is! BridgeSideInterp_Dynamic;

bool sidesTogether(List<BridgeKeyframe> keys, int index,
    {bool acceleration = false}) {
  if (!spanShapes(keys, index - 1) || !spanShapes(keys, index)) return false;
  return sidesLevel(keys, index, acceleration: acceleration);
}

bool sidesLevel(List<BridgeKeyframe> keys, int index,
    {bool acceleration = false}) {
  if (!acceleration) {
    return sameSpeed(sideSpeedAtKey(keys, index, isOut: false),
        sideSpeedAtKey(keys, index, isOut: true));
  }
  final into = sideAccelerationAtKey(keys, index, isOut: false);
  final out = sideAccelerationAtKey(keys, index, isOut: true);
  return (into - out).abs() <=
      1e-6 * math.max(into.abs(), out.abs()) +
          _accelerationSlack(keys, index, isOut: false) +
          _accelerationSlack(keys, index, isOut: true);
}

BridgeKeyframe keyWithSidesApart(List<BridgeKeyframe> keys, int index,
    {bool acceleration = false}) {
  final ease = keyEaseOf(keys, index);
  final turns = acceleration &&
      sideAccelerationAtKey(keys, index, isOut: true).abs() > 1e-9;
  final key = keys[index];
  BridgeKeyframe apart(double speed, double influence) => BridgeKeyframe(
        time: key.time,
        value: key.value,
        interpIn: key.interpIn,
        interpOut: BridgeSideInterp.bezier(
            BridgeBezierSide(speed: speed, influence: influence)),
      );
  bool parted(BridgeKeyframe key) => !sidesTogether(
      [...keys]..[index] = key, index,
      acceleration: acceleration);
  final speed = ease.outSpeed!, influence = ease.outInfluence!;
  if (turns) {
    final eased = apart(speed, influence * (1 - 1e-5));
    if (parted(eased)) return eased;
  }
  var by = 1e-8;
  while (by < 1e-4 && !parted(apart(_nudged(speed, by), influence))) {
    by *= 10;
  }
  return apart(_nudged(speed, by), influence);
}

BridgeKeyframe keyWithOneSpeed(List<BridgeKeyframe> keys, int index) {
  final ease = keyEaseOf(keys, index);
  final speed = (ease.inSpeed! + ease.outSpeed!) / 2;
  return keyWithEase(
      keys,
      index,
      KeyEase(
          inSpeed: speed,
          inInfluence: ease.inInfluence,
          outSpeed: speed,
          outInfluence: ease.outInfluence));
}

/// Two sides that turn the same way meet at their mean by influence. Two that
/// turn opposite ways can only meet at one speed, where both turn as hard.
BridgeKeyframe? keyWithOneAcceleration(List<BridgeKeyframe> keys, int index) {
  if (!spanShapes(keys, index - 1) || !spanShapes(keys, index)) return null;
  final into = sideAccelerationAtKey(keys, index, isOut: false);
  final out = sideAccelerationAtKey(keys, index, isOut: true);
  BridgeKeyframe? met;
  if (into * out > 0) {
    met = keyWithAcceleration(keys, index, (into + out) / 2);
  } else {
    final a = keys[index - 1], key = keys[index], b = keys[index + 1];
    final before = rationalSeconds(key.time) - rationalSeconds(a.time);
    final after = rationalSeconds(b.time) - rationalSeconds(key.time);
    final (r1, into1) =
        spanInfluences(sideInfluence(a.interpOut), sideInfluence(key.interpIn));
    final (out2, r2) =
        spanInfluences(sideInfluence(key.interpOut), sideInfluence(b.interpIn));
    final w1 = 1 / (into1 * into1 * before), w2 = 1 / (out2 * out2 * after);
    final s1 = sideSpeedAtKey(keys, index - 1, isOut: true);
    final s2 = sideSpeedAtKey(keys, index + 1, isOut: false);
    final shared = w2 * (1 - r2) + w1 * (1 - r1);
    if (before <= 0 || after <= 0 || !shared.isFinite || shared < 1e-9) {
      return null;
    }
    final speed = (w2 * ((b.value - key.value) / after - r2 * s2) +
            w1 * ((key.value - a.value) / before - r1 * s1)) /
        shared;
    met = keyWithEase(
        keys,
        index,
        KeyEase(
            inSpeed: speed,
            inInfluence: sideInfluence(key.interpIn),
            outSpeed: speed,
            outInfluence: sideInfluence(key.interpOut)));
  }
  if (met == null) return null;
  final shaped = [...keys]..[index] = met;
  return sidesTogether(shaped, index, acceleration: true) ? met : null;
}

/// The influence moves and the speed stays, as far as an influence can reach. A
/// straight side has no influence to move, so its speed does.
BridgeKeyframe? keyWithAcceleration(
    List<BridgeKeyframe> keys, int index, double target,
    {bool? isOut}) {
  BridgeSideInterp? side(bool out, double target) {
    final reach =
        influenceForAcceleration(keys, index, isOut: out, target: target);
    return reach == null
        ? sideForAcceleration(keys, index, isOut: out, target: target)
        : BridgeSideInterp.bezier(BridgeBezierSide(
            speed: sideSpeedAtKey(keys, index, isOut: out), influence: reach));
  }

  BridgeKeyframe? shaped(double target) {
    final into = isOut == true ? keys[index].interpIn : side(false, target);
    final out = isOut == false ? keys[index].interpOut : side(true, target);
    return into == null || out == null
        ? null
        : BridgeKeyframe(
            time: keys[index].time,
            value: keys[index].value,
            interpIn: into,
            interpOut: out);
  }

  final key = shaped(target);
  if (key == null || isOut != null) return key;
  final reached = [...keys]..[index] = key;
  if (sidesLevel(reached, index, acceleration: true)) return key;
  final into = sideAccelerationAtKey(reached, index, isOut: false);
  final out = sideAccelerationAtKey(reached, index, isOut: true);
  return shaped((into - target).abs() > (out - target).abs() ? into : out);
}

/// A side's influence, defaulting to ⅓ where the side is not a bezier —
/// what a handle shows before its first drag. An automatic side keeps its own
/// reach: the neighbours point the tangent, they do not lengthen it.
double sideInfluence(BridgeSideInterp side) => switch (side) {
      BridgeSideInterp_Bezier(:final field0) =>
        field0.influence.clamp(minTangentReach, maxInfluence).toDouble(),
      BridgeSideInterp_Auto(:final field0) =>
        field0.influence.clamp(minTangentReach, maxInfluence).toDouble(),
      _ => 1.0 / 3.0,
    };

/// One keyframe's two eases as numbers: speed in value units per second and
/// influence as a fraction of the span, for the side the key arrives on and the
/// side it leaves by.
///
/// The same shape does two jobs. Read off a key ([keyEaseOf]) a null number is
/// a side the key has not got, which is the far side of an end key. Written
/// onto one ([keyWithEase]) a null number is one left alone, so typing a speed
/// into one side never quietly rewrites the other.
class KeyEase {
  final double? inSpeed;
  final double? inInfluence;
  final double? outSpeed;
  final double? outInfluence;
  final BridgeDynamicSide? outDynamic;

  const KeyEase({
    this.inSpeed,
    this.inInfluence,
    this.outSpeed,
    this.outInfluence,
    this.outDynamic,
  });

  bool get hasIn => inSpeed != null || inInfluence != null;
  bool get hasOut => outSpeed != null || outInfluence != null;
  bool get isEmpty => !hasIn && !hasOut;

  KeyEase merge(KeyEase other) => KeyEase(
        inSpeed: other.inSpeed ?? inSpeed,
        inInfluence: other.inInfluence ?? inInfluence,
        outSpeed: other.outSpeed ?? outSpeed,
        outInfluence: other.outInfluence ?? outInfluence,
        outDynamic: other.outDynamic ?? outDynamic,
      );

  KeyEase side({required bool isOut}) => isOut
      ? KeyEase(
          outSpeed: outSpeed,
          outInfluence: outInfluence,
          outDynamic: outDynamic)
      : KeyEase(inSpeed: inSpeed, inInfluence: inInfluence);

  @override
  bool operator ==(Object other) =>
      other is KeyEase &&
      other.inSpeed == inSpeed &&
      other.inInfluence == inInfluence &&
      other.outSpeed == outSpeed &&
      other.outInfluence == outInfluence &&
      other.outDynamic == outDynamic;

  @override
  int get hashCode =>
      Object.hash(inSpeed, inInfluence, outSpeed, outInfluence, outDynamic);

  @override
  String toString() =>
      'KeyEase(in: $inSpeed @ $inInfluence, out: $outSpeed @ $outInfluence)';
}

/// The eases `keys[index]` reads at: what its handles show, with an automatic
/// side resolved against its neighbours. An end key has one side only.
KeyEase keyEaseOf(List<BridgeKeyframe> keys, int index) {
  final key = keys[index];
  final hasIn = index > 0 && !spanIsDynamic(keys, index, isOut: false);
  final hasOut = index + 1 < keys.length;
  final out = key.interpOut;
  final eased = hasOut && out is! BridgeSideInterp_Dynamic;
  return KeyEase(
    inSpeed: hasIn ? sideSpeedAtKey(keys, index, isOut: false) : null,
    inInfluence: hasIn ? sideInfluence(key.interpIn) : null,
    outSpeed: eased ? sideSpeedAtKey(keys, index, isOut: true) : null,
    outInfluence: eased ? sideInfluence(out) : null,
    outDynamic: hasOut && out is BridgeSideInterp_Dynamic ? out.field0 : null,
  );
}

bool spanIsDynamic(List<BridgeKeyframe> keys, int index,
    {required bool isOut}) {
  final first = isOut ? index : index - 1;
  return first >= 0 &&
      first + 1 < keys.length &&
      keys[first].interpOut is BridgeSideInterp_Dynamic;
}

/// `keys[index]` with the numbers in [ease] written onto it.
///
/// A side given either number becomes a bezier at that speed and that
/// influence, taking whichever of the two was not given from what the side
/// reads now, so a straight side given a speed keeps the reach its handle
/// already showed. A bezier is a Free side, which is what typing a number
/// means: the hand has overruled the neighbours. A side given nothing is left
/// exactly as it was.
BridgeKeyframe keyWithEase(List<BridgeKeyframe> keys, int index, KeyEase ease) {
  final key = keys[index];
  BridgeSideInterp side(bool isOut, double? speed, double? influence) {
    final was = isOut ? key.interpOut : key.interpIn;
    if (speed == null && influence == null ||
        spanIsDynamic(keys, index, isOut: isOut)) {
      return was;
    }
    return BridgeSideInterp.bezier(BridgeBezierSide(
      speed: speed ?? sideSpeedAtKey(keys, index, isOut: isOut),
      influence: (influence ?? sideInfluence(was))
          .clamp(minTangentReach, maxInfluence)
          .toDouble(),
    ));
  }

  return BridgeKeyframe(
    time: key.time,
    value: key.value,
    interpIn: side(false, ease.inSpeed, ease.inInfluence),
    interpOut: ease.outDynamic == null
        ? side(true, ease.outSpeed, ease.outInfluence)
        : BridgeSideInterp.dynamic_(ease.outDynamic!),
  );
}

List<BridgeKeyframe> keysWithEase(
        List<BridgeKeyframe> keys, int index, KeyEase ease) =>
    [
      for (var i = 0; i < keys.length; i++)
        if (i == index) keyWithEase(keys, i, ease) else keys[i],
    ];

/// Where a key's tangent handle endpoint sits, in (seconds, value) — the
/// bezier control point itself: reach `influence·Δt` toward the neighbour,
/// rise `speed` per second along it.
({double time, double value}) handleEndpoint({
  required double keyTime,
  required double keyValue,
  required double neighbourTime,
  required bool isOut,
  required double speed,
  required double influence,
}) {
  final dt = (neighbourTime - keyTime).abs();
  final reach = influence * dt;
  return (
    time: isOut ? keyTime + reach : keyTime - reach,
    value: isOut ? keyValue + speed * reach : keyValue - speed * reach,
  );
}

/// The least of its span a tangent may reach across, so it is never quite
/// vertical.
///
/// A *perfectly* vertical tangent covers no time at all, and that is the one
/// shape this geometry cannot come back from: with zero reach there is no
/// speed that describes it, so the length it was drawn at is unrecoverable and
/// the handle would return somewhere else. Held a hair off vertical everything
/// stays reversible — a thousandth of the gap is far under a pixel at any
/// sane zoom, and no ease anyone shapes can tell the difference.
const double minTangentReach = 1e-3;

/// The furthest a tangent may reach, as a fraction of its span: 1000%. Keep
/// in step with `MAX_INFLUENCE` in lumit-core `anim.rs`.
const double maxInfluence = 10.0;

/// The influences a span's curve is built from, given the two its sides
/// store: lumit-core `span_influences`, the same arithmetic so the Graph
/// editor and the render agree.
///
/// A pair that would make time run backwards along the span is scaled down
/// in proportion until it no longer does. Any pair both at most 1 is never
/// touched.
(double, double) spanInfluences(double a, double b) {
  final x = a.clamp(minTangentReach, maxInfluence).toDouble();
  final y = b.clamp(minTangentReach, maxInfluence).toDouble();
  if (x <= 1 && y <= 1) return (x, y);
  final f = x + y - math.sqrt(x * y);
  if (f <= 1) return (x, y);
  return (x / f, y / f);
}

/// A dragged handle endpoint read back into (speed, influence): the inverse
/// of [handleEndpoint], so the handle lands under the cursor. The reach may
/// pass the neighbouring key, up to [maxInfluence] of the span, and never
/// stands exactly upright ([minTangentReach]). Time along the curve stays in
/// order because the curve is built from [spanInfluences], not because the
/// handle is held back.
({double speed, double influence}) handleFromDrag({
  required double keyTime,
  required double keyValue,
  required double neighbourTime,
  required bool isOut,
  required double dragTime,
  required double dragValue,
}) {
  final dt = (neighbourTime - keyTime).abs();
  if (dt <= 1e-9) return (speed: 0, influence: 1 / 3);
  final reach = (isOut ? dragTime - keyTime : keyTime - dragTime)
      .clamp(dt * minTangentReach, dt * maxInfluence);
  final influence =
      (reach / dt).clamp(minTangentReach, maxInfluence).toDouble();
  final speed = (isOut ? dragValue - keyValue : keyValue - dragValue) / reach;
  return (speed: speed, influence: influence);
}

/// The (low, high) a set of curves needs vertically: every key's value, every
/// bezier handle endpoint (a steep handle pokes past the curve), and the
/// curve's own samples (a bezier overshoots its keys), padded 15%. `values`
/// carries each channel's keys; a static channel contributes its one value.
(double, double) fitValueRange(
  List<List<BridgeKeyframe>> channels,
  List<double> staticValues, {
  double? timeLo,
  double? timeHi,
}) {
  var lo = double.infinity, hi = -double.infinity;
  void grow(double v) {
    if (v < lo) lo = v;
    if (v > hi) hi = v;
  }

  for (final v in staticValues) {
    grow(v);
  }
  for (final keys in channels) {
    for (var i = 0; i < keys.length; i++) {
      final k = keys[i];
      grow(k.value);
      final t = rationalSeconds(k.time);
      for (final isOut in const [true, false]) {
        final nb = isOut
            ? (i + 1 < keys.length ? keys[i + 1] : null)
            : (i > 0 ? keys[i - 1] : null);
        if (nb == null) continue;
        final side = isOut ? k.interpOut : k.interpIn;
        if (side is! BridgeSideInterp_Bezier &&
            side is! BridgeSideInterp_Auto) {
          continue;
        }
        final e = handleEndpoint(
          keyTime: t,
          keyValue: k.value,
          neighbourTime: rationalSeconds(nb.time),
          isOut: isOut,
          speed: sideSpeedAtKey(keys, i, isOut: isOut),
          // Held to the span, so a long handle does not stretch the fit.
          influence: sideInfluence(side).clamp(0.0, 1.0),
        );
        grow(e.value);
      }
    }
    if (keys.length >= 2) {
      final t0 = timeLo ?? rationalSeconds(keys.first.time);
      final t1 = timeHi ?? rationalSeconds(keys.last.time);
      for (var s = 0; s <= 64; s++) {
        grow(evaluateKeys(keys, t0 + (t1 - t0) * s / 64));
      }
      for (var i = 0; i + 1 < keys.length; i++) {
        if (keys[i].interpOut is! BridgeSideInterp_Dynamic) continue;
        final a = rationalSeconds(keys[i].time);
        final b = rationalSeconds(keys[i + 1].time);
        for (var s = 1; s < 48; s++) {
          final t = a + (b - a) * s / 48;
          if (t >= t0 && t <= t1) grow(evaluateKeys(keys, t));
        }
      }
    }
  }
  if (lo > hi) return (0, 1);
  final pad =
      ((hi - lo).abs() < 1e-9 ? (lo.abs() < 1 ? 1.0 : lo.abs()) : hi - lo) *
          0.15;
  return (lo - pad, hi + pad);
}

/// The same framing for the speed lens: every span side's speed at its keys,
/// plus dense samples of the derivative (a bezier span's speed peaks between
/// keys), padded 15% and always including 0 so the axis has its floor.
(double, double) fitSpeedRange(List<List<BridgeKeyframe>> channels,
        {Iterable<double> samples = const [], (double,double)? window}) =>
    _fitRate(channels, sideSpeedAtKey, evaluateKeysSpeed, samples,window);

(double, double) fitAccelerationRange(List<List<BridgeKeyframe>> channels,
        {Iterable<double> samples = const [], (double,double)? window}) =>
    _fitRate(
        channels, sideAccelerationAtKey, evaluateKeysAcceleration, samples,window);

(double, double) _fitRate(
  List<List<BridgeKeyframe>> channels,
  double Function(List<BridgeKeyframe>, int, {required bool isOut}) atKey,
  double Function(List<BridgeKeyframe>, double) along,
  Iterable<double> samples,(double,double)? window,
) {
  final (w0,w1)=window??(double.negativeInfinity,double.infinity);
  var lo = 0.0, hi = 0.0, fastest = 1.0;
  void grow(double v) {
    if (v < lo) lo = v;
    if (v > hi) hi = v;
  }

  for (final v in samples) {
    grow(v);
  }
  for (final keys in channels) {
    for (var i = 0; i < keys.length; i++) {
      final t = rationalSeconds(keys[i].time);
      if (t < w0 || t > w1) continue;
      for (final isOut in const [true, false]) {
        grow(atKey(keys, i, isOut: isOut));
        fastest =
            math.max(fastest, sideSpeedAtKey(keys, i, isOut: isOut).abs());
      }
    }
    if (keys.length >= 2) {
      final t0 = math.max(rationalSeconds(keys.first.time), w0);
      final t1 = math.min(rationalSeconds(keys.last.time), w1);
      if (t1 < t0) continue;
      for (var s = 0; s <= 64; s++) {
        grow(along(keys, t0 + (t1 - t0) * s / 64));
      }
    }
  }
  final pad = ((hi - lo).abs() < 1e-5 * fastest ? 1.0 : hi - lo) * 0.15;
  return (lo - pad, hi + pad);
}

/// One property's worth of clipboard rows: the property line (tab-joined, e.g.
/// `Transform<TAB>Position`), its value column headings, and one row per frame
/// carrying that property's values — and each value's easing — in column order.
class LumitClipGroup {
  final List<String> property;
  final List<String> columns;
  final List<LumitClipRow> rows;
  const LumitClipGroup({
    required this.property,
    required this.columns,
    required this.rows,
  });
}

/// One frame's worth of a property: its values in column order, and each
/// column's `(in, out)` easing. [eases] is either empty or as long as [values].
class LumitClipRow {
  final double frame;
  final List<double> values;
  final List<(BridgeSideInterp, BridgeSideInterp)> eases;
  const LumitClipRow({
    required this.frame,
    required this.values,
    this.eases = const [],
  });
}

/// How a side's easing is written in the clipboard text: `linear`, `hold`,
/// `bezier(speed,influence)`, or — for an automatic side —
/// `auto(speed,influence)` / `clamp(speed,influence)`, carrying the ease it is
/// remembering so a copied key pastes in the mode it was in.
String easeToText(BridgeSideInterp side) => switch (side) {
      BridgeSideInterp_Hold() => 'hold',
      BridgeSideInterp_Bezier(:final field0) =>
        'bezier(${_number(field0.speed)},${_number(field0.influence)})',
      BridgeSideInterp_Auto(:final field0) =>
        '${field0.clamped ? 'clamp' : 'auto'}'
            '(${_number(field0.speed)},${_number(field0.influence)})',
      BridgeSideInterp_Dynamic(:final field0) => '${field0.kind.name}'
          '(${_directionText[field0.direction]},'
          '${_number(field0.amplitude)},${_number(field0.period)}'
          '${field0.damping == 10 ? '' : ',${_number(field0.damping)}'})',
      _ => 'linear',
    };

const _directionText = {
  BridgeEaseDirection.in_: 'in',
  BridgeEaseDirection.out: 'out',
  BridgeEaseDirection.inOut: 'in_out',
};

/// The easing a clipboard cell names, defaulting to linear for anything this
/// build does not recognise — including a table from another editor, which
/// carries values and no easing at all.
BridgeSideInterp easeFromText(String text) {
  final cell = text.trim().toLowerCase();
  if (cell == 'hold') return const BridgeSideInterp.hold();
  for (final name in const ['bezier', 'auto', 'clamp']) {
    if (!cell.startsWith('$name(') || !cell.endsWith(')')) continue;
    final parts = cell.substring(name.length + 1, cell.length - 1).split(',');
    if (parts.length != 2) break;
    final speed = double.tryParse(parts[0]);
    final influence = double.tryParse(parts[1]);
    if (speed == null || influence == null) break;
    final reach = influence.clamp(minTangentReach, maxInfluence).toDouble();
    return name == 'bezier'
        ? BridgeSideInterp.bezier(
            BridgeBezierSide(speed: speed, influence: reach))
        : BridgeSideInterp.auto(BridgeAutoSide(
            clamped: name == 'clamp', speed: speed, influence: reach));
  }
  for (final kind in BridgeDynamicKind.values) {
    if (!cell.startsWith('${kind.name}(') || !cell.endsWith(')')) continue;
    final parts =
        cell.substring(kind.name.length + 1, cell.length - 1).split(',');
    if (parts.length != 3 && parts.length != 4) break;
    final direction = _directionText.entries
        .where((e) => e.value == parts[0])
        .firstOrNull
        ?.key;
    final amplitude = double.tryParse(parts[1]);
    final period = double.tryParse(parts[2]);
    final damping = parts.length == 4 ? double.tryParse(parts[3]) : 10.0;
    if (direction == null || amplitude == null || period == null || damping == null || !damping.isFinite) break;
    return BridgeSideInterp.dynamic_(BridgeDynamicSide(
        kind: kind, direction: direction, amplitude: amplitude, period: period, damping: damping));
  }
  return const BridgeSideInterp.linear();
}

/// The keyframe clipboard text for [groups].
///
/// A tab-separated table under a named header, in the shape the
/// motion-graphics world already expects of copied keyframes — so a copied
/// ramp can be read by a script, dropped in a spreadsheet, or ported to
/// another tool — extended with **two easing columns per value** so a bezier
/// survives the round trip instead of flattening to linear. The easing columns
/// come last, after every value, so a reader that does not know them simply
/// stops at the values it does.
String lumitClipboardText({
  required String version,
  required double fps,
  required int width,
  required int height,
  required List<LumitClipGroup> groups,
}) {
  final b = StringBuffer()
    ..writeln('Lumit $version Keyframe Data')
    ..writeln()
    ..writeln('\tUnits Per Second\t${_number(fps)}')
    ..writeln('\tSource Width\t$width')
    ..writeln('\tSource Height\t$height')
    ..writeln('\tSource Pixel Aspect Ratio\t1')
    ..writeln('\tComp Pixel Aspect Ratio\t1')
    ..writeln();
  for (final group in groups) {
    final eased = group.rows.any((r) => r.eases.isNotEmpty);
    final heading = [
      ...group.columns,
      if (eased)
        for (final column in group.columns) ...[
          '$column$easeInSuffix',
          '$column$easeOutSuffix',
        ],
    ];
    b
      ..writeln(group.property.join('\t'))
      ..writeln('\tFrame\t${heading.join('\t')}\t');
    for (final row in group.rows) {
      const linear = BridgeSideInterp.linear();
      final cells = [
        ...row.values.map(_number),
        if (eased)
          for (var i = 0; i < row.values.length; i++) ...[
            easeToText(i < row.eases.length ? row.eases[i].$1 : linear),
            easeToText(i < row.eases.length ? row.eases[i].$2 : linear),
          ],
      ];
      b.writeln('\t${_number(row.frame)}\t${cells.join('\t')}\t');
    }
    b.writeln();
  }
  b.writeln('End of Keyframe Data');
  return b.toString();
}

const String easeInSuffix = ' Ease In';
const String easeOutSuffix = ' Ease Out';

String _number(double v) {
  if (v == v.roundToDouble()) return v.round().toString();
  var s = v.toStringAsFixed(6);
  while (s.endsWith('0')) {
    s = s.substring(0, s.length - 1);
  }
  if (s.endsWith('.')) s = s.substring(0, s.length - 1);
  return s;
}

/// Parsed keyframe clipboard text, or null when the text is not that.
///
/// Tolerant on purpose: only the header line, the rate and the group tables
/// matter, the easing columns are optional, and anything else is skipped — so
/// a keyframe table from another editor still pastes, as linear keys.
({double fps, List<LumitClipGroup> groups})? parseClipboardText(String text) {
  final lines = text.split(RegExp(r'\r?\n'));
  if (lines.isEmpty || !lines.first.contains('Keyframe Data')) return null;
  var fps = 0.0;
  final groups = <LumitClipGroup>[];
  List<String>? property;
  List<String>? columns;
  List<LumitClipRow>? rows;
  var valueCount = 0;
  var hasEases = false;

  void closeGroup() {
    if (property != null && columns != null && rows != null) {
      groups.add(
          LumitClipGroup(property: property!, columns: columns!, rows: rows!));
    }
    property = null;
    columns = null;
    rows = null;
  }

  for (final line in lines.skip(1)) {
    if (line.trim().isEmpty || line.startsWith('End of Keyframe Data')) {
      closeGroup();
      continue;
    }
    final cells = line.split('\t');
    if (!line.startsWith('\t')) {
      // A property line: `Transform<TAB>Position`, `Effects<TAB>…`.
      closeGroup();
      property = [for (final c in cells) c.trim()];
      continue;
    }
    final body = [for (final c in cells.skip(1)) c.trim()];
    if (body.isEmpty) continue;
    if (body.first == 'Units Per Second') {
      fps = double.tryParse(body.elementAtOrNull(1) ?? '') ?? 0;
    } else if (body.first == 'Frame') {
      final heading = [
        for (final c in body.skip(1))
          if (c.isNotEmpty) c,
      ];
      // Every value column carries two easing columns after all the values, so
      // an eased table is exactly three times as wide as it has values — and
      // the first column past the values says so in its name.
      hasEases = heading.length >= 3 &&
          heading.length % 3 == 0 &&
          heading[heading.length ~/ 3].endsWith(easeInSuffix);
      valueCount = hasEases ? heading.length ~/ 3 : heading.length;
      columns = heading.take(valueCount).toList();
      rows = [];
    } else if (rows != null) {
      final frame = double.tryParse(body.first);
      if (frame == null) continue;
      final cells = body.skip(1).toList();
      // A table whose value columns are unnamed — which foreign keyframe text
      // often is — says nothing about how many there are, so every number on
      // the row counts as one.
      final values = valueCount == 0
          ? [
              for (final c in cells)
                if (double.tryParse(c) != null) double.parse(c),
            ]
          : [
              for (var i = 0; i < valueCount && i < cells.length; i++)
                double.tryParse(cells[i]) ?? 0,
            ];
      final eases = <(BridgeSideInterp, BridgeSideInterp)>[];
      if (hasEases) {
        for (var i = 0; i < values.length; i++) {
          final at = valueCount + i * 2;
          if (at + 1 >= cells.length) break;
          eases.add((easeFromText(cells[at]), easeFromText(cells[at + 1])));
        }
      }
      rows!.add(LumitClipRow(frame: frame, values: values, eases: eases));
    }
  }
  closeGroup();
  if (fps <= 0 || groups.isEmpty) return null;
  return (fps: fps, groups: groups);
}

/// The vertical range a Retime channel's envelope opens at, in per cent.
///
/// Headroom over normal playback, because at exactly 100 the flat line every
/// un-retimed clip draws sits on the very top edge of the graph, and enough
/// below zero to show that a point down there runs the clip backwards. It only
/// ever grows: a curve reaching past either end reframes the axis.
const (double, double) envelopeDefaultRange = (-25.0, 125.0);

/// The influence that makes a cubic side lie on its chord — the polynomial
/// subclass. The envelope authors every side at this influence, which
/// is what makes its straight lines exactly straight (see [envelopeToKeys]).
const double _chordInfluence = 1 / 3;

/// The shape the speed takes between two envelope points: how far each point's
/// handle reaches along the span, and the average share of the step from one
/// speed to the next.
///
/// The named ones are Vegas's. Each has reaches of its own, which is how it is
/// read back, so Fast, Slow and Hold sit just beside ⅓.
@immutable
class SpeedCurve {
  final String name;
  final double out, into, share;

  final double rise;

  const SpeedCurve._(this.name, this.out, this.into, this.share,
      [this.rise = 0]);

  static const linear =
      SpeedCurve._('linear', _chordInfluence, _chordInfluence, 0.5);
  static const fast = SpeedCurve._('fast', 0.34, 0.34, 2 / 3);
  static const slow = SpeedCurve._('slow', 0.35, 0.35, 1 / 3);
  static const hold = SpeedCurve._('hold', 0.36, 0.36, 0);
  static const smooth = SpeedCurve._('smooth', 0.5, 0.5, 0.5);
  static const sharp = SpeedCurve._('sharp', 0.12, 0.12, 0.5);
  static const values = [linear, fast, slow, smooth, sharp, hold];

  static SpeedCurve? _named(double out, double into) {
    for (final curve in values) {
      if ((out - curve.out).abs() < 0.002 && (into - curve.into).abs() < 0.002) {
        return curve;
      }
    }
    return (out - 0.6).abs() < 0.002 && (into - 0.6).abs() < 0.002
        ? smooth
        : null;
  }

  /// The two reaches share the span and never pass each other, or the speed
  /// would overshoot the two it runs between.
  factory SpeedCurve._shaped(double out, double into, double lean) {
    final share = into + lean.clamp(0.0, 1.0) * (1 - out - into);
    final named = _named(out, into);
    if (named != null && (named.share - share).abs() < 0.01) return named;
    return SpeedCurve._(
        'shaped', named == null ? out : out - 0.005, into, share);
  }

  factory SpeedCurve._covering(
      double out, double into, double from, double to, double average) {
    final middle = 1 - out - into, step = to - from;
    final curve = SpeedCurve._shaped(
        out,
        into,
        middle < 1e-6 || step.abs() < 1e-4
            ? 0.5
            : ((average - from) / step - into) / middle);
    final rise = average - curve.averageOf(from, to);
    return rise.abs() < (curve.isShaped ? 1e-6 : 0.01 * step.abs() + 1e-6)
        ? curve
        : SpeedCurve._('shaped', curve.isShaped ? curve.out : curve.out - 0.005,
            curve.into, curve.share, rise);
  }

  bool get isShaped => name == 'shaped';

  double averageOf(double from, double to) => from + (to - from) * share + rise;

  @override
  bool operator ==(Object other) =>
      other is SpeedCurve &&
      other.name == name &&
      other.out == out &&
      other.into == into &&
      other.share == share &&
      other.rise == rise;

  @override
  int get hashCode => Object.hash(name, out, into, share, rise);

  @override
  String toString() => 'SpeedCurve($name, $out, $into, $share, $rise)';
}

List<SpeedCurve> envelopeCurves(List<BridgeKeyframe> keys) => [
      for (var i = 0; i + 1 < keys.length; i++)
        keys[i].interpOut is BridgeSideInterp_Hold ||
                i + 2 < keys.length &&
                    keys[i + 1].interpOut is BridgeSideInterp_Hold &&
                    _steady(keys, i)
            ? SpeedCurve.hold
            : _curveOf(keys, i),
    ];

SpeedCurve _curveOf(List<BridgeKeyframe> keys, int i) {
  final a = keys[i], b = keys[i + 1];
  if (a.interpOut is BridgeSideInterp_Dynamic) return SpeedCurve.linear;
  var out = sideInfluence(a.interpOut), into = sideInfluence(b.interpIn);
  if (SpeedCurve._named(out, into) case final named?) return named;
  if (out + into > 1) (out, into) = (out / (out + into), into / (out + into));
  final from = sideSpeedAtKey(keys, i, isOut: true);
  final to = sideSpeedAtKey(keys, i + 1, isOut: false);
  final dt = rationalSeconds(b.time) - rationalSeconds(a.time);
  return dt <= 0
      ? SpeedCurve._shaped(out, into, 0.5)
      : SpeedCurve._covering(out, into, from * 100, to * 100,
          (b.value - a.value) / dt * 100);
}

bool _steady(List<BridgeKeyframe> keys, int i) {
  final (a, b) = (keys[i], keys[i + 1]);
  final chord = (b.value - a.value) /
      (rationalSeconds(b.time) - rationalSeconds(a.time));
  return (sideSpeedAtKey(keys, i, isOut: true) - chord).abs() < 1e-6 &&
      (sideSpeedAtKey(keys, i + 1, isOut: false) - chord).abs() < 1e-6;
}

/// The envelope's points for [keys]: the playback speed at each key, in per
/// cent, where 100 is source rate and a negative value runs backwards.
///
/// A key's two sides carry a speed each, and most envelope points are keys whose
/// two agree. Where they do not, this is the speed leaving the point, or the one
/// reaching it at the last key, and [envelopeArrivals] has the other.
///
/// The last point after a Hold span arrives at the held speed, so its own
/// is kept on its outgoing side, which plays nothing.
double envelopeSpeedAtKey(List<BridgeKeyframe> keys, int i) =>
    switch (keys[i].interpOut) {
      BridgeSideInterp_Bezier(:final field0)
          when i == keys.length - 1 &&
              i > 0 &&
              _curveOf(keys, i - 1) == SpeedCurve.hold =>
        field0.speed,
      _ => sideSpeedAtKey(keys, i, isOut: i < keys.length - 1),
    } *
    100;

List<double> envelopeSpeeds(List<BridgeKeyframe> keys) => [
      for (var i = 0; i < keys.length; i++) envelopeSpeedAtKey(keys, i),
    ];

/// The speed reaching each point: its own ([envelopeSpeeds]) unless its sides
/// are apart. After a Hold it's its own too, as the point before sets the rest.
List<double> envelopeArrivals(List<BridgeKeyframe> keys) {
  final speeds = envelopeSpeeds(keys);
  final curves = envelopeCurves(keys);
  return [
    for (var i = 0; i < keys.length; i++)
      if (i == 0 || i == keys.length - 1 || curves[i - 1] == SpeedCurve.hold)
        speeds[i]
      else if (sideSpeedAtKey(keys, i, isOut: false) case final into
          when !sameSpeed(into, speeds[i] / 100))
        into * 100
      else
        speeds[i],
  ];
}

bool envelopeApart(List<BridgeKeyframe> keys, int index) =>
    index > 0 &&
    index < keys.length - 1 &&
    envelopeArrivals(keys)[index] != envelopeSpeeds(keys)[index];

/// Keys carrying [speeds] (per cent, one per key), with the source positions
/// re-integrated from them and the **first key pinned**.
///
/// This is the Vegas edit: change a speed and the frames after it change,
/// while every keyframe *time* and the layer's own box stay exactly where they
/// are. The first key is what "pinned" means — a clip's first frame is its own
/// trim-in whatever its speed, so re-speeding never moves where it starts.
///
/// **Why the trapezoid is exact rather than an approximation.** Between two
/// points a Linear span draws a straight line, so the source advanced across
/// it is the area under that line: the average of the two speeds times the
/// span. Setting a cubic's value change to exactly that, with its endpoint
/// slopes at the two speeds and influence ⅓, makes the cubic's own derivative
/// come out *exactly* that straight line — the u² term cancels. So the
/// envelope is the same curve as the one underneath, read the other way round.
/// Fast and Slow move the area to two thirds and one third of the step; Smooth
/// and Sharp keep the half and lean on the influence instead.
///
/// [curves] and [arrivals] default to what [keys] have.
List<BridgeKeyframe> envelopeToKeys(
    List<BridgeKeyframe> keys, List<double> speeds,
    {List<SpeedCurve>? curves, List<double>? arrivals}) {
  if (keys.isEmpty || speeds.length != keys.length) return keys;
  final shapes = curves ?? envelopeCurves(keys);
  if (shapes.length != keys.length - 1) return keys;
  final into = arrivals ??
      (curves == null
          ? _follow(keys, envelopeSpeeds(keys), envelopeArrivals(keys), speeds)
          : speeds);
  // Every key's new source position first, so each side can be compared
  // against the chord of the span it governs.
  final values = <double>[keys.first.value];
  for (var i = 1; i < keys.length; i++) {
    final dt =
        rationalSeconds(keys[i].time) - rationalSeconds(keys[i - 1].time);
    final from = speeds[i - 1], to = into[i];
    // Non-positive only for keys sharing a time, which the editing ops
    // forbid; treated as no advance rather than as a reason to fail.
    values.add(dt > 0
        ? values[i - 1] + shapes[i - 1].averageOf(from, to) / 100 * dt
        : values[i - 1]);
  }

  /// The side governing span `s` (keys `s` and `s + 1`), from its start when
  /// [isOut]. **A Linear span is linear when its speed is the chord** — the
  /// two are then the same curve, and writing the bezier form anyway would
  /// change how the key *looks* (a diamond becomes a circle) for no change in
  /// what it does. Dragging one point of a flat envelope used to re-shape
  /// every key on the channel that way.
  BridgeSideInterp side(int s, {required bool isOut}) {
    final curve = shapes[s];
    // Hold arrives at the next point still at the speed it left with.
    final speed =
        (isOut || curve == SpeedCurve.hold ? speeds[s] : into[s + 1]) / 100;
    if (curve == SpeedCurve.linear) {
      final dt =
          rationalSeconds(keys[s + 1].time) - rationalSeconds(keys[s].time);
      final chord = dt > 0 ? (values[s + 1] - values[s]) / dt : 0.0;
      if ((speed - chord).abs() < 1e-9) return const BridgeSideInterp.linear();
    }
    return BridgeSideInterp.bezier(
      BridgeBezierSide(speed: speed, influence: isOut ? curve.out : curve.into),
    );
  }

  return [
    for (var i = 0; i < keys.length; i++)
      BridgeKeyframe(
        time: keys[i].time,
        value: values[i],
        // The first key has no span before it and the last none after it;
        // those sides govern nothing, so they stay as plain as possible.
        interpIn: i == 0
            ? const BridgeSideInterp.linear()
            : side(i - 1, isOut: false),
        interpOut: i < keys.length - 1
            ? side(i, isOut: true)
            : i > 0 && shapes[i - 1] == SpeedCurve.hold
                ? BridgeSideInterp.bezier(BridgeBezierSide(
                    speed: speeds[i] / 100, influence: _chordInfluence))
                : const BridgeSideInterp.linear(),
      ),
  ];
}

List<double> _follow(List<BridgeKeyframe> keys, List<double> were,
        List<double> into, List<double> speeds) =>
    [
      for (var i = 0; i < keys.length; i++)
        into[i] == were[i] ? speeds[i] : into[i],
    ];

/// [source]'s speed line laid onto a clip [seconds] long that plays from
/// [lowest] on, or back to it: every point at the same share of the length, keeping its
/// speed and the curve after it. [timeAt] rounds a clip time the way the
/// clip's keys are written. Empty when there is nothing to lay down.
List<BridgeKeyframe> envelopeStretchedOnto(
  List<BridgeKeyframe> source,
  double seconds,
  double lowest,
  BridgeRational Function(double seconds) timeAt,
) {
  if (source.length < 2 || seconds <= 0) return const [];
  final from = rationalSeconds(source.first.time);
  final length = rationalSeconds(source.last.time) - from;
  if (length <= 0) return const [];
  final speeds = envelopeSpeeds(source);
  final arrivals = envelopeArrivals(source);
  final curves = envelopeCurves(source);
  final keys = <BridgeKeyframe>[];
  final kept = <double>[];
  final into = <double>[];
  final shapes = <SpeedCurve>[];
  for (var i = 0; i < source.length; i++) {
    final time = timeAt(
        (rationalSeconds(source[i].time) - from) / length * seconds +
            math.min(from, 0));
    // A short clip can round two points onto one time. The later goes, but
    // never the clip's own end, which takes the place of the one before it.
    if (keys.isNotEmpty &&
        rationalSeconds(time) <= rationalSeconds(keys.last.time)) {
      if (i < source.length - 1 || keys.length < 2) continue;
      keys.removeLast();
      kept.removeLast();
      into.removeLast();
      shapes.removeLast();
    }
    if (keys.isNotEmpty) shapes.add(curves[i - 1]);
    keys.add(BridgeKeyframe(
      time: time,
      value: lowest,
      interpIn: const BridgeSideInterp.linear(),
      interpOut: const BridgeSideInterp.linear(),
    ));
    kept.add(speeds[i]);
    into.add(arrivals[i]);
  }
  if (keys.length < 2) return const [];
  final laid = envelopeToKeys(keys, kept, curves: shapes, arrivals: into);
  final back = laid.first.value - laid.last.value;
  if (back <= 0) return laid;
  return [
    for (final key in laid)
      BridgeKeyframe(
        time: key.time,
        value: key.value + back,
        interpIn: key.interpIn,
        interpOut: key.interpOut,
      ),
  ];
}

/// [keys] without the points that change nothing: an inner point between two
/// Linear spans whose speed is already where the straight line between its
/// neighbours would put it.
List<BridgeKeyframe> thinEnvelope(List<BridgeKeyframe> keys) {
  if (keys.length < 3) return keys;
  final speeds = envelopeSpeeds(keys);
  final arrivals = envelopeArrivals(keys);
  final curves = envelopeCurves(keys);
  final keep = <int>[0];
  for (var i = 1; i < keys.length - 1; i++) {
    final a = keep.last;
    final t0 = rationalSeconds(keys[a].time);
    final t1 = rationalSeconds(keys[i + 1].time);
    final linear = curves[i - 1] == SpeedCurve.linear &&
        curves[i] == SpeedCurve.linear;
    // Every point dropped since the last one kept has to sit on the new
    // line too, or a gentle curve thins away to a straight line.
    var bent = !linear;
    for (var j = a + 1; j <= i && !bent; j++) {
      final f = t1 > t0 ? (rationalSeconds(keys[j].time) - t0) / (t1 - t0) : 0;
      final straight = speeds[a] + (arrivals[i + 1] - speeds[a]) * f;
      bent = math.max((speeds[j] - straight).abs(),
              (arrivals[j] - straight).abs()) >
          0.01;
    }
    if (bent) keep.add(i);
  }
  keep.add(keys.length - 1);
  if (keep.length == keys.length) return keys;
  return envelopeToKeys(
    [for (final i in keep) keys[i]],
    [for (final i in keep) speeds[i]],
    curves: [for (var k = 0; k + 1 < keep.length; k++) curves[keep[k + 1] - 1]],
    arrivals: [for (final i in keep) arrivals[i]],
  );
}

List<BridgeKeyframe> envelopeWithout(List<BridgeKeyframe> keys, int index) =>
    index <= 0 || index >= keys.length - 1
        ? keys
        : envelopeToKeys(
            [...keys]..removeAt(index),
            [...envelopeSpeeds(keys)]..removeAt(index),
            curves: [...envelopeCurves(keys)]..removeAt(index),
            arrivals: envelopeArrivals(keys)..removeAt(index),
          );

/// The speed of [keys] at [seconds], in per cent. Read just inside the two end
/// keys, since a curve has no speed outside itself and its ends would read as
/// nothing.
double envelopeSpeedAt(List<BridgeKeyframe> keys, double seconds) {
  if (keys.length < 2) return 0;
  const nudge = 1e-6;
  final first = rationalSeconds(keys.first.time) + nudge;
  final last = rationalSeconds(keys.last.time) - nudge;
  return evaluateKeysSpeed(keys, seconds.clamp(first, last).toDouble()) * 100;
}

/// One side of a key once time runs the other way. A curve that was climbing
/// through the key is falling through it now, so a stored speed changes sign.
BridgeSideInterp turnedSide(BridgeSideInterp side, BridgeSideInterp? across,
        {bool retime = false}) =>
    switch (side) {
      BridgeSideInterp_Bezier(:final field0) => BridgeSideInterp.bezier(
          BridgeBezierSide(
              speed: -field0.speed,
              influence: switch (retime
                  ? SpeedCurve._named(
                      field0.influence, sideInfluence(across ?? side))
                  : null) {
                SpeedCurve.fast => SpeedCurve.slow.out,
                SpeedCurve.slow => SpeedCurve.fast.out,
                _ => field0.influence,
              })),
      _ => side,
    };

(BridgeSideInterp, BridgeSideInterp) turnedSides(
        BridgeKeyframe key, BridgeKeyframe? before, BridgeKeyframe? after,
        {bool retime = false}) =>
    (
      switch (key.interpOut) {
        BridgeSideInterp_Dynamic() => after == null
            ? const BridgeSideInterp.linear()
            : turnedSide(after.interpIn, null, retime: retime),
        BridgeSideInterp_Hold() when after != null =>
          turnedSide(after.interpIn, null, retime: retime),
        final side => turnedSide(side, after?.interpIn, retime: retime),
      },
      switch (before?.interpOut) {
        BridgeSideInterp_Dynamic(:final field0) =>
          BridgeSideInterp.dynamic_(reversedDynamicSide(field0)),
        BridgeSideInterp_Hold() => const BridgeSideInterp.hold(),
        _ => turnedSide(key.interpIn, before?.interpOut, retime: retime),
      },
    );

/// [keys] played backwards across the stretch they cover: the same times from
/// end to end, each key's value and eases coming the other way round. [timeOf]
/// puts a moment in seconds on the composition's grid.
List<BridgeKeyframe> reversedKeys(
    List<BridgeKeyframe> keys, BridgeRational Function(double seconds) timeOf,
    {double? endsSum}) {
  if (keys.length < 2) return keys;
  final sum = endsSum ??
      rationalSeconds(keys.first.time) + rationalSeconds(keys.last.time);
  return [
    for (var i = keys.length - 1; i >= 0; i--)
      if (turnedSides(keys[i], i > 0 ? keys[i - 1] : null,
              i + 1 < keys.length ? keys[i + 1] : null, retime: true)
          case (final into, final out))
        BridgeKeyframe(
          time: timeOf(sum - rationalSeconds(keys[i].time)),
          value: keys[i].value,
          interpIn: into,
          interpOut: out,
        ),
  ];
}

/// [keys] with a ramp in them: a point at [from] seconds holding the speed
/// already there, and a second at [to] seconds at [percent], the curve between
/// them [curve]. Points between the two go. With no point of its own left after
/// [to] the line stays at [percent] to its end, so a ramp is where the speed ends
/// up and not a dip that comes back by itself.
List<BridgeKeyframe> rampEnvelope(
  List<BridgeKeyframe> keys,
  double from,
  double to,
  double percent,
  SpeedCurve curve,
  BridgeRational Function(double seconds) timeOf,
) {
  if (keys.length < 2) return keys;
  double at(BridgeKeyframe key) => rationalSeconds(key.time);
  final first = at(keys.first), last = at(keys.last);
  final start = from.clamp(first, last);
  final end = to.clamp(first, last);
  if (end <= start) return keys;
  final speeds = envelopeSpeeds(keys);
  final arrivals = envelopeArrivals(keys);
  final curves = envelopeCurves(keys);
  // A span's curve is the one its starting point carries, and a point within
  // half a thousandth of the ramp's ends stands for it.
  const near = 5e-4;
  var spanEnd = 0;
  while (spanEnd + 2 < keys.length && at(keys[spanEnd + 1]) <= end + near) {
    spanEnd++;
  }
  final standing = keys.indexWhere((k) => (at(k) - start).abs() <= near);
  final here =
      standing < 0 ? envelopeSpeedAt(keys, start) : speeds[standing];
  BridgeKeyframe plain(double seconds) => BridgeKeyframe(
        time: timeOf(seconds),
        value: 0,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear(),
      );
  final outKeys = <BridgeKeyframe>[];
  final outSpeeds = <double>[];
  final outArrivals = <double>[];
  final outCurves = <SpeedCurve>[];
  void point(BridgeKeyframe key, double speed, SpeedCurve? next,
      [double? into]) {
    outKeys.add(key);
    outSpeeds.add(speed);
    outArrivals.add(into ?? speed);
    if (next != null) outCurves.add(next);
  }

  for (var i = 0; i < keys.length && at(keys[i]) < start - near; i++) {
    point(keys[i], speeds[i], curves[i], arrivals[i]);
  }
  final startsOnFirst = start <= first + near;
  point(startsOnFirst ? keys.first : plain(start), here, curve,
      standing < 0 ? null : arrivals[standing]);
  final after = [
    for (var i = 1; i + 1 < keys.length; i++)
      if (at(keys[i]) > end + near) i,
  ];
  if (end >= last - near) {
    point(keys.last, percent, null);
  } else {
    point(plain(end), percent, after.isEmpty ? SpeedCurve.linear : curves[spanEnd]);
    for (var i = 0; i < after.length; i++) {
      final k = after[i];
      point(keys[k], speeds[k], curves[k], arrivals[k]);
    }
    point(keys.last, after.isEmpty ? percent : speeds.last, null);
  }
  return envelopeToKeys(outKeys, outSpeeds,
      curves: outCurves, arrivals: outArrivals);
}

/// [keys] back to one straight run at 100%, from the first key's moment to the
/// last key's time.
List<BridgeKeyframe> resetEnvelope(List<BridgeKeyframe> keys) {
  if (keys.length < 2) return keys;
  final first = keys.first, last = keys.last;
  final from = BridgeKeyframe(
      time: first.time,
      value: math.min(first.value, last.value),
      interpIn: first.interpIn,
      interpOut: first.interpOut);
  return envelopeToKeys([from, last], const [100.0, 100.0],
      curves: const [SpeedCurve.linear]);
}

List<BridgeKeyframe> setEnvelopeCurve(
    List<BridgeKeyframe> keys, int span, SpeedCurve curve) {
  if (span < 0 || span + 1 >= keys.length) return keys;
  final arrivals = envelopeArrivals(keys);
  final curves = envelopeCurves(keys)..[span] = curve;
  return envelopeToKeys(keys, envelopeSpeeds(keys),
      curves: curves, arrivals: arrivals);
}

double envelopeHandleSpeed(List<BridgeKeyframe> keys, int index,
    {required bool isOut}) {
  final span = isOut ? index : index - 1;
  final curve = _curveOf(keys, span);
  final from = sideSpeedAtKey(keys, span, isOut: true) * 100;
  final to = sideSpeedAtKey(keys, span + 1, isOut: false) * 100;
  final (near, far) = isOut ? (from, to) : (to, from);
  final (own, other) =
      isOut ? (curve.out, curve.into) : (curve.into, curve.out);
  return near +
      (curve.averageOf(from, to) - near * (1 - other) - far * other) /
          (1.5 * own);
}

double envelopeHandleSlope(List<BridgeKeyframe> keys, int index,
    {required bool isOut}) {
  final span = isOut ? index : index - 1;
  final curve = _curveOf(keys, span);
  final length =
      rationalSeconds(keys[span + 1].time) - rationalSeconds(keys[span].time);
  return (envelopeHandleSpeed(keys, index, isOut: isOut) -
          sideSpeedAtKey(keys, index, isOut: isOut) * 100) /
      ((isOut ? curve.out : -curve.into) * length);
}

List<BridgeKeyframe> setEnvelopeHandle(
    List<BridgeKeyframe> keys, int index, double reach, double percent,
    {required bool isOut}) {
  final span = isOut ? index : index - 1;
  if (span < 0 || span + 1 >= keys.length) return keys;
  final curve = envelopeCurves(keys)[span];
  if (curve == SpeedCurve.hold) return keys;
  final from = envelopeSpeeds(keys)[span];
  final to = envelopeArrivals(keys)[span + 1];
  final (near, far) = isOut ? (from, to) : (to, from);
  final own = reach.clamp(0.01, 0.99).toDouble();
  final most = 1 - own, step = far - near;
  final was = (isOut ? curve.into : curve.out).clamp(0.01, most).toDouble();
  final slope = (envelopeHandleSpeed(keys, isOut ? index + 1 : index - 1,
              isOut: !isOut) -
          far) /
      (isOut ? curve.into : curve.out);
  final lift = 1.5 * own * (percent - near);
  final c = step * most - lift;
  double turn(double b) => ((step * b - c) / (1.5 * b * b) - slope).abs();
  final root = math.sqrt(math.max(0, step * step - 6 * slope * c));
  final tried = [
    was,
    for (final b in [
      0.01,
      most,
      2 * c / step,
      c / step,
      (step + root) / (3 * slope),
      (step - root) / (3 * slope),
    ])
      if (b >= 0.01 && b <= most) b,
  ]..sort((a, b) => (a - was).abs().compareTo((b - was).abs()));
  final close = 1e-6 * (1 + step.abs() + slope.abs());
  final other =
      tried.reduce((best, b) => turn(b) < turn(best) - close ? b : best);
  return setEnvelopeCurve(
      keys,
      span,
      SpeedCurve._covering(isOut ? own : other, isOut ? other : own, from, to,
          near * (1 - other) + far * other + lift));
}

List<BridgeKeyframe> envelopeHandlesInLine(List<BridgeKeyframe> keys, int index,
    {required bool isOut}) {
  final slope = envelopeHandleSlope(keys, index, isOut: isOut);
  if ((envelopeHandleSlope(keys, index, isOut: !isOut) - slope).abs() < 1e-3) {
    return keys;
  }
  final span = isOut ? index - 1 : index;
  final curve = _curveOf(keys, span);
  final reach = isOut ? curve.into : curve.out;
  final run = reach *
      (rationalSeconds(keys[span + 1].time) - rationalSeconds(keys[span].time));
  return setEnvelopeHandle(
      keys,
      index,
      reach,
      sideSpeedAtKey(keys, index, isOut: !isOut) * 100 +
          (isOut ? -slope : slope) * run,
      isOut: !isOut);
}

List<BridgeKeyframe> setEnvelopeApart(
    List<BridgeKeyframe> keys, int index, bool apart) {
  if (index <= 0 ||
      index >= keys.length - 1 ||
      apart == envelopeApart(keys, index)) {
    return keys;
  }
  final speeds = envelopeSpeeds(keys);
  final arrivals = envelopeArrivals(keys);
  if (apart) {
    speeds[index] = _nudged(speeds[index] / 100) * 100;
  } else {
    speeds[index] = arrivals[index] = (speeds[index] + arrivals[index]) / 2;
  }
  return envelopeToKeys(keys, speeds, arrivals: arrivals);
}

/// [keys] with the envelope point at [index] moved to [time], keeping the
/// speed it had.
///
/// **The values are re-integrated, not carried over.** A key's stored tangent
/// is a speed; the span's *chord* is its average. Move a key in time and the
/// chord changes while the tangent does not, so a span that was straight stops
/// being straight. Re-running the integration through the same speeds puts
/// every span back on its own straight line.
List<BridgeKeyframe> moveEnvelopePoint(
    List<BridgeKeyframe> keys, int index, BridgeRational time) {
  if (index < 0 || index >= keys.length) return keys;
  final speeds = envelopeSpeeds(keys);
  final arrivals = envelopeArrivals(keys);
  final moved = [
    for (var i = 0; i < keys.length; i++)
      if (i == index)
        BridgeKeyframe(
          time: time,
          value: keys[i].value,
          interpIn: keys[i].interpIn,
          interpOut: keys[i].interpOut,
        )
      else
        keys[i],
  ];
  return envelopeToKeys(moved, speeds,
      curves: envelopeCurves(keys), arrivals: arrivals);
}

/// [keys] with a point at [seconds] playing at [percent]: the point there, or
/// a new one splitting the span it lands in. The other points keep their speeds.
List<BridgeKeyframe> envelopeWithSpeedAt(List<BridgeKeyframe> keys,
    double seconds, double percent, BridgeRational Function(double) timeOf) {
  if (keys.length < 2) return keys;
  double at(BridgeKeyframe key) => rationalSeconds(key.time);
  const near = 5e-4;
  final hit = keys.indexWhere((k) => (at(k) - seconds).abs() <= near);
  if (hit >= 0) return setEnvelopeSpeed(keys, hit, percent);
  if (seconds <= at(keys.first) || seconds >= at(keys.last)) return keys;
  final index = keys.indexWhere((k) => at(k) > seconds);
  return setEnvelopeSpeed(
      envelopeWithPoint(keys, timeOf(seconds)), index, percent);
}

/// A span shaped by its handles is cut in two where the point goes. In one with
/// a name, both halves keep the name.
List<BridgeKeyframe> envelopeWithPoint(
    List<BridgeKeyframe> keys, BridgeRational time) {
  if (keys.length < 2) return keys;
  final seconds = rationalSeconds(time);
  final found = keys.indexWhere((k) => rationalSeconds(k.time) > seconds);
  final index = found < 0 ? keys.length : found;
  final inside = index > 0 && index < keys.length;
  final curves = envelopeCurves(keys);
  if (inside && curves[index - 1].isShaped) {
    final cubic = _shapedSpan(keys, index - 1);
    final cut = cubic == null ? null : _splitSpan(keys, index - 1, cubic, time);
    if (cut != null) {
      return [...keys]
        ..[index - 1] = cut.$1
        ..[index] = cut.$3
        ..insert(index, cut.$2);
    }
  }
  final speeds = envelopeSpeeds(keys);
  final planted = inside
      ? evaluateKeysSpeed(keys, seconds) * 100
      : index == 0
          ? speeds.first
          : speeds.last;
  return envelopeToKeys(
    [...keys]..insert(
        index,
        BridgeKeyframe(
          time: time,
          value: 0,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear(),
        )),
    [...speeds]..insert(index, planted),
    curves: [...curves]..insert(
        inside ? index : math.min(index, curves.length),
        inside ? curves[index - 1] : SpeedCurve.linear),
    arrivals: envelopeArrivals(keys)..insert(index, planted),
  );
}

List<BridgeKeyframe> setEnvelopeSpeed(
    List<BridgeKeyframe> keys, int index, double percent,
    {bool? isOut}) {
  if (index < 0 || index >= keys.length) return keys;
  final speeds = envelopeSpeeds(keys);
  final arrivals = envelopeArrivals(keys);
  if (isOut != false) speeds[index] = percent;
  if (isOut != true) arrivals[index] = percent;
  return envelopeToKeys(keys, speeds, arrivals: arrivals);
}

List<BridgeKeyframe> envelopeWithSpanMoved(
    List<BridgeKeyframe> keys, int span, double by) {
  if (span < 0 || span + 1 >= keys.length) return keys;
  final speeds = envelopeSpeeds(keys);
  final arrivals = envelopeArrivals(keys);
  if (arrivals[span] == speeds[span]) arrivals[span] += by;
  speeds[span] += by;
  if (arrivals[span + 1] == speeds[span + 1]) speeds[span + 1] += by;
  arrivals[span + 1] += by;
  return envelopeToKeys(keys, speeds, arrivals: arrivals);
}

Iterable<double> _speedsAlong(List<BridgeKeyframe> keys, int span) {
  final from = rationalSeconds(keys[span].time);
  final length = rationalSeconds(keys[span + 1].time) - from;
  return [
    for (var n = 1; n < 32; n++)
      speedInSpan(keys, span, from + length * n / 32) * 100,
  ];
}

/// The framing for an envelope: [envelopeDefaultRange], grown to hold every
/// point. Unlike the other lenses this has a floor and a ceiling to start
/// from, because "100% is normal" is a fact about the axis rather than
/// something to discover from the data.
(double, double) fitEnvelopeRange(List<List<BridgeKeyframe>> channels) {
  var (lo, hi) = envelopeDefaultRange;
  for (final keys in channels) {
    final curves = envelopeCurves(keys);
    for (final v in [
      ...envelopeSpeeds(keys),
      ...envelopeArrivals(keys),
      for (var i = 0; i < curves.length; i++)
        if (curves[i].rise != 0) ..._speedsAlong(keys, i),
    ]) {
      if (v < lo) lo = v;
      if (v > hi) hi = v;
    }
  }
  // Padded only where the data pushed past the default, so an untouched
  // channel opens at exactly the documented range.
  final (dlo, dhi) = envelopeDefaultRange;
  final pad = (hi - lo) * 0.08;
  return (lo < dlo ? lo - pad : dlo, hi > dhi ? hi + pad : dhi);
}

/// How near the every-frame guide a dragged point has to come to land on it,
/// in pixels.
const double envelopeSnapReach = 3;

/// [speed] taken onto [guide] when it is within [reach] per cent of it.
double snapEnvelopeSpeed(double speed, double? guide, double reach) =>
    guide != null && (speed - guide).abs() <= reach ? guide : speed;

/// A speed as a point's drag readout writes it, without the sign: whole per
/// cent, or one decimal place while the drag is [fine]. Only the reading is
/// rounded, never the speed the drag stores.
String speedText(double percent, {required bool fine}) =>
    fine ? percent.toStringAsFixed(1) : '${percent.round()}';

/// The every-frame guide's own number: two places, with the noughts trimmed,
/// so 8 reads 8 and 23.976 in 300 reads 7.99.
String guideSpeedText(double percent) =>
    percent.toStringAsFixed(2).replaceFirst(RegExp(r'\.?0+$'), '');

/// The least distance, in logical pixels, between two major grid lines —
/// Blender's *Minimum Grid Spacing*, at its default.
const double graphGridMinSpacing = 45;

/// The grid's major and minor steps along one axis, as Blender's View2D picks
/// them (`view2d_draw.cc`): starting from [base] (10 for values, the frame
/// rate for frames), a step is divided by 2, 3 or 5 while its lines stay at
/// least [minSpacing] pixels apart, or doubled until they are. Below one unit
/// it goes on in hundredths: 0.5, 0.1, 0.05, 0.01. The minor step divides the
/// major one by 2, 3 or 5 again, and is null where its lines would come closer
/// than a fifth of [minSpacing].
(double, double?) gridSteps(double span, double pixels, double base,
    {double minSpacing = graphGridMinSpacing}) {
  if (!span.isFinite || span <= 0 || pixels <= 0) return (1, null);
  int divisor(int d) {
    for (final x in const [2, 3, 5]) {
      if (d % x == 0) return x;
    }
    return d;
  }

  double step(double base, double perUnit) {
    var distance = base < 1 ? 1.0 : base.roundToDouble();
    if (perUnit * distance > minSpacing) {
      while (distance > 1) {
        final next = distance / divisor(distance.round());
        if (perUnit * next < minSpacing) break;
        distance = next;
      }
    } else {
      while (perUnit * distance < minSpacing && distance < (1 << 30)) {
        distance *= 2;
      }
    }
    return distance;
  }

  final perUnit = pixels / span;
  var major = step(base, perUnit);
  if (major <= 1) major = step(100, perUnit / 100) / 100;
  final whole = (major > 1 ? major : major * 100).round();
  final minor = major / divisor(whole < 1 ? 1 : whole);
  return (major, perUnit * minor > minSpacing / 5 ? minor : null);
}

List<double> gridLines(double lo, double hi, double step, {int limit = 400}) {
  if (!lo.isFinite || !hi.isFinite || !(step > 0)) return const [];
  final out = <double>[];
  for (var n = (lo / step).ceil(); n * step <= hi && out.length < limit; n++) {
    out.add(n * step);
  }
  return out;
}

/// A major grid line's number, as Blender writes it: by the step, not the
/// value — whole numbers from a step of one up, one place from a half, two
/// from a hundredth, three below.
String gridStepLabel(double v, double step) {
  final text = step >= 1
      ? v.round().toString()
      : v.toStringAsFixed(step >= 0.5
          ? 1
          : step >= 0.01
              ? 2
              : 3);
  // No "-0".
  return double.parse(text) == 0 ? text.replaceFirst('-', '') : text;
}

/// **What interpolation a brand-new keyframe is born with** (M19).
///
/// Not a fixed default: it takes after the keys it lands between, each side
/// matching what it faces.
///
/// **The kind, not the shape.** A bezier side's speed is in value units per
/// second and its influence is a reach in time — both belong to the key that
/// stores them, so copying them onto a key somewhere else would be copying a
/// curve nobody drew. A new bezier side is therefore the easy ease every fresh
/// bezier is (speed 0, influence a third), and an Auto side is carried over as
/// it stands, since an Auto tangent works itself out from its neighbours
/// anyway.
BridgeSideInterp inheritedSide(BridgeSideInterp? facing) => switch (facing) {
      BridgeSideInterp_Hold() => const BridgeSideInterp.hold(),
      BridgeSideInterp_Bezier() =>
        BridgeSideInterp.bezier(BridgeBezierSide(speed: 0, influence: 1 / 3)),
      BridgeSideInterp_Auto() => facing,
      _ => const BridgeSideInterp.linear(),
    };

/// The keys one row of several axes shows: one for each time any axis has a
/// key. The axes are separate curves, and a 3D handle, a value box or the graph
/// can key one alone. Nearly always they agree, and this is the first's own list.
List<BridgeKeyframe> rowKeysOf(Iterable<BridgeScalar> axes) {
  final keyed = [
    for (final axis in axes)
      if (axis.baseCurve case BridgeScalar_Keyframed(:final field0)) field0,
  ];
  if (keyed.isEmpty) return const [];
  final lead = keyed.first;
  bool agrees(List<BridgeKeyframe> keys) {
    if (keys.length != lead.length) return false;
    for (var i = 0; i < keys.length; i++) {
      if (rationalSeconds(keys[i].time) != rationalSeconds(lead[i].time)) {
        return false;
      }
    }
    return true;
  }

  if (keyed.every(agrees)) return lead;
  final byTime = SplayTreeMap<double, BridgeKeyframe>();
  for (final keys in keyed) {
    for (final key in keys) {
      byTime.putIfAbsent(rationalSeconds(key.time), () => key);
    }
  }
  return byTime.values.toList();
}

/// Where the row's key [index] sits among one axis's [keys], or null when that
/// axis has no key at that time. [rowKeys] is what [rowKeysOf] made.
int? axisKeyIndex(
  List<BridgeKeyframe> rowKeys,
  int index,
  List<BridgeKeyframe> keys,
) {
  if (index < 0 || index >= rowKeys.length) return null;
  final at = rationalSeconds(rowKeys[index].time);
  // Nearly always the same slot. A baked camera is thousands of keys, so the
  // search is only for axes keyed apart.
  if (index < keys.length && rationalSeconds(keys[index].time) == at) {
    return index;
  }
  final own = keys.indexWhere((k) => rationalSeconds(k.time) == at);
  return own < 0 ? null : own;
}

BridgeScalar filledScalar(BridgeScalar scalar, List<BridgeKeyframe> row) =>
    switch (scalar) {
      BridgeScalar_Static(:final field0) when row.isNotEmpty =>
        BridgeScalar.keyframed([
          for (final key in row)
            BridgeKeyframe(
              time: key.time,
              value: field0,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      BridgeScalar_Keyframed(:final field0) when field0.length < row.length =>
        BridgeScalar.keyframed(
            keysFilledAt(field0, [for (final key in row) key.time])),
      _ => scalar,
    };

List<BridgeKeyframe> keysFilledAt(
    List<BridgeKeyframe> keys, List<BridgeRational> times) {
  if (keys.isEmpty) return keys;
  const linear = BridgeSideInterp.linear();
  BridgeKeyframe made(BridgeRational time, double value,
          {BridgeSideInterp into = linear, BridgeSideInterp out = linear}) =>
      BridgeKeyframe(
          time: time, value: value, interpIn: into, interpOut: out);
  BridgeKeyframe withSides(BridgeKeyframe k,
          {BridgeSideInterp? into, BridgeSideInterp? out}) =>
      made(k.time, k.value,
          into: into ?? k.interpIn, out: out ?? k.interpOut);
  BridgeSideInterp level(BridgeSideInterp side) =>
      side is BridgeSideInterp_Bezier
          ? BridgeSideInterp.bezier(
              BridgeBezierSide(speed: 0, influence: side.field0.influence))
          : side;

  final gaps = [for (var i = 0; i <= keys.length; i++) <BridgeRational>[]];
  var gap = 0;
  for (final time in times) {
    final t = rationalSeconds(time);
    while (gap < keys.length && rationalSeconds(keys[gap].time) < t) {
      gap++;
    }
    if (gap < keys.length && rationalSeconds(keys[gap].time) == t) continue;
    if (gap > 0 &&
        gap < keys.length &&
        keys[gap - 1].interpOut is BridgeSideInterp_Dynamic) {
      continue;
    }
    gaps[gap].add(time);
  }

  final own = [
    for (var i = 0; i < keys.length; i++)
      gaps[i].isEmpty && gaps[i + 1].isEmpty
          ? keys[i]
          : withSides(keys[i],
              into: resolvedSide(keys, i, isOut: false),
              out: resolvedSide(keys, i, isOut: true)),
  ];
  if (gaps.first.isNotEmpty) {
    own.first = withSides(own.first, into: level(own.first.interpIn));
  }
  if (gaps.last.isNotEmpty) {
    own.last = withSides(own.last, out: level(own.last.interpOut));
  }

  final out = <BridgeKeyframe>[
    for (final time in gaps.first) made(time, own.first.value),
  ];
  for (var i = 0; i < own.length; i++) {
    var left = own[i];
    if (i + 1 == own.length) {
      out.add(left);
      for (final time in gaps.last) {
        out.add(made(time, left.value));
      }
      break;
    }
    for (final time in gaps[i + 1]) {
      final span = [left, own[i + 1]];
      if (left.interpOut is BridgeSideInterp_Hold) {
        out.add(left);
        left = made(time, left.value, out: left.interpOut);
      } else if (_shapedSpan(span, 0) case final cubic?) {
        final (a, key, b) = _splitSpan(span, 0, cubic, time) ??
            (left, made(time, evaluateKeys(span, rationalSeconds(time))), span[1]);
        out.add(a);
        left = key;
        own[i + 1] = b;
      } else {
        out.add(left);
        left = made(time, evaluateKeys(span, rationalSeconds(time)));
      }
    }
    out.add(left);
  }
  return out;
}

/// [keys] with a key planted at [time] that leaves the curve as it was, the way
/// a point added to a path leaves the path: the span's cubic is cut in two
/// there (de Casteljau), the new key takes the cut's two handles, and the two
/// keys around it keep their speeds with their influences shortened to the
/// halves. An automatic side of those two keys is fixed as the bezier it
/// reads now, since a new neighbour would otherwise turn it. Outside the keys,
/// on a held or straight span, the key is planted as [keyframeAmong] does,
/// which keeps those curves already. [keys] need not be sorted; the list given
/// back is.
List<BridgeKeyframe> keysWithKeyOnCurve(
    List<BridgeKeyframe> keys, BridgeRational time) {
  final sorted = [...keys]
    ..sort((a, b) => rationalSeconds(a.time).compareTo(rationalSeconds(b.time)));
  final t = rationalSeconds(time);
  List<BridgeKeyframe> plain() => [
        ...sorted,
        keyframeAmong(sorted, time, evaluateKeys(sorted, t)),
      ]..sort(
          (a, b) => rationalSeconds(a.time).compareTo(rationalSeconds(b.time)));
  if (newKeySide() != null ||
      sorted.length < 2 ||
      t <= rationalSeconds(sorted.first.time) ||
      t >= rationalSeconds(sorted.last.time)) {
    return plain();
  }
  final (i, a, b, t1, t2) = _spanAt(sorted, t);
  final cubic = _shapedSpan(sorted, i);
  if (cubic == null || t <= t1 || t >= t2) return plain();

  final split = _splitSpan(sorted, i, cubic, time);
  if (split == null) return plain();
  return [...sorted]
    ..[i] = split.$1
    ..[i + 1] = split.$3
    ..insert(i + 1, split.$2);
}

(BridgeKeyframe, BridgeKeyframe, BridgeKeyframe)? _splitSpan(
    List<BridgeKeyframe> keys, int i, CubicSpan cubic, BridgeRational time) {
  final a = keys[i], b = keys[i + 1];
  final t1 = rationalSeconds(a.time), t2 = rationalSeconds(b.time);
  final u = cubic.solveU(rationalSeconds(time));
  Offset at(int k) => Offset(cubic.x[k], cubic.y[k]);
  Offset lerp(Offset p, Offset q) => p + (q - p) * u;
  final p0 = at(0), p1 = at(1), p2 = at(2), p3 = at(3);
  final l1 = lerp(p0, p1), m = lerp(p1, p2), r2 = lerp(p2, p3);
  final l2 = lerp(l1, m), r1 = lerp(m, r2);
  final mid = lerp(l2, r1);
  final left = mid.dx - t1, right = t2 - mid.dx;
  if (left <= 0 || right <= 0) return null;

  double slope(Offset from, Offset to) =>
      (to.dx - from.dx).abs() < 1e-12 ? 0 : (to.dy - from.dy) / (to.dx - from.dx);
  BridgeSideInterp side(double speed, double influence) =>
      BridgeSideInterp.bezier(BridgeBezierSide(
          speed: speed,
          influence:
              influence.clamp(minTangentReach, maxInfluence).toDouble()));
  return (
    BridgeKeyframe(
      time: a.time,
      value: a.value,
      interpIn: resolvedSide(keys, i, isOut: false),
      interpOut: side(slope(p0, p1), (l1.dx - t1) / left),
    ),
    BridgeKeyframe(
      time: time,
      value: mid.dy,
      interpIn: side(slope(l2, r1), (mid.dx - l2.dx) / left),
      interpOut: side(slope(l2, r1), (r1.dx - mid.dx) / right),
    ),
    BridgeKeyframe(
      time: b.time,
      value: b.value,
      interpIn: side(slope(p2, p3), (t2 - r2.dx) / right),
      interpOut: resolvedSide(keys, i + 1, isOut: true),
    ),
  );
}

/// A new keyframe at [seconds] carrying [value], taking its interpolation from
/// the keys around it (M19). [keys] need not be sorted; a key already at that
/// moment is ignored, since planting on one is an edit and not an insertion.
BridgeKeyframe keyframeAmong(
  List<BridgeKeyframe> keys,
  BridgeRational time,
  double value,
) {
  if (newKeySide() case final side?) {
    return BridgeKeyframe(
        time: time, value: value, interpIn: side, interpOut: side);
  }
  final seconds = rationalSeconds(time);
  BridgeKeyframe? before;
  BridgeKeyframe? after;
  for (final key in keys) {
    final at = rationalSeconds(key.time);
    if (at < seconds && (before == null || at > rationalSeconds(before.time))) {
      before = key;
    }
    if (at > seconds && (after == null || at < rationalSeconds(after.time))) {
      after = key;
    }
  }
  final carried = before?.interpOut;
  return BridgeKeyframe(
    time: time,
    value: value,
    interpIn: inheritedSide(carried ?? after?.interpIn),
    interpOut: after != null && carried is BridgeSideInterp_Dynamic
        ? carried
        : inheritedSide(after?.interpIn ?? carried),
  );
}

double? everyFrameSpeed(double compFps, double footageFps) =>
    compFps > 0 && footageFps > compFps * 1.005
        ? compFps / footageFps * 100
        : null;
