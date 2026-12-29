import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/particle_designer.dart';
import 'package:lumit_flutter/panels/shader_editor.dart' show InstanceHome;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:uuid/uuid.dart';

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
    comp.addFootageLayer(footage: footage);
    final layer = comp.getLayers().single;
    layer.addEffect(name: 'particulate');
    final head = layer.getEffects().single.id();
    List<List<BridgeParamValue>> values() =>
        [for (final e in layer.getEffects()) e.getInfo().values];

    Future<bool>? shown;
    var frame = 0;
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
            frame: frame,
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

    Future<void> editAmount() async {
      final field = find.byKey(ValueKey('fx-float-$head-overall_amount'));
      await tester.ensureVisible(field);
      await tester.pump();
      await tester.tap(field);
      await tester.pump();
      await tester.enterText(find.byType(EditableText).first, '75');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
    }

    const edited = BridgeEffectValue.float(BridgeScalar.static_(75));
    BridgeEffectValue amount() =>
        layer.getEffects().first.getValue(id: 'overall_amount');

    final before = values();
    final steps = project.appliedSteps();

    await open();
    await editAmount();
    expect(values(), before, reason: 'an edit stays in the window');
    await press('fx-system-add');
    await press('fx-system-new');
    expect(layer.getEffects(), hasLength(2));
    expect(amount(), edited, reason: 'adding a system lands the staged edit');
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyZ);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
    expect(layer.getEffects(), hasLength(1),
        reason: 'undo in the window takes the new system out');
    await press('fx-system-add');
    await press('fx-system-new');
    final second = layer.getEffects().last.id();
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(
        location: tester.getCenter(find.byKey(ValueKey('fx-system-$head'))));
    await tester.pump();
    await press('fx-system-remove-$head');
    await mouse.removePointer();
    expect(layer.getEffects().single.id(), second);
    expect(find.byKey(ValueKey('fx-system-$second')), findsOneWidget,
        reason: 'the list follows the system that is left');
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyZ);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
    expect([for (final e in layer.getEffects()) e.id()], [head, second]);
    await press('particle-designer-cancel');
    expect(await shown, isFalse);
    expect(values(), before, reason: 'Cancel puts the effect back');
    expect(project.appliedSteps(), steps);

    await open();
    await editAmount();
    await press('particle-designer-use');
    expect(await shown, isTrue);
    expect(amount(), edited);
    expect(project.appliedSteps(), steps + 1, reason: 'Use is one step');
    project.undo();
    expect(values(), before);

    frame = 12;
    await open();
    final watch = find.byKey(ValueKey('kf-stopwatch-$head-overall_amount'));
    await tester.ensureVisible(watch);
    await press('kf-stopwatch-$head-overall_amount');
    await press('particle-designer-use');
    final keys = (amount() as BridgeEffectValue_Float).field0;
    expect((keys as BridgeScalar_Keyframed).field0.single.time,
        comp.timeOfFrame(frame: 12),
        reason: "the key goes to the designer's own frame");
  });

  testWidgets('Cancel keeps a relink and puts back only the effect',
      (tester) async {
    tester.view.physicalSize = const Size(1500, 950);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    final footage = project.importFootage(path: 'C:/clips/shot.mov');
    comp.addFootageLayer(footage: footage);
    final layer = comp.getLayers().single;
    layer.addEffect(name: 'particulate');
    final head = layer.getEffects().single.id();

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
    Future<void> press(Finder what) async {
      await tester.tap(what);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 50));
    }

    Finder key(String name) => find.byKey(ValueKey(name));
    final slow = SlowFootage();
    final left = p.state.relink(slow, 'N:/other.mov');
    await tester.tapAt(const Offset(4, 4));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
    await press(key('fx-system-add'));
    await press(key('fx-system-new'));
    expect(layer.getEffects(), hasLength(2));
    await tester.runAsync(() => p.state.relink(footage, silentWavFile()));
    await press(key('particle-designer-cancel'));
    expect(await shown, isFalse);
    expect(layer.getEffects(), hasLength(1));
    expect(footage.filePath(), endsWith('back.wav'));
    slow.done.complete();
    await left;
  });

  testWidgets("a clip's systems are listed and designed on the clip itself",
      (tester) async {
    tester.view.physicalSize = const Size(1500, 950);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    final footage = project.importFootage(path: 'C:/clips/shot.mov');
    comp.addFootageLayer(footage: footage);
    final layer = comp.getLayers().single;
    layer.cutClipAt(frame: 40);
    final [first, last] = [for (final c in layer.getClips()) c.id];
    layer.addEffect(name: 'particulate');
    layer.addClipEffect(clip: first, name: 'particulate');
    layer.addClipEffect(clip: last, name: 'particulate');
    List<BridgeEffectInstance> on(UuidValue clip) =>
        layer.getClipEffects(clip: clip, onCompClock: true);
    List<List<BridgeParamValue>> values(List<BridgeEffectInstance> stack) =>
        [for (final e in stack) e.getInfo().values];
    final head = on(last).single.id();
    final others = [values(layer.getEffects()), values(on(first))];

    final ui = p.uiState..setSelectedComp(comp);
    ui.model.refresh();
    ui.playheadFrame.value = 52;
    ui.selectTimelineClip(layer, last);
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: ui,
      size: const Size(1500, 950),
      child: const EffectControlsPanelFrb(),
    ));
    await tester.pumpAndSettle();
    Finder key(String name) => find.byKey(ValueKey(name));
    Future<void> press(String name) async {
      await tester.ensureVisible(key(name).last);
      await tester.pump();
      await tester.tap(key(name).last);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
    }

    await press('fx-system-add');
    await press('fx-system-new');
    final [_, second] = [for (final e in on(last)) e.id()];
    expect(key('fx-system-$second'), findsOneWidget);
    expect(key('fx-twirl-$second'), findsNothing,
        reason: 'the second system is in the list, not a card of its own');
    await press('fx-system-$second');
    expect(ui.selectedEffectTarget, (layer: layer, clip: last));
    expect(ui.selectedEffects.value, [second]);

    final before = values(on(last));
    final steps = project.appliedSteps();
    await press('fx-design-$head');
    expect(key('particle-designer-use'), findsOneWidget);
    await press('kf-stopwatch-$second-overall_amount');
    await press('particle-designer-use');
    final keyed = on(last).last.getValue(id: 'overall_amount');
    expect(
        ((keyed as BridgeEffectValue_Float).field0 as BridgeScalar_Keyframed)
            .field0
            .single
            .time,
        comp.timeOfFrame(frame: 52));
    expect([values(layer.getEffects()), values(on(first))], others);
    expect(project.appliedSteps(), steps + 1);
    project.undo();
    expect(values(on(last)), before);
    ui.model.refresh();
    await tester.pumpAndSettle();

    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(
        location: tester.getCenter(key('fx-system-$second')));
    await tester.pump();
    await press('fx-system-remove-$second');
    await mouse.removePointer();
    expect([for (final e in on(last)) e.id()], [head]);
    expect([values(layer.getEffects()), values(on(first))], others);
  });
}
