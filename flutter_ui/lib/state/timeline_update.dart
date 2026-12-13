import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/composition/timeline_model.dart';

BridgeCompModel mergeTimelineRead(
    BridgeCompModel? held, BridgeTimelineRead update) {
  final next = update.model;
  final changes = update.changes;
  if (changes == null) return next;
  if (held == null || changes.length != next.layers.length) {
    throw StateError('Inconsistent timeline update');
  }
  final layers = List<BridgeLayerEntry>.of(held.layers);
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
