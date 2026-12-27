import 'animation_lanes.dart';
import '../src/rust/api/layer/editorial_clips.dart' show BridgeSourceVisit;
import '../state/property_changes.dart' show PropertyChanges;
import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import 'clip_curve_clock.dart';
import 'clip_source_time.dart';
import 'curve_window.dart' show curveTime;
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

BridgeKeyframe _map(BridgeKeyframe k, _Visit v, BridgeRational origin) => BridgeKeyframe(
      time: addCurveTime(origin, v.time),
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

  final List<BridgeRational> _pending = [];
  bool get searching => _pending.isNotEmpty;

  ArtworkClock(this.clip, this.start, BridgeLayerEntry source)
      : _offset = addCurveTime(start, clip.sourceIn, subtract: true) {
    if (!clip.retimed) return;
    final keys = {for (final k in layerKeys(entry: source)) k.time}.toList();
    if (keys.isEmpty) return;
    if (clip.retime is BridgeScalar_Expression) {
      _pending.addAll(keys);
    } else {
      _include(clip.sourceMap!.clock.projectKeys(times: keys));
    }
  }

  Future<void> search(bool Function() live, void Function() ready) async {
    if (!searching || !live()) return;
    final scan = clip.sourceMap!.clock.searchKeys(times: _pending);
    try {
      while (live()) {
        final (visits, completed, total) = await scan.readPage();
        if (!live()) return;
        _include(visits);
        if (completed == total) {
          _pending.clear();
          ready();
          return;
        }
      }
    } finally {
      scan.dispose();
    }
  }

  void _include(List<BridgeSourceVisit> visits) {
    for (final v in visits) {
      final list = _visits[v.source] ??= [];
      final hold = v.last != v.first;
      list.add((
        time: v.first,
        before: v.speedIn,
        after: hold ? 0.0 : v.speedOut,
        hold: hold
      ));
      if (hold && !v.endExclusive) {
        list.add((
          time: v.last,
          before: 0.0,
          after: v.speedOut,
          hold: false
        ));
      }
    }
  }

  Map<BridgeRational, (_Visit, BridgeKeyframe)> _visible(
          Iterable<BridgeKeyframe> keys) =>
      searching ? {} : {
        for (final key in keys)
          for (final visit in _visits[key.time] ?? const <_Visit>[])
            visit.time: (visit, key),
      };

  late final display = ClipSourceTime.keyed(clip);
  late final first = rationalSeconds(start);
  late final duration = rationalSeconds(clip.placeDuration);

  BridgeRational sourceTime(BridgeRational time) {
    if (!clip.retimed) return addCurveTime(time, _offset, subtract: true);
    final local = addCurveTime(time, start, subtract: true);
    return clip.sourceMap!.clock.sourceSamples(local: [local]).single.source;
  }

  BridgeScalar project(BridgeScalar scalar, {CurvePlacement? placement}) {
    final origin = placement == null
        ? start : clipProgrammeStart(placement.entry, placement.clip);
    if (!clip.retimed) {
      final offset = placement == null
          ? _offset : addCurveTime(origin, placement.clip.sourceIn, subtract: true);
      return shiftCurveClock(scalar, offset);
    }
    if (scalar is BridgeScalar_Layered) {
      return scalar.mapStack((v) => project(v, placement: placement));
    }
    final keys = _keys(scalar);
    if (keys == null) return scalar;
    return _replace(
        scalar,
        keysInTimeOrder([
          for (final (visit, key) in _visible(keys).values) _map(key, visit, origin),
        ]));
  }

  BridgeScalar restore(BridgeScalar scalar, BridgeScalar old) {
    if (!clip.retimed) return shiftCurveClock(scalar, _offset, subtract: true);
    if (scalar is BridgeScalar_Layered) {
      return BridgeScalar.layered(restore(scalar.field0,old.baseCurve),[
        for(final l in scalar.lanes)
          l.change(value:restore(l.value,old.lane(l.id.toString())?.value ?? l.value),
            weight:restore(l.weight,old.lane(l.id.toString())?.weight ?? l.weight))
      ]);
    }
    final edited = _keys(scalar);
    if (edited == null && scalar is! BridgeScalar_Static) return scalar;
    final restored = restoredKeys(edited ?? const [], _keys(old) ?? const []);
    if (restored.isEmpty && scalar is BridgeScalar_Static) return scalar;
    return _replace(scalar, restored);
  }

  List<BridgeKeyframe> restoredKeys(
      List<BridgeKeyframe> edited, List<BridgeKeyframe> original,
      {ClipSourceTime? preview}) {
    if (searching) PropertyChanges.refuse();
    final incoming = {for (final k in edited) _normalTime(k.time): k};
    final preserved = {for (final key in original) key.time: key};
    final changes =
        <(_Visit, BridgeKeyframe, BridgeKeyframe, BridgeKeyframe)>[];
    for (final (visit, key) in _visible(original).values) {
      final was = _map(key, visit, start);
      final next = incoming.remove(was.time);
      if (next != null &&
          next.value == was.value &&
          next.interpIn == was.interpIn &&
          next.interpOut == was.interpOut) {
        continue;
      }
      preserved.remove(key.time);
      if (next != null) changes.add((visit, key, was, next));
    }
    final added = incoming.values.toList();
    if (preview != null) {
      for (final k in added) {
        final t = (rationalSeconds(k.time) - first).clamp(0.0, duration);
        final source = curveTime(preview.time(t));
        final speed = preview.derivatives(t).$1;
        preserved[source] = _sourceKey(k, source, speed, speed);
      }
    } else if (added.isNotEmpty) {
      final samples = clip.sourceMap!.clock.sourceSamples(local: [
        for (final k in added) addCurveTime(k.time, start, subtract: true)
      ]);
      for (final (i, k) in added.indexed) {
        final point = samples[i];
        preserved[point.source] =
            _sourceKey(k, point.source, point.speedIn, point.speedOut);
      }
    }
    for (final (visit, k, previous, now) in changes) {
      preserved[k.time] = _sourceKey(now, k.time, visit.before, visit.after,
          old: preserved[k.time] ?? k, projected: previous);
    }
    return keysInTimeOrder(preserved.values.toList());
  }
}

BridgeRational _normalTime(BridgeRational time) {
  final gcd = time.num.gcd(time.den);
  if (gcd == 1) return time;
  return BridgeRational(num: time.num ~/ gcd, den: time.den ~/ gcd);
}
