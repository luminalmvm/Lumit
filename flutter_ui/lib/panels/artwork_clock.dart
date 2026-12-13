import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/layer/editorial_clips.dart';
import 'clip_curve_clock.dart';
import 'graph_maths.dart' show keysInTimeOrder, rationalSeconds;
import 'layer_fold_frb.dart' show layerKeys;

typedef _Visit = ({
  BridgeRational time,
  double before,
  double after,
  bool hold
});

List<BridgeKeyframe>? _keys(BridgeScalar scalar) => switch (scalar) {
      BridgeScalar_Expression(:final field2) => field2,
      BridgeScalar_Keyframed(:final field0) => field0,
      _ => null,
    };

BridgeScalar _replace(BridgeScalar scalar, List<BridgeKeyframe> keys) =>
    scalar is BridgeScalar_Expression
        ? BridgeScalar.expression(scalar.field0, scalar.field1, keys)
        : BridgeScalar.keyframed(keys);

BridgeSideInterp _scale(BridgeSideInterp side, double rate) => switch (side) {
      BridgeSideInterp_Bezier(:final field0) => BridgeSideInterp.bezier(
          BridgeBezierSide(
              speed: field0.speed * rate, influence: field0.influence)),
      BridgeSideInterp_Auto(:final field0) => BridgeSideInterp.auto(
          BridgeAutoSide(
              clamped: field0.clamped,
              speed: field0.speed * rate,
              influence: field0.influence)),
      _ => side,
    };

BridgeKeyframe _map(BridgeKeyframe k, _Visit v) => BridgeKeyframe(
      time: v.time,
      value: k.value,
      interpIn: _scale(v.before < 0 ? k.interpOut : k.interpIn, v.before),
      interpOut: v.hold
          ? const BridgeSideInterp.hold()
          : _scale(v.after < 0 ? k.interpIn : k.interpOut, v.after),
    );

BridgeKeyframe _sourceKey(
    BridgeKeyframe k, BridgeRational at, double before, double after,
    {BridgeKeyframe? old, BridgeKeyframe? projected}) {
  var left = old?.interpIn ?? k.interpIn;
  var right = old?.interpOut ?? k.interpOut;
  if (k.interpIn != projected?.interpIn && before.abs() >= 1e-8) {
    final side = _scale(k.interpIn, 1 / before);
    if (before < 0) {
      right = side;
    } else {
      left = side;
    }
  }
  if (k.interpOut != projected?.interpOut && after.abs() >= 1e-8) {
    final side = _scale(k.interpOut, 1 / after);
    if (after < 0) {
      left = side;
    } else {
      right = side;
    }
  }
  return BridgeKeyframe(
      time: at, value: k.value, interpIn: left, interpOut: right);
}

class ArtworkClock {
  final BridgeClip clip;
  final BridgeRational start;
  final BridgeRational _offset;
  final Map<BridgeRational, List<_Visit>> _visits = {};

  ArtworkClock(this.clip, this.start, BridgeLayerEntry source)
      : _offset = addCurveTime(start, clip.sourceIn, subtract: true) {
    if (!clip.retimed) return;
    final keys = layerKeys(entry: source);
    if (keys.isEmpty) return;
    final visits = clip.sourceMap!.clock
        .projectKeys(times: [for (final k in keys) k.time]);
    for (final v in visits) {
      final list = _visits[v.source] ??= [];
      final hold = v.last != v.first;
      list.add((
        time: addCurveTime(start, v.first),
        before: v.speedIn,
        after: hold ? 0.0 : v.speedOut,
        hold: hold
      ));
      if (hold) {
        list.add((
          time: addCurveTime(start, v.last),
          before: 0.0,
          after: v.speedOut,
          hold: false
        ));
      }
    }
  }

  BridgeRational? nearest(BridgeRational source, BridgeRational focus) {
    if (!clip.retimed) return addCurveTime(source, _offset);
    BridgeRational? nearest;
    var distance = double.infinity;
    for (final BridgeSourceVisit v
        in clip.sourceMap!.clock.projectKeys(times: [source])) {
      final a = addCurveTime(start, v.first);
      final b = addCurveTime(start, v.last);
      final now = rationalSeconds(focus);
      final t = now < rationalSeconds(a)
          ? a
          : now > rationalSeconds(b)
              ? b
              : focus;
      final d = (rationalSeconds(t) - now).abs();
      if (d < distance) {
        nearest = t;
        distance = d;
      }
    }
    return nearest;
  }

  BridgeScalar project(BridgeScalar scalar) {
    if (!clip.retimed) return shiftCurveClock(scalar, _offset);
    final keys = _keys(scalar);
    if (keys == null) return scalar;
    final projected = <BridgeRational, BridgeKeyframe>{};
    for (final k in keys) {
      for (final v in _visits[k.time] ?? const <_Visit>[]) {
        projected[v.time] = _map(k, v);
      }
    }
    return _replace(scalar, keysInTimeOrder(projected.values.toList()));
  }

  BridgeScalar restore(BridgeScalar scalar, BridgeScalar old) {
    if (!clip.retimed) return shiftCurveClock(scalar, _offset, subtract: true);
    final edited = _keys(scalar);
    if (edited == null && scalar is! BridgeScalar_Static) return scalar;
    final incoming = {
      for (final k in edited ?? const <BridgeKeyframe>[]) k.time: k
    };
    final preserved = <BridgeRational, BridgeKeyframe>{};
    final changes =
        <BridgeRational, (_Visit, BridgeKeyframe, BridgeKeyframe)>{};
    for (final k in _keys(old) ?? const <BridgeKeyframe>[]) {
      final visits = _visits[k.time] ?? const <_Visit>[];
      var changed = false;
      for (final visit in visits) {
        final next = incoming[visit.time];
        final was = _map(k, visit);
        if (next == was) {
          incoming.remove(visit.time);
        } else {
          changed = true;
          if (next != null) changes[visit.time] = (visit, k, was);
        }
      }
      if (!changed) preserved[k.time] = k;
    }
    final added =
        incoming.values.where((k) => !changes.containsKey(k.time)).toList();
    final samples = added.isEmpty
        ? const <BridgeSourceVisit>[]
        : clip.sourceMap!.clock.sourceSamples(local: [
            for (final k in added) addCurveTime(k.time, start, subtract: true)
          ]);
    for (final (i, k) in added.indexed) {
      final point = samples[i];
      preserved[point.source] =
          _sourceKey(k, point.source, point.speedIn, point.speedOut);
    }
    for (final entry in changes.entries) {
      final (visit, k, previous) = entry.value;
      final now = incoming[entry.key]!;
      preserved[k.time] = _sourceKey(now, k.time, visit.before, visit.after,
          old: preserved[k.time] ?? k, projected: previous);
    }
    if (preserved.isEmpty && scalar is BridgeScalar_Static) return scalar;
    return _replace(scalar, keysInTimeOrder(preserved.values.toList()));
  }
}
