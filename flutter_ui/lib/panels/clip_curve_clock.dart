import 'animation_lanes.dart';
import '../src/rust/api/cut/selection.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/shape.dart';
import 'graph_maths.dart' show rationalSeconds;

extension ClipCurve on BridgeClip {
  static final _linear = Expando<BridgeScalar>();

  BridgeScalar get displayedRetime =>
      retime ?? (_linear[this] ??= BridgeScalar.keyframed([
        _endpoint(const BridgeRational(num: 0, den: 1), sourceIn),
        _endpoint(placeDuration, sourceOut),
      ]));

  static BridgeKeyframe _endpoint(BridgeRational time, BridgeRational source) =>
      BridgeKeyframe(
        time: time,
        value: rationalSeconds(source),
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear(),
      );
}

typedef CurvePlacement = ({BridgeLayerEntry entry, BridgeClip clip});

typedef ClipCurveWriter = bool Function(List<BridgeClipCurve> curves);

BridgeClipCurve localCurve(CurvePlacement placement, BridgeScalar value) =>
    BridgeClipCurve(
      clip: placement.clip.id,
      value: clipCurveClock(value, placement.entry, placement.clip, local: true),
    );

class ProgrammeClipEffects {
  (CurvePlacement, List<BridgeEffectInstanceInfo>)? _held;

  List<BridgeEffectInstanceInfo> read(CurvePlacement placement) {
    final held = _held;
    if (held != null && identical(held.$1.entry, placement.entry) &&
        identical(held.$1.clip, placement.clip)) {
      return held.$2;
    }
    final effects = [
      for (final effect in placement.clip.effects)
        clipEffectOnProgrammeClock(effect, placement),
    ];
    _held = (placement, effects);
    return effects;
  }
}

BridgeEffectInstanceInfo clipEffectOnProgrammeClock(
    BridgeEffectInstanceInfo fx, CurvePlacement placement) {
  BridgeScalar shift(BridgeScalar s) =>
      clipCurveClock(s, placement.entry, placement.clip);
  BridgeColour colour(BridgeColour c) =>
      BridgeColour(r: shift(c.r), g: shift(c.g), b: shift(c.b), a: shift(c.a));
  BridgeEffectValue value(BridgeEffectValue v) => switch (v) {
        BridgeEffectValue_Float(:final field0) =>
          BridgeEffectValue.float(shift(field0)),
        BridgeEffectValue_Seed(:final field0) =>
          BridgeEffectValue.seed(shift(field0)),
        BridgeEffectValue_Point(:final field0) => BridgeEffectValue.point(
            BridgePoint(x: shift(field0.x), y: shift(field0.y))),
        BridgeEffectValue_Colour(:final field0) =>
          BridgeEffectValue.colour(colour(field0)),
        BridgeEffectValue_File(:final field0) => BridgeEffectValue.file(
            BridgeFileParam(paths: field0.paths, index: shift(field0.index))),
        BridgeEffectValue_Gradient(
          :final start,
          :final end,
          :final midpoints,
          :final stops
        ) =>
          BridgeEffectValue.gradient(
            start: start,
            end: end,
            midpoints: midpoints,
            stops: [
              for (final stop in stops)
                BridgeGradientStop(
                    position: shift(stop.position),
                    colour: colour(stop.colour),
                    opacity: shift(stop.opacity),
                    midpoint: stop.midpoint),
            ],
          ),
        _ => v,
      };
  return BridgeEffectInstanceInfo(
      id: fx.id,
      name: fx.name,
      transformCrop: fx.transformCrop,
      customName: fx.customName,
      partOf: fx.partOf,
      hideDisabledRows: fx.hideDisabledRows,
      enabled: fx.enabled,
      audio: fx.audio,
      values: [
        for (final p in fx.values)
          BridgeParamValue(id: p.id, value: value(p.value))
      ],
      linkedPairs: fx.linkedPairs,
      badgeReason: fx.badgeReason,
      badgeDetail: fx.badgeDetail,
      derivedParams: fx.derivedParams,
      hiddenRows: fx.hiddenRows,
      disabledRows: fx.disabledRows,
      rowOptions: fx.rowOptions,
      rowLabels: fx.rowLabels,
      nodeGraphComp: fx.nodeGraphComp);
}

BridgeRational addCurveTime(BridgeRational a, BridgeRational b,
    {bool subtract = false}) {
  final ad = BigInt.from(a.den), bd = BigInt.from(b.den);
  final n =
      BigInt.from(a.num) * bd + BigInt.from(subtract ? -b.num : b.num) * ad;
  final d = ad * bd, gcd = n.gcd(d);
  return BridgeRational(num: (n ~/ gcd).toInt(), den: (d ~/ gcd).toInt());
}

BridgeRational clipProgrammeStart(BridgeLayerEntry entry, BridgeClip clip) =>
    addCurveTime(entry.info.span.startOffset, clip.placeStart);

BridgeScalar clipCurveClock(
    BridgeScalar scalar, BridgeLayerEntry entry, BridgeClip clip,
    {bool local = false}) => shiftCurveClock(
      scalar, clipProgrammeStart(entry, clip),
      subtract: local);

BridgeScalar shiftCurveClock(BridgeScalar scalar, BridgeRational origin,
    {bool subtract = false}) {
  if (scalar is BridgeScalar_Layered) {
    return scalar.mapStack((v) => shiftCurveClock(v, origin, subtract: subtract));
  }
  if (scalar is! BridgeScalar_Keyframed &&
      (scalar is! BridgeScalar_Expression || scalar.field2 == null)) {
    return scalar;
  }
  if (origin.num == 0) return scalar;
  List<BridgeKeyframe> shift(List<BridgeKeyframe> keys) => [
        for (final k in keys)
          BridgeKeyframe(
              time: addCurveTime(k.time, origin, subtract: subtract),
              value: k.value,
              interpIn: k.interpIn,
              interpOut: k.interpOut),
      ];
  return switch (scalar) {
    BridgeScalar_Keyframed(:final field0) =>
      BridgeScalar.keyframed(shift(field0)),
    BridgeScalar_Expression(:final field0, :final field1, :final field2) =>
      BridgeScalar.expression(
          field0, field1, field2 == null ? null : shift(field2)),
    _ => scalar,
  };
}
