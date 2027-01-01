import 'dart:io';

import 'insert_footage.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/connections.dart' show mayOpen;
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/layer_settings_frb.dart' show chooseSolidFrb;
import '../state/dock.dart';
import '../state/layer_edits.dart' show reportEditFailure;
import '../state/copies.dart';
import '../state/tools.dart';
import '../widgets/controls.dart';
import 'artwork_target.dart';
import 'template_place.dart' show bringTemplate;
import 'viewer_type.dart' show viewerTypeEditRequest;

UuidValue? _targetTrack(LumitUiState ui, int? row) {
  final layers = ui.model.layers;
  return row != null && row >= 0 && row < layers.length
      ? layers[row].layer.internallayerId
      : null;
}

Future<void> insertCutGraphic(LumitState app, LumitUiState ui,
    CompositionReference comp, int frame, int? row, BridgeArtwork artwork,
    {bool startTyping = false}) async {
  final region = ui.activeCutTimeSelection;
  final target = _targetTrack(ui, row);
  final title = artwork is BridgeArtwork_Title;
  final path = ui.workspace.titleTemplate;
  CompositionReference? template;
  if (title && !startTyping && path.isNotEmpty &&
      mayOpen(path: path) && File(path).existsSync()) {
    template = await bringTemplate(app, path);
    if (template == null || ui.selectedComp != comp) return;
  }
  try {
    if (template == null) {
      final made = comp.createArtwork(
        artwork: artwork,
        span: artworkSpan(ui, frame, target),
      );
      app.notifyDocumentChanged();
      selectArtwork(ui, made);
      if (startTyping) {
        if (region != null && (frame < region.start || frame >= region.end)) {
          ui.scrubTo(region.start);
        }
        openTypeEdit(ui, made.content);
      }
      final panel = title ? Panel.text : Panel.effectControls;
      setPanelVisible(ui.split, panel, true);
      ui.frontPanel(panel);
      ui.panelsChanged();
      return;
    }
    final made = comp.cutInsertTemplate(
      span: artworkSpan(ui, frame, target),
      template: template.internalid,
    );
    app.notifyDocumentChanged();
    ui.model.refresh();
    ui.selectTimelineClip(made.layer, made.clip);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (ui.cutClip.value?.clip == made.clip) {
        focusCopyWords(ui, made.layer, clip: made.clip);
      }
    });
  } on BridgeError catch (error) {
    if (template != null) {
      reportEditFailure(app, error);
      return;
    }
    app.postNotice(title ? l10n.couldNotAddTextLayer : l10n.couldNotAddShapeLayer,
        error: true, cause: error);
  }
}

/// Open [layer]'s words for typing in the Viewer, all of them picked, so a
/// first key replaces them.
void openTypeEdit(LumitUiState ui, LayerReference layer) {
  // The Viewer has to have the layer's box before it can open it, and it reads
  // the request as the Type tool arrives, so a Type tool already in hand is
  // put down first.
  final tools = ui.tools;
  if (tools.tool == ToolMode.typeHorizontal) tools.select(ToolMode.select);
  WidgetsBinding.instance.addPostFrameCallback((_) {
    viewerTypeEditRequest = (view: null, layer: layer, at: null);
    tools.select(ToolMode.typeHorizontal);
    WidgetsBinding.instance
        .addPostFrameCallback((_) => viewerTypeEditRequest = null);
  });
}

Future<void> insertSolid(BuildContext context, CompositionReference comp, int frame, int? row) async {
  final app = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  final region = ui.activeCutTimeSelection;
  final target = _targetTrack(ui, row);
  final definition = await chooseSolidFrb(context, comp);
  if (!context.mounted || ui.selectedComp != comp || definition == null) return;
  try {
    final made = comp.cutInsertSolid(definition: definition, target: target,
        startFrame: region?.start ?? frame, endFrame: region?.end);
    app.notifyDocumentChanged();
    ui.model.refresh();
    ui.selectTimelineClip(made.layer, made.clip);
  } catch (error) {
    app.postNotice(l10n.couldNotInsertSolidClip, error: true, cause: error);
  }
}

void insertAdjustmentClip(LumitState app, LumitUiState ui,
    CompositionReference comp, int frame, int? row) {
  final region = ui.activeCutTimeSelection;
  final target = _targetTrack(ui, row);
  try {
    final made = comp.cutInsertAdjustment(
        target: target, startFrame: region?.start ?? frame, endFrame: region?.end);
    app.notifyDocumentChanged();
    ui.model.refresh();
    ui.selectTimelineClip(made.layer, made.clip);
  } catch (error) {
    app.postNotice(l10n.couldNotInsertAdjustmentClip, error: true, cause: error);
  }
}

List<Widget> cutInsertRows(
  BuildContext context,
  LumitUiState ui,
  CompositionReference comp, {
  required VoidCallback close,
  required int frame,
  required int? row,
  LayerReference? track,
  bool soundTrack=false,
}) =>
    [
      MenuRow(
        key: const ValueKey('insert-footage'),
        onPressed: () {
          close();
          insertFootage(context, ui, comp,
              frame: frame,
              cut: true,
              row: row,
              track: track,
              soundTrack: soundTrack);
        },
        child: MenuLabel(l10n.insertFootage),
      ),
      MenuRow(
        key: const ValueKey('insert-title'),
        onPressed: () {
          close();
          insertCutGraphic(context.read<LumitState>(), ui, comp, frame, row,
              BridgeArtwork.title(name: l10n.menuText));
        },
        child: MenuLabel(l10n.insertTitle, action: 'cut.insert.title'),
      ),
      MenuRow(
        key: const ValueKey('insert-rectangle'),
        onPressed: () {
          close();
          insertCutGraphic(context.read<LumitState>(), ui, comp, frame, row,
              BridgeArtwork.rectangle(name: l10n.toolShapeRectangle));
        },
        child: MenuLabel(l10n.cutInsertRectangle),
      ),
      MenuRow(
        key: const ValueKey('insert-adjustment-clip'),
        onPressed: () {
          close();
          insertAdjustmentClip(context.read<LumitState>(), ui, comp, frame, row);
        },
        child: MenuLabel(l10n.insertAdjustmentClip),
      ),
      MenuRow(
        key: const ValueKey('insert-solid'),
        onPressed: () {
          close();
          insertSolid(context, comp, frame, row);
        },
        child: MenuLabel(l10n.insertSolid),
      ),
    ];
