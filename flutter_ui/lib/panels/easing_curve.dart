// The easing curve: one normalised bezier shape, reusable across keyframes.
// Pure, so it unit-tests without a widget tree and never crosses the bridge.
//
// In plain terms: the graph editor shapes one span at a time, by dragging the
// tangent handles of two particular keyframes. An *easing curve* is the same
// shape held apart from any one span — drawn once in a unit box, then stamped
// onto every span the selection covers. It is the shape editors mean when they
// say "put my ease on these keyframes".
//
// **Why the stored numbers differ per span.** A keyframe stores its side as
// AE-style *speed* (value-units per second) and *influence* (how far the handle
// reaches, as a fraction of the gap) — see `crates/lumit-core/src/anim.rs`.
// Speed is an absolute rate, so the same drawn shape becomes a different speed
// on a span that covers 400 pixels than on one that covers 40. Influence is
// already a fraction, so it carries across untouched. [EasingCurve.sidesFor]
// is that conversion, and it is the whole reason this file exists.

import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';

import 'dynamic_ease.dart';
import 'graph_maths.dart'
    show
        minTangentReach,
        rationalSeconds,
        sideInfluence,
        sideSpeedAtKey,
        spanInfluences;

/// How far past the unit box a control point may reach vertically, in box
/// heights — so y lives in −0.5 … 1.5.
///
/// Unlike the horizontal bound this one is not a correctness rule; overshoot is
/// perfectly legal to store, and the engine would evaluate any speed given to
/// it. It is a *reachability* rule: the editor draws a fixed window, and a
/// handle dragged past the edge of it becomes a handle that cannot be seen, and
/// so cannot be dragged back. The editor sizes its drawing area from this
/// constant, which is why the two agree by construction.
const double easingHandleReach = 0.5;

/// Which sides of each span a shape lands on. A preset Shift-clicked eases into
/// the later key only, and Ctrl-clicked out of the earlier key only, as Flow
/// does. The other side keeps what it had.
enum EaseSides { both, into, outOf }

typedef ApplyEasing = void Function(EasingCurve curve, EaseSides sides);

/// A normalised easing shape: the cubic bezier from (0, 0) to (1, 1) whose two
/// control points are [x1], [y1] and [x2], [y2] — the same four numbers CSS
/// writes as `cubic-bezier(x1, y1, x2, y2)`.
///
/// **The two axes are bounded for different reasons.** x is time, and
/// docs/impl/keyframe-eval.md §1 keeps the curve x-monotone by holding both
/// control points inside the span — that bound is correctness. y is value, and
/// overshooting it is the point of a bouncy ease, so y is free to leave the
/// box; it stops only at [easingHandleReach], where the editor's own view ends.
class EasingCurve {
  /// The out-side control point of the span's first key.
  final double x1;
  final double y1;

  /// The in-side control point of the span's second key.
  final double x2;
  final double y2;

  /// Both control points clamped to a legal, reachable shape: x inside the span
  /// and never quite touching its own end, y inside the editor's view.
  EasingCurve(double x1, double y1, double x2, double y2)
      : x1 = x1.clamp(minTangentReach, 1.0),
        y1 = y1.clamp(-easingHandleReach, 1 + easingHandleReach),
        x2 = x2.clamp(0.0, 1 - minTangentReach),
        y2 = y2.clamp(-easingHandleReach, 1 + easingHandleReach);

  /// The two keyframe sides this shape becomes on a span whose chord slope is
  /// [chordSlope] (Δvalue ÷ Δtime, in value-units per second).
  ///
  /// The mapping falls straight out of the control points in
  /// docs/impl/keyframe-eval.md §1. Writing the span's out-side influence as
  /// `b1` and speed as `s1`, that note places the first control point at
  /// `(t1 + b1·Δt, v1 + s1·b1·Δt)`, while this curve places it at
  /// `(t1 + x1·Δt, v1 + y1·Δv)`. Equating the two coordinates gives
  /// `b1 = x1` and `s1 = (y1 / x1)·(Δv / Δt)`, and the in-side follows the same
  /// way from the far end, where the reach is measured back from `t2`.
  ///
  /// A flat span has `chordSlope` 0, and every speed with it: a shape stamped
  /// on a span that does not move still does not move.
  ({BridgeSideInterp out, BridgeSideInterp inTo}) sidesFor(double chordSlope) {
    // Reach measured back from the far end, so the in-side's fraction is what
    // is left of the span rather than x2 itself.
    //
    // The clamp restates the constructor's guarantee at the point that depends
    // on it: this is the divisor two lines down, and influence is the number
    // actually stored, so both want the bound held here rather than inferred
    // from a bound on x2 several lines up. It does not currently bite — the
    // narrowest legal reach is 1 − 0.999, which is 0.001000000000000001 and so
    // already clear of the limit.
    final inReach = (1 - x2).clamp(minTangentReach, 1.0);
    return (
      out: BridgeSideInterp.bezier(BridgeBezierSide(
        speed: y1 / x1 * chordSlope,
        influence: x1,
      )),
      inTo: BridgeSideInterp.bezier(BridgeBezierSide(
        speed: (1 - y2) / inReach * chordSlope,
        influence: inReach,
      )),
    );
  }

