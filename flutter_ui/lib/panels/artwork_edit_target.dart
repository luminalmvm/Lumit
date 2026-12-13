import 'dart:async';
import '../src/rust/api.dart' show BridgeError;
import '../state/layer_edits.dart' show reportEditFailure;
import 'package:flutter/foundation.dart';
import '../src/rust/api/cut/place/timeline.dart' show PlacementClock;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_model.dart';
import '../state/property_changes.dart';
import '../state/timeline_selection.dart';
import 'clip_curve_clock.dart';
import 'artwork_clock.dart';
import 'layer_fold_frb.dart' show clipFoldPrefix;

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
  final PropertyScope scope;
  final ArtworkEditTargets _targets;
  Map<UuidValue, UuidValue> idsFor(LayerReference copy) =>
      _targets.idsFor(selection, layer, copy);
  UuidValue? copiedId(LayerReference copy, UuidValue id) =>
      layer == copy.unbound ? id : idsFor(copy)[id];
  final BridgeRational programmeStart;
  final ArtworkClock clock;
  final PlacementClock _timing;
  final ValueNotifier<int> _sourceFrame;
  ValueListenable<int> get playhead => _sourceFrame;

  ArtworkEditTarget._({
    required ArtworkEditTargets targets,
    required this.host,
    required this.source,
    required this.owner,
    required this.clip,
    required this.entry,
    required this.sourceSettings,
    required this.shared,
    required this.scope,
    required this.programmeStart,
    required this.clock,
    required PlacementClock timing,
  })  : _targets = targets,
        _timing = timing,
        _sourceFrame = ValueNotifier(timing.sourceFrame(frame: targets.programme.value));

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

  int sourceFrame(int frame) => frame == _targets.programme.value
      ? _sourceFrame.value
      : _timing.sourceFrame(frame: frame);

  int? programmeFrame(int frame, int focus) =>
      _timing.programmeFrame(frame: frame, focus: focus);

  Future<void> seek(int frame, void Function(int) apply) async {
    final serial = ++_targets._seek;
    final focus = _targets.programme.value;
    if (clip.retime is! BridgeScalar_Expression) {
      if (programmeFrame(frame, focus) case final at?) apply(at);
      return;
    }
    bool live() => _targets._seek == serial && _targets.programme.value == focus &&
        _targets.held(host, scope.model, selection) == this &&
        scope.model.holds(host, scope.revision!);
    int? offset = 0;
    try {
      while (offset != null && live()) {
        final (at, more) = await _timing.expressionFrame(frame: frame, focus: focus, offset: offset);
        if (at != null && live()) {
          apply(at);
          return;
        }
        offset = more;
      }
    } on BridgeError catch (error) {
      if (live()) reportEditFailure(scope.app, error);
    }
  }

  BridgeScalar onProgrammeClock(BridgeScalar scalar) => clock.project(scalar);

  BridgeScalar onSourceClock(BridgeScalar scalar, BridgeScalar original) =>
      clock.restore(scalar, original);

  bool editMask(UuidValue id, void Function(LayerReference, UuidValue) write) {
    if (!info.masks.any((mask) => mask.id == id)) return false;
    return edit((layer) {
      write(layer, copiedId(layer, id) ?? PropertyChanges.refuse());
    });
  }

  bool edit(void Function(LayerReference) write, {PropertyChanges? changes}) {
    if (changes == null) {
      return PropertyChanges.run(layer, (change) => edit(write, changes: change),
          scope: scope);
    }
    final editable = changes.draft.stageArtwork(
      host: host,
      layer: owner.layer.internallayerId,
      clip: clip.id,
      expected: layer,
    );
    if (editable.content != layer) {
      final previous = _targets._copies[selection];
      changes.onDiscard(() {
        if (previous == null) {
          _targets._copies.remove(selection);
        } else {
          _targets._copies[selection] = previous;
        }
      });
      _targets._copies[selection] = (
        from: layer,
        to: editable.content,
        ids: {for (final (old, copy) in editable.ids) old: copy}
      );
    }
    write(changes.bind(editable.content));
    return true;
  }
}

class ArtworkEditTargets {
  final PropertyScope Function(int) scopeAt;

  int _seek = 0;
  final ValueListenable<int> programme;
  ArtworkEditTargets(this.scopeAt, this.programme);

  void followPlayhead() {
    if (_targets.isEmpty) return;
    final frame = programme.value;
    for (final target in _targets.values.nonNulls.toList(growable: false)) {
      if (frame != programme.value) break;
      target._sourceFrame.value = target._timing.sourceFrame(frame: frame);
    }
  }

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
    if (copy.from == from && copy.to == to.unbound) return copy.ids;
    if (copy.to == from && copy.from == to.unbound) {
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
    final placement = model.placement(pick.clip.toString());
    if (placement == null) return null;
    final (:entry, :clip) = placement;
    final row = entry;
    if (row.layer != pick.layer ||
        (!clip.sourceIsComp && !clip.sourceIsAdjustment) ||
        clip.angle != null) {
      return null;
    }
    final read = host.readArtwork(layer: row.layer.internallayerId,
        clip: clip.id, revision: model.heldRevision);
    if (read == null) return null;
    final content = read.entry;
    final layer = content.layer;
    final source = CompositionReference(
        internalproject: layer.internalprojectId,
        internalid: layer.internalcompId);
    final start = addCurveTime(row.info.span.startOffset, clip.placeStart);
    final clock = ArtworkClock(clip, start, content);
    if (clock.searching) {
      bool live() => model.holds(host, read.revision) &&
          _targets[pick]?.clock == clock;
      scheduleMicrotask(() async {
        try {
          await clock.search(live, () => model.animationReady(host, read.revision));
        } on BridgeError catch (error) {
          if (live()) reportEditFailure(scopeAt(read.revision).app, error);
        }
      });
    }
    return ArtworkEditTarget._(
      targets: this,
      host: host,
      source: source,
      owner: row,
      clip: clip,
      entry: content,
      sourceSettings: read.source,
      timing: read.clock,
      scope: scopeAt(read.revision),
      shared: read.shared,
      programmeStart: start,
      clock: clock,
    );
  }
}
