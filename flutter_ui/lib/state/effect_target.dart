import 'package:uuid/uuid.dart';

import '../src/rust/api/effect.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/layer/reactions.dart';
import 'copies.dart' show shownClipName;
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

extension GraphSelection on LumitUiState {
  String graphSourceName(LayerReference layer) {
    final id = layer.graphClip;
    final clip = id == null ? null : model.placement(id.toString())?.clip;
    if (clip != null) return shownClipName(clip);
    return model.byId(layer.internallayerId)?.info.name ?? layer.getName();
  }

  LayerReference? get graphLayer {
    final pick = cutClip.value;
    if (pick == null) return timelineClipIds.value.isEmpty ? selectedLayer.value : null;
    final entry = model.placement(pick.clip.toString());
    if (entry == null || entry.entry.layer != pick.layer) return null;
    if (model.byId(pick.layer.internallayerId)?.info.clips.isEmpty ?? true) return pick.layer;
    return pick.layer.forGraph(pick.clip);
  }
}

extension StackGraphReference on LayerReference {
  LayerReference forGraph(UuidValue? id) => graphClip == id ? this : LayerReference(
    internalprojectId: internalprojectId,
    internalcompId: internalcompId,
    internallayerId: internallayerId,
    edit: edit,
    graphClip: id,
  );

  EffectTarget get graphTarget => (layer: forGraph(null), clip: graphClip);
}

extension ReactionParts on List<BridgeReacting> {
  Set<UuidValue> get parts => {
        for (final r in this)
          if (r.reaction != null) ...r.parts,
      };
}

extension ClipEffects on BridgeClip {
  bool isAppliedEffect(UuidValue key) => key != id && key != transformEffect;
  bool get hasAppliedEffects => effects.any((fx) => !fx.transformCrop && isAppliedEffect(fx.id));
}

extension EffectTargetStack on EffectTarget {
  String get cropPath => '$path/crop';

  BridgeEffectInstanceInfo get emptyCrop => BridgeEffectInstanceInfo(
    id: UuidValue.fromString(const Uuid().v5(Namespace.nil.value, '${clip ?? layer.internallayerId}/crop')),
    name: 'crop', transformCrop: true, enabled: true, audio: false, values: const [],
    linkedPairs: const [], derivedParams: const [], hiddenRows: const [], disabledRows: const [],
    hideDisabledRows: false,
    rowOptions: const [], rowLabels: const [],
  );

  bool audioOnly(LumitUiState ui) {
    final kind = ui.model.byId(layer.internallayerId, placement: clip != null)?.info.kind;
    return kind == BridgeLayerKind.audio || kind == BridgeLayerKind.bus;
  }

  bool acceptsGraph(LumitUiState ui) {
    final entry = ui.model.byId(layer.internallayerId, placement: clip != null);
    return entry != null && !entry.info.switches.locked && !audioOnly(ui);
  }

  String get path => clip == null ? '${layer.internallayerId}' : 'c:$clip';

  void paste(String text, int frame) {
    layer.forGraph(clip ?? layer.graphClip).pasteEffects(text: text, atFrame: frame);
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

  Iterable<BridgeEffectInstance> appliedInstances([LumitUiState? ui]) {
    final parts = ui == null ? const <UuidValue>{} : reactionParts(ui);
    return instances().where((fx) =>
        fx.id() != clip &&
        !parts.contains(fx.id()) &&
        !fx.getInfo().transformCrop);
  }

  Set<UuidValue> reactionParts(LumitUiState ui) => switch (clip) {
        final clip? => ui.model.placement('$clip')?.clip.reactions.parts,
        null => ui.model.byId(layer.internallayerId)?.info.reactions.parts,
      } ??
      const {};

  bool hasEffects(LumitUiState ui) {
    final entry = ui.model.byId(layer.internallayerId, placement: clip != null);
    if (clip == null) {
      final parts = entry?.info.reactions.parts ?? const {};
      return entry?.info.effects
              .any((fx) => !fx.transformCrop && !parts.contains(fx.id)) ??
          false;
    }
    return entry?.info.clips.any((c) => c.id == clip && c.hasAppliedEffects) ??
        false;
  }
}