  EasingCurve withHandle({
    required bool first,
    required double x,
    required double y,
  }) =>
      first ? EasingCurve(x, y, x2, y2) : EasingCurve(x1, y1, x, y);

  /// The curve's y at parameter [u] — the shape as drawn, for the preview
  /// stroke. Parametric in u rather than solved for x: the editor draws the
  /// curve, it does not sample it at particular times, so the root-solve the
  /// engine needs (docs/impl/keyframe-eval.md §2) would buy nothing here.
  double yAt(double u) {
    final v = 1 - u;
    return 3 * v * v * u * y1 + 3 * v * u * u * y2 + u * u * u;
  }

  double xAt(double u) {
    final v = 1 - u;
    return 3 * v * v * u * x1 + 3 * v * u * u * x2 + u * u * u;
  }

  /// How far along the value is at [x] of the time: the curve solved for x,
  /// for the editor's preview. Bisection is safe because the curve never
  /// doubles back in x (see the class note).
  double valueAt(double x) {
    var lo = 0.0;
    var hi = 1.0;
    for (var i = 0; i < 24; i++) {
      final mid = (lo + hi) / 2;
      if (xAt(mid) < x) {
        lo = mid;
      } else {
        hi = mid;
      }
    }
    return yAt((lo + hi) / 2);
  }

  EasingCurve get reversed => EasingCurve(1 - x2, 1 - y2, 1 - x1, 1 - y1);

  @override
  bool operator ==(Object other) =>
      other is EasingCurve &&
      other.x1 == x1 &&
      other.y1 == y1 &&
      other.x2 == x2 &&
      other.y2 == y2;

  @override
  int get hashCode => Object.hash(x1, y1, x2, y2);

  @override
  String toString() => 'EasingCurve($x1, $y1, $x2, $y2)';
}

class DynamicEasingCurve extends EasingCurve {
  final BridgeDynamicSide side;

  DynamicEasingCurve(this.side) : super(0, 0, 1, 1);

  @override
  ({BridgeSideInterp out, BridgeSideInterp inTo}) sidesFor(
          double chordSlope) =>
      (out: BridgeSideInterp.dynamic_(side), inTo: BridgeSideInterp.dynamic_(side));

  @override
  double xAt(double u) => u;

  @override
  double yAt(double u) => dynamicShape(side, u);

  @override
  double valueAt(double x) => yAt(x);

  @override
  EasingCurve get reversed => DynamicEasingCurve(reversedDynamicSide(side));

  @override
  bool operator ==(Object other) =>
      other is DynamicEasingCurve && other.side == side;

  @override
  int get hashCode => side.hashCode;
}

bool easeSpan(List<BridgeKeyframe> keys, int index, EasingCurve curve, EaseSides sides) {
  final a = keys[index], b = keys[index + 1];
  final dt = rationalSeconds(b.time) - rationalSeconds(a.time);
  if (dt <= 0) return false;
  final eased = curve.sidesFor((b.value - a.value) / dt);
  if (sides != EaseSides.into) {
    keys[index] = BridgeKeyframe(
      time: a.time, value: a.value, interpIn: a.interpIn, interpOut: eased.out,
    );
  }
  if (sides != EaseSides.outOf && eased.out is! BridgeSideInterp_Dynamic) {
    keys[index + 1] = BridgeKeyframe(
      time: b.time, value: b.value, interpIn: eased.inTo, interpOut: b.interpOut,
    );
  }
  return true;
}

