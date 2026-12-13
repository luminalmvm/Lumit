import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart' show Widget;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:uuid/uuid.dart';

import 'artwork_edit_target.dart';
import 'fx_key_strip.dart';
import 'shape_entries.dart';

class ClipArtworkBinding {
  final ArtworkEditTarget placement;
  final ValueListenable<int> playhead;
  final LumitUiState ui;
  BridgeTextDocument? get text => info.textSource;

  const ClipArtworkBinding({
    required this.placement,
    required this.playhead,
    required this.ui,
  });

  factory ClipArtworkBinding.read(
          LumitUiState ui, ArtworkEditTarget placement) =>
      ClipArtworkBinding(
        placement: placement,
        ui: ui,
        playhead: placement.playhead,
      );

  CompositionReference get host => placement.host;
  CompositionReference get source => placement.source;
  LayerReference get layer => placement.layer;
  ClipSelection get target => placement.selection;
  BridgeLayerInfo get info => placement.info;
  bool get shared => placement.shared;
  bool get canSeek =>
      !placement.clip.retimed ||
      placement.clip.endFrame > placement.clip.startFrame;
  String keyOf(String row) => 'artwork-$row';

  void seek(int frame) {
    placement.seek(frame, ui.scrubTo);
  }

  void edit(void Function(LayerReference) write) {
    if (ui.selectedComp == host) placement.edit(write);
  }

  void editToolItem(
      UuidValue id, void Function(LayerReference, UuidValue) write) {
    edit((layer) => write(layer, placement.member(layer, id)));
  }

  void editShapeContents(
      List<BridgeShapeEntry> Function(List<BridgeShapeEntry>) change,
      {BridgeRational? at}) {
    edit((content) {
      final entries = content.getShapeContents();
      final ids = placement.idsFor(content);
      final original = withShapeIds(entries, {
        for (final pair in ids.entries) pair.value: pair.key,
      });
      content.setShapeContents(
          contents: withShapeIds(change(original), ids), at: at);
    });
  }

  void editShapeEntry(
          UuidValue id, void Function(LayerReference, UuidValue) write) =>
      editToolItem(id, write);

  Widget? lane(String key, List<BridgeScalar> scalars,
      ValueChanged<List<BridgeScalar>> write) {
    if (!canSeek) return null;
    return FxKeyLane(
      rowKey: keyOf(key),
      scalars: scalars.map(placement.onProgrammeClock).toList(),
      onWrite: (next) => write([
        for (final (i, s) in next.indexed)
          placement.onSourceClock(s, scalars[i])
      ]),
    );
  }
}
