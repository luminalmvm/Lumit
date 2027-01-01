import 'dart:async';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:lumit_flutter/src/rust/api/cut/fold/decompose.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/connections.dart' show mayOpen;
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/template/library.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/settings_account.dart' show askBefore;
import '../state/drag_payloads.dart';
import '../state/effect_target.dart';
import 'artwork_target.dart' show viewerEditsClips;
import 'place_items.dart';

/// Bring the library template at [path] into the open project, filed in the
/// Graphics templates folder, and answer its composition. A project that has
/// that version already answers the one it has.
Future<CompositionReference?> bringTemplate(LumitState app, String path) async {
  final project = app.project;
  if (project == null) return null;
  if (!mayOpen(path: path) || !await File(path).exists()) {
    app.postNotice(l10n.templateGone, error: true);
    return null;
  }
  try {
    if (app.project != project) return null;
    final placed = await project.placeTemplate(
        path: path, folder: l10n.templatesFolder);
    unawaited(app.offerConnections());
    return placed;
  } catch (error) {
    app.postNotice(l10n.templatePlaceFailed, error: true, cause: error);
    return null;
  }
}

bool unpackDrop(Object data) =>
    HardwareKeyboard.instance.isAltPressed &&
    switch (data) {
      NodeGraphDragData() => false,
      CompDragData(:final items) => items.length <= 1,
      TemplateDragData(:final unpackable) => unpackable,
      _ => false,
    };

typedef _Location = ({int frame, UuidValue? track});

class _UnpackSession {
  final CompositionReference comp;
  final Object data;
  final Future<UnpackDrag?> source;
  _Location? location;
  Future<void>? running;

  _UnpackSession(this.comp, this.data, _Location at)
      : source = comp.prepareUnpack(
            action: switch (data) {
          CompDragData(:final comp) => BridgeUnpack.project(
              composition: comp.internalid, frame: at.frame, track: at.track),
          TemplateDragData(:final path) =>
            BridgeUnpack.library_(path: path, frame: at.frame, track: at.track),
          _ => throw ArgumentError.value(data),
        });

  Future<void> close() async {
    location = null;
    await running;
    try {
      (await source)?.dispose();
    } catch (_) {}
  }
}

class UnpackPreview extends ValueNotifier<List<BridgeUnpackRow>> {
  UnpackPreview() : super(const []);
  _UnpackSession? _session;
  void Function(List<BridgeUnpackRow>)? _reserve;

  _UnpackSession _open(CompositionReference target, Object data, _Location at) {
    final current = _session;
    if (current != null && current.comp == target && current.data == data) {
      return current;
    }
    clear();
    return _session = _UnpackSession(target, data, at);
  }

  void show(CompositionReference target, Object data, int frame,
      UuidValue? track, void Function(List<BridgeUnpackRow>) reserve) {
    final at = (frame: frame, track: track);
    final session = _open(target, data, at);
    _reserve = reserve;
    if (session.location == at) return;
    if (session.location?.track != track) value = const [];
    session.location = at;
    session.running ??= _preview(session);
  }

  Future<void> _preview(_UnpackSession session) async {
    try {
      final drag = await session.source;
      if (drag == null) return;
      while (session.location != null) {
        final at = session.location!;
        final rows = await drag.landings(frame: at.frame, track: at.track);
        if (session.location == at) {
          _reserve?.call(rows);
          value = rows;
          break;
        }
      }
    } catch (_) {
      if (_session == session) {
        _reserve?.call(const []);
        value = const [];
      }
    } finally {
      session.running = null;
    }
  }

  Future<void> drop(
      LumitState app,
      LumitUiState ui,
      CompositionReference target,
      Object data,
      int frame,
      UuidValue? track) async {
    final session = _open(target, data, (frame: frame, track: track));
    _session = null;
    _reserve = null;
    session.location = null;
    value = const [];
    try {
      await _unpack(app, ui, target, () async {
        await session.running;
        final drag = await session.source;
        if (drag == null) return BridgeCutResult.nestingLoop;
        if (ui.selectedComp != target) return BridgeCutResult.stale;
        return drag.placeAt(frame: frame, track: track);
      });
    } finally {
      await session.close();
    }
  }

  void clear() {
    _reserve?.call(const []);
    _reserve = null;
    _session?.close();
    _session = null;
    value = const [];
  }

  @override
  void dispose() {
    _session?.close();
    _session = null;
    super.dispose();
  }
}

Future<void> decomposeInPlace(LumitState app, LumitUiState ui,
        CompositionReference target, LayerReference layer, [UuidValue? clip]) =>
    _unpack(
        app,
        ui,
        target,
        () => target.unpackComposition(
            action: clip == null
                ? BridgeUnpack.layer(layer: layer.internallayerId)
                : BridgeUnpack.clip(clip: clip)));

Future<void> _unpack(
    LumitState app,
    LumitUiState ui,
    CompositionReference target,
    Future<BridgeCutResult> Function() commit) async {
  if (ui.selectedComp != target) return;
  final project = app.project;
  final before = {
    for (final e in ui.model.layers) e.layer.internallayerId: e.info.clips,
  };
  try {
    final result = await commit();
    if (app.project != project) return;
    if (result != BridgeCutResult.done) {
      ui.reportCut(result);
      return;
    }
    app.notifyDocumentChanged();
    if (ui.selectedComp != target) return;
    ui.model.refresh();
    final layers = <LayerReference>[];
    final placed = <String>{};
    for (final entry in ui.model.layers) {
      final previous = before[entry.layer.internallayerId];
      if (identical(previous, entry.info.clips)) continue;
      final existing = previous?.map((c) => c.id).toSet();
      final added =
          entry.info.clips.where((c) => existing?.contains(c.id) != true);
      if (previous != null && added.isEmpty) continue;
      layers.add(entry.layer);
      placed.addAll(added.map((c) => c.id.toString()));
    }
    if (placed.isEmpty) {
      ui.selectPlacedLayers(layers);
    } else {
      ui.setSelection(layers);
      ui.selectTimelineClips(placed, selectLayer: false);
    }
  } catch (error) {
    app.postNotice(l10n.cannotUnpackComposition, error: true, cause: error);
  }
}

