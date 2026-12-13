import 'package:uuid/uuid.dart';

import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'timeline_selection.dart';
import 'package:lumit_flutter/src/rust/api/composition/timeline_model.dart';

BridgeLayerEntry timelineLayer(BridgeLayerEntry layer) => layer.cutInfo == null
    ? layer
    : BridgeLayerEntry(layer: layer.layer, info: layer.cutInfo!);

BridgeCompModel mergeTimelineRead(
    BridgeCompModel? held, BridgeTimelineRead update) {
  final next = update.model;
  final changes = update.changes;
  if (changes == null) return next;
  if (held == null || changes.length != next.layers.length) {
    throw StateError('Inconsistent timeline update');
  }
  final layers =
      changes.isEmpty ? held.layers : List<BridgeLayerEntry>.of(held.layers);
  for (var i = 0; i < changes.length; i++) {
    final change = changes[i];
    final entry = next.layers[i];
    final previous = layers[change.index];
    final old = previous.info.clips;
    final clips = entry.info.clips;
    final end = change.start + change.removed;
    if (entry.layer != previous.layer ||
        end > old.length ||
        old.length - change.removed + clips.length != change.total) {
      throw StateError('Inconsistent clip update');
    }
    clips.insertAll(0, old.take(change.start));
    clips.addAll(old.skip(end));
    layers[change.index] = entry;
  }
  return BridgeCompModel(
      durationFrames: next.durationFrames,
      startFrame: next.startFrame,
      fps: next.fps,
      fpsNum: next.fpsNum,
      fpsDen: next.fpsDen,
      motionBlurEnabled: next.motionBlurEnabled,
      background: next.background,
      isNodeGraph: next.isNodeGraph,
      graphBoxes: next.graphBoxes,
      layers: layers,
      groups: next.groups);
}

class ClipLinks {
  final _groups = <Object, Set<String>>{};
  final _memberships = <String, List<Object>>{};

  void add(String id, Object key) {
    if ((_groups[key] ??= {}).add(id)) (_memberships[id] ??= []).add(key);
  }

  void remove(String id) {
    for (final key in _memberships.remove(id) ?? const []) {
      final group = _groups[key]!..remove(id);
      if (group.isEmpty) _groups.remove(key);
    }
  }

  bool contains(String id) => _memberships.containsKey(id);

  Set<String> expand(Iterable<String> ids, {bool Function(String)? visible}) {
    final result = <String>{};
    final firstHop = <Object>{};
    final secondHop = <Object>{};
    for (final id in ids) {
      result.add(id);
      for (final key in _memberships[id] ?? const []) {
        if (!firstHop.add(key)) continue;
        for (final peer in _groups[key]!) {
          if (visible != null && !visible(peer)) continue;
          for (final group in _memberships[peer]!) {
            if (!secondHop.add(group)) continue;
            final members = _groups[group]!;
            result.addAll(visible == null ? members : members.where(visible));
          }
        }
      }
    }
    return result;
  }
}

class TimelinePlacements {
  TimelinePlacements(this._layers) {
    for (final (row, entry) in _layers.indexed) {
      _add(row, entry.info.clips);
    }
  }

  List<BridgeLayerEntry> _layers;
  final _locations = <String, (int, BridgeClip)>{};
  final _audible = <UuidValue, Set<String>>{};
  final links = ClipLinks();

  TimelinePlacement? operator [](String id) {
    final found = _locations[id];
    return found == null ? null : (entry: _layers[found.$1], clip: found.$2);
  }

  Set<String> soundOnPicture(Set<UuidValue> sources) => sources.isEmpty
      ? const {}
      : {for (final source in sources) ...?_audible[source]};

  void _add(int row, Iterable<BridgeClip> clips) {
    final picture = _layers[row].info.kind == BridgeLayerKind.sequence;
    for (final clip in clips) {
      final id = clip.id.toString();
      _locations[id] = (row, clip);
      if (clip.link case final link?) links.add(id, (false, link));
      if (clip.group case final group?) links.add(id, (true, group));
      if (picture && clip.audible) (_audible[clip.source] ??= {}).add(id);
    }
  }

  void update(List<BridgeLayerEntry> layers, List<BridgeClipChange> changes,
      {required bool Function(int row) projected}) {
    final before = _layers;
    for (final change in changes) {
      final old = before[change.index].info.clips;
      final removed = projected(change.index)
          ? old
          : old.getRange(change.start, change.start + change.removed);
      for (final clip in removed) {
        final id = clip.id.toString();
        _locations.remove(id);
        links.remove(id);
        final owners = _audible[clip.source];
        if (owners != null && owners.remove(id) && owners.isEmpty) {
          _audible.remove(clip.source);
        }
      }
    }
    _layers = layers;
    for (final change in changes) {
      final clips = layers[change.index].info.clips;
      if (projected(change.index)) {
        _add(change.index, clips);
        continue;
      }
      final added = clips.length -
          before[change.index].info.clips.length +
          change.removed;
      _add(change.index, clips.getRange(change.start, change.start + added));
    }
  }
}
