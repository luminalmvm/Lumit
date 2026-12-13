import 'dart:io';
import 'dart:math' show max;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../shell/layer_settings_frb.dart' show newSolidFrb;
import '../state/dock.dart';
import '../state/copies.dart';
import '../state/tools.dart';
import '../widgets/controls.dart';
import 'layer_fold_frb.dart';
import 'template_place.dart' show bringTemplate;
import 'viewer_type.dart' show viewerTypeEditRequest;

const int _insertSeconds = 5;

/// [layer] over five seconds from [frame], with its own clock starting there.
/// A composition too short for it grows, as it does for a clip put past its
/// end.
void _place(CompositionReference comp, LayerReference layer, int frame) {
  final settings = comp.getSettings();
  final (fpsNum, fpsDen) = (settings.fpsNum, settings.fpsDen);
  final frames = (_insertSeconds * fpsNum / max(1, fpsDen)).round();
  final start = timeOfSubframe(frame.toDouble(), fpsNum, fpsDen);
  final end = timeOfSubframe((frame + frames).toDouble(), fpsNum, fpsDen);
  layer.setSpan(
      span: BridgeSpan(inPoint: start, outPoint: end, startOffset: start));
  final length = settings.duration.num / max(1, settings.duration.den);
  if (end.num / end.den <= length) return;
  comp.setSettings(
    settings: BridgeCompSettings(
      name: settings.name,
      width: settings.width,
      height: settings.height,
      fpsNum: fpsNum,
      fpsDen: fpsDen,
      duration: end,
      background: settings.background,
      shutterAngle: settings.shutterAngle,
      motionBlurSamples: settings.motionBlurSamples,
      motionBlurLimit: settings.motionBlurLimit,
    ),
  );
}

Future<void> insertCutGraphic(LumitState app, LumitUiState ui,
    CompositionReference comp, int frame, int? row, BridgeGraphic kind) async {
  final region = ui.activeCutTimeSelection;
  final layers = comp.getLayers();
  final target = row != null && row >= 0 && row < layers.length
      ? layers[row].internallayerId
      : null;
  final title = kind == BridgeGraphic.title;
  final path = ui.workspace.titleTemplate;
  CompositionReference? template;
  if (title && path.isNotEmpty && File(path).existsSync()) {
    template = await bringTemplate(app, path);
    if (template == null || ui.selectedComp != comp) return;
  }
  try {
    final made = comp.cutInsertGraphic(
      graphic: kind,
      name: title ? l10n.menuText : l10n.toolShapeRectangle,
      target: target,
      startFrame: region?.start ?? frame,
      endFrame: region?.end,
      template: template?.internalid,
    );
    app.notifyDocumentChanged();
    ui.model.refresh();
    ui.selectTimelineClip(made.layer, made.clip);
    if (title) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (ui.cutClip.value?.clip == made.clip) {
          focusCopyWords(ui, made.layer, clip: made.clip);
        }
      });
    } else {
      setPanelVisible(ui.split, Panel.effectControls, true);
      ui.frontPanel(Panel.effectControls);
      ui.workspace.touch();
    }
  } catch (_) {
    app.postNotice(title ? l10n.couldNotAddTextLayer : l10n.couldNotAddShapeLayer,
        error: true);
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

void insertSolid(BuildContext context, CompositionReference comp, int frame,
        int? row,
        {required VoidCallback onDone}) =>
    newSolidFrb(
      context: context,
      comp: comp,
      row: row,
      place: (layer) => _place(comp, layer, frame),
      onDone: onDone,
    );

List<Widget> cutInsertRows(
  BuildContext context,
  LumitUiState ui,
  CompositionReference comp, {
  required VoidCallback close,
  required int frame,
  required int? row,
  required VoidCallback onDone,
}) =>
    [
      MenuRow(
        key: const ValueKey('insert-title'),
        onPressed: () {
          close();
          insertCutGraphic(context.read<LumitState>(), ui, comp, frame, row,
              BridgeGraphic.title);
        },
        child: MenuLabel(l10n.insertTitle, action: 'cut.insert.title'),
      ),
      MenuRow(
        key: const ValueKey('insert-rectangle'),
        onPressed: () {
          close();
          insertCutGraphic(context.read<LumitState>(), ui, comp, frame, row,
              BridgeGraphic.rectangle);
        },
        child: MenuLabel(l10n.cutInsertRectangle),
      ),
      MenuRow(
        key: const ValueKey('insert-solid'),
        onPressed: () {
          close();
          insertSolid(context, comp, frame, row, onDone: onDone);
        },
        child: MenuLabel(l10n.insertSolid),
      ),
    ];
