// The shell's keyboard shortcuts, against the real engine.
//
// The port dropped the previous shell's key handler entirely, so nothing on the
// keyboard did anything — space did not play, and Ctrl+Z did not undo. These
// drive `LumitAppView` itself rather than a panel, because the handler is the
// shell's and a panel-level test would not prove it is reachable.

import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/state/comp_time.dart' show markersOf;
import 'package:lumit_flutter/panels/viewer_puppet.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/clipboard.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/group_clock.dart' show clearGroupClocks;
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/state/viewer_view.dart';
import 'package:lumit_flutter/widgets/controls.dart' show Caret, MenuRow;
import 'package:lumit_flutter/widgets/escape_ladder.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Shell shortcuts (frb)', () {
    Future<({LumitState state, LumitUiState uiState})> mount(
        WidgetTester tester) async {
      tester.view.physicalSize = const Size(1800, 1100);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      await tester.pumpWidget(hostPanel(
        child: const LumitAppView(),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();
      return p;
    }

    testWidgets('fronting another comp stops playback', (tester) async {
      final p = await mount(tester);
      final next = p.state.project!.newComposition(name: 'Next');
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump();
      expect(p.uiState.playing.value, isTrue);
      p.uiState.setSelectedComp(next);
      expect(p.uiState.playing.value, isFalse);
      await tester.pumpAndSettle();
    });

    testWidgets('the keyframe keys stop at markers and the work area',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final layer = comp.addSolidLayer();
      layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          BridgeKeyframe(
            time: comp.timeOfFrame(frame: 60),
            value: 50,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
        ]),
      );
      addMarkerFrb(comp, frame: 30);
      comp.setWorkArea(
          span: BridgeSpan(
              inPoint: comp.timeOfFrame(frame: 10),
              outPoint: comp.timeOfFrame(frame: 101),
              startOffset: comp.timeOfFrame(frame: 0)));
      p.uiState.model.refresh();
      await tester.pumpAndSettle();

      final stops = <int>[];
      for (var i = 0; i < 4; i++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.period);
        await tester.pumpAndSettle();
        stops.add(p.uiState.playheadFrame.value);
      }
      expect(stops, [10, 30, 60, 100]);
      await tester.sendKeyEvent(LogicalKeyboardKey.comma);
      await tester.pumpAndSettle();
      expect(p.uiState.playheadFrame.value, 60);
    });

    testWidgets('a marker in a slowed group stops them where it is shown',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final layer = comp.addSolidLayer();
      layer.setMarkers(markers: [
        BridgeMarker(
            id: const Uuid().v4obj(),
            time: comp.timeOfFrame(frame: 30),
            label: '',
            isBeat: false),
      ]);
      final group = comp.createLayerGroup(name: 'Group');
      comp.moveGroupEntries(
          entries: [layer.internallayerId],
          target: group,
          drop: BridgeGroupDrop.inside);
      comp.setGroupRetime(
          group: group,
          enabled: true,
          value: BridgeScalar.keyframed([
            for (final (at, value) in [(0, 0.0), (4, 2.0)])
              BridgeKeyframe(
                  time: BridgeRational(num: at, den: 1),
                  value: value,
                  interpIn: const BridgeSideInterp.linear(),
                  interpOut: const BridgeSideInterp.linear()),
          ]));
      clearGroupClocks();
      p.uiState.setSelection([layer]);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.period);
      await tester.pumpAndSettle();
      expect(p.uiState.playheadFrame.value, 60);
    });

    testWidgets('space plays with the Timeline maximised and with two Viewers',
        (tester) async {
      final p = await mount(tester);
      p.uiState.maximisedPane.value = panesIn(p.uiState.split)
          .firstWhere((pane) => pane.panel == Panel.timeline);
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump();
      expect(p.uiState.playing.value, isTrue, reason: 'no Viewer on screen');
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pumpAndSettle();
      expect(p.uiState.playing.value, isFalse);

      p.uiState.maximisedPane.value = null;
      p.uiState.addViewerPanel();
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump();
      expect(p.uiState.playing.value, isTrue, reason: 'two Viewers, one press');
      p.uiState.stopPlayback();
      await tester.pumpAndSettle();
    });

    /// With the console up, the keyboard is the console's: a
    /// keystroke aimed at its search box must never also run a shell command
    /// — the exact bug was typing over the open console renaming and adding
    /// layers underneath it.
    testWidgets('with the console open, typing cannot run shell commands',
        (tester) async {
      final p = await mount(tester);
      var play = 0;
      p.uiState.playing.addListener(() => play++);

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();

      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pumpAndSettle();
      expect(play, 0, reason: 'the space bar is typing, not the transport');

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pumpAndSettle();
      expect(play, 1, reason: 'closed, the keys are the shell again');
    });

    testWidgets('a word still being composed keeps Enter and Escape',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();

      const word = TextEditingValue(
          text: 'glow',
          selection: TextSelection.collapsed(offset: 4),
          composing: TextRange(start: 0, end: 4));
      tester.testTextInput.updateEditingValue(word);
      await tester.pumpAndSettle();
      expect(find.text('Glow'), findsOneWidget, reason: 'a result to run');
      for (final key in [
        LogicalKeyboardKey.enter,
        LogicalKeyboardKey.escape,
      ]) {
        await tester.sendKeyEvent(key);
        await tester.pumpAndSettle();
        expect(find.text('glow'), findsOneWidget, reason: key.keyLabel);
      }
      expect(comp.getLayers(), isEmpty);

      tester.testTextInput
          .updateEditingValue(word.copyWith(composing: TextRange.empty));
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.text('glow'), findsNothing);
    });

    /// **The recurring space-bar funeral.** Menus, popups and the palette all
    /// live in the Overlay outside the shell's focus scope; any of them could
    /// walk focus away for good, and every shortcut died until something was
    /// clicked. Shortcuts are global now — they work with focus parked
    /// nowhere at all, which is exactly the broken state this reproduces.
    testWidgets('space still toggles when focus has wandered off',
        (tester) async {
      final p = await mount(tester);
      var asked = 0;
      p.uiState.playing.addListener(() => asked++);

      FocusManager.instance.primaryFocus?.unfocus();
      await tester.pump();

      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump();
      expect(asked, 1,
          reason: 'shortcuts must not depend on where focus is sitting');
    });

    /// `Mod`+arrow steps the playhead. The **bare** arrows do not: they
    /// belong to whatever has focus — a list moving its highlight, a field
    /// moving its cursor — which is the whole reason the step took a modifier.
    testWidgets('Ctrl and the arrows step the playhead within the comp',
        (tester) async {
      final p = await mount(tester);

      Future<void> step(LogicalKeyboardKey arrow) async {
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(arrow);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.pump();
      }

      await step(LogicalKeyboardKey.arrowRight);
      expect(p.uiState.playheadFrame.value, 1);

      await step(LogicalKeyboardKey.arrowLeft);
      expect(p.uiState.playheadFrame.value, 0);

      await step(LogicalKeyboardKey.arrowLeft);
      expect(p.uiState.playheadFrame.value, 0);

      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pump();
      expect(p.uiState.playheadFrame.value, 0,
          reason: 'the bare arrows are free for whatever has focus');
    });

    testWidgets('a frame step, Home and End take the playhead off playback',
        (tester) async {
      final p = await mount(tester);
      for (final (key, mod) in [
        (LogicalKeyboardKey.arrowRight, true),
        (LogicalKeyboardKey.home, false),
        (LogicalKeyboardKey.end, false),
      ]) {
        p.uiState.playing.value = true;
        if (mod) await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(key);
        if (mod) await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.pump();
        expect(p.uiState.playing.value, isFalse, reason: key.keyLabel);
      }
    });

    testWidgets('Ctrl+Z undoes and Ctrl+Shift+Z redoes', (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      comp.addSolidLayer();
      expect(comp.getLayers(), hasLength(1));

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyZ);
      await tester.pump();
      expect(comp.getLayers(), isEmpty, reason: 'Ctrl+Z undid the layer');

      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyZ);
      await tester.pump();
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      expect(comp.getLayers(), hasLength(1),
          reason: 'and Ctrl+Shift+Z put it back');
    });

    testWidgets('Delete removes the selected layer, and nothing without one',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      comp.addSolidLayer();

      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.pump();
      expect(comp.getLayers(), hasLength(1));

      p.uiState.selectedLayer.value = comp.getLayers().single;
      p.uiState.activePane.value = Panel.timeline.pane();
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.pump();
      expect(comp.getLayers(), isEmpty);
      expect(p.uiState.selectedLayer.value, isNull,
          reason: 'the selection cannot outlive the layer');
    });

    testWidgets('a held Delete stops at what was picked', (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      p.uiState.setSelection([comp.addSolidLayer()]);
      p.uiState.activePane.value = Panel.timeline.pane();
      var keys = 1;
      p.uiState.deleteClaim = () => keys-- > 0;
      await tester.sendKeyDownEvent(LogicalKeyboardKey.delete);
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.delete);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.delete);
      await tester.pump();
      expect(comp.getLayers(), hasLength(1));
    });

    testWidgets('a held switch key flips it once', (tester) async {
      final p = await mount(tester);
      final layer = p.uiState.selectedComp!.addSolidLayer();
      p.uiState.model.refresh();
      p.uiState.setSelection([layer]);
      p.uiState.activePane.value = Panel.timeline.pane();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.keyX);
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.keyX);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.keyX);
      await tester.pump();
      expect(layer.getInfo().switches.visible, isFalse);
    });

    testWidgets('the eye key passes over locked layers', (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final open = comp.addSolidLayer();
      final locked = comp.addSolidLayer();
      locked.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
      p.uiState.model.refresh();
      p.uiState.activePane.value = Panel.timeline.pane();
      for (final picked in [[locked], [locked, open]]) {
        p.uiState.setSelection(picked);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
        await tester.pump();
        expect(tester.takeException(), isNull);
      }
      expect(locked.getInfo().switches.visible, isTrue);
      expect(open.getInfo().switches.visible, isFalse);
    });

    testWidgets('Backspace takes a stroke or a pin and leaves the layer',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final layer = comp.addSolidLayer();
      UuidValue id() => UuidValue.fromString(const Uuid().v4());
      layer.addStroke(
        stroke: BridgeStroke(
          id: id(),
          name: 'Brush 1',
          points: const [BridgeStrokePoint(x: 10, y: 10, pressure: 1)],
          colour: const BridgeColourRgba(r: 1, g: 0, b: 0, a: 1),
          width: 20,
          hardness: 0.8,
          shape: BridgeBrushShape.round,
          opacity: 100,
          start: const BridgeScalar.static_(0),
          end: const BridgeScalar.static_(100),
          mode: BridgePaintMode.paint,
          blend: 0,
          cloneOffsetX: 0,
          cloneOffsetY: 0,
        ),
      );
      layer.setPuppet(
        puppet: BridgePuppet(
          referenceTime: comp.timeOfFrame(frame: 0),
          density: 10,
          expansion: 8,
          pins: [
            BridgePuppetPin(
              id: id(),
              name: 'Position 1',
              kind: BridgePuppetPinKind.position,
              x: const BridgeScalar.static_(400),
              y: const BridgeScalar.static_(300),
              rotation: const BridgeScalar.static_(0),
              scale: const BridgeScalar.static_(100),
              amount: const BridgeScalar.static_(0),
              extent: 0,
            ),
          ],
        ),
      );
      p.uiState.setSelection([layer]);
      p.uiState.activePane.value = Panel.viewer.pane();
      p.uiState.tools.select(ToolMode.brush);
      p.uiState.model.refresh();
      await tester.pump();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      await tester.pump();
      expect(comp.getLayers(), hasLength(1));
      expect(layer.getPaint(), isEmpty);

      p.uiState.tools.select(ToolMode.puppetStarch);
      await tester.pump();
      p.uiState.tools.select(ToolMode.puppetPosition);
      await tester.pump();
      (double, double) mesh() =>
          (layer.getPuppet()!.density, layer.getPuppet()!.expansion);
      expect(mesh(), (10, 8));
      p.uiState.tools.puppetDensity = 30;
      expect(mesh(), (30, 8));
      p.uiState.model.refresh();
      await tester.pump();
      final view = find.byType(ViewerPuppetLayer);
      final box = tester.widget<ViewerPuppetLayer>(view).boxes.single;
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(
          location: tester.getTopLeft(view) +
              box.map.toScreen(400, 300));
      await mouse.moveBy(const Offset(1, 0));
      await tester.pump();
      p.uiState.activePane.value = Panel.viewer.pane();
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      await tester.pump();
      expect(comp.getLayers(), hasLength(1));
      expect(layer.getPuppet()?.pins ?? const [], isEmpty);
    });

    testWidgets('Delete leaves a locked layer and takes the rest',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      for (var i = 0; i < 3; i++) {
        comp.addSolidLayer();
      }
      final layers = comp.getLayers();
      layers[1].setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
      p.uiState.model.refresh();
      p.uiState.setSelection(layers);
      p.uiState.activePane.value = Panel.timeline.pane();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.pump();
      expect(comp.getLayers().single.internallayerId,
          layers[1].internallayerId);
      expect(p.uiState.selectedLayers.value, isEmpty);
    });

    testWidgets('Delete in Effect controls leaves the layer', (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final layer = comp.addSolidLayer();
      layer.addEffect(name: 'blur');
      layer.addEffect(name: 'invert');
      p.uiState.selectedLayer.value = comp.getLayers().single;
      p.uiState.activePane.value = Panel.effectControls.pane();
      await tester.pump();

      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.pump();
      expect(comp.getLayers(), hasLength(1),
          reason: 'nothing picked is not a reason to delete the layer');

      final stack = comp.getLayers().single.getEffects();
      p.uiState.setEffectSelection(comp.getLayers().single, [stack[0].id()]);
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.pump();
      expect(comp.getLayers(), hasLength(1), reason: 'the layer stayed');
      expect([
        for (final e in comp.getLayers().single.getEffects()) e.name()
      ], [
        stack[1].name()
      ], reason: 'and the picked effect went');
    });

    /// **Ctrl+Alt+T is the Retime chord**: After Effects' own Time Remap
    /// chord, and one Windows cannot steal. On gives the layer a Retime; off
    /// removes the property rather than leaving a flattened curve behind.
    testWidgets('Ctrl+Alt+T toggles the selected layer\'s Retime',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final source = p.state.project!.newComposition(name: 'Shot');
      final layer = comp.addPrecompLayer(comp: source);
      p.uiState.setSelection([layer]);
      p.uiState.model.refresh();
      await tester.pump();

      Future<void> press() async {
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyT);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.pump();
      }

      await press();
      expect(layer.getRetimeProperty(), isNotNull);
      await press();
      expect(layer.getRetimeProperty(), isNull);
    });

    testWidgets('Alt+Shift+P keys Position, Shift+= steps the blend mode',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final layer = comp.addSolidLayer();
      p.uiState.setSelection([layer]);
      p.uiState.playheadFrame.value = 12;
      p.uiState.model.refresh();
      await tester.pump();

      Future<void> press(LogicalKeyboardKey key, {bool alt = false}) async {
        if (alt) await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyEvent(key);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
        if (alt) await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
        await tester.pump();
      }

      await press(LogicalKeyboardKey.keyP, alt: true);
      final keyed = layer.getTransform().positionX;
      expect(keyed, isA<BridgeScalar_Keyframed>());
      expect(
          comp.frameAtTime(
              time: (keyed as BridgeScalar_Keyframed).field0.single.time),
          12,
          reason: 'one key, on the playhead');
      expect(layer.getTransform().positionY, isA<BridgeScalar_Keyframed>(),
          reason: 'both axes of the row');

      await press(LogicalKeyboardKey.keyP, alt: true);
      expect(layer.getTransform().positionX, isA<BridgeScalar_Static>(),
          reason: 'the second press takes the key away');

      expect(layer.getBlend(), 0);
      await press(LogicalKeyboardKey.equal);
      expect(layer.getBlend(), 1);
      await press(LogicalKeyboardKey.minus);
      expect(layer.getBlend(), 0);
    });

    testWidgets('Ctrl+Y and Ctrl+Alt+Y add a Solid and an Adjustment layer',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      expect(comp.getLayers(), isEmpty);

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyY);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('layer-settings-confirm')));
      await tester.pumpAndSettle();
      expect(comp.getLayers().single.getKind(), BridgeLayerKind.solid);

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyY);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      expect(comp.getLayers().map((l) => l.getKind()),
          [BridgeLayerKind.adjustment, BridgeLayerKind.solid]);

      p.uiState.setSelection([comp.getLayers().last]);
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyY);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('layer-settings-confirm')));
      await tester.pumpAndSettle();
      expect(comp.getLayers().map((l) => l.getKind()), [
        BridgeLayerKind.adjustment,
        BridgeLayerKind.solid,
        BridgeLayerKind.solid,
      ], reason: 'above the selected layer, not at the top');
    });

    /// Otherwise every letter typed into a layer name would also be a command.
    ///
    /// Driven through the Timeline's own search field, which lives inside the
    /// shell exactly as a rename field does — a field mounted *beside* the
    /// shell would not exercise the gate at all, since its keys never reach the
    /// shell's handler in the first place.
    testWidgets('a focused text field keeps its keys', (tester) async {
      final p = await mount(tester);
      var asked = 0;
      p.uiState.playing.addListener(() => asked++);

      final search = find.byKey(const ValueKey('tl-search'));
      expect(search, findsOneWidget, reason: 'the Timeline is in the shell');
      await tester.tap(search);
      await tester.pump();

      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump();
      expect(asked, 0,
          reason: 'the space went into the field, not the transport');

      FocusManager.instance.primaryFocus?.unfocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pump();
      expect(asked, 1);
    });

    testWidgets('a box with words keeps I and O, and gives the keys back',
        (tester) async {
      final p = await mount(tester);
      p.uiState.selectedLayer.value = p.uiState.selectedComp!.addSolidLayer();
      p.uiState.playheadFrame.value = 9;
      await tester.pumpAndSettle();
      final zoom = find.byKey(const ValueKey('viewer-zoom'));
      final editor =
          find.descendant(of: zoom, matching: find.byType(EditableText));
      Finder reads(String text) =>
          find.descendant(of: zoom, matching: find.text(text));
      Future<void> press(Finder at) async {
        await tester.tap(at, kind: PointerDeviceKind.mouse);
        await tester.pumpAndSettle();
      }

      Future<void> plays(String after) async {
        await tester.sendKeyEvent(LogicalKeyboardKey.space);
        await tester.pump();
        expect(p.uiState.playing.value, isTrue, reason: after);
        p.uiState.stopPlayback();
        p.uiState.playheadFrame.value = 9;
        await tester.pumpAndSettle();
      }

      final arrow = find.descendant(of: zoom, matching: find.byType(Caret));
      await press(arrow);
      await press(find.descendant(
          of: find.byType(MenuRow), matching: find.text('100%')));
      expect(reads('100%'), findsOneWidget);
      await plays('a pick');
      await press(find.byKey(const ValueKey('viewer-stage')));
      expect(reads('100%'), findsOneWidget);

      await press(zoom);
      for (final key in [LogicalKeyboardKey.keyI, LogicalKeyboardKey.keyO]) {
        await tester.sendKeyEvent(key);
        await tester.pump();
        expect(editor, findsOneWidget);
        expect(p.uiState.playheadFrame.value, 9);
      }
      await tester.enterText(editor, 'fit');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(reads('Fit'), findsOneWidget);
      await plays('Enter');
    });

    /// **Ctrl+S did nothing.** `file.save` was in the keymap from the day the
    /// keymap came back, but the shell's dispatch had no case for it — so the
    /// chord resolved to an action nobody ran and the status line went on
    /// saying "Unsaved changes". Saved to a path already, so no picker
    /// is involved: this is about the dispatch, not the dialogue.
    testWidgets('Ctrl+S saves the project', (tester) async {
      final p = await mount(tester);
      final dir = Directory.systemTemp.createTempSync('lumit-save');
      addTearDown(() => dir.deleteSync(recursive: true));
      // Off the fake clock: a bridge Future only completes on the real event
      // loop (which is also why the chord below is settled, not pumped).
      await tester.runAsync(
          () => p.state.project!.save(path: '${dir.path}/scene.lumit'));

      p.uiState.selectedComp!.addSolidLayer();
      p.state.notifyDocumentChanged();
      await tester.pump();
      expect(p.state.project!.isDirty(), isTrue, reason: 'there is work to lose');

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyS);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await settleFrb(tester, until: () => !p.state.project!.isDirty());

      expect(p.state.project!.isDirty(), isFalse,
          reason: 'the chord reached the same save the File menu runs');
    });

    testWidgets('B and N set the work area from the playhead', (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      expect(comp.getWorkArea(), isNull, reason: 'a new comp has none set');

      p.uiState.playheadFrame.value = 12;
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.keyB);
      await tester.pump();
      expect(comp.frameAtTime(time: comp.getWorkArea()!.inPoint), 12);

      p.uiState.playheadFrame.value = 30;
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.keyN);
      await tester.pump();
      final work = comp.getWorkArea()!;
      expect(comp.frameAtTime(time: work.inPoint), 12,
          reason: 'setting the end leaves the start alone');
      expect(comp.frameAtTime(time: work.outPoint), 31,
          reason: 'the frame under the playhead is the last one inside');
    });

    testWidgets('Shift+1 sets marker 1 and the bare 1 returns to it',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;

      p.uiState.playheadFrame.value = 24;
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.digit1);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();

      final marker = comp.getMarkers().single;
      expect(marker.label, '1', reason: 'the digit is what the marker says');
      expect(comp.frameAtTime(time: marker.time), 24);

      p.uiState.playheadFrame.value = 0;
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.digit1);
      await tester.pump();
      expect(p.uiState.playheadFrame.value, 24,
          reason: 'the bare digit went back to the marker');
    });

    testWidgets('Ctrl+C copies the selected layer, Ctrl+V pastes it',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final layer = comp.addSolidLayer();
      p.uiState.setSelection([layer]);
      await tester.pump();
      // A system clipboard that keeps what Copy mirrors to it, as the real one
      // does. Paste asks it whether something else was copied since.
      String? mirrored;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform, (call) async {
        if (call.method == 'Clipboard.setData') {
          mirrored = (call.arguments as Map)['text'] as String?;
        }
        if (call.method == 'Clipboard.getData') return {'text': mirrored};
        return null;
      });
      addTearDown(() => tester.binding.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, null));

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
      await tester.pump();
      expect(p.uiState.clipboard.kind, ClipboardKind.layer,
          reason: 'the chord reached the same call the Edit menu makes');

      await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      expect(comp.getLayers(), hasLength(2),
          reason: 'and Ctrl+V put the copy back into the composition');

      final elsewhere = mirrored;
      p.uiState.setSelection([comp.addNullLayer()]);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
      await tester.pump();
      mirrored = elsewhere;
      await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      for (var i = 0; i < 40 && comp.getLayers().length < 4; i++) {
        await tester.runAsync(() => Future.delayed(const Duration(milliseconds: 25)));
        await tester.pump();
      }
      p.uiState.model.refresh();
      final kinds = [for (final e in p.uiState.model.layers) e.info.kind];
      expect(kinds, hasLength(4));
      expect(kinds.where((k) => k == BridgeLayerKind.nullLayer), hasLength(1),
          reason: 'what was copied last came from another window');
    });

    /// `M` still reveals Masks in the Timeline, which is why the plain marker
    /// key is `Shift+M`.
    testWidgets('Cut selects clips on the left and adjusts time on the right before saving a marker',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      comp.addSequenceLayer();
      final work = BridgeSpan(
        inPoint: comp.timeOfFrame(frame: 10),
        outPoint: comp.timeOfFrame(frame: 60),
        startOffset: comp.timeOfFrame(frame: 0),
      );
      comp.setWorkArea(span: work);
      p.uiState.model.refresh();
      p.uiState.workspace.applyWorkspacePreset(WorkspacePreset.cut);
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('tl-work-area')), findsNothing);

      final lane = tester.getRect(find.byKey(const ValueKey('ctl-lane-pointer')));
      final from = lane.topLeft + const Offset(45, 28);
      await tester.dragFrom(from, const Offset(95, 0));
      await tester.pumpAndSettle();
      expect(p.uiState.activeCutTimeSelection, isNull);
      final right = await tester.startGesture(from,
          kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
      await right.moveBy(const Offset(95, 0));
      await right.up();
      await tester.pumpAndSettle();
      final range = p.uiState.activeCutTimeSelection;
      expect(range, isNotNull);
      expect(p.uiState.playheadFrame.value, range!.start);

      final leftGrip = find.byKey(const ValueKey('ctl-region-start'));
      final rightGrip = find.byKey(const ValueKey('ctl-region-end'));
      await tester.drag(leftGrip, const Offset(21, 0));
      await tester.pumpAndSettle();
      final resized = p.uiState.activeCutTimeSelection!;
      expect(resized.start, greaterThan(range.start));
      expect(resized.end, range.end);
      await tester.drag(rightGrip, const Offset(26, 0));
      await tester.pumpAndSettle();
      expect(p.uiState.activeCutTimeSelection!.start, resized.start);
      expect(p.uiState.activeCutTimeSelection!.end, greaterThan(range.end));
      final cancel = await tester.startGesture(tester.getCenter(leftGrip));
      final before = p.uiState.activeCutTimeSelection;
      await cancel.moveBy(const Offset(20, 0));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await cancel.up();
      await tester.pumpAndSettle();
      expect(p.uiState.activeCutTimeSelection, before);
      p.uiState.cutTimeSelection.value = range;
      await tester.pumpAndSettle();

      Future<void> mark() async {
        await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyM);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
        await tester.pumpAndSettle();
      }

      await mark();
      final region = markersOf(comp).single;
      expect(comp.frameAtTime(time: region.time), range.start);
      expect(region.durationFrames, range.end - range.start);
      expect(comp.getWorkArea(), work);

      final frame = p.uiState.playheadFrame.value;
      await tester.tapAt(from + const Offset(140, 0));
      expect(p.uiState.activeCutTimeSelection, isNull);
      expect(p.uiState.playheadFrame.value, frame);
      final ticks = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
      await tester.tapAt(ticks.topLeft + Offset(185, ticks.height / 4));
      await tester.pumpAndSettle();
      expect(p.uiState.playheadFrame.value, greaterThan(range.end));
      await mark();
      final point = markersOf(comp).last;
      expect(comp.frameAtTime(time: point.time), p.uiState.playheadFrame.value);
      expect(point.durationFrames, isNull);

      await tester.tap(find.byKey(ValueKey('tl-marker-${region.id}')),
          buttons: kSecondaryMouseButton, kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('ctl-region-select')));
      await tester.pumpAndSettle();
      expect(p.uiState.activeCutTimeSelection, range);
      expect(p.uiState.playheadFrame.value, range.start);

      final rulerFinder = find.byKey(const ValueKey('tl-ruler'));
      final ruler = tester.getRect(rulerFinder);
      final axis = tester.widget<TimelineRuler>(find.byType(TimelineRuler)).axis;
      final edge = ruler.topLeft + Offset(
          axis.xOf(range.start) * ruler.width / axis.width, ruler.height / 4);
      final scrub = await tester.startGesture(
          edge - const Offset(32, 0), kind: PointerDeviceKind.mouse);
      await tester.pump(const Duration(milliseconds: 60));
      await scrub.moveTo(edge - const Offset(8, 0));
      await tester.pump();
      await scrub.moveTo(edge + const Offset(4, 0));
      await tester.pump();
      final latch = find.byKey(const ValueKey('tl-latched-marker'));
      expect(latch, findsOneWidget);
      expect(p.uiState.playheadFrame.value, range.start);
      await scrub.moveTo(edge + const Offset(18, 0));
      await tester.pump();
      expect(latch, findsNothing);
      await scrub.up();
    });

    testWidgets('a time selection takes priority over a picked clip without losing the clipboard',
        (tester) async {
      final p = await mount(tester);
      final ui = p.uiState;
      final comp = ui.selectedComp!;
      final nested = p.state.project!.newComposition(name: 'Insert');
      final target = comp.addSequenceLayer();
      comp.cutPlaceComp(target: target, comp: nested, atFrame: 0);
      ui.model.refresh();
      ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
      ui.activePane.value = Panel.cutTimeline.pane();
      await tester.pumpAndSettle();
      final clip = target.getClips().single;
      ui.selectTimelineClip(target, clip.id);
      ui.cutTimeSelection.value = (comp: comp.internalid, start: 10, end: 30);
      await tester.pumpAndSettle();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      expect(target.getClips().single.id, clip.id);
      target.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final frame in [20, 60, 65, 70, 120])
            BridgeKeyframe(
              time: comp.timeOfFrame(frame: frame),
              value: frame / 2,
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      List<int> frames() => [
        for (final key in (target.getTransform().opacity as BridgeScalar_Keyframed).field0)
          comp.frameAtTime(time: key.time)
      ];
      ui.model.refresh();
      await tester.pumpAndSettle();
      ui.cutTimeSelection.value = (comp: comp.internalid, start: 60, end: 70);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pumpAndSettle();
      expect(target.getClips().last.endFrame, clip.endFrame - 10);
      expect(frames(), [20, 59, 60, 110]);
      final joined = (target.getTransform().opacity as BridgeScalar_Keyframed).field0;
      expect(joined[1].value, closeTo(29.5, 1e-9));
      expect(joined[1].interpOut, const BridgeSideInterp.hold());
      expect(joined[2].value, 35);
      p.state.project!.undo();
      expect(frames(), [20, 60, 65, 70, 120]);
      p.state.project!.redo();
      expect(frames(), [20, 59, 60, 110]);
      expect(ui.activeCutTimeSelection, isNull);
      final paste = comp.cutRipplePaste(atFrame: 0, target: target);
      expect(paste.endFrame, 20);
      expect(frames(), [40, 79, 80, 130]);
      ui.model.refresh();
      ui.cutTimeSelection.value = (comp: comp.internalid, start: 80, end: 110);
      await tester.pumpAndSettle();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      expect(ui.activeCutTimeSelection, isNull);
      expect(target.getClips().map((c) => (c.startFrame, c.endFrame)),
          unorderedEquals([(0, 20), (20, 80), (80, clip.endFrame - 20)]));
      expect(comp.cutRipplePaste(atFrame: 0, target: target).endFrame, 30);
    });

    testWidgets('scrubbing to a clip highlights just its track edge', (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final nested = p.state.project!.newComposition(name: 'Insert');
      final target = comp.addSequenceLayer();
      comp.cutPlaceComp(target: target, comp: nested, atFrame: 400);
      comp.addSequenceLayer();
      p.uiState.model.refresh();
      p.uiState.workspace.applyWorkspacePreset(WorkspacePreset.cut);
      await tester.pumpAndSettle();
      final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
      final axis = tester.widget<TimelineRuler>(find.byType(TimelineRuler)).axis;
      final edge = ruler.topLeft + Offset(axis.xOf(400) * ruler.width / axis.width, ruler.height / 4);
      final drag = await tester.startGesture(edge - const Offset(34, 0), kind: PointerDeviceKind.mouse);
      await tester.pump(const Duration(milliseconds: 60));
      await drag.moveTo(edge - const Offset(8, 0));
      await tester.pump();
      await drag.moveTo(edge + const Offset(3, 0));
      await tester.pump();
      expect(p.uiState.playheadFrame.value, 400);
      final cue = find.byKey(const ValueKey('ctl-latched-edge'));
      final lit = tester.getRect(cue);
      final row = tester.getRect(find.byKey(ValueKey('ctl-row-${target.internallayerId}')));
      expect(lit.top, greaterThanOrEqualTo(row.top));
      expect(lit.bottom, lessThanOrEqualTo(row.bottom));
      expect(lit.width, lessThan(7));
      await drag.up();
      await tester.pump();
      expect(cue, findsNothing);
    });

    testWidgets('Shift+M drops a marker at the playhead', (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;

      p.uiState.playheadFrame.value = 9;
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyM);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();

      expect(comp.getMarkers(), hasLength(1));
      expect(comp.getMarkers().single.label, isEmpty);
      expect(comp.frameAtTime(time: comp.getMarkers().single.time), 9);
    });

    /// The Viewer's own chords (docs/07 §15). They are scoped to the Viewer
    /// context, so the panel has to be the active one for them to mean
    /// anything at all — which is the half of this that a Global-context test
    /// would not prove.
    testWidgets('Ctrl+J and its siblings set the preview resolution',
        (tester) async {
      final p = await mount(tester);
      p.uiState.activePane.value = Panel.viewer.pane();
      await tester.pump();

      Future<void> chord(List<LogicalKeyboardKey> modifiers,
          LogicalKeyboardKey key) async {
        for (final m in modifiers) {
          await tester.sendKeyDownEvent(m);
        }
        await tester.sendKeyEvent(key);
        for (final m in modifiers.reversed) {
          await tester.sendKeyUpEvent(m);
        }
        await tester.pump();
      }

      await chord(
        [LogicalKeyboardKey.controlLeft, LogicalKeyboardKey.shiftLeft],
        LogicalKeyboardKey.keyJ,
      );
      expect(p.uiState.previewResolution, PreviewResolution.half);

      await chord([LogicalKeyboardKey.controlLeft], LogicalKeyboardKey.keyJ);
      expect(p.uiState.previewResolution, PreviewResolution.full);
    });

    /// The magnification chords do not zoom here — they *ask* the Viewer to,
    /// because "fit" is a rule only the panel can resolve.
    testWidgets('Ctrl+= asks the Viewer for a magnification', (tester) async {
      final p = await mount(tester);
      p.uiState.activePane.value = Panel.viewer.pane();
      await tester.pump();

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.equal);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();

      expect(p.uiState.viewerZoomRequest.value?.$2, ViewerZoomCommand.zoomIn);
    });

    /// **Slide and trim are two key pairs** (A8, docs/07 §4.4). `[` and `]`
    /// put the layer's in or out point on the playhead by **moving the whole
    /// layer**, and a layer's keyframes are timed against its own clock — they
    /// reach the composition's through the start offset, which travels
    /// with a move — so the animation goes with the bar. `Alt` makes it a trim:
    /// one edge moves over content that stays put, and every keyframe is
    /// exactly where it was.
    ///
    /// The pair reads as one claim and is asserted as one: a `[` that carried
    /// no keyframes, or an `Alt+[` that carried them, would each be the whole
    /// distinction gone.
    testWidgets('[ slides the layer with its keyframes, Alt+[ trims without',
        (tester) async {
      final p = await mount(tester);
      final comp = p.uiState.selectedComp!;
      final layer = comp.addSolidLayer();
      layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final f in [10, 40])
            BridgeKeyframe(
              time: comp.timeOfFrame(frame: f),
              value: f.toDouble(),
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      p.uiState.setSelection([layer]);
      p.uiState.model.refresh();
      await tester.pump();

      List<int> keyFrames() => [
            for (final k
                in (layer.getTransform().opacity as BridgeScalar_Keyframed)
                    .field0)
              comp.frameAtTime(time: k.time)
          ];
      int inFrame() => comp.frameAtTime(time: layer.getSpan().inPoint);
      int outFrame() => comp.frameAtTime(time: layer.getSpan().outPoint);

      expect(inFrame(), 0);
      final was = outFrame();
      expect(keyFrames(), [10, 40]);

      p.uiState.playheadFrame.value = 20;
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.bracketLeft);
      await tester.pump();
      expect(inFrame(), 20);
      expect(outFrame(), was + 20, reason: 'the tail travelled the same way');
      expect(keyFrames(), [30, 60], reason: 'the keyframes slid with the bar');

      p.uiState.playheadFrame.value = 25;
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.bracketLeft);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
      await tester.pump();
      expect(inFrame(), 25, reason: 'the head was trimmed to the playhead');
      expect(outFrame(), was + 20, reason: 'and the tail was left alone');
      expect(keyFrames(), [30, 60], reason: 'a trim moves no keyframes');
    });

    group('the navigation chords the table shipped', () {
      Future<void> chord(WidgetTester tester, LogicalKeyboardKey key,
          {bool shift = false}) async {
        if (shift) await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyEvent(key);
        if (shift) await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
        await tester.pump();
      }

      testWidgets('X in the Timeline turns the eye off for the selection',
          (tester) async {
        final p = await mount(tester);
        final comp = p.uiState.selectedComp!;
        final a = comp.addSolidLayer();
        final b = comp.addSolidLayer();
        p.uiState.setSelection([a, b]);
        p.uiState.activePane.value = Panel.timeline.pane();
        p.uiState.model.refresh();
        await tester.pump();

        await chord(tester, LogicalKeyboardKey.keyX);
        expect(a.getSwitches().visible, isFalse);
        expect(b.getSwitches().visible, isFalse,
            reason: 'the whole selection, not the primary alone');
      });

      testWidgets('the timeline keeps the keyboard through a workspace change',
          (tester) async {
        final p = await mount(tester);
        final ui = p.uiState;
        final layer = ui.selectedComp!.addSolidLayer();
        ui.model.refresh();
        ui.setSelection([layer]);
        ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
        await tester.pumpAndSettle();
        ui.activePane.value = Panel.cutTimeline.pane();
        ui.workspace.applyWorkspacePreset(WorkspacePreset.edit);
        await tester.pumpAndSettle();
        expect(ui.activePanel, Panel.timeline);
        await chord(tester, LogicalKeyboardKey.keyX);
        expect(layer.getSwitches().visible, isFalse);
        ui.activePane.value = Panel.shots.pane();
        ui.workspace.applyWorkspacePreset(WorkspacePreset.cut);
        expect(ui.activePanel, isNull);
      });

      testWidgets('F10 to F12 switch 3D views and Escape waits its turn',
          (tester) async {
        final p = await mount(tester);
        final ui = p.uiState;
        ui.activePane.value = Panel.timeline.pane();
        await tester.pump();
        final id = ui.views.active!.engineId;

        await chord(tester, LogicalKeyboardKey.f10);
        expect(ui.viewOf(id), ViewerView.front);
        await chord(tester, LogicalKeyboardKey.f11, shift: true);
        expect(ui.viewSlotOf(1), ViewerView.front, reason: 'Shift assigns');
        await chord(tester, LogicalKeyboardKey.f12);
        expect(ui.viewOf(id), ViewerView.activeCamera);

        ui.activePane.value = Panel.viewer.pane();
        await tester.pump();
        var menuOpen = true;
        final release = EscapeLadder.register(EscapeRung.popup, () {
          if (!menuOpen) return false;
          menuOpen = false;
          return true;
        });
        addTearDown(release);
        await chord(tester, LogicalKeyboardKey.escape);
        expect(menuOpen, isFalse);
        expect(ui.viewOf(id), ViewerView.activeCamera);
        await chord(tester, LogicalKeyboardKey.escape);
        expect(ui.viewOf(id), ViewerView.front, reason: 'the last 3D view');
        await chord(tester, LogicalKeyboardKey.escape);
        expect(ui.viewOf(id), ViewerView.activeCamera, reason: 'and back');
      });
    });
  }, skip: !engineAvailable);
}
