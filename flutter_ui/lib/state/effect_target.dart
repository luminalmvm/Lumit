import 'package:uuid/uuid.dart';

import '../src/rust/api/effect.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/layer.dart';
import 'ui_state.dart';

typedef EffectTarget = ({LayerReference layer, UuidValue? clip});

List<({BridgeLayerEntry entry, BridgeClip clip})> selectedEffectClips(
    LumitUiState ui) {
  final ids = ui.timelineClipIds.value;
  return [
    for (final id in ids)
      if (ui.model.placement(id) case final placement?) placement,
  ];
}

bool editsSeveralClips(LumitUiState ui) {
  final ids = ui.timelineClipIds.value;
  if (ids.length < 2) return false;
  final primary = ui.cutClip.value;
  if (primary == null) return true;
  final link = ui.model.placement(primary.clip.toString())?.clip.link;
  return link == null || ids.any((id) => ui.model.placement(id)?.clip.link != link);
}

List<EffectTarget> selectedEffectTargets(
    LumitUiState ui, Iterable<LayerReference> layers) {
  final primary = ui.cutClip.value;
  if (primary != null && !editsSeveralClips(ui)) return [primary];
  if (ui.timelineClipIds.value.isEmpty) {
    return [for (final layer in layers) (layer: layer, clip: null)];
  }
  return [
    for (final p in selectedEffectClips(ui))
      (layer: p.entry.layer, clip: p.clip.id),
  ];
}

extension ClipEffects on BridgeClip {
  bool isAppliedEffect(UuidValue key) => key != id && key != transformEffect;
  bool get hasAppliedEffects => effects.any((fx) => isAppliedEffect(fx.id));
}

extension EffectTargetStack on EffectTarget {
  bool audioOnly(LumitUiState ui) {
    final kind = ui.model.byId(layer.internallayerId, placement: clip != null)?.info.kind;
    return kind == BridgeLayerKind.audio || kind == BridgeLayerKind.bus;
  }

  String get path => clip == null ? '${layer.internallayerId}' : 'c:$clip';

  void paste(String text, int frame) {
    if (clip == null) {
      layer.pasteEffects(text: text, atFrame: frame);
    } else {
      layer.loadPreset(text: text, clip: clip);
    }
  }

  List<BridgeEffectInstance> instances({bool onCompClock = true,
          bool includeTransform = false}) => clip == null
      ? layer.getEffects()
      : layer.getClipEffects(clip: clip!, onCompClock: onCompClock,
          includeTransform: includeTransform);

  List<UuidValue> duplicate(List<UuidValue> picked) {
    if (clip == null) return layer.duplicateEffects(effects: picked);
    return layer.duplicateClipEffects(clip: clip!, effects: picked);
  }

  bool hasEffects(LumitUiState ui) {
    final entry = ui.model.byId(layer.internallayerId, placement: clip != null);
    if (clip == null) return entry?.info.effects.isNotEmpty ?? false;
    return entry?.info.clips.any((c) => c.id == clip && c.hasAppliedEffects) ??
        false;
  }
}
