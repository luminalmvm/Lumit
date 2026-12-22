import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/insert_footage.dart';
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
      })> mount(WidgetTester tester, {bool app = false}) async {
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
        return app ? const LumitAppView() : const SizedBox.expand();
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

  for (final paths in [
    ['anim.json', 'still.png'],
    ['still.png'],
  ]) {
    testWidgets('a project change during the import stops it, $paths',
        (tester) async {
      final p = await mount(tester);
      final folder = File(p.still).parent.path;
      File('$folder${Platform.pathSeparator}anim.json').writeAsStringSync(
          '{"v":"5.7.0","fr":30,"ip":0,"op":30,"w":100,"h":100,"ddd":0,'
          '"assets":[],"layers":[]}');
      final old = p.state.project!;
      final items = old.getItems().length;
      var changed = false;
      void change() {
        if (changed || old.getItems().length == items) return;
        changed = true;
        p.state.newProject(ask: false);
      }

      p.state.addListener(change);
      await tester.runAsync(() => insertFootage(p.context, p.uiState, p.comp,
          frame: 10,
          cut: false,
          picker: () async => [
                for (final name in paths)
                  '$folder${Platform.pathSeparator}$name'
              ]));
      p.state.removeListener(change);
      expect(changed, isTrue);
      expect(p.state.project, isNot(old));
      expect(p.state.project!.getItems(), isEmpty);
      expect(p.state.busy.value, isNull);
      await tester.pump(const Duration(seconds: 6));
    });
  }

  testWidgets('undo waits while inserted files are read', (tester) async {
    tester.view.physicalSize = const Size(1800, 1100);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final p = await mount(tester, app: true);
    p.comp.addNullLayer();
    var pressed = false;
    void undo() {
      if (pressed ||
          p.state.busy.value == null ||
          p.state.busyProgress.value != null) {
        return;
      }
      pressed = true;
      for (final (key, down) in [
        (LogicalKeyboardKey.controlLeft, true),
        (LogicalKeyboardKey.keyZ, true),
        (LogicalKeyboardKey.keyZ, false),
        (LogicalKeyboardKey.controlLeft, false),
      ]) {
        final physical = key == LogicalKeyboardKey.keyZ
            ? PhysicalKeyboardKey.keyZ
            : PhysicalKeyboardKey.controlLeft;
        HardwareKeyboard.instance.handleKeyEvent(down
            ? KeyDownEvent(
                physicalKey: physical,
                logicalKey: key,
                timeStamp: Duration.zero)
            : KeyUpEvent(
                physicalKey: physical,
                logicalKey: key,
                timeStamp: Duration.zero));
      }
    }

    p.state.busy.addListener(undo);
    await tester.runAsync(() => insertFootage(p.context, p.uiState, p.comp,
        frame: 10, cut: false, picker: () async => [p.still]));
    p.state.busy.removeListener(undo);
    expect(pressed, isTrue);
    expect(p.comp.getLayers(), hasLength(2));
    p.state.project!.undo();
    expect(p.comp.getLayers(), hasLength(1));
    await tester.pump(const Duration(seconds: 6));
  });
}
