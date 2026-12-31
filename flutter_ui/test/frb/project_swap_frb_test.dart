// Adopting another project is announced on the scoped-change stream.
//
// Every per-document cache in the shell drops itself on an `items` change and
// on nothing else: the Project panel's item, name and probe caches, the comp
// read model, the comp-time cache. Swapping the project without saying so left
// all of them holding the previous document — whose handles the swap has just
// closed — and the first build that touched one threw, which in a release build
// is a blank grey panel and no message anywhere.
//
// So the regression to hold is not "the caches are right", which each panel
// tests for itself; it is that the swap is *published at all*. Without the fix
// no event arrives and these two time out.

import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/state/dock.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a second new project is published as an items change',
      (tester) async {
    final state = LumitState()..newProject();
    final seen = <ScopedChange>[];
    final sub = state.onChange.listen(seen.add);
    addTearDown(sub.cancel);

    state.newProject();
    await tester.pump();

    expect(seen, isNotEmpty,
        reason: 'the swap must reach the panels that cache per document');
    expect(seen.single.items, isTrue,
        reason: 'a different tree is an items change, which is the one scope '
            'the Project panel and the comp read model listen for');
  });

  testWidgets('nothing else opens while a new project reads its template',
      (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit-template');
    addTearDown(() => dir.deleteSync(recursive: true));
    final state = LumitState()..newProject();
    await tester.runAsync(() async {
      final project = state.project!;
      project.newComposition(name: 'From the template');
      await project.save(path: '${dir.path}/template.lum');
      state.newProject();
      await state.project!.save(path: '${dir.path}/other.lum');
      state.projectTemplate = () => '${dir.path}/template.lum';

      final making = state.newProject();
      expect(state.opening.value, isTrue);
      await state.openProject('${dir.path}/other.lum');
      final asked = state.openWhenFree('${dir.path}/other.lum');
      await making;
      expect(state.opening.value, isFalse);
      expect(state.project!.path(), isNull);
      expect(state.comps(), hasLength(1));
      await asked;
    });
    expect(state.project!.path(), '${dir.path}/other.lum');
    state.project!.close();
  });

  testWidgets('every panel still draws once its project has closed',
      (tester) async {
    tester.view.physicalSize = const Size(1800, 1100);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final threw = <String>[];
    for (final preset in WorkspacePreset.values) {
      for (final empty in [true, false]) {
        final p = freshProject();
        final project = p.state.project!;
        if (!empty) {
          final comp = project.newComposition(name: 'Scene');
          p.uiState.setSelectedComp(comp);
          comp.addTextLayer();
        }
        await tester.pumpWidget(LumitAppNew(p.state, p.uiState, welcome: false));
        p.uiState.workspace.applyWorkspacePreset(preset);
        await tester.pump(const Duration(seconds: 3));
        await tester.pump();

        if (empty) p.state.newProject();
        p.state.project!.close();
        void again(Element e) {
          e.markNeedsBuild();
          e.visitChildren(again);
        }

        tester.binding.rootElement!.visitChildren(again);
        await tester.pump();
        for (Object? e; (e = tester.takeException()) != null;) {
          threw.add('${preset.name} ${empty ? 'empty' : 'with a comp'}: $e');
        }
        p.uiState.workspace.applyWorkspacePreset(WorkspacePreset.edit);
        await tester.pumpWidget(const SizedBox());
        await tester.pump(const Duration(seconds: 1));
      }
    }
    expect(threw, isEmpty);
  });
}
