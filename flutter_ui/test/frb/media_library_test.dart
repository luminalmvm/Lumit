import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/project_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/cut/fold/decompose.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/media_library.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';
import 'test_signal.dart';

void main() {
  setUpAll(initEngineForTests);
  setUpAll(initTestSignals);
  tearDownAll(removeTestSignals);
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
      final beforeItems = project.getItems().length;
      final beforeHistory = project.history();
      final drag = (await comp.prepareUnpack(
          action: BridgeUnpack.library_(path: path, frame: 70)))!;
      try {
        final preview = (await drag.landings(frame: 70)).single;
        expect(preview.clips.map((c) => c.startFrame), [70, 100]);
        expect(preview.clips.map((c) => c.endFrame), [90, 120]);
        expect(comp.getLayers(), isEmpty);
        expect(project.getItems(), hasLength(beforeItems));
        expect(project.history(), beforeHistory);
        expect(await drag.placeAt(frame: 70), BridgeCutResult.done);
        expect(comp.getLayers().single.internallayerId, preview.layer);
      } finally {
        drag.dispose();
      }
    });
    final clips = comp.getLayers().expand((layer) => layer.getClips()).toList()
      ..sort((a, b) => a.startFrame.compareTo(b.startFrame));
    expect(clips.map((c) => c.startFrame), [70, 100]);
    expect(clips.first.id, isNot(original));
    expect(clips.first.group, isNotNull);
    expect(clips.first.group, clips.last.group);
    expect(clips.first.group, isNot(group));
    expect(clips.first.effects, isNotEmpty);
    final originalTrack = comp.getLayers().single;
    await tester.runAsync(() async {
      await comp.unpackComposition(
          action: BridgeUnpack.library_(
              path: path, frame: 130, track: originalTrack.internallayerId));
    });
    expect(comp.getLayers(), [originalTrack]);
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

  testWidgets(
      'decomposing a trimmed instance keeps the source and neighbouring clips intact',
      (tester) async {
    final project = freshProject().state.project!;
    final source = project.newComposition(name: 'Scene');
    final title = source.createArtwork(
        artwork: const BridgeArtwork.title(name: 'Title'),
        span: const BridgeArtworkSpan(startFrame: 5, endFrame: 55));
    final dest = project.newComposition(name: 'Edit');
    final neighbour = dest.createArtwork(
        artwork: const BridgeArtwork.title(name: 'Other'),
        span: const BridgeArtworkSpan(startFrame: 0, endFrame: 10));
    expect(dest.cutPlaceComp(target: neighbour.row, comp: source, atFrame: 20),
        BridgeCutResult.done);
    final nested = neighbour.row.getClips().last;
    expect(
        dest.cutTrim(
            clip: nested.id,
            startFrame: 30,
            endFrame: 60,
            ripple: false,
            linked: true,
            overlap: false),
        BridgeCutResult.done);
    final result = await tester.runAsync(() =>
        dest.unpackComposition(action: BridgeUnpack.clip(clip: nested.id)));
    expect(result, BridgeCutResult.done);
    expect(dest.getLayers(), [neighbour.row]);
    expect(neighbour.row.getClips().first.id, neighbour.clip);
    final extracted = neighbour.row.getClips().last;
    expect((extracted.startFrame, extracted.endFrame), (30, 60));
    expect(extracted.id, isNot(title.clip));
    expect(title.row.getClips().single.startFrame, 5);
    project.undo();
    expect(neighbour.row.getClips().last.id, nested.id);
    expect(dest.getLayers(), hasLength(1));
    project.redo();
    expect(neighbour.row.getClips().last.id, extracted.id);
  });

  testWidgets(
      'decompose fills free tracks in order without overwriting an intervening clip',
      (tester) async {
    final project = freshProject().state.project!;
    final source = project.newComposition(name: 'Stack');
    for (final start in [0, 5, 10]) {
      source.createArtwork(
          artwork: const BridgeArtwork.title(name: 'Title'),
          span: BridgeArtworkSpan(startFrame: start, endFrame: 50));
    }
    final original =
        source.getLayers().map((r) => r.getClips().single.startFrame).toList();
    expect(original, hasLength(3));
    final dest = project.newComposition(name: 'Edit');
    final block = dest.createArtwork(
        artwork: const BridgeArtwork.title(name: 'Keep'),
        span: const BridgeArtworkSpan(startFrame: 20, endFrame: 60));
    final base = dest.addSequenceLayer(row: 1);
    final free = dest.addSequenceLayer(row: 0);
    expect(dest.getLayers(), [free, block.row, base]);
    expect(dest.cutPlaceComp(target: base, comp: source, atFrame: 20),
        BridgeCutResult.done);
    final nested = base.getClips().single;
    final result = await tester.runAsync(() =>
        dest.unpackComposition(action: BridgeUnpack.clip(clip: nested.id)));
    expect(result, BridgeCutResult.done);
    final rows = dest.getLayers();
    expect(rows.skip(1), [free, block.row, base]);
    expect(block.row.getClips().single.id, block.clip);
    expect(
        rows
            .where((r) => r != block.row)
            .map((r) => r.getClips().single.startFrame),
        original.map((f) => 20 + f));
    project.undo();
    expect(dest.getLayers(), [free, block.row, base]);
    expect(free.getClips(), isEmpty);
    expect(base.getClips().single.id, nested.id);
    await tester.runAsync(() async {
      final track = base.internallayerId;
      final drag = (await dest.prepareUnpack(
          action: BridgeUnpack.project(
              composition: source.internalid, frame: 20, track: track)))!;
      try {
        await drag.landings(frame: 100, track: track);
        final preview = await drag.landings(frame: 20, track: track);
        expect(preview.where((r) => r.insertAt == null).single.layer,
            free.internallayerId);
        expect(preview.where((r) => r.insertAt != null), hasLength(2));
        expect(
            await drag.placeAt(frame: 20, track: track), BridgeCutResult.done);
        for (final row in preview) {
          final placed = dest
              .getLayers()
              .singleWhere((l) => l.internallayerId == row.layer)
              .getClips()
              .single;
          expect(placed.startFrame, row.clips.single.startFrame);
          expect(placed.endFrame, row.clips.single.endFrame);
        }
      } finally {
        drag.dispose();
      }
    });
    expect(dest.getLayers().skip(2), [free, block.row, base]);
    expect(base.getClips().single.id, nested.id);
    expect(block.row.getClips().single.id, block.clip);
    expect(free.getClips().single.startFrame, original.last + 20);
    project.undo();
    expect(dest.getLayers(), [free, block.row, base]);
    expect(free.getClips(), isEmpty);
  });

  testWidgets(
      'a project drop and a precomp layer unpack the same editable contents',
      (tester) async {
    final project = freshProject().state.project!;
    final source = project.newComposition(name: 'Scene');
    source.createArtwork(
        artwork: const BridgeArtwork.title(name: 'Title'),
        span: const BridgeArtworkSpan(startFrame: 5, endFrame: 55));
    final dest = project.newComposition(name: 'Edit');
    final nested = dest.addPrecompLayer(comp: source);
    await tester.runAsync(() async {
      expect(
          await dest.unpackComposition(
              action: BridgeUnpack.layer(layer: nested.internallayerId)),
          BridgeCutResult.done);
      final clip = dest.getLayers().single.getClips().single;
      expect(clip.startFrame, 5);
      expect(
          await dest.unpackComposition(
              action: BridgeUnpack.project(
                  composition: source.internalid, frame: 100)),
          BridgeCutResult.done);
      expect(dest.getLayers(), hasLength(1));
      final all = dest.getLayers().expand((l) => l.getClips()).toList();
      expect(all.map((c) => c.startFrame), [5, 105]);
      expect(all.map((c) => c.id).toSet(), hasLength(2));
      expect(
          await dest.unpackComposition(
              action:
                  BridgeUnpack.project(composition: dest.internalid, frame: 0)),
          BridgeCutResult.nestingLoop);
    });
  });

  testWidgets(
      'linked sound is decomposed once and an effect prevents destructive replacement',
      (tester) async {
    final project = freshProject().state.project!;
    final audio = project.importFootage(path: toneWavFile());
    final source = project.newComposition(name: 'Scene');
    source.addFootageLayer(footage: audio);
    source.createArtwork(
        artwork: const BridgeArtwork.title(name: 'Title'),
        span: const BridgeArtworkSpan(startFrame: 0, endFrame: 15));
    final dest = project.newComposition(name: 'Edit');
    final row = dest.addSequenceLayer();
    expect(dest.cutPlaceComp(target: row, comp: source, atFrame: 10),
        BridgeCutResult.done);
    final mate = dest.getLayers().singleWhere((r) => r != row);
    final sound = mate.getClips().single;
    final nested = row.getClips().single;
    row.addClipEffect(clip: nested.id, name: 'blur');
    final action = BridgeUnpack.clip(clip: sound.id);
    await tester.runAsync(() async {
      await expectLater(
          dest.unpackComposition(action: action), throwsA(isA<BridgeError>()));
      expect(row.getClips().single.id, nested.id);
      project.undo();
      expect(
          await dest.unpackComposition(action: action), BridgeCutResult.done);
    });
    final clips = dest.getLayers().expand((r) => r.getClips()).toList();
    expect(clips, hasLength(2));
    expect(dest.getLayers(), unorderedEquals([row, mate]));
    expect(mate.getClips().single.source, audio.internalid);
    expect(clips.where((c) => c.source == audio.internalid), hasLength(1));
    expect(clips.map((c) => c.startFrame), everyElement(10));
    await tester.runAsync(() async {
      final track = row.internallayerId;
      final drag = (await dest.prepareUnpack(
          action: BridgeUnpack.project(
              composition: source.internalid, frame: 100, track: track)))!;
      try {
        final preview = await drag.landings(frame: 100, track: track);
        expect(preview.singleWhere((r) => r.audioOnly).layer,
            mate.internallayerId);
        expect(preview.singleWhere((r) => !r.audioOnly).layer, track);
        expect(
            preview.map((r) => r.clips.single.startFrame), everyElement(100));
        expect(
            await drag.placeAt(frame: 100, track: track), BridgeCutResult.done);
      } finally {
        drag.dispose();
      }
    });
    expect(dest.getLayers(), unorderedEquals([row, mate]));
    expect(row.getClips().map((c) => c.startFrame), [10, 100]);
    expect(mate.getClips().map((c) => c.startFrame), [10, 100]);
    project.undo();
    expect(mate.getClips().single.id,
        clips.singleWhere((c) => c.source == audio.internalid).id);
    project.undo();
    expect(row.getClips().single.id, nested.id);
  });

  testWidgets(
      'saving a selection remembers whether footage is copied, only once it saves',
      (tester) async {
    final path = toneWavFile();
    final folder = Directory.systemTemp.createTempSync('lumit-link-');
    final prior = Workspace.libraryHome;
    Workspace.libraryHome = folder.path;
    addTearDown(() {
      Workspace.libraryHome = prior;
      folder.deleteSync(recursive: true);
    });
    final p = freshProject();
    final project = p.state.project!;
    final source = project.newComposition(name: 'Scene');
    source.addFootageLayer(footage: project.importFootage(path: path));
    p.uiState
      ..setSelectedComp(source)
      ..setSelection(source.getLayers());
    final library = MediaLibrary.current;
    await tester.pumpWidget(hostPanel(
        child: const ProjectPanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: const Size(800, 600)));
    await settleFrb(tester, until: () => library.loaded);
    await tester.tap(find.byKey(const ValueKey('asset-tab-library')));
    await settleFrb(tester);

    final tick = find.byKey(const ValueKey('save-selection-copy'));
    Future<void> choose(
        {required bool remembered,
        bool flip = false,
        bool cancel = false}) async {
      await tester.tap(find.text(l10n.fxAdd));
      await tester.pump();
      await tester.tap(find.text(l10n.assetsSave));
      await tester.pump();
      expect(tester.widget<HouseCheckbox>(tick).value, remembered);
      if (flip) {
        await tester.tap(tick);
        await tester.pump();
      }
      await tester.tap(
          find.byKey(ValueKey(cancel ? 'theme-name-cancel' : 'theme-name-ok')));
      await settleFrb(tester, until: () => !library.busy);
    }

    await choose(remembered: false, flip: true, cancel: true);
    await choose(remembered: false);
    await choose(remembered: false, flip: true);
    await choose(remembered: true, flip: true, cancel: true);
    await choose(remembered: true);
    await choose(remembered: true, flip: true);
    await choose(remembered: false, cancel: true);
    expect([for (final item in library.entries.values) item.name],
        everyElement('Scene selection'));
    expect(library.entries, hasLength(4));
    await tester.runAsync(() async {
      for (final (index, item) in library.entries.values.indexed) {
        final file = library.resolve(item);
        final target = freshProject().state.project!;
        final dest = target.newComposition(name: 'Edit');
        expect(
            await dest.unpackComposition(
                action: BridgeUnpack.library_(path: file, frame: 0)),
            BridgeCutResult.done);
        final used = target
            .getItems()
            .whereType<ItemReference_Footage>()
            .single
            .field0
            .filePath();
        expect(File(used).existsSync(), isTrue);
        expect(FileSystemEntity.identicalSync(used, path), index == 0 || index == 3);
      }
    });
  });
}
