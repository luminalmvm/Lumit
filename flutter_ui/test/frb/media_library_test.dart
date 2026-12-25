import 'dart:io';
import 'package:lumit_flutter/state/media_library.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);
  test('removing a saved folder keeps media used by other projects', () async {
    final prior = Workspace.libraryHome;
    final home = await Directory.systemTemp.createTemp('lumit-assets-');
    addTearDown(() async {
      Workspace.libraryHome = prior;
      await home.delete(recursive: true);
    });
    Workspace.libraryHome = home.path;
    final library = MediaLibrary.current;
    final original = File('${home.path}/source.png');
    await original.writeAsBytes([1, 2, 3, 4]);
    final path = await library.copy(original.path);
    final folder = LibraryAsset('folder', 'Source', AssetKind.folder);
    final media = LibraryAsset('copy', 'Logo', AssetKind.media,
        path: path!, parent: folder.id);
    await library.add([
      folder,
      media,
      LibraryAsset('file', 'Reference', AssetKind.media,
          path: original.path, parent: folder.id)
    ]);
    Workspace.libraryHome = Directory('${home.path}/other').path;
    await MediaLibrary.current.ready;
    expect(MediaLibrary.current.entries, isEmpty);
    Workspace.libraryHome = home.path;
    final reopened = MediaLibrary.current;
    await reopened.ready;
    expect(reopened.entries, hasLength(3));
    final file = File(reopened.resolve(reopened.entries[media.id]!));
    await reopened.remove({folder.id});
    expect(reopened.entries, isEmpty);
    expect(await file.readAsBytes(), [1, 2, 3, 4]);
    expect(await original.readAsBytes(), [1, 2, 3, 4]);
  });

  testWidgets(
      'a saved edit owns fresh clips, keeps their spacing and undoes in one step',
      (tester) async {
    final folder = Directory.systemTemp.createTempSync('lumit-edit-');
    addTearDown(() => folder.deleteSync(recursive: true));
    final path = '${folder.path}/group.lumt';
    final source = freshProject().state.project!.newComposition(name: 'Scene');
    final first = source.createArtwork(
        artwork: const BridgeArtwork.title(name: 'First'),
        span: const BridgeArtworkSpan(startFrame: 5, endFrame: 25));
    final last = source.createArtwork(
        artwork: const BridgeArtwork.title(name: 'Last'),
        span: const BridgeArtworkSpan(startFrame: 35, endFrame: 55));
    first.row.addClipEffect(clip: first.clip!, name: 'blur');
    source.editSelection(
        action: BridgeSelectionEdit.group(
            clips: [first.clip!, last.clip!], join: true));
    final group = first.row.getClips().first.group;
    expect(group, isNotNull);
    final original = first.row.getClips().first.id;
    await tester.runAsync(() async {
      await source.saveLibraryAsset(
          path: path,
          name: 'Pair',
          clips: [first.clip!],
          layers: [],
          linked: true);
    });
    expect(first.row.getClips().first.id, original);
    expect(first.row.getClips().first.startFrame, 5);
    final project = freshProject().state.project!;
    final history = project.history();
    expect(project.isDirty(), isFalse);
    await tester.runAsync(() async {
      await project.previewLibraryAsset(path: path, package: true);
    });
    expect(project.getItems(), isEmpty);
    expect(project.isDirty(), isFalse);
    expect(project.history(), history);
    final comp = project.newComposition(name: 'Destination');
    await tester.runAsync(() async {
      await comp.insertArrangement(path: path, frame: 70);
    });
    final clips = comp.getLayers().expand((layer) => layer.getClips()).toList()
      ..sort((a, b) => a.startFrame.compareTo(b.startFrame));
    expect(clips.map((c) => c.startFrame), [70, 100]);
    expect(clips.first.id, isNot(original));
    expect(clips.first.group, isNotNull);
    expect(clips.first.group, clips.last.group);
    expect(clips.first.group, isNot(group));
    expect(clips.first.effects, isNotEmpty);
    await tester.runAsync(() async {
      await comp.insertArrangement(path: path, frame: 130);
    });
    final repeated = comp
        .getLayers()
        .expand((layer) => layer.getClips())
        .where((c) => c.startFrame >= 130);
    expect(repeated, hasLength(2));
    expect(repeated.first.group, isNot(clips.first.group));
    expect(repeated.first.group, repeated.last.group);
    project.undo();
    expect(comp.getLayers().expand((layer) => layer.getClips()), hasLength(2));
    project.undo();
    expect(comp.getLayers(), isEmpty);
    project.redo();
    expect(
        comp.getLayers().expand((layer) => layer.getClips()).map((c) => c.id),
        unorderedEquals(clips.map((c) => c.id)));
  });
}
