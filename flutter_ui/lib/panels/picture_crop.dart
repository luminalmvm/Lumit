import 'dart:ui';

import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import '../state/comp_time.dart' show sampledExpression, sampledScalar;
import 'clip_curve_clock.dart';
import 'effect_param_row_frb.dart' show EffectStackEditor;

Rect cropRect(Size size, double Function(String) read) {
  double edge(String id) => read(id).clamp(0.0, 100.0) / 100;
  final l = size.width * edge('left');
  final t = size.height * edge('top');
  final r = size.width * (1 - edge('right'));
  final b = size.height * (1 - edge('bottom'));
  return Rect.fromLTRB(l, t, r < l ? l : r, b < t ? t : b);
}

BridgeEffectInstanceInfo? _builtIn(List<BridgeEffectInstanceInfo> effects) {
  for (final fx in effects) {
    if (fx.transformCrop && fx.enabled) return fx;
  }
  return null;
}

Offset pictureCentre(List<BridgeEffectInstanceInfo> effects, Size size) {
  final fx = _builtIn(effects);
  if (fx == null) return size.center(Offset.zero);
  var animated = false;
  final rect = cropRect(size, (id) {
    final value = fx.values.where((v) => v.id == id).firstOrNull?.value;
    if (value is! BridgeEffectValue_Float) return 0;
    final scalar = value.field0;
    if (scalar is BridgeScalar_Static) return scalar.field0;
    animated = true;
    return 0;
  });
  return animated || rect.isEmpty ? size.center(Offset.zero) : rect.center;
}

Rect? transformCropRect(BridgeLayerEntry entry, Size size,
    BridgeRational Function() time, int? revision,
    {BridgeClip? clip}) {
  final stored = _builtIn(clip?.effects ?? entry.info.effects);
  if (stored == null) return null;
  final fx = clip == null
      ? stored
      : clipEffectOnProgrammeClock(stored, (entry: entry, clip: clip));
  final staged = EffectStackEditor.staging.value;
  return cropRect(size, (id) {
    final value = staged[(fx.id, id)] ??
        fx.values.where((v) => v.id == id).firstOrNull?.value;
    if (value is! BridgeEffectValue_Float) return 0;
    final scalar = value.field0;
    if (scalar is BridgeScalar_Static) return scalar.field0;
    if (scalar is BridgeScalar_Expression) {
      return sampledExpression(scalar, time(), entry.layer, revision,
          row: BridgeExpressionRow.effect(effect: fx.id, param: id));
    }
    return sampledScalar(scalar, time());
  });
}
