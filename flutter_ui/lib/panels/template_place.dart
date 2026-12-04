
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/template/library.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show newLayerRow;
import '../shell/settings_account.dart' show askBefore;
import '../state/dock.dart';
import '../state/template_library.dart';
import 'layer_fold_frb.dart' show startLayersAt;

/// Bring the library template at [path] into the open project, filed in the
/// Graphics templates folder, and answer its composition. A project that has
/// that version already answers the one it has.
Future<CompositionReference?> bringTemplate(LumitState app, String path) async {
  final project = app.project;
  if (project == null) return null;
  if (!File(path).existsSync()) {
    app.postNotice(l10n.templateGone, error: true);
    return null;
  }
  try {
    return await project.placeTemplate(
        path: path, folder: l10n.templatesFolder);
  } catch (_) {
    app.postNotice(l10n.templatePlaceFailed, error: true);
    return null;
  }
}

Future<void> openTemplate(LumitState app, LumitUiState ui, String path) async {
  final comp = await bringTemplate(app, path);
  if (comp == null) return;
  app.notifyDocumentChanged();
  ui.setSelectedComp(comp);
}

/// The template at [path] as a Precomp layer in [comp] at [row], as a
/// composition dropped on the Timeline lands. With [atFrame] its first frame
/// is there. One undo step, and the new copy is selected.
Future<void> placeTemplateInTimeline(LumitState app, LumitUiState ui,
    CompositionReference comp, String path,
    {int? row, int? atFrame}) async {
  final project = app.project;
  if (project == null) return;
  LayerReference? made;
  project.beginUndoGroup();
  try {
    final template = await bringTemplate(app, path);
    if (template == null) return;
    final layer = comp.addPrecompLayer(comp: template, row: row);
    made = layer;
    if (atFrame != null) startLayersAt(comp, [layer], atFrame);
  } catch (_) {
    // A composition cannot place itself. The engine refuses and nothing is
    // placed.
  } finally {
    project.endUndoGroup();
  }
  app.notifyDocumentChanged();
  ui.model.refresh();
  if (made case final layer?) ui.setSelection([layer]);
}

/// The template at [path] as one clip in [comp] at [frame], on [target] or a
/// new track, as a composition dropped on the Cut timeline lands. Answers it, or null when
/// nothing was placed.
Future<({LayerReference layer, UuidValue clip})?> placeTemplateInCut(
    LumitState app, LumitUiState ui, CompositionReference comp, String path,
    {LayerReference? target, required int frame}) async {
  final project = app.project;
  if (project == null) return null;
  var result = BridgeCutResult.nothing;
  ({LayerReference layer, UuidValue clip})? made;
  project.beginUndoGroup();
  try {
    final template = await bringTemplate(app, path);
    if (template == null) return null;
    final before = {
      for (final clip in target?.getClips() ?? const <BridgeClip>[]) clip.id,
    };
    result = comp.cutPlaceComp(target: target, comp: template, atFrame: frame);
    if (result == BridgeCutResult.done) {
      final layer = target ?? comp.getLayers().first;
      final clip = layer
          .getClips()
          .where((c) => !before.contains(c.id))
          .firstOrNull;
      if (clip != null) {
        made = (layer: layer, clip: clip.id);

      }
    }
  } catch (_) {
  } finally {
    project.endUndoGroup();
  }
  ui.reportCut(result);
  if (result != BridgeCutResult.done) return null;
  app.notifyDocumentChanged();
  ui.model.refresh();
  if (made case final picked?) {
    ui.selectTimelineClip(picked.layer, picked.clip);
  }
  return made;
}

/// The picture track a template placed at the playhead in the Cut timeline
/// goes on: the picked clip's, else the selected layer when it is one. Null
/// makes a new track.
LayerReference? _pictureTrack(LumitUiState ui) {
  final picked = ui.cutClip.value?.layer ?? ui.selectedLayer.value;
  if (picked == null) return null;
  final entry = ui.model.byId(picked.internallayerId);
  return entry?.info.kind == BridgeLayerKind.sequence ? picked : null;
}

/// Double-click, `Enter` or **Place** on a tile: at the playhead, in
/// whichever of the Timeline and the Cut timeline had the keys last.
Future<void> placeTemplateAtPlayhead(
    LumitState app, LumitUiState ui, String path) async {
  final comp = ui.selectedComp;
  if (comp == null) {
    app.postNotice(l10n.selectACompositionFirst);
    return;
  }
  final frame = ui.playheadFrame.value;
  if (TemplateUpdates.of(app, ui).lastTimeline == Panel.cutTimeline) {
    await placeTemplateInCut(app, ui, comp, path,
        target: _pictureTrack(ui), frame: frame);
  } else {
    await placeTemplateInTimeline(app, ui, comp, path,
        row: newLayerRow(ui, comp), atFrame: frame);
  }
}

String _stem(String path) {
  final name = path.split(RegExp(r'[/\\]')).last;
  final dot = name.lastIndexOf('.');
  return dot <= 0 ? name : name.substring(0, dot);
}

/// Put each `.lumt` in [paths] into the library, asking first before one
/// takes the place of another template of its name. Each one added is said
/// on the status line.
Future<void> installTemplateFiles(BuildContext context, LumitState app,
    LumitUiState ui, Iterable<String> paths) async {
  for (final path in paths) {
    final name = _stem(path);
    String? at;
    try {
      at = await installTemplate(path: path, replace: false);
      if (at == null) {
        if (!context.mounted) return;
        if (!await askBefore(context, l10n.templateReplace(name),
            l10n.gradeLookReplaceYes)) {
          continue;
        }
        at = await installTemplate(path: path, replace: true);
      }
    } catch (_) {
      app.postNotice(l10n.templateNotAdded(name), error: true);
      continue;
    }
    if (at == null) continue;
    ui.presetsChanged.value++;
    final added = listTemplates().where((t) => t.path == at).firstOrNull;
    app.postNotice(l10n.templateAdded(added?.name ?? name));
  }
}