/// The shape the span from `keys[index]` to the key after it is drawn in:
/// [EasingCurve.sidesFor] run backwards, for the panel's Read. Null where
/// there is no shape to take, a held span, two keys on one frame, or two at
/// the same value, whose speeds say nothing against no travel at all.
EasingCurve? easingCurveOfSpan(List<BridgeKeyframe> keys, int index) {
  if (index < 0 || index + 1 >= keys.length) return null;
  final a = keys[index];
  final b = keys[index + 1];
  if (a.interpOut is BridgeSideInterp_Hold) return null;
  if (a.interpOut case BridgeSideInterp_Dynamic(:final field0)) {
    return DynamicEasingCurve(field0);
  }
  final dt = rationalSeconds(b.time) - rationalSeconds(a.time);
  final dv = b.value - a.value;
  if (dt <= 0 || dv == 0) return null;
  final slope = dv / dt;
  final (r1, r2) =
      spanInfluences(sideInfluence(a.interpOut), sideInfluence(b.interpIn));
  final out = r1.clamp(0.0, 1.0);
  final inReach = r2.clamp(0.0, 1.0);
  return EasingCurve(
    out,
    sideSpeedAtKey(keys, index, isOut: true) * out / slope,
    1 - inReach,
    1 - sideSpeedAtKey(keys, index + 1, isOut: false) * inReach / slope,
  );
}

/// A preset shape and the id its name is looked up by. The name itself lives in
/// the l10n table, not here: this file stays pure so the maths unit-tests
/// without a locale (the same reason `graph_maths.dart` holds no strings).
class EasingPreset {
  final String id;
  final EasingCurve curve;
  const EasingPreset(this.id, this.curve);
}

/// The shipped shapes: five house basics, then the standard cubic-bezier
/// families the rest of the trade ships — the grid the Easing panel
/// draws, and the very curves Apply stamps, one list for both.
///
/// The first is the F9 easy ease exactly: speed 0 at both ends, influence one
/// third — the same constant as [easyEase], drawn rather than stated.
///
/// **Two naming senses, on purpose.** The basics name which end of the travel
/// is slow ("slow start"), because "in" and "out" already mean a keyframe
/// *side* here. The families wear the web's names — `Sine in` is
/// easings.net's `easeInSine`, a slow start — because those names are what
/// the family shapes are known by everywhere else, and every tile draws its
/// curve, so which end is slow is shown rather than argued.
///
/// The family numbers are easings.net's, with the Back family's vertical
/// points written pre-clamped to [easingHandleReach] so the value stated here
/// is the value stored — the old Overshoot and Anticipate presets were these
/// two Back shapes under house names, and the family absorbs them.
///
/// A side drawn *on the chord* (handle at 1/3 along the diagonal) is what
/// `anim.rs` calls a linear side, so "slow start" really is flat out of the
/// first key and straight into the second.
final List<EasingPreset> easingPresets = [
  EasingPreset('easy', EasingCurve(1 / 3, 0, 2 / 3, 1)),
  EasingPreset('slowStart', EasingCurve(1 / 3, 0, 2 / 3, 2 / 3)),
  EasingPreset('slowFinish', EasingCurve(1 / 3, 1 / 3, 2 / 3, 1)),
  EasingPreset('heavy', EasingCurve(0.77, 0, 0.175, 1)),
  EasingPreset('snap', EasingCurve(0.16, 1, 0.3, 1)),
  EasingPreset('sineIn', EasingCurve(0.12, 0, 0.39, 0)),
  EasingPreset('sineOut', EasingCurve(0.61, 1, 0.88, 1)),
  EasingPreset('sineInOut', EasingCurve(0.37, 0, 0.63, 1)),
  EasingPreset('quadIn', EasingCurve(0.11, 0, 0.5, 0)),
  EasingPreset('quadOut', EasingCurve(0.5, 1, 0.89, 1)),
  EasingPreset('quadInOut', EasingCurve(0.45, 0, 0.55, 1)),
  EasingPreset('cubicIn', EasingCurve(0.32, 0, 0.67, 0)),
  EasingPreset('cubicOut', EasingCurve(0.33, 1, 0.68, 1)),
  EasingPreset('cubicInOut', EasingCurve(0.65, 0, 0.35, 1)),
  EasingPreset('quartIn', EasingCurve(0.5, 0, 0.75, 0)),
  EasingPreset('quartOut', EasingCurve(0.25, 1, 0.5, 1)),
  EasingPreset('quartInOut', EasingCurve(0.76, 0, 0.24, 1)),
  EasingPreset('expoIn', EasingCurve(0.7, 0, 0.84, 0)),
  EasingPreset('expoOut', EasingCurve(0.16, 1, 0.84, 1)),
  EasingPreset('expoInOut', EasingCurve(0.87, 0, 0.13, 1)),
  EasingPreset('backIn', EasingCurve(0.36, 0, 0.66, -0.5)),
  EasingPreset('backOut', EasingCurve(0.34, 1.5, 0.64, 1)),
  EasingPreset('backInOut', EasingCurve(0.68, -0.5, 0.32, 1.5)),
];
