import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_model.dart';
import '../state/timeline_selection.dart';
import 'clip_curve_clock.dart';
import 'artwork_clock.dart';
import 'layer_fold_frb.dart' show asOneUndoStep, clipFoldPrefix;

export '../state/timeline_selection.dart' show ClipSelection;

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
  final ArtworkEditTargets _targets;
  Map<UuidValue, UuidValue> idsFor(LayerReference copy) =>
      _targets.idsFor(selection, layer, copy);
  UuidValue? copiedId(LayerReference copy, UuidValue id) =>
      layer == copy ? id : idsFor(copy)[id];
  final BridgeRational programmeStart;
  final ArtworkClock clock;
  (int, int)? _sourceFrame;

  ArtworkEditTarget._({
    required ArtworkEditTargets targets,
    required this.host,
    required this.source,
    required this.owner,
    required this.clip,
    required this.entry,
    required this.sourceSettings,
    required this.shared,
    required this.programmeStart,
    required this.clock,
  }) : _targets = targets;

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

  int? programmeFrame(int frame, int focus) {
    final time = clock.nearest(
        source.timeOfFrame(frame: frame), host.timeOfFrame(frame: focus));
    if (time == null) return null;
    return host
        .frameAtTime(time: time)
        .clamp(clip.startFrame, clip.endFrame - 1);
  }

  BridgeScalar onProgrammeClock(BridgeScalar scalar) => clock.project(scalar);

  BridgeScalar onSourceClock(BridgeScalar scalar, BridgeScalar original) =>
      clock.restore(scalar, original);

  bool editMask(UuidValue id, void Function(LayerReference, UuidValue) write) {
    if (!info.masks.any((mask) => mask.id == id)) return false;
    return edit((layer) {
      if (copiedId(layer, id) case final next?) write(layer, next);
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
      final editable = host.prepareArtworkEdit(
          layer: owner.layer.internallayerId, clip: clip.id);
      if (editable == null) return;
      if (editable.content != layer) {
        _targets._copies[selection] = (
          from: layer,
          to: editable.content,
          ids: {
            for (final (old, copy) in editable.ids) old: copy,
          }
        );
      }
      write(editable.content);
      changed = true;
    });
    return changed;
  }
}

class ArtworkEditTargets {
  final _copies = <ClipSelection,
      ({
    LayerReference from,
    LayerReference to,
    Map<UuidValue, UuidValue> ids,
  })>{};

  Map<UuidValue, UuidValue> idsFor(
      ClipSelection pick, LayerReference from, LayerReference to) {
    final copy = _copies[pick];
    if (copy == null) return const {};
    if (copy.from == from && copy.to == to) return copy.ids;
    if (copy.to == from && copy.from == to) {
      return {for (final e in copy.ids.entries) e.value: e.key};
    }
    return const {};
  }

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
      if (_revision?.$1 != host) _copies.clear();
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
    final content = BridgeLayerEntry(layer: layer, info: info);
    return ArtworkEditTarget._(
      targets: this,
      host: host,
      source: source,
      owner: row,
      clip: clip,
      entry: content,
      sourceSettings: source.getSettings(),
      shared: source.compositionUseCount() > 1,
      programmeStart: start,
      clock: ArtworkClock(row.layer, clip, start, content),
    );
  }
}
