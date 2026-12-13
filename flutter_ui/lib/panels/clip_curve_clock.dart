import '../src/rust/api/effect.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/layer.dart';

BridgeRational _sum(BridgeRational a, BridgeRational b,
    {bool subtract = false}) {
  final ad = BigInt.from(a.den), bd = BigInt.from(b.den);
  final n =
      BigInt.from(a.num) * bd + BigInt.from(subtract ? -b.num : b.num) * ad;
  final d = ad * bd, gcd = n.gcd(d);
  return BridgeRational(num: (n ~/ gcd).toInt(), den: (d ~/ gcd).toInt());
}

BridgeScalar clipCurveClock(
    BridgeScalar scalar, BridgeLayerEntry entry, BridgeClip clip,
    {bool local = false}) {
  if (scalar is! BridgeScalar_Keyframed &&
      (scalar is! BridgeScalar_Expression || scalar.field2 == null)) {
    return scalar;
  }
  final origin = _sum(entry.info.span.startOffset, clip.placeStart);
  if (origin.num == 0) return scalar;
  List<BridgeKeyframe> shift(List<BridgeKeyframe> keys) => [
        for (final k in keys)
          BridgeKeyframe(
              time: _sum(k.time, origin, subtract: local),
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
