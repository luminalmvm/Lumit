import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_model.dart';
import 'clip_curve_clock.dart';
import 'layer_fold_frb.dart' show asOneUndoStep, clipFoldPrefix;

typedef ClipSelection = ({LayerReference layer, UuidValue clip});

String? artworkClipIdOf(String path) {
  final parts = path.split('/');
  if (parts.length < 3 ||
      parts[1] != 'artwork' ||
      !parts.first.startsWith('c:')) {
    return null;
  }
  return parts.first.substring(2);
}

class ArtworkEditTarget {
  final CompositionReference host;
  final CompositionReference source;
  final BridgeLayerEntry owner;
  final BridgeClip clip;
  final BridgeLayerEntry entry;
  final BridgeCompSettings sourceSettings;
  final bool shared;
  final BridgeRational programmeStart;
  final BridgeRational? programmeOffset;
  (int, int)? _sourceFrame;

  ArtworkEditTarget._({
    required this.host,
    required this.source,
    required this.owner,
    required this.clip,
    required this.entry,
    required this.sourceSettings,
    required this.shared,
    required this.programmeStart,
    required this.programmeOffset,
  });

  ClipSelection get selection => (layer: owner.layer, clip: clip.id);
  LayerReference get layer => entry.layer;
  BridgeLayerInfo get info => entry.info;

  String get propertyRoot => '${clipFoldPrefix(clip.id)}/artwork';

  String propertyPath(String layerPath) =>
      '$propertyRoot/${layerPath.substring(layerPath.indexOf('/') + 1)}';

  String layerPath(String propertyPath) =>
      '${layer.internallayerId}${propertyPath.substring(propertyRoot.length)}';

  List<String> toLayerPaths(List<String> selection) => [
        for (final path in selection)
          path.startsWith('$propertyRoot/') ? layerPath(path) : path,
      ];

  int sourceFrame(int frame) {
    if (_sourceFrame case (final from, final to) when from == frame) return to;
    final to = host.cutNestedFrame(
        layer: owner.layer.internallayerId, clip: clip.id, frame: frame);
    _sourceFrame = (frame, to);
    return to;
  }

  int? programmeFrame(int frame) {
    final offset = programmeOffset;
    if (offset == null) return null;
    final time = addCurveTime(source.timeOfFrame(frame: frame), offset);
    return host
        .frameAtTime(time: time)
        .clamp(clip.startFrame, clip.endFrame - 1);
  }

  BridgeScalar onProgrammeClock(BridgeScalar scalar) => programmeOffset == null
      ? scalar
      : shiftCurveClock(scalar, programmeOffset!);

  BridgeScalar onSourceClock(BridgeScalar scalar) => programmeOffset == null
      ? scalar
      : shiftCurveClock(scalar, programmeOffset!, subtract: true);

  bool editMask(UuidValue id, void Function(LayerReference, UuidValue) write) {
    final index = info.masks.indexWhere((mask) => mask.id == id);
    if (index < 0) return false;
    return edit((layer) {
      final next = layer == this.layer ? id : layer.getMasks().elementAtOrNull(index)?.id;
      if (next != null) write(layer, next);
    });
  }

  bool edit(void Function(LayerReference) write, {bool group = false}) {
    if (owner.info.switches.locked ||
        info.switches.locked ||
        host.artworkLayer(layer: owner.layer.internallayerId, clip: clip.id) !=
            layer) {
      return false;
    }
    var changed = false;
    asOneUndoStep(
        shared || group
            ? ProjectReference(internalid: host.internalproject)
            : null, () {
      final editable = host.editArtworkLayer(
          layer: owner.layer.internallayerId, clip: clip.id);
      if (editable == null) return;
      write(editable);
      changed = true;
    });
    return changed;
  }
}

Map<UuidValue, UuidValue> artworkMaskIds(List<BridgeMask> before, List<BridgeMask> after) => {
  for (final (index, mask) in before.indexed)
    if (after.elementAtOrNull(index) case final next?) mask.id: next.id,
};

Map<UuidValue, UuidValue> artworkToolIds(BridgeLayerInfo before, BridgeLayerInfo after) => {
  for (final (index, stroke) in before.paint.indexed)
    if (after.paint.elementAtOrNull(index) case final next?) stroke.id: next.id,
  for (final (index, pin) in (before.puppet?.pins ?? const <BridgePuppetPin>[]).indexed)
    if (after.puppet?.pins.elementAtOrNull(index) case final next?) pin.id: next.id,
  for (final (index, material) in (before.materials ?? const <BridgeEffectInstanceInfo>[]).indexed)
    if (after.materials?.elementAtOrNull(index) case final next?) material.id: next.id,
};

class ArtworkEditTargets {
  (CompositionReference, int?)? _revision;
  final _targets = <ClipSelection, ArtworkEditTarget?>{};
  ArtworkEditTarget? held(
          CompositionReference? host, CompModel model, ClipSelection pick) =>
      _revision == (host, model.heldRevision) ? _targets[pick] : null;

  bool hasRead(
          CompositionReference? host, CompModel model, ClipSelection pick) =>
      _revision == (host, model.heldRevision) && _targets.containsKey(pick);

  ArtworkEditTarget? read(
      CompositionReference host, CompModel model, ClipSelection pick) {
    final revision = (host, model.heldRevision);
    if (_revision != revision) {
      _revision = revision;
      _targets.clear();
    }
    return _targets.putIfAbsent(pick, () => _read(host, model, pick));
  }

  ArtworkEditTarget? _read(
      CompositionReference host, CompModel model, ClipSelection pick) {
    if (host.internalid != pick.layer.internalcompId ||
        host.internalproject != pick.layer.internalprojectId) {
      return null;
    }
    final row = model.heldCutLayers
        .where((entry) => entry.layer == pick.layer)
        .firstOrNull;
    final clip =
        row?.info.clips.where((clip) => clip.id == pick.clip).firstOrNull;
    if (row == null ||
        clip == null ||
        (!clip.sourceIsComp && !clip.sourceIsAdjustment) ||
        clip.angle != null) {
      return null;
    }
    final layer =
        host.artworkLayer(layer: row.layer.internallayerId, clip: clip.id);
    if (layer == null) return null;
    final info = layer.getInfo();
    if (info.kind != BridgeLayerKind.text &&
        info.kind != BridgeLayerKind.shape &&
        info.kind != BridgeLayerKind.adjustment) {
      return null;
    }
    final source = CompositionReference(
        internalproject: layer.internalprojectId,
        internalid: layer.internalcompId);
    final start = addCurveTime(row.info.span.startOffset, clip.placeStart);
    return ArtworkEditTarget._(
      host: host,
      source: source,
      owner: row,
      clip: clip,
      entry: BridgeLayerEntry(layer: layer, info: info),
      sourceSettings: source.getSettings(),
      shared: source.compositionUseCount() > 1,
      programmeStart: start,
      programmeOffset: clip.retimed
          ? null
          : addCurveTime(start, clip.sourceIn, subtract: true),
    );
  }
}
