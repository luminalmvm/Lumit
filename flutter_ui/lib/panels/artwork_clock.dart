import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/layer/editorial_clips.dart';
import 'clip_curve_clock.dart';
import 'graph_maths.dart' show keysInTimeOrder, rationalSeconds;
import 'layer_fold_frb.dart' show layerKeys;

typedef _Visit = ({BridgeRational time, double rate, bool hold});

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

BridgeKeyframe _map(BridgeKeyframe k, BridgeRational at, double speed,
        {bool hold = false}) =>
    BridgeKeyframe(
      time: at,
      value: k.value,
      interpIn: _scale(speed < 0 ? k.interpOut : k.interpIn, speed),
      interpOut: hold
          ? const BridgeSideInterp.hold()
          : _scale(speed < 0 ? k.interpIn : k.interpOut, speed),
    );

class ArtworkClock {
  final LayerReference row;
  final BridgeClip clip;
  final BridgeRational start;
  final BridgeRational _offset;
  final Map<BridgeRational, List<_Visit>> _visits = {};

  ArtworkClock(this.row, this.clip, this.start, BridgeLayerEntry source)
      : _offset = addCurveTime(start, clip.sourceIn, subtract: true) {
    if (!clip.retimed) return;
    final keys = layerKeys(entry: source);
    if (keys.isEmpty) return;
    final visits = row
        .projectClipKeys(clip: clip.id, times: [for (final k in keys) k.time]);
    for (final v in visits) {
      final list = _visits[v.source] ??= [];
      final hold = v.last != v.first;
      list.add((time: addCurveTime(start, v.first), rate: v.speed, hold: hold));
      if (hold) {
        list.add((time: addCurveTime(start, v.last), rate: 0.0, hold: false));
      }
    }
  }

  BridgeRational? nearest(BridgeRational source, BridgeRational focus) {
    if (!clip.retimed) return addCurveTime(source, _offset);
    BridgeRational? nearest;
    var distance = double.infinity;
    for (final BridgeSourceVisit v
        in row.projectClipKeys(clip: clip.id, times: [source])) {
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
        projected[v.time] = _map(k, v.time, v.rate, hold: v.hold);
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
        final was = _map(k, visit.time, visit.rate, hold: visit.hold);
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
    final times = added.isEmpty
        ? const <BridgeRational>[]
        : row.clipSourceTimes(clip: clip.id, local: [
            for (final k in added) addCurveTime(k.time, start, subtract: true)
          ]);
    for (final (i, k) in added.indexed) {
      preserved[times[i]] = _map(k, times[i], 1);
    }
    for (final entry in changes.entries) {
      final (visit, k, previous) = entry.value;
      final now = incoming[entry.key]!;
      final rate = visit.rate.abs() < 1e-8 ? 1.0 : 1 / visit.rate;
      final changed = _map(now, k.time, rate);
      final sameIn = now.interpIn == previous.interpIn;
      final sameOut = now.interpOut == previous.interpOut;
      preserved[k.time] = BridgeKeyframe(
          time: k.time,
          value: now.value,
          interpIn:
              (rate < 0 ? sameOut : sameIn) ? k.interpIn : changed.interpIn,
          interpOut:
              (rate < 0 ? sameIn : sameOut) ? k.interpOut : changed.interpOut);
    }
    if (preserved.isEmpty && scalar is BridgeScalar_Static) return scalar;
    return _replace(scalar, keysInTimeOrder(preserved.values.toList()));
  }
}
