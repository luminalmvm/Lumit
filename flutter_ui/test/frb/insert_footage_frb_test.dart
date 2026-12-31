import 'dart:convert';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/insert_footage.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show importFootageFrb;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'frb_test_support.dart';

const _still =
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

void main() {
  setUpAll(initEngineForTests);

  Future<
      ({
        LumitState state,
        LumitUiState uiState,
        CompositionReference comp,
        BuildContext context,
        String still,
        String broken,
      })> mount(WidgetTester tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    final dir = Directory.systemTemp.createTempSync('lumit-insert');
    addTearDown(() => dir.deleteSync(recursive: true));
    final still = File('${dir.path}${Platform.pathSeparator}still.png')
      ..writeAsBytesSync(base64Decode(_still));
    final broken = File('${dir.path}${Platform.pathSeparator}broken.mp4')
      ..writeAsBytesSync(List.filled(64, 7));
    late BuildContext context;
    await tester.pumpWidget(hostPanel(
      child: Builder(builder: (c) {
        context = c;
        return const SizedBox.expand();
      }),
      state: p.state,
      uiState: p.uiState,
    ));
    return (
      state: p.state,
      uiState: p.uiState,
      comp: comp,
      context: context,
      still: still.path,
      broken: broken.path,
    );
  }

  testWidgets('undo waits for an insert to finish', (tester) async {
    final p = await mount(tester);
    final project = p.state.project!;
    final items = project.getItems().length;
    var asked = 0;
    await tester.runAsync(() async {
      var done = false;
      final insert = insertFootage(p.context, p.uiState, p.comp,
              frame: 0, cut: false, picker: () async => [p.still])
          .whenComplete(() => done = true);
      await Future<void>.delayed(Duration.zero);
      while (!done) {
        p.state.undo();
        asked++;
        await Future<void>.delayed(const Duration(milliseconds: 1));
      }
      await insert;
    });
    expect(asked, greaterThan(0));
    expect(p.comp.getLayers(), hasLength(1));
    p.state.undo();
    expect(p.comp.getLayers(), isEmpty);
    expect(project.getItems(), hasLength(items));
    await tester.pump(const Duration(seconds: 6));
  });

  testWidgets('everything imported at once is one undo step', (tester) async {
    final p = await mount(tester);
    final project = p.state.project!;
    final items = project.getItems().length;
    final folder = File(p.still).parent.path;
    final made = [
      for (final name in ['a', 'b'])
        (File('$folder/$name.json')
              ..writeAsStringSync('{"v":"5.5.0","fr":30,"ip":0,"op":30,'
                  '"w":16,"h":16,"layers":[]}'))
            .path,
    ];
    await tester.runAsync(() => importFootageFrb(p.context, p.state,
        picker: () async => [...made, p.still]));
    expect(project.getItems().length, greaterThan(items + 1));
    project.undo();
    expect(project.getItems(), hasLength(items));
    await tester.pump(const Duration(seconds: 6));
  });

  testWidgets('a frame of a run in the project is found', (tester) async {
    final p = await mount(tester);
    final folder = File(p.still).parent.path;
    final frames = [
      for (var i = 1; i <= 3; i++)
        (File('$folder${Platform.pathSeparator}shot.000$i.png')
              ..writeAsBytesSync(base64Decode(_still)))
            .path,
    ];
    await tester.runAsync(() => p.state.importFootagePaths([frames.first]));
    final run = runInProject(p.state.project!, frames.last);
    expect(run?.filePath(), frames.first);
    await tester.pump(const Duration(seconds: 6));
  });

  for (final cut in [false, true]) {
    testWidgets('inserted files are one undo step, cut: $cut', (tester) async {
      final p = await mount(tester);
      final project = p.state.project!;
      final items = project.getItems().length;
      Future<void> insert(List<String> paths) => tester.runAsync(() =>
          insertFootage(p.context, p.uiState, p.comp,
              frame: 10, cut: cut, picker: () async => paths));

      await insert(const []);
      expect(project.getItems(), hasLength(items));
      expect(p.comp.getLayers(), isEmpty);

      await insert([p.still, p.broken]);
      expect(project.getItems(), hasLength(items + 2));
      final layer = p.comp.getLayers().single;
      if (cut) {
        expect(layer.getKind(), BridgeLayerKind.sequence);
        expect(layer.getClips().single.startFrame, 10);
      } else {
        expect(layer.getInfo().inFrame, 10);
      }

      await insert([p.still]);
      expect(project.getItems(), hasLength(items + 2),
          reason: 'a file the project holds is used again');
      expect(p.comp.getLayers(), hasLength(2));

      project.undo();
      expect(p.comp.getLayers(), hasLength(1));
      project.undo();
      expect(p.comp.getLayers(), isEmpty);
      expect(project.getItems(), hasLength(items));
      await tester.pump(const Duration(seconds: 6));
    });
  }
}
