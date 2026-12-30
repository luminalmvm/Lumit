import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../state/comp_time.dart';
import '../state/group_clock.dart';
import 'clip_artwork_binding.dart';
import 'keyframe_controls_frb.dart';
import 'layer_fold_frb.dart';

typedef ClipProperty = ({
  LayerReference layer,
  BridgeClip clip,
  ClipArtworkBinding? artwork,
  LayerFoldRow row
});

class ClipPropertyEdit extends InheritedWidget {
  final List<ClipProperty> members;
  final ValueListenable<int> playhead;
  int get frame => playhead.value;
  final BridgeClip active;

  const ClipPropertyEdit(
      {super.key,
      required this.members,
      required this.active,
      required this.playhead,
      required super.child});

  static ClipPropertyEdit? of(BuildContext context) =>
      context.getInheritedWidgetOfExactType<ClipPropertyEdit>();

  @override
  bool updateShouldNotify(ClipPropertyEdit oldWidget) =>
      oldWidget.members != members ||
      oldWidget.active != active ||
      oldWidget.playhead != playhead;

  BridgeScalar? scalar(CompositionReference comp, BridgeClip to,
      BridgeScalar before, BridgeScalar written, BridgeScalar other) {
    if (other is BridgeScalar_Expression || written is BridgeScalar_Expression) {
      return null;
    }
    final layer = members.where((m) => m.clip.id == active.id).firstOrNull?.layer;
    final flat = flatComp(comp);
    comp = onClock(comp, layer);
    final own = layer == null ? frame : ownFrameOf(layer, frame).floorNear;
    final target = to.startFrame + own - active.startFrame;
    if (written is BridgeScalar_Static) {
      if (before is BridgeScalar_Keyframed) {
        return other is BridgeScalar_Keyframed
            ? BridgeScalar.static_(
                sampledScalar(other, timeOfFrame(flat, target)))
            : other;
      }
      if (other is BridgeScalar_Static) return written;
      if (target < to.startFrame || target >= to.endFrame) return null;
      return scalarWithValueAt(other, written.field0, flat, target);
    }
    if (written is! BridgeScalar_Keyframed ||
        target < to.startFrame ||
        target >= to.endFrame) {
      return null;
    }
    final key = written.field0
        .where((k) => comp.frameAtTime(time: k.time) == frame)
        .firstOrNull;
    if (key == null) {
      if (other is! BridgeScalar_Keyframed ||
          other.field0.isEmpty ||
          before is! BridgeScalar_Keyframed ||
          !before.field0.any((k) => comp.frameAtTime(time: k.time) == frame)) {
        return null;
      }
      final kept = other.field0
          .where((k) => flat.frameAtTime(time: k.time) != target)
          .toList();
      return kept.isEmpty
          ? BridgeScalar.static_(other.field0.first.value)
          : BridgeScalar.keyframed(kept);
    }
    final value = before is BridgeScalar_Static
        ? sampledScalar(other, timeOfFrame(flat, target))
        : key.value;
    if (other is BridgeScalar_Keyframed) {
      return scalarWithValueAt(other, value, flat, target);
    }
    return BridgeScalar.keyframed([
      BridgeKeyframe(
          time: timeOfFrame(flat, target),
          value: value,
          interpIn: key.interpIn,
          interpOut: key.interpOut)
    ]);
  }

  Map<String, BridgeEffectValue> effect(
      CompositionReference comp,
      BridgeClip to,
      FoldEffectParamRow source,
      FoldEffectParamRow peer,
      Map<String, BridgeEffectValue> written) {
    final result = <String, BridgeEffectValue>{};
    for (final entry in written.entries) {
      final before =
          source.info.values.where((v) => v.id == entry.key).firstOrNull?.value;
      final other =
          peer.info.values.where((v) => v.id == entry.key).firstOrNull?.value;
      final value = entry.value;
      if (before is BridgeEffectValue_Float &&
          other is BridgeEffectValue_Float &&
          value is BridgeEffectValue_Float) {
        final next =
            scalar(comp, to, before.field0, value.field0, other.field0);
        if (next != null) result[entry.key] = BridgeEffectValue.float(next);
      } else if (before is BridgeEffectValue_Seed &&
          other is BridgeEffectValue_Seed &&
          value is BridgeEffectValue_Seed) {
        final next =
            scalar(comp, to, before.field0, value.field0, other.field0);
        if (next != null) result[entry.key] = BridgeEffectValue.seed(next);
      } else if (before is BridgeEffectValue_Point &&
          other is BridgeEffectValue_Point &&
          value is BridgeEffectValue_Point) {
        final x =
            scalar(comp, to, before.field0.x, value.field0.x, other.field0.x);
        final y =
            scalar(comp, to, before.field0.y, value.field0.y, other.field0.y);
        if (x != null && y != null) {
          result[entry.key] = BridgeEffectValue.point(BridgePoint(x: x, y: y));
        }
      } else if (before is BridgeEffectValue_Colour &&
          other is BridgeEffectValue_Colour &&
          value is BridgeEffectValue_Colour) {
        final r =
            scalar(comp, to, before.field0.r, value.field0.r, other.field0.r);
        final g =
            scalar(comp, to, before.field0.g, value.field0.g, other.field0.g);
        final b =
            scalar(comp, to, before.field0.b, value.field0.b, other.field0.b);
        final a =
            scalar(comp, to, before.field0.a, value.field0.a, other.field0.a);
        if (r != null && g != null && b != null && a != null) {
          result[entry.key] =
              BridgeEffectValue.colour(BridgeColour(r: r, g: g, b: b, a: a));
        }
      } else if (other != null &&
          value.runtimeType == other.runtimeType &&
          value is! BridgeEffectValue_MaskPath &&
          value is! BridgeEffectValue_Layer &&
          value is! BridgeEffectValue_Clip &&
          value is! BridgeEffectValue_Gradient) {
        result[entry.key] = value;
      }
    }
    return result;
  }
}
