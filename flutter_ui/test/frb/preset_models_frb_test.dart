import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/effects_presets_panel_frb.dart';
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

  testWidgets('Refresh lists a model put in the folder since', (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-models-');
    addTearDown(() => dir.deleteSync(recursive: true));
    void model(String name) => File('${dir.path}/$name.obj').writeAsStringSync(
        'v -1 0 -1\nv 1 0 -1\nv 1 0 1\nv 0 1 0\nf 1 2 3\nf 1 4 2\n');
    model('oak');
    final (:state, :uiState) = freshProject();
    uiState.workspace.setModelFolders([dir.path]);
    await tester.pumpWidget(hostPanel(
        child: Navigator(
            onGenerateRoute: (_) => PageRouteBuilder<void>(
                pageBuilder: (_, __, ___) => const PresetsPanelFrb())),
        state: state,
        uiState: uiState,
        size: const Size(400, 700)));
    final refresh = find.byKey(const ValueKey('preset-models-refresh'));
    Future<void> until(bool Function() done) async {
      for (var round = 0; round < 100 && !done(); round++) {
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 20)));
        await tester.pump(const Duration(milliseconds: 20));
      }
      expect(done(), isTrue);
    }

    bool shown(String name) => find.text(name).evaluate().isNotEmpty;
    await until(() => shown('3D models'));
    await tester.tap(find.text('3D models').first);
    await until(() => shown('oak'));
    model('pine');
    await tester.pump();
    expect(shown('pine'), isFalse);
    await tester.tap(refresh);
    await until(() => shown('pine'));
    uiState.workspace.setModelFolders([]);
    await settleFrb(tester);
  });
}
