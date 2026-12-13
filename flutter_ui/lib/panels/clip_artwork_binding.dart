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
  final BridgeTextDocument? text;

  const ClipArtworkBinding({
    required this.placement,
    required this.playhead,
    required this.ui,
    required this.text,
  });

  factory ClipArtworkBinding.read(LumitUiState ui, ArtworkEditTarget placement) =>
      ClipArtworkBinding(
        placement: placement,
        ui: ui,
        text: placement.info.kind == BridgeLayerKind.text ? placement.layer.getText() : null,
        playhead: _ArtworkPlayhead(ui.playheadFrame, placement.sourceFrame),
      );

  CompositionReference get host => placement.host;
  CompositionReference get source => placement.source;
  LayerReference get layer => placement.layer;
  ClipSelection get target => placement.selection;
  BridgeLayerInfo get info => placement.info;
  bool get shared => placement.shared;
  bool get canSeek => placement.programmeOffset != null;
  String keyOf(String row) => 'artwork-$row';

  Map<String, String> propertyIdsFrom(ClipArtworkBinding previous) => {
    previous.layer.internallayerId: layer.internallayerId,
    ...shapeIdsBetween(previous.info.shapeContents, info.shapeContents),
    ...artworkMaskIds(previous.info.masks, info.masks),
    ...artworkToolIds(previous.info, info),
  }.map((from, to) => MapEntry(from.toString(), to.toString()));

  void followSourceCopy(ClipArtworkBinding previous) {
    final ids = propertyIdsFrom(previous);
    final prefix = '${placement.propertyRoot}/';
    String remap(String path) => path.startsWith(prefix)
        ? path.split('/').map((part) => ids[part] ?? part).join('/')
        : path;
    final open = ui.folds.timelineOpen;
    final paths = open.where((path) => path.startsWith(prefix)).toList();
    open
      ..removeAll(paths)
      ..addAll(paths.map(remap));
    if (ui.cutClip.value == target) {
      final selected = ui.selectedProperties;
      final remapped = selected.value.map(remap).toList();
      if (!listEquals(remapped, selected.value)) selected.value = remapped;
    }
  }

  void seek(int frame) {
    if (placement.programmeFrame(frame) case final programme?) {
      ui.scrubTo(programme);
    }
  }

  void edit(void Function(LayerReference) write) {
    if (ui.selectedComp == host) placement.edit(write);
  }

  void editToolItem(UuidValue id,
      void Function(LayerReference, UuidValue) write) {
    edit((layer) {
      if (layer == this.layer) {
        write(layer, id);
      } else if (artworkToolIds(info, layer.getInfo())[id] case final next?) {
        write(layer, next);
      }
    });
  }

  void editShapeContents(
      List<BridgeShapeEntry> Function(List<BridgeShapeEntry>) change,
      {BridgeRational? at}) {
    final before = layer.getShapeContents();
    edit((content) {
      final entries = content.getShapeContents();
      final ids = shapeIdsBetween(before, entries);
      final original = withShapeIds(entries, {
        for (final pair in ids.entries) pair.value: pair.key,
      });
      content.setShapeContents(contents: withShapeIds(change(original), ids), at: at);
    });
  }

  void editShapeEntry(UuidValue id,
      void Function(LayerReference, UuidValue) write) {
    final before = layer.getShapeContents();
    edit((content) {
      final ids = shapeIdsBetween(before, content.getShapeContents());
      if (ids[id] case final next?) write(content, next);
    });
  }

  Widget? lane(String key, List<BridgeScalar> scalars,
      ValueChanged<List<BridgeScalar>> write) {
    if (!canSeek) return null;
    return FxKeyLane(
      rowKey: keyOf(key),
      scalars: scalars.map(placement.onProgrammeClock).toList(),
      onWrite: (next) => write(next.map(placement.onSourceClock).toList()),
    );
  }
}

class _ArtworkPlayhead implements ValueListenable<int> {
  final ValueListenable<int> programme;
  final int Function(int) map;
  int? _programmeFrame;
  int _sourceFrame = 0;

  _ArtworkPlayhead(this.programme, this.map);

  @override
  int get value {
    final frame = programme.value;
    if (_programmeFrame != frame) {
      _programmeFrame = frame;
      try {
        _sourceFrame = map(frame);
      } catch (_) {}
    }
    return _sourceFrame;
  }

  @override
  void addListener(VoidCallback listener) => programme.addListener(listener);

  @override
  void removeListener(VoidCallback listener) =>
      programme.removeListener(listener);
}
