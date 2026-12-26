import '../l10n/strings.dart';
import '../src/rust/api/effect.dart';
import 'graph_maths.dart';

extension LaneScalar on BridgeScalar {
  BridgeScalar get baseCurve => switch (this) {
        BridgeScalar_Layered(:final field0) => field0,
        _ => this,
      };

  List<BridgeAnimationLane> get lanes => switch (this) {
        BridgeScalar_Layered(:final field1) => field1,
        _ => const [],
      };

  BridgeAnimationLane? lane(String id) =>
      lanes.where((l) => l.id.toString() == id).firstOrNull;

  BridgeScalar replaceBase(BridgeScalar next) =>
      next is BridgeScalar_Layered || lanes.isEmpty
          ? next
          : BridgeScalar.layered(next, lanes);

  BridgeScalar mapStack(BridgeScalar Function(BridgeScalar) curve) =>
      BridgeScalar.layered(curve(baseCurve), [
        for (final l in lanes)
          l.change(value: curve(l.value), weight: curve(l.weight))
      ]);
}

String blendName(BridgeLaneBlend blend) => switch (blend) {
      BridgeLaneBlend.additive => l10n.animationAdditive,
      BridgeLaneBlend.multiply => l10n.animationMultiply,
      BridgeLaneBlend.override => l10n.animationOverride,
    };

extension LaneChanges on BridgeAnimationLane {
  String get title => name.isEmpty ? blendName(blend) : name;
  BridgeAnimationLane change(
          {String? name,
          bool? enabled,
          bool? linked,
          BridgeLaneBlend? blend,
          BridgeScalar? value,
          BridgeScalar? weight}) =>
      BridgeAnimationLane(
          id: id,
          name: name ?? this.name,
          enabled: enabled ?? this.enabled,
          linked: linked ?? this.linked,
          blend: blend ?? this.blend,
          value: value ?? this.value,
          weight: weight ?? this.weight);
}

double evaluateStack(BridgeScalar_Layered stack, double t) =>
    _stackAt(stack, t, null).value;

({double value, double influence}) _stackAt(
    BridgeScalar_Layered stack, double t, String? target) {
  var value = evaluateScalar(stack.field0, t);
  var influence = target == null ? 1.0 : 0.0;
  for (final lane in stack.field1) {
    if (!lane.enabled) continue;
    final w = evaluateScalar(lane.weight, t).clamp(0, 100) / 100;
    if (w == 0) continue;
    final x = evaluateScalar(lane.value, t);
    final (next, incoming, own) = switch (lane.blend) {
      BridgeLaneBlend.additive => (value + x, 1.0, 1.0),
      BridgeLaneBlend.multiply => (value * (x / 100), x / 100, value / 100),
      BridgeLaneBlend.override => (x, 0.0, 1.0),
    };
    final blended = value + (next - value) * w;
    if (!blended.isFinite) continue;
    value = blended;
    influence = target != null && lane.id.toString() == target
        ? own * w
        : influence * (1 + (incoming - 1) * w);
  }
  return (value: value, influence: influence);
}

BridgeScalar editStackResult(
    BridgeScalar_Layered stack,
    double t,
    String? target,
    double wanted,
    BridgeScalar Function(BridgeScalar, double) write) {
  final lane = target == null ? null : stack.lane(target);
  if (target != null && lane == null ||
      stack.field0 is BridgeScalar_Expression) {
    return stack;
  }
  final at = _stackAt(stack, t, target);
  if (at.influence.abs() < 1e-10 || !at.influence.isFinite) return stack;
  final curve = lane?.value ?? stack.field0;
  final next = evaluateScalar(curve, t) + (wanted - at.value) / at.influence;
  if (!next.isFinite) return stack;
  final changed = write(curve, next);
  if (lane == null) return stack.replaceBase(changed);
  return BridgeScalar.layered(stack.field0, [
    for (final l in stack.field1)
      identical(l, lane) ? l.change(value: changed) : l,
  ]);
}

List<BridgeKeyframe> childLaneKeys(Iterable<BridgeScalar> axes) =>
    rowKeysOf(axes
        .expand((axis) => axis.lanes)
        .expand((lane) => [lane.value, lane.weight]));

String lanePath(String path, BridgeAnimationLane lane, bool weight) =>
    '$path/lane/${lane.id}/${weight ? "weight" : "value"}';
