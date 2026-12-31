import 'dart:async';
import '../src/rust/api.dart' show BridgeError;
import '../state/layer_edits.dart' show reportEditFailure;
import 'package:flutter/foundation.dart';
import '../src/rust/api/cut/place/timeline.dart' show PlacementClock;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import '../state/artwork_address.dart';
import '../state/comp_model.dart';
import '../state/property_changes.dart';
import '../state/timeline_selection.dart';
import 'clip_curve_clock.dart';
import 'artwork_clock.dart';

export '../state/timeline_selection.dart' show ClipSelection;

String? artworkClipIdOf(String path) => ArtworkAddress.clipOf(path);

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
  late final address = ArtworkAddress(selection, layer, _targets.copies.of(layer));

  Map<UuidValue, UuidValue> idsFor(LayerReference copy) =>
      address.members.to(_targets.copies.of(copy));

  UuidValue member(LayerReference copy, UuidValue id) {
    if (layer == copy.unbound) return id;
    return address.members.copied(_targets.copies.of(copy), id) ??
        PropertyChanges.refuse();
  }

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
  (UuidValue, UuidValue) get occurrence => (owner.layer.internallayerId, clip.id);
  LayerReference get layer => entry.layer;
  BridgeLayerInfo get info => entry.info;

  String get propertyRoot => address.root;
  String propertyPath(String layerPath) => address.programme(layerPath);
  String layerPath(String propertyPath) => address.localPath(propertyPath);

  List<String> toLayerPaths(List<String> selection) =>
      selection.map(address.localPath).toList();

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

  BridgeScalar onProgrammeClock(BridgeScalar scalar, {CurvePlacement? placement}) {
    if (placement == null || identical(placement.clip, clip) &&
        placement.entry.info.span.startOffset == owner.info.span.startOffset) {
      return clock.project(scalar);
    }
    return clock.project(scalar, placement: placement);
  }

  BridgeScalar onSourceClock(BridgeScalar scalar, BridgeScalar original) =>
      clock.restore(scalar, original);

  bool editMask(UuidValue id, void Function(LayerReference, UuidValue) write) {
    if (!info.masks.any((mask) => mask.id == id)) return false;
    return edit((layer) {
      write(layer, member(layer, id));
    });
  }

  bool edit(void Function(LayerReference) write, {PropertyChanges? changes}) {
    if (changes == null) {
      return PropertyChanges.run(layer, (change) => edit(write, changes: change),
          scope: scope);
    }
    write(bind(changes));
    return true;
  }

  LayerReference bind(PropertyChanges changes) {
    final editable = changes.draft.stageArtwork(
      host: host,
      layer: owner.layer.internallayerId,
      clip: clip.id,
      expected: layer,
    );
    final copy = editable.content;
    if (copy != layer) {
      _targets.copies.remember(layer.internalprojectId, layer.internalcompId,
          copy.internalcompId, editable.ids);
      changes.onDiscard(() => _targets.copies.discard(copy));
    }
    return changes.bind(copy);
  }
}

class ArtworkEditTargets {
  final PropertyScope Function(int) scopeAt;
  final ArtworkCopies copies = ArtworkCopies();
  int _seek = 0;
  final ValueListenable<int> programme;
  final bool Function(UuidValue) controlsShown;
  ArtworkEditTargets(this.scopeAt, this.programme, this.controlsShown);

  void leaveComposition(CompositionReference? next) {
    _seek++;
    _targets.clear();
    _last = null;
    _revision = null;
    copies.bind(next?.internalproject);
  }

  void followPlayhead() {
    if (_targets.isEmpty) return;
    _releaseHidden();
    final frame = programme.value;
    for (final target in _targets.values.nonNulls.toList(growable: false)) {
      if (frame != programme.value) break;
      target._sourceFrame.value = target._timing.sourceFrame(frame: frame);
    }
  }

  ClipSelection? _last;
  bool _queued = false;

  void _releaseHidden() {
    if (_targets.length < 2) return;
    _targets.removeWhere((pick, _) => pick != _last && !controlsShown(pick.clip));
  }

  (CompositionReference, int?)? _revision;
  final _targets = <ClipSelection, ArtworkEditTarget?>{};
  ArtworkEditTarget? held(
          CompositionReference? host, CompModel model, ClipSelection pick) =>
      _revision == (host, model.heldRevision) ? _targets[pick] : null;

  ArtworkEditTarget? heldClip(CompositionReference? host, CompModel model, String clipId) {
    if (_revision != (host, model.heldRevision)) return null;
    final placement = model.placement(clipId);
    if (placement == null) return null;
    return _targets[(layer:placement.entry.layer,clip:placement.clip.id)];
  }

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
    _last = pick;
    final target = _targets.putIfAbsent(pick, () => _read(host, model, pick));
    if (!_queued && _targets.length > 1) {
      _queued = true;
      scheduleMicrotask(() {
        _queued = false;
        _releaseHidden();
      });
    }
    return target;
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
    final start = clipProgrammeStart(row, clip);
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
