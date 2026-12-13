import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/particle_designer.dart';
import 'package:lumit_flutter/panels/shader_editor.dart' show InstanceHome;
import 'package:lumit_flutter/src/rust/api/effect.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets(
      'the designer stages its edits, Cancel puts them back and Use '
      'is one undo step', (tester) async {
    tester.view.physicalSize = const Size(1500, 950);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    final footage = project.importFootage(path: 'C:/clips/shot.mov');
    comp.addFootageLayer(footage: footage, asSequence: false);
    final layer = comp.getLayers().single;
    layer.addEffect(name: 'particulate');
    final head = layer.getEffects().single.id();
    List<List<BridgeParamValue>> values() =>
        [for (final e in layer.getEffects()) e.getInfo().values];

    Future<bool>? shown;
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      size: const Size(1500, 950),
      child: Builder(
        builder: (context) => GestureDetector(
          key: const ValueKey('open'),
          behavior: HitTestBehavior.opaque,
          onTap: () => shown = showParticleDesigner(
            context: context,
            home: InstanceHome.layer(layer),
            layer: layer,
            comp: comp,
            head: head,
            system: head,
            frame: 0,
          ),
        ),
      ),
    ));
    Future<void> open() async {
      await tester.tapAt(const Offset(4, 4));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 50));
      expect(
          find.byKey(const ValueKey('particle-designer-use')), findsOneWidget);
    }

    Future<void> press(String key) async {
      await tester.tap(find.byKey(ValueKey(key)));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 50));
    }

    Future<void> randomise() async {
      final rows = find.byWidgetPredicate((w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>)
              .value
              .startsWith('particle-designer-rows'));
      String shown() => [
            for (final t in tester.widgetList<RichText>(
                find.descendant(of: rows, matching: find.byType(RichText))))
              t.text.toPlainText(),
          ].join();
      final was = shown();
      await press('particle-designer-randomise');
      for (var i = 0; i < 100 && shown() == was; i++) {
        await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 100)));
        await tester.pump();
      }
    }

    final before = values();
    final steps = project.appliedSteps();

    await open();
    await randomise();
    expect(values(), before, reason: 'an edit stays in the window');
    await press('fx-system-add');
    await press('fx-system-new');
    expect(layer.getEffects(), hasLength(2));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyZ);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
    expect(layer.getEffects(), hasLength(1),
        reason: 'undo in the window takes the new system out');
    await press('fx-system-add');
    await press('fx-system-new');
    await press('particle-designer-cancel');
    expect(await shown, isFalse);
    expect(values(), before, reason: 'Cancel puts the effect back');
    expect(project.appliedSteps(), steps);

    await open();
    await randomise();
    await press('particle-designer-use');
    expect(await shown, isTrue);
    expect(values(), isNot(before));
    expect(project.appliedSteps(), steps + 1, reason: 'Use is one step');
    project.undo();
    expect(values(), before);
  });
}
