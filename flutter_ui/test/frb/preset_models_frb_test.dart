import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/preset_actions.dart';
import 'package:lumit_flutter/panels/preset_library.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/library.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets(
      'a folder of models is listed beside the presets and lands in one undo',
      (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-models-');
    libraryUseHome(home: dir.path);
    addTearDown(() {
      libraryUseHome();
      dir.deleteSync(recursive: true);
    });
    final folder = Directory('${dir.path}/Chairs')..createSync();
    for (final name in ['oak', 'pine']) {
      File('${folder.path}/$name.obj').writeAsStringSync(
          'v -1 0 -1\nv 1 0 -1\nv 1 0 1\nv 0 1 0\nf 1 2 3\nf 1 4 2\n');
    }
    final fresh = freshProject();
    final (app, ui) = (fresh.state, fresh.uiState);
    final comp = app.project!.newComposition(name: 'Scene');
    ui.setSelectedComp(comp);
    ui.workspace.setModelFolders([folder.path]);

    await tester.runAsync(() async {
      List<LibraryPreset> models(PresetLibrary library) => library
          .items(ui.workspace)
          .where((p) => p.kind == PresetKind.models)
          .toList();
      final library = await PresetLibrary.read(ui);
      expect(models(library), isEmpty);
      await PresetLibrary.listModels(ui.workspace);
      expect(models(library).map((p) => (p.group, p.name)),
          [('Chairs', 'oak'), ('Chairs', 'pine')]);

      expect(await applyLibraryPreset(app, ui, models(library).first), isTrue);
    });
    expect(comp.getLayers().map((l) => l.getInfo().kind),
        contains(BridgeLayerKind.model));
    expect(ui.workspace.recentPresets.first, endsWith('oak.obj'));
    app.project!.undo();
    expect(comp.getLayers(), isEmpty);
    expect(app.project!.getItems(), hasLength(1));

    ui.workspace.setModelFolders([]);
    await settleFrb(tester);
  });
}
