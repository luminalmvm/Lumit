import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/tools.dart';
import '../widgets/controls.dart';
import 'artwork_target.dart';
import 'cut_insert.dart' show openTypeEdit;

class ViewerClipTools extends StatelessWidget {
  final CompositionReference comp;
  final LumitUiState ui;
  final VoidCallback onChanged;
  final bool nativeTransform;

  const ViewerClipTools(
      {super.key,
      required this.comp,
      required this.ui,
      required this.onChanged,
      this.nativeTransform = false});

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: Listenable.merge(
            [ui.cutClip, ui.cutClips, ui.timelineClipIds, ui.model, ui.tools, ui.workspace]),
        builder: (context, _) {
          if (!viewerEditsClips(ui)) return const SizedBox.shrink();
          final group = ui.tools.tool.group;
          if (nativeTransform && (group == ToolGroup.paint || group == ToolGroup.puppet)) {
            return const SizedBox.shrink();
          }
          if (!const {
                ToolGroup.shape,
                ToolGroup.pen,
                ToolGroup.type,
                ToolGroup.paint,
                ToolGroup.roto,
                ToolGroup.puppet,
              }.contains(group)) {
            return const SizedBox.shrink();
          }
          final target = selectedViewerClip(ui);
          if (target == null) return const SizedBox.shrink();
          final row = ui.model.heldCutLayers
              .where((row) => row.layer == target.layer)
              .firstOrNull;
          final clip = row?.info.clips
              .where((clip) => clip.id == target.clip)
              .firstOrNull;
          if (clip == null ||
              clip.sourceIsAdjustment ||
              clip.angle != null ||
              row?.info.switches.locked == true ||
              (group == ToolGroup.roto && !clip.sourceIsComp) ||
              clip.solid != null ||
              (group == ToolGroup.type && !clip.sourceIsComp)) {
            return const SizedBox.shrink();
          }
          return HouseButton(
            small: true,
            onPressed: () => _open(context, target, clip, group),
            child: Text(clip.sourceIsComp
                    ? l10n.cutEditClipContents
                    : l10n.cutNewCompositionFromClip),
          );
        },
      );

  void _open(BuildContext context, ViewerClipTarget target, BridgeClip clip,
      ToolGroup group) {
    try {
      final artwork = openArtworkContents(ui, comp, target);
      if (artwork != null) {
        onChanged();
        if (group == ToolGroup.type && artwork.getText() != null) {
          openTypeEdit(ui, artwork);
        }
        return;
      }
      final source = comp.cutClipToComposition(clip: clip.id);
      if (source == null) return;
      ui.openTimelineSource(comp, target.layer, target.clip, source);
      final layer = source.getLayers().singleOrNull;
      if (layer != null) ui.setSelection([layer]);
      if (!clip.sourceIsComp) onChanged();
    } catch (error) {
      context
          .read<LumitState>()
          .postNotice(l10n.editFailed, error: true, cause: error);
    }
  }
}
