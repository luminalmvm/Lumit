import '../src/rust/api/folder.dart' show FolderReference;
import 'dart:io';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import '../main.dart';
import '../shell/lottie_import_frb.dart';
import 'timeline_drop.dart';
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
    {FolderReference? parent}) async {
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
    final part = marks[path];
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

Future<List<ItemReference>> addLibraryFiles(
    BuildContext context, LumitState app, List<String> files,
    {FolderReference? parent}) async {
  final comps = <CompositionReference>[];
  var footage = const <FootageReference>[];
  await asOneImport(app, () async {
    final rest = await importLottieFrb(context, app, files, front: false, comps: comps);
    if (rest.isNotEmpty) footage = await importLibraryFiles(app, rest, parent: parent);
    return comps.isNotEmpty || footage.isNotEmpty;
  });
  return [
    ...comps.map(ItemReference.composition),
    ...footage.map(ItemReference.footage),
  ];
}

Future<void> placeLibraryDrop(BuildContext context, LumitState app,
    LumitUiState ui, CompositionReference comp, LibraryDragData drag, int frame) {
  final drop = TimelineFiles(drag.paths, library: drag);
  bool insert(List<ItemReference> items) {
    final layers = placeItems(app, ui, comp, items,
        frame: frame, row: 0, endToEnd: true, sourceDrags: timelineSources(drop));
    if (layers.isEmpty) return false;
    ui.model.refresh();
    ui.selectPlacedLayers(layers);
    return true;
  }
  return drop.place(context, comp,
      (files) => insert(files.map(ItemReference.footage).toList()),
      (items) { insert(items); });
}
