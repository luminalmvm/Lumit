import '../src/rust/api/folder.dart' show FolderReference;
import 'dart:io';
import 'dart:async';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import '../main.dart';
import '../l10n/strings.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/footage.dart';
import '../src/rust/api/project.dart';
import '../src/rust/api/project_item.dart';
import '../state/drag_payloads.dart';
import '../state/media_library.dart' show assetJoin, MediaLibrary;
import '../widgets/window_drag.dart';
import 'place_items.dart';

class LibraryReceiver {
  const LibraryReceiver(this.save);
  final void Function(String? layer) save;
}

VoidCallback? libraryTargetAt(BuildContext context, Offset position, {String? layer}) {
  final viewId = View.of(context).viewId;
  final target = WindowDrags.at(context, viewId, position);
  final hit = HitTestResult();
  WidgetsBinding.instance.hitTestInView(hit, target?.point ?? position, target?.view ?? viewId);
  for (final target in hit.path) {
    if (target.target
        case RenderMetaData(metaData: LibraryReceiver(:final save))) {
      return () => save(layer);
    }
  }
  return null;
}

String libraryPath(ProjectReference project, FootageReference f) {
  final path = f.filePath();
  if (File(path).isAbsolute) return path;
  final doc = project.path();
  return doc == null
      ? File(path).absolute.path
      : File(assetJoin(File(doc).parent.path, path))
          .absolute
          .uri
          .normalizePath()
          .toFilePath();
}

Future<List<FootageReference>> importLibraryFiles(
    LumitState app, List<String> files,
    {FolderReference? parent, bool placing = false}) async {
  final project = app.project;
  if (project == null) return [];
  final byPath = <String, FootageReference>{};
  String key(String p) =>
      Platform.isWindows ? p.toLowerCase().replaceAll('/', '\\') : p;
  void collect(List<ItemReference> items) {
    for (final i in items) {
      if (i case ItemReference_Footage(:final field0)) {
        byPath.putIfAbsent(key(libraryPath(project, field0)), () => field0);
      } else if (i case ItemReference_Folder(:final field0)) {
        collect(field0.getChildren());
      }
    }
  }

  collect(project.getItems());
  final needed =
      files.where((p) => !byPath.containsKey(key(p))).toSet().toList();
  if (needed.isNotEmpty) {
    final result = await project.importFiles(
        paths: needed, bins: const [], parent: parent?.internalid);
    if (result.cancelled || project != app.project) return [];
    app.notifyDocumentChanged();
    collect(project.getItems());
  }
  final marks = MediaLibrary.current.marks;
  var changed = false;
  for (final path in files) {
    final item = byPath[key(path)];
    final part = marks[path] ?? (placing ? const BridgeFootageTrim() : null);
    if (item == null || part == null || item.trim() == part) continue;
    item.setTrim(trimIn: part.trimIn, trimOut: part.trimOut);
    changed = true;
  }
  if (changed) app.notifyDocumentChanged();
  return [
    for (final path in files)
      if (byPath[key(path)] case final item?) item
  ];
}

Future<List<FootageReference>> resolveLibraryDrop(
    LumitState app, LibraryDragData drag) async {
  try {
    final files = await importLibraryFiles(app, drag.paths, placing: true);
    if (files.isNotEmpty) _recent(drag);
    return files;
  } catch (_) {
    app.postNotice(l10n.assetsProblem, error: true);
    return [];
  }
}

void _recent(LibraryDragData drag) {
  if (drag.ids.isNotEmpty) {
    unawaited(MediaLibrary.current.used(drag.ids).catchError((Object _) {}));
  }
}

Future<void> placeLibraryDrop(LumitState app, LumitUiState ui,
    CompositionReference comp, LibraryDragData drag, int frame,
    {int row = 0}) async {
  final files = await resolveLibraryDrop(app, drag);
  if (files.isEmpty || ui.selectedComp != comp) return;
  final layers = placeItems(
      app, ui, comp, files.map(ItemReference.footage).toList(),
      frame: frame, row: row, endToEnd: true, sourceDrag: drag.sourceDrag);
  ui.model.refresh();
  if (layers.isNotEmpty) ui.selectPlacedLayers(layers);
}