bool graphEffectDrop(Object? data) =>
    data is NodeGraphDragData || data is TemplateDragData && data.pictureInput;

Future<bool> useGenerator(LumitState app, LumitUiState ui, String path,
    bool Function(CompositionReference) place) async {
  final project = app.project;
  final comp = ui.selectedComp;
  if (project == null || comp == null) return false;
  project.beginUndoGroup();
  try {
    final source = await bringTemplate(app, path);
    if (source == null || app.project != project || ui.selectedComp != comp) {
      return false;
    }
    if (source == comp) {
      app.postNotice(l10n.graphBoxRefused, error: true);
      return false;
    }
    final placed = place(source);
    app.notifyDocumentChanged();
    return placed;
  } catch (error) {
    app.postNotice(l10n.templatePlaceFailed, error: true, cause: error);
    return false;
  } finally {
    project.endUndoGroup();
  }
}

Future<bool> applyGraphDrop(
    LumitState app, LumitUiState ui, EffectTarget target, Object data,
    {UuidValue? before, Offset? at}) async {
  bool apply(CompositionReference graph) =>
      ui.applySavedGraph(target, graph, before: before, at: at);
  if (data is NodeGraphDragData) return apply(data.comp);
  if (data is! TemplateDragData ||
      !data.pictureInput ||
      !target.acceptsGraph(ui)) {
    return false;
  }
  return useGenerator(app, ui, data.path, apply);
}

Future<void> openTemplate(LumitState app, LumitUiState ui, String path) async {
  final project = app.project;
  final comp = await bringTemplate(app, path);
  if (comp == null || app.project != project) return;
  app.notifyDocumentChanged();
  ui.setSelectedComp(comp);
}

/// The template at [path] as a Precomp layer in [comp] at [row], as a
/// composition dropped on the Timeline lands. With [atFrame] its first frame
/// is there. One undo step, and the new copy is selected.
Future<void> placeTemplateInTimeline(
    LumitState app, LumitUiState ui, CompositionReference comp, String path,
    {int? row, int? atFrame}) async {
  if (ui.selectedComp != comp) return;
  List<LayerReference> made = const [];
  final placed = await useGenerator(app, ui, path, (template) {
    made = placeItems(app, ui, comp, [ItemReference.composition(template)],
        row: row, frame: atFrame);
    return made.isNotEmpty;
  });
  if (!placed || ui.selectedComp != comp) return;
  ui.model.refresh();
  ui.selectPlacedLayers(made);
}

/// The template at [path] as one clip in [comp] at [frame], on [target] or a
/// new track, as a composition dropped on the Cut timeline lands. Answers it, or null when
/// nothing was placed.
Future<({LayerReference layer, UuidValue clip})?> placeTemplateInCut(
    LumitState app, LumitUiState ui, CompositionReference comp, String path,
    {LayerReference? target, required int frame}) async {
  if (ui.selectedComp != comp) return null;
  ({LayerReference layer, UuidValue clip})? made;
  final placed = await useGenerator(app, ui, path, (template) {
    final before = {
      for (final clip in target?.getClips() ?? const <BridgeClip>[]) clip.id,
    };
    final result =
        comp.cutPlaceComp(target: target, comp: template, atFrame: frame);
    if (result == BridgeCutResult.done) {
      final layer = target ?? comp.getLayers().first;
      final clip = layer
          .getClips()
          .where((c) =>
              c.source == template.internalid &&
              c.startFrame == frame &&
              !before.contains(c.id))
          .firstOrNull;
      if (clip != null) {
        made = (layer: layer, clip: clip.id);
      }
    }
    ui.reportCut(result);
    return result == BridgeCutResult.done;
  });
  if (!placed || ui.selectedComp != comp) return null;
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
  final entry = ui.model.byId(picked.internallayerId, placement: true);
  return entry?.info.kind == BridgeLayerKind.sequence ? picked : null;
}

Future<void> placeTemplateAtPlayhead(
    LumitState app, LumitUiState ui, String path) async {
  final comp = ui.selectedComp;
  if (comp == null || ui.model.isNodeGraph) {
    await openTemplate(app, ui, path);
    return;
  }
  final frame = ui.playheadFrame.value;
  if (!viewerEditsClips(ui)) {
    await placeTemplateInTimeline(app, ui, comp, path, atFrame: frame);
    return;
  }
  await placeTemplateInCut(app, ui, comp, path,
      target: _pictureTrack(ui), frame: frame);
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
        if (!await askBefore(
            context, l10n.templateReplace(name), l10n.gradeLookReplaceYes)) {
          continue;
        }
        at = await installTemplate(path: path, replace: true);
      }
    } catch (error) {
      app.postNotice(l10n.importFailed(path),
          error: true, cause: error, path: path);
      continue;
    }
    if (at == null) continue;
    ui.presetsChanged.value++;
    final added = listTemplates().where((t) => t.path == at).firstOrNull;
    app.postNotice(l10n.templateAdded(added?.name ?? name), done: true);
  }
}
