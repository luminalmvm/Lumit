import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('Find textures is offered where a model can use it',
      (tester) async {
    final dir = Directory.systemTemp.createTempSync('lumit_pictures');
    addTearDown(() => dir.deleteSync(recursive: true));
    const faces = 'v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\n'
        'usemtl Oak\nf 1/1 2/2 3/3\n';
    final plain = File('${dir.path}/plain.obj')..writeAsStringSync(faces);
    final other = File('${dir.path}/plain.stl')
      ..writeAsStringSync('solid a\nfacet normal 0 0 1\nouter loop\n'
          'vertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n'
          'endsolid a\n');
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    final button = find.byKey(const ValueKey('fx-find-pictures'));

    Future<void> show(File file) async {
      final item = p.state.project!.importFootage(path: file.path);
      comp.addFootageLayer(footage: item);
      final name = file.uri.pathSegments.last;
      final layer =
          comp.getLayers().firstWhere((l) => l.getInfo().name == name);
      await tester.runAsync(() => layer.sceneParts());
      p.uiState.selectedLayer.value = layer;
      p.uiState.model.refresh();
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state,
        uiState: p.uiState,
      ));
      await settleFrb(tester);
    }

    await show(other);
    expect(button, findsNothing);
    await show(plain);
    expect(button, findsOneWidget);

    final before = comp.documentRevision();
    await tester.tap(button);
    await settleFrb(tester, until: () => p.state.recentNotices.isNotEmpty);
    expect(p.state.recentNotices.map((n) => n.message), ['No textures found']);
    expect(comp.documentRevision(), before);
  });
}
