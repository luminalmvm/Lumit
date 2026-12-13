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
    for (final entry in ui.model.heldCutLayers)
      for (final clip in entry.info.clips)
        if (ids.contains(clip.id.toString())) (entry: entry, clip: clip),
  ];
}

List<EffectTarget> selectedEffectTargets(
    LumitUiState ui, Iterable<LayerReference> layers) {
  final primary = ui.cutClip.value;
  if (primary != null) return [primary];
  if (ui.timelineClipIds.value.isEmpty) {
    return [for (final layer in layers) (layer: layer, clip: null)];
  }
  return [
    for (final p in selectedEffectClips(ui))
      (layer: p.entry.layer, clip: p.clip.id),
  ];
}

extension EffectTargetStack on EffectTarget {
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
    final before = [for (final fx in instances()) fx.id()];
    final indices = [
      for (final (i, id) in before.indexed)
        if (picked.contains(id)) i
    ];
    if (indices.isEmpty) return [];
    layer.loadPreset(text: layer.copyEffects(effects: picked), clip: clip);
    final copies = instances().skip(before.length).toList();
    final ids = [for (final fx in copies) fx.id()];
    for (final (i, fx) in copies.indexed) {
      layer.reorderEffect(effect: fx, newIndex: indices[i] + i + 1);
    }
    return ids;
  }

  bool hasEffects(LumitUiState ui) {
    final entry = ui.model.byId(layer.internallayerId, placement: clip != null);
    if (clip == null) return entry?.info.effects.isNotEmpty ?? false;
    return entry?.info.clips.any((c) => c.id == clip && c.effects.isNotEmpty) ??
        false;
  }
}
