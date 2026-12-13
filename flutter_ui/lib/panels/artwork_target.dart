import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import '../state/dock.dart';
import 'artwork_edit_target.dart';

typedef ViewerClipTarget = ClipSelection;

bool viewerEditsClips(LumitUiState ui) =>
    ui.workspace.activePreset == WorkspacePreset.cut;

ViewerClipTarget? selectedViewerClip(LumitUiState ui) {
  final picked = ui.cutClip.value;
  if (picked == null || ui.timelineClipIds.value.length != 1) return null;
  if (!ui.cutClips.value.contains(picked) ||
      !ui.selectedLayerIds.contains(picked.layer.internallayerId)) {
    return null;
  }
  return picked;
}

bool viewerRowCanMask(LumitUiState ui, UuidValue id) =>
    ui.model.heldLayers
            .where((entry) => entry.layer.internallayerId == id)
            .firstOrNull
            ?.info
            .kind !=
        BridgeLayerKind.sequence;

Set<UuidValue> selectedClipRows(LumitUiState ui) {
  final ids = ui.timelineClipIds.value;
  if (ids.isEmpty) return const {};
  final selection = ui.selectedLayerIds;
  return {
    for (final target in ui.cutClips.value)
      if (selection.contains(target.layer.internallayerId) &&
          ids.contains(target.clip.toString()))
        target.layer.internallayerId,
  };
}

BridgeArtworkSpan artworkSpan(LumitUiState ui, int frame, UuidValue? row) {
  final region = ui.activeCutTimeSelection;
  return BridgeArtworkSpan(
    target: row,
    startFrame: region?.start ?? frame,
    endFrame: region?.end,
  );
}

BridgeArtworkSpan? viewerArtworkSpan(LumitUiState ui) {
  if (!viewerEditsClips(ui)) return null;
  final layer = ui.selectedLayer.value;
  final entry = layer == null ? null : ui.model.byId(layer.internallayerId);
  final pictureRow = entry?.info.kind == BridgeLayerKind.sequence;
  return artworkSpan(
      ui, ui.playheadFrame.value, pictureRow ? layer?.internallayerId : null);
}

void selectArtwork(LumitUiState ui, BridgeArtworkPlacement made) {
  ui.model.refresh();
  if (made.clip case final clip?) {
    ui.selectTimelineClip(made.row, clip);
  } else {
    ui.setSelection([made.content]);
  }
}

LayerReference? openArtworkContents(
    LumitUiState ui, CompositionReference host, ViewerClipTarget placement) {
  final id = placement.layer.internallayerId;
  final content = host.editArtworkLayer(layer: id, clip: placement.clip);
  if (content == null) return null;
  final source = CompositionReference(
    internalproject: content.internalprojectId,
    internalid: content.internalcompId,
  );
  ui.openTimelineSource(host, placement.layer, placement.clip, source);
  ui.setSelection([content]);
  return content;
}
