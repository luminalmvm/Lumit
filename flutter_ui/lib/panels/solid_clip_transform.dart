import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:uuid/uuid.dart';

import 'clip_curve_clock.dart';

const solidTransformParams = {
  BridgeTransformProp.anchorX: 'anchor_x',
  BridgeTransformProp.anchorY: 'anchor_y',
  BridgeTransformProp.positionX: 'position_x',
  BridgeTransformProp.positionY: 'position_y',
  BridgeTransformProp.scaleX: 'scale_x',
  BridgeTransformProp.scaleY: 'scale_y',
  BridgeTransformProp.rotation: 'rotation',
  BridgeTransformProp.opacity: 'opacity',
};

class SolidClipTransform {
  final LayerReference layer;
  final UuidValue clip;
  final BridgeEffectInstanceInfo effect;

  const SolidClipTransform(this.layer, this.clip, this.effect);

  static SolidClipTransform? read(CurvePlacement placement,
      BridgeEffectInstanceInfo? defaultEffect) {
    final clip = placement.clip;
    if (!clip.sourceIsSolid) return null;
    final effect = clip.effects.where((fx) => fx.id == clip.transformEffect).firstOrNull ??
        defaultEffect;
    return effect == null ? null : SolidClipTransform(placement.entry.layer,
        clip.id, clipEffectOnProgrammeClock(effect, placement));
  }

  BridgeScalar _value(String id, [double fallback = 0]) =>
      switch (effect.values.where((v) => v.id == id).firstOrNull?.value) {
        BridgeEffectValue_Float(:final field0) => field0,
        _ => BridgeScalar.static_(fallback),
      };

  BridgeTransform get value => BridgeTransform(
        anchorX: _value('anchor_x'),
        anchorY: _value('anchor_y'),
        positionX: _value('position_x'),
        positionY: _value('position_y'),
        positionZ: const BridgeScalar.static_(0),
        scaleX: _value('scale_x', 100),
        scaleY: _value('scale_y', 100),
        orient: BridgeOrient.off,
        rotation: _value('rotation'),
        rotationX: const BridgeScalar.static_(0),
        rotationY: const BridgeScalar.static_(0),
        opacity: _value('opacity', 100),
      );

  BridgeAxisModes get modes => BridgeAxisModes(
        anchor: BridgeAxisMode.combined,
        position: BridgeAxisMode.combined,
        scale: effect.linkedPairs.contains('scale')
            ? BridgeAxisMode.linked : BridgeAxisMode.combined,
      );

  void _edit(void Function(BridgeEffectInstance) apply,
      void Function(List<BridgeEffectInstance>) finish) {
    final stack = layer.getClipEffects(
        clip: clip, onCompClock: true, includeTransform: true);
    final effect = stack.where((fx) => fx.id() == this.effect.id).firstOrNull;
    if (effect == null) return;
    apply(effect);
    finish(stack);
  }

  void write(List<BridgeTransformProp> props, List<BridgeScalar> values) =>
      _edit((effect) {
        for (final (i, prop) in props.indexed) {
          if (solidTransformParams[prop] case final id?) {
            effect.setValue(id: id, value: BridgeEffectValue.float(values[i]));
          }
        }
      }, (stack) => layer.setEffects(effects: stack));

  void linkScale(bool linked) => _edit(
      (fx) => fx.setPairLinked(stem: 'scale', linked: linked),
      (stack) => layer.setEffects(effects: stack));

  void preview(CompositionReference comp, int frame, double scale,
      Map<BridgeTransformProp, BridgeScalar> values) =>
      _edit((effect) {
        for (final MapEntry(key: prop, value: scalar) in values.entries) {
          effect.setValue(id: solidTransformParams[prop]!,
              value: BridgeEffectValue.float(scalar));
        }
      }, (stack) => comp.renderFrameWithPreview(
          frame: frame, scale: scale, layer: layer, effects: stack));
}
