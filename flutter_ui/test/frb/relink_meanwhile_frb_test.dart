// What can be done while a relink is still finding files: save, undo, and
// leave the project.

import 'dart:async';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show saveProjectFrb;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a save holds the relink, whatever is being typed',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final dir = Directory.systemTemp.createTempSync('lumit-save-relink');
    addTearDown(() => dir.deleteSync(recursive: true));
    final path = '${dir.path}/scene.lum';
    final footage = project.importFootage(path: '${dir.path}/shot.mov');
    // What a text box in a copy does on the first letter typed into it.
    project.beginUndoGroup();
    await tester.runAsync(() async {
      unawaited(p.state.relink(footage, silentWavFile()));
      await saveProjectFrb(p.state, p.uiState, picker: () async => path)
          .timeout(const Duration(seconds: 20));
    });
    expect(File(path).readAsStringSync(), contains('back.wav'));
    project.abandonUndoGroup();
    expect(footage.filePath(), endsWith('back.wav'));
  }, skip: !engineAvailable);

  testWidgets('a save asks where to go without waiting for a relink',
      (tester) async {
    final p = freshProject();
    final slow = SlowFootage();
    final relinking = p.state.relink(slow, 'N:/shot.mov');
    var asked = 0;
    final saving = saveProjectFrb(p.state, p.uiState, picker: () async {
      asked++;
      return null;
    });
    expect(asked, 1);
    slow.done.complete();
    await tester.runAsync(() => Future.wait([saving, relinking]));
  }, skip: !engineAvailable);

  testWidgets('undo during a relink takes back the relink', (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    project.newComposition(name: 'Scene');
    final footage = project.importFootage(path: 'C:/clips/shot.mov');
    final steps = project.appliedSteps();
    final relinking = p.state.relink(footage, silentWavFile());
    p.state.undo();
    p.state.undo();
    expect(project.appliedSteps(), steps);
    await tester.runAsync(() => relinking);
    await settleFrb(tester, until: () => project.appliedSteps() == steps);
    expect(footage.filePath(), endsWith('shot.mov'));
    expect(project.history().canRedo, isTrue);
    expect(p.state.comps(), hasLength(1));
  }, skip: !engineAvailable);

  testWidgets('a relink left by a closed project does not hold the next one',
      (tester) async {
    final p = freshProject();
    final slow = SlowFootage();
    final left = p.state.relink(slow, 'N:/shot.mov');
    p.state.undo();
    expect(p.state.relinking, isTrue);

    await p.state.newProject(ask: false);
    expect(p.state.relinking, isFalse);
    expect(p.state.historyHeld, isFalse);
    final project = p.state.project!;
    project.newComposition(name: 'Scene');
    final steps = project.appliedSteps();

    slow.done.complete();
    await tester.runAsync(() => left);
    await tester.pump();
    expect(project.appliedSteps(), steps);
    p.state.undo();
    expect(p.state.comps(), isEmpty);
  }, skip: !engineAvailable);
}
