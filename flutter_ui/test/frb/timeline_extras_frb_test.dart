import 'package:lumit_flutter/src/rust/api/cut/selection.dart';

import 'dart:io';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/clip_curve_clock.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/retime_commands.dart' show reverseClips;
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';

import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/state/comp_time.dart' show writeMarkers;
import 'package:lumit_flutter/widgets/ui_scale.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Timeline chrome (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference comp})
        withComp() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp);
    }

    Future<void> mount(WidgetTester tester, dynamic p) async {
      // The outline alone is 800 px of columns; the default 800×600 test
      // surface would push its right edge (and the lanes) off screen.
      tester.view.physicalSize = const Size(1280, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(1280, 600),
      ));
      await tester.pump();
    }

    Future<void> openMore(WidgetTester tester) async {
      await tester.tap(find.byKey(const ValueKey('tl-more')));
      await tester.pumpAndSettle();
    }

    testWidgets('the comp tabs show the open comps and front one',
        (tester) async {
      final p = withComp();
      final second = p.state.project!.newComposition(name: 'Titles');
      await mount(tester, p);

      expect(find.byKey(ValueKey<String>('tl-tab-${p.comp.internalid}')),
          findsOneWidget);
      expect(find.byKey(ValueKey<String>('tl-tab-${second.internalid}')),
          findsNothing,
          reason: 'a comp nobody has fronted is not an open tab');

      p.uiState.setSelectedComp(second);
      await tester.pump();
      final tab = find.byKey(ValueKey<String>('tl-tab-${second.internalid}'));
      expect(tab, findsOneWidget, reason: 'fronting a comp opens its tab');

      await tester
          .tap(find.byKey(ValueKey<String>('tl-tab-${p.comp.internalid}')));
      await tester.pump();
      expect(p.uiState.selectedComp?.internalid, p.comp.internalid);
      expect(tab, findsOneWidget, reason: 'switching away keeps the tab open');

      Future<void> wheel() async {
        await tester.sendEventToBinding(PointerScrollEvent(
            position: tester.getCenter(tab),
            scrollDelta: const Offset(0, 100)));
        await tester.pump();
      }

      await wheel();
      expect(p.uiState.selectedComp?.internalid, second.internalid);
      await wheel();
      expect(p.uiState.selectedComp?.internalid, second.internalid);
      p.uiState.workspace.interface.wheelLoopsTabs = true;
      await wheel();
      expect(p.uiState.selectedComp?.internalid, p.comp.internalid);
    });

    testWidgets('closing a comp tab keeps the comp and fronts a neighbour',
        (tester) async {
      final p = withComp();
      final second = p.state.project!.newComposition(name: 'Titles');
      p.uiState.setSelectedComp(second);
      await mount(tester, p);

      await tester.tap(
          find.byKey(ValueKey<String>('tl-tab-close-${second.internalid}')));
      await tester.pump();

      expect(find.byKey(ValueKey<String>('tl-tab-${second.internalid}')),
          findsNothing);
      expect(p.uiState.selectedComp?.internalid, p.comp.internalid,
          reason: 'the neighbour fronted');
      expect(p.state.comps().map((c) => c.$2), contains('Titles'),
          reason: 'closing a tab never deletes the comp');

      await tester.tap(
          find.byKey(ValueKey<String>('tl-tab-close-${p.comp.internalid}')));
      await tester.pump();
      expect(p.uiState.selectedComp, isNull);
      expect(find.text('No composition'), findsOneWidget);
    });

    testWidgets("a tab's Flowchart is the composition on the tab",
        (tester) async {
      final p = withComp();
      final second = p.state.project!.newComposition(name: 'Titles');
      p.uiState.setSelectedComp(second);
      await mount(tester, p);

      await tester.tap(
          find.byKey(ValueKey<String>('tl-tab-${p.comp.internalid}')),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('tl-tab-menu-flowchart')));
      await tester.pumpAndSettle();
      expect(
          find.descendant(
              of: find.byKey(const ValueKey('flowchart-centre')),
              matching: find.text('Scene')),
          findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
    });

    testWidgets('the Markers window keeps its buttons with many markers',
        (tester) async {
      final p = withComp();
      for (var i = 0; i < 60; i++) {
        addMarkerFrb(p.comp, frame: i);
      }
      await mount(tester, p);
      showMarkerEditorFrb(
          context: tester.element(find.byType(TimelinePanelFrb)),
          comp: p.comp,
          playheadFrame: 0);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      await tester.tap(find.byKey(const ValueKey('marker-close')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('marker-close')), findsNothing);
    });

    /// **The bridge error where the Timeline should be.** Pre-compose, step
    /// into the new comp, undo: the layers come back and the comp they were
    /// packed into stops existing — with the Timeline still fronting it, every
    /// panel read a comp the engine had never heard of. What has gone cannot
    /// stay fronted, so the user goes back where they came from.
    testWidgets('undoing away the fronted comp goes back to the previous one',
        (tester) async {
      final p = withComp();
      p.comp.addSolidLayer();
      final packed = p.comp.precompose(
        layerIds: [p.comp.getLayers().single.internallayerId],
        name: 'Packed',
        leaveAttributes: false,
        adjustDuration: false,
      );
      final inner = switch (packed.getSourceItem()!) {
        ItemReference_Composition(:final field0) => field0,
        _ => throw StateError('a Precomp layer draws from a composition'),
      };
      p.uiState.setSelectedComp(inner);
      await mount(tester, p);
      expect(p.uiState.selectedComp?.internalid, inner.internalid);

      p.state.project!.undo();
      // What the engine's change event calls. A gone comp moved no revision,
      // so this used to say nothing and the comp stayed fronted.
      p.uiState.model.refreshIfMoved();
      await tester.pump();

      expect(p.uiState.selectedComp?.internalid, p.comp.internalid,
          reason: 'the comp the user came from fronts again');
      expect(find.byKey(ValueKey<String>('tl-tab-${inner.internalid}')),
          findsNothing,
          reason: 'and the tab it had goes with it');
      expect(tester.takeException(), isNull);
    });

    testWidgets('search narrows the outline to matching rows', (tester) async {
      final p = withComp();
      p.comp.addTextLayer();
      p.comp.addCameraLayer();
      await mount(tester, p);

      expect(find.text('Text'), findsOneWidget);
      expect(find.text('Camera'), findsOneWidget);

      await tester.enterText(find.byKey(const ValueKey('tl-search')), 'cam');
      await tester.pump();

      expect(find.text('Camera'), findsOneWidget);
      expect(find.text('Text'), findsNothing,
          reason: 'search hides the rows that do not match');
    });

    testWidgets('the parent picker parents a layer, and None clears it',
        (tester) async {
      final p = withComp();
      final parent = p.comp.addAdjustmentLayer();
      final child = p.comp.addCameraLayer();
      await mount(tester, p);

      expect(child.getParent(), isNull);
      await tester.tap(
          find.byKey(ValueKey<String>('tl-parent-${child.internallayerId}')));
      await tester.pumpAndSettle();
      await tester.tap(find.textContaining(parent.getName()).last);
      await tester.pumpAndSettle();

      expect(child.getParent(), parent.internallayerId);

      await tester.tap(
          find.byKey(ValueKey<String>('tl-parent-${child.internallayerId}')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('None').last);
      await tester.pumpAndSettle();
      expect(child.getParent(), isNull);
    });

    testWidgets('a parent link lands on the lowest row at a large UI scale',
        (tester) async {
      final p = withComp();
      final layers = [for (var i = 0; i < 20; i++) p.comp.addCameraLayer()];
      p.uiState.model.refresh();
      tester.view.physicalSize = const Size(2000, 600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const UiScaleView(scale: 1.5, child: TimelinePanelFrb()),
        state: p.state,
        uiState: p.uiState,
        size: const Size(2000, 600),
      ));
      await tester.pump();

      Finder mark(LayerReference layer) => find
          .byKey(ValueKey<String>('tl-parent-link-${layer.internallayerId}'))
          .hitTestable();
      final shown = [
        for (final layer in layers)
          if (mark(layer).evaluate().isNotEmpty)
            (layer, tester.getCenter(mark(layer))),
      ]..sort((a, b) => a.$2.dy.compareTo(b.$2.dy));
      final (top, from) = shown.first;
      final (low, to) = shown.last;
      final drag =
          await tester.startGesture(from, kind: PointerDeviceKind.mouse);
      await drag.moveBy(const Offset(0, 8));
      await tester.pump();
      await drag.moveTo(to);
      await tester.pump();
      await drag.up();
      await tester.pumpAndSettle();
      expect(top.getParent(), low.internallayerId);
    });

    testWidgets('Set in and Set out move the work area, Clear removes it',
        (tester) async {
      final p = withComp();
      p.comp.addAdjustmentLayer();
      await mount(tester, p);

      expect(p.comp.getWorkArea(), isNull);

      p.uiState.playheadFrame.value = 20;
      await tester.pump();
      await openMore(tester);
      await tester.tap(find.byKey(const ValueKey('tl-work-in')));
      await tester.pumpAndSettle();

      var area = p.comp.getWorkArea();
      expect(area, isNotNull);
      expect(p.comp.frameAtTime(time: area!.inPoint), 20);

      p.uiState.playheadFrame.value = 60;
      await tester.pump();
      await openMore(tester);
      await tester.tap(find.byKey(const ValueKey('tl-work-out')));
      await tester.pumpAndSettle();

      area = p.comp.getWorkArea();
      expect(p.comp.frameAtTime(time: area!.outPoint), 61);
      expect(p.comp.frameAtTime(time: area.inPoint), 20,
          reason: 'setting the out point leaves the in point alone');

      await openMore(tester);
      await tester.tap(find.byKey(const ValueKey('tl-clear-work-area')));
      await tester.pumpAndSettle();
      expect(p.comp.getWorkArea(), isNull);
    });

    /// **Dragging an edge cannot leave the comp.** A pointer past either end
    /// gave a frame outside it, and a negative in point took the render worker
    /// down: cast unsigned for the cache fill it became a first frame of
    /// eighteen quintillion, `clamp` panicked on the crossed bounds, and every
    /// later frame request came back a send error. The helper the drag commits
    /// through clamps, so the handle stops at the edge.
    testWidgets('a work-area edge dragged past the comp stops at its end',
        (tester) async {
      final p = withComp();
      await mount(tester, p);
      final frames = p.comp.durationFrames();

      p.comp.setWorkArea(
        span: workAreaWith(
          comp: p.comp,
          current: null,
          wanted: frames + 500,
          isStart: false,
        ),
      );
      expect(p.comp.frameAtTime(time: p.comp.getWorkArea()!.outPoint), frames,
          reason: 'the out point stops at the end of the comp');

      p.comp.setWorkArea(
        span: workAreaWith(
          comp: p.comp,
          current: p.comp.getWorkArea(),
          wanted: -500,
          isStart: true,
        ),
      );
      final area = p.comp.getWorkArea()!;
      expect(p.comp.frameAtTime(time: area.inPoint), 0,
          reason: 'and the in point at frame zero');
      expect(p.comp.frameAtTime(time: area.outPoint),
          greaterThan(p.comp.frameAtTime(time: area.inPoint)));
    });

    /// Scrubbing during playback used to be unwinnable: the engine handed back
    /// a frame every tick and each one put the playhead straight back where the
    /// transport wanted it. Taking hold of the playhead takes it off the
    /// transport, and it stays where the drag left it — the
    /// return-to-start of a normal stop would undo the very gesture.
    testWidgets('dragging the ruler during playback stops it and holds',
        (tester) async {
      final p = withComp();
      p.comp.addAdjustmentLayer();
      await mount(tester, p);

      p.uiState.play();
      await tester.pump();
      expect(p.uiState.playing.value, isTrue);

      final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
      final drag = await tester.startGesture(
          ruler.topLeft + Offset(60, ruler.height / 4),
          kind: PointerDeviceKind.mouse);
      await tester.pump(const Duration(milliseconds: 120));
      await drag.moveBy(const Offset(120, 0));
      await tester.pump();
      await drag.up();
      await tester.pumpAndSettle();

      expect(p.uiState.playing.value, isFalse,
          reason: 'taking hold of the playhead stops the transport');
      expect(p.uiState.playheadFrame.value, greaterThan(0),
          reason: 'and it stays where the drag left it, not back at the start');
    });

    /// `Ctrl` held over the ruler sounds each frame the playhead lands on.
    /// Nothing here can listen, so this holds the other half: it is still the
    /// same scrub, and asking to hear a comp with no sound in it is not an
    /// error that stops the drag.
    testWidgets('a Ctrl-drag on the ruler scrubs like a plain one',
        (tester) async {
      final p = withComp();
      p.comp.addAdjustmentLayer();
      await mount(tester, p);

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      final ruler = tester.getRect(find.byKey(const ValueKey('tl-ruler')));
      final drag = await tester.startGesture(
          ruler.topLeft + Offset(60, ruler.height / 4),
          kind: PointerDeviceKind.mouse);
      await tester.pump(const Duration(milliseconds: 120));
      await drag.moveBy(const Offset(120, 0));
      await tester.pump();
      await drag.up();
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();

      expect(p.uiState.playheadFrame.value, greaterThan(0));
    });

    testWidgets('dragging a marker keeps others with its label',
        (tester) async {
      final p = withComp();
      p.comp.addAdjustmentLayer();
      addMarkerFrb(p.comp, frame: 10);
      addMarkerFrb(p.comp, frame: 900);
      writeMarkers(p.comp,
          [for (final m in p.comp.getMarkers()) m.withLabel('Hit')]);
      await mount(tester, p);

      final id = p.comp.getMarkers().first.id;
      await tester.drag(
          find.byKey(ValueKey<String>('tl-marker-$id')), const Offset(80, 0));
      await tester.pumpAndSettle();
      final frames = {
        for (final m in p.comp.getMarkers())
          m.id: p.comp.frameAtTime(time: m.time)
      };
      expect(frames, hasLength(2));
      expect(frames.remove(id), inExclusiveRange(10, 900));
      expect(frames.values, [900]);
    });

    testWidgets('a marker flag drags along the ruler', (tester) async {
      final p = withComp();
      p.comp.addAdjustmentLayer();
      addMarkerFrb(p.comp, frame: 10, label: 'Chorus');
      await mount(tester, p);

      final id = p.comp.getMarkers().single.id;
      final flag = find.byKey(ValueKey<String>('tl-marker-$id'));
      expect(flag, findsOneWidget, reason: 'the marker draws on the ruler');

      await tester.drag(flag, const Offset(80, 0));
      await tester.pumpAndSettle();

      final moved = p.comp.getMarkers().single;
      expect(p.comp.frameAtTime(time: moved.time), greaterThan(10),
          reason: 'the drag moved the marker later in the comp');
      expect(moved.label, 'Chorus', reason: 'and left what it says alone');
      expect(moved.id, id, reason: 'it is the same marker, not a new one');
    });

    testWidgets('a marker can be deleted from its own menu', (tester) async {
      final p = withComp();
      p.comp.addAdjustmentLayer();
      addMarkerFrb(p.comp, frame: 10, label: 'Chorus');
      await mount(tester, p);

      await tester.tap(
          find.byKey(
              ValueKey<String>('tl-marker-${p.comp.getMarkers().single.id}')),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('marker-menu-delete')));
      await tester.pumpAndSettle();

      expect(p.comp.getMarkers(), isEmpty);
    });

    /// Markers do not stack. Two flags on one frame are two things to click and
    /// one place, and the second hides the first exactly — so the newcomer wins,
    /// whether it arrives by shortcut or by being dragged on top.
    test('a marker added to an occupied frame replaces what is there', () {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      addMarkerFrb(comp, frame: 20, label: 'Chorus');
      addMarkerFrb(comp, frame: 20, label: 'Drop');
      expect(comp.getMarkers(), hasLength(1));
      expect(comp.getMarkers().single.label, 'Drop');
    });

    /// A Sequence layer, ready to open. Added layers land at the top of the
    /// stack, so it is always the first — which lets a test put something
    /// underneath it first.
    Future<LayerReference> sequencedLayer(dynamic p) async {
      final footage = p.state.project!.importFootage(path: File('../web/src/assets/projects/stack.mp4').absolute.path);
      p.comp.addFootageLayer(footage: footage);
      return p.comp.getLayers().first as LayerReference;
    }

    testWidgets('double-clicking a Sequence layer opens its clips in its row',
        (tester) async {
      final p = withComp();
      final layer = await sequencedLayer(p);
      await mount(tester, p);
      await tester.pump();

      final clip = layer.getClips().single;
      expect(find.byKey(ValueKey<String>('seq-clip-${clip.id}')), findsNothing,
          reason: 'shut until it is opened');

      final name = find.descendant(
        of: find.byKey(ValueKey<String>('tl-name-${layer.internallayerId}')),
        matching: find.text(layer.getName()),
      );
      await tester.tap(name);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(name);
      await tester.pumpAndSettle();

      expect(
          find.byKey(ValueKey<String>('seq-clip-${clip.id}')), findsOneWidget,
          reason: 'the clip is on screen');
      expect(find.byKey(const ValueKey('seq-envelope')), findsNothing);

      await tester.tap(name);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(name);
      await tester.pumpAndSettle();
      expect(find.byKey(ValueKey<String>('seq-clip-${clip.id}')), findsNothing);
    });

    Future<void> toggleEnvelope(WidgetTester tester, Finder clip) async {
      await tester.tap(clip, buttons: kSecondaryMouseButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('ctl-menu-speed')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('seq-menu-speed-envelope')));
      await tester.pumpAndSettle();
    }

    testWidgets('a drag keeps going once the readout appears', (tester) async {
      final p = withComp();
      final layer = await sequencedLayer(p);
      await mount(tester, p);
      await tester.pump();
      final name = find.descendant(
        of: find.byKey(ValueKey<String>('tl-name-${layer.internallayerId}')),
        matching: find.text(layer.getName()),
      );
      await tester.tap(name);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(name);
      await tester.pumpAndSettle();

      final before = layer.getClips().single;
      final clip = find.byKey(ValueKey<String>('seq-clip-${before.id}'));
      await toggleEnvelope(tester, clip);
      final strip = tester.getRect(find.byKey(const ValueKey('seq-envelope')));
      final clipBox = tester.getRect(clip);
      final from = Offset(clipBox.center.dx, strip.top + strip.height * 0.3);

      // One event at a time, because a single synthetic move never
      // reproduces a drag that dies part way (the same reason an earlier
      // round of tests all passed).
      final gesture = await tester.startGesture(from);
      for (var i = 0; i < 6; i++) {
        await gesture.moveBy(const Offset(0, 8));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      final after = layer.getClips().single;
      expect(after.speedPercent, isNotNull);
      final oneStepOnly = 100 - (8 / strip.height) * 161;
      expect(after.speedPercent!, lessThan(oneStepOnly - 20),
          reason: 'every move counted, not just the one before the readout '
              'appeared');
      await toggleEnvelope(tester, clip);
      expect(find.byKey(const ValueKey('seq-envelope')), findsNothing);
      expect(layer.getClips().single.retime, after.retime);
    });

    testWidgets('Reset speed plays a reversed clip forwards over the same footage',
        (tester) async {
      final p = withComp();
      final layer = await sequencedLayer(p);
      await mount(tester, p);
      await tester.pump();
      final name = find.descendant(
        of: find.byKey(ValueKey<String>('tl-name-${layer.internallayerId}')),
        matching: find.text(layer.getName()),
      );
      await tester.tap(name);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(name);
      await tester.pumpAndSettle();
      final before = layer.getClips().single;
      reverseClips(tester.element(find.byType(TimelinePanelFrb)),
          [(layer: layer, clip: before)]);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();

      final clip = find.byKey(ValueKey<String>('seq-clip-${before.id}'));
      await toggleEnvelope(tester, clip);
      final strip = tester.getRect(find.byKey(const ValueKey('seq-envelope')));
      await tester.tapAt(
          Offset(tester.getRect(clip).center.dx, strip.top + strip.height * 0.3),
          buttons: kSecondaryMouseButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('seq-envelope-reset-clip')));
      await tester.pumpAndSettle();

      expect(keysOf(layer.getClips().single.displayedRetime),
          keysOf(before.displayedRetime));
    });

    testWidgets('Escape leaves a speed line as it was', (tester) async {
      final p = withComp();
      final layer = await sequencedLayer(p);
      await mount(tester, p);
      await tester.pump();
      final name = find.descendant(
        of: find.byKey(ValueKey<String>('tl-name-${layer.internallayerId}')),
        matching: find.text(layer.getName()),
      );
      await tester.tap(name);
      await tester.pump(kDoubleTapMinTime);
      await tester.tap(name);
      await tester.pumpAndSettle();

      final before = layer.getClips().single;
      final clip = find.byKey(ValueKey<String>('seq-clip-${before.id}'));
      await toggleEnvelope(tester, clip);
      final strip = tester.getRect(find.byKey(const ValueKey('seq-envelope')));
      final clipBox = tester.getRect(clip);
      final gesture = await tester.startGesture(
          Offset(clipBox.center.dx, strip.top + strip.height * 0.3));
      await gesture.moveBy(const Offset(0, 20));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await gesture.moveBy(const Offset(0, 20));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();

      expect(layer.getClips().single.speedPercent, before.speedPercent);

      final pan = await tester.startGesture(
          Offset(clipBox.center.dx, strip.top + strip.height * 0.3),
          kind: PointerDeviceKind.mouse,
          buttons: kMiddleMouseButton);
      await pan.moveBy(const Offset(0, 30));
      await tester.pump();
      await pan.up();
      await tester.pumpAndSettle();
      expect(layer.getClips().single.speedPercent, before.speedPercent);

      final frames = (before.endFrame - before.startFrame).toInt();
      p.uiState.writeClipCurves([BridgeClipCurve(
          clip: before.id,
          value: BridgeScalar.keyframed([
            for (final frame in [0, frames ~/ 2, frames])
              BridgeKeyframe(
                  time: p.comp.timeOfFrame(frame: frame),
                  value: frame / p.comp.fps(),
                  interpIn: const BridgeSideInterp.linear(),
                  interpOut: const BridgeSideInterp.linear())
          ]))]);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      int points() => switch (layer.getClips().single.retime) {
            BridgeScalar_Keyframed(:final field0) => field0.length,
            _ => 0,
          };
      expect(points(), 3);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await tester.tapAt(Offset(clipBox.left + clipBox.width * 0.4,
          strip.bottom - strip.height * 0.1));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
      await tester.pumpAndSettle();
      expect(points(), 3);

      List<BridgeKeyframe> keys() =>
          (layer.getClips().single.retime as BridgeScalar_Keyframed).field0;
      p.uiState.writeClipCurves([BridgeClipCurve(
          clip: before.id,
          value: BridgeScalar.keyframed(setEnvelopeSpeed(
              setEnvelopeApart(keys(), 1, true), 1, 60,
              isOut: true)))]);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      final jump = envelopeArrivals(keys())[1] - envelopeSpeeds(keys())[1];
      expect(jump, closeTo(40, 1e-3));
      double? height;
      for (var y = strip.top + 2; height == null && y < strip.bottom; y += 5) {
        final press =
            await tester.startGesture(Offset(clipBox.right - 30, y));
        await press.moveBy(const Offset(0, 1));
        await tester.pump();
        final readout = find.byKey(const ValueKey('seq-envelope-readout'));
        if (readout.evaluate().isNotEmpty) {
          height = tester.getRect(readout).top + 9;
        }
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await press.up();
        await tester.pumpAndSettle();
      }
      await tester.dragFrom(
          Offset(clipBox.center.dx, height!), const Offset(0, 24));
      await tester.pumpAndSettle();
      expect(envelopeSpeeds(keys())[1], isNot(closeTo(60, 1)));
      expect(envelopeArrivals(keys())[1] - envelopeSpeeds(keys())[1],
          closeTo(jump, 1e-3),
          reason: 'a separated point keeps its step when it is moved here');
    });

    testWidgets('the razor cuts a sequence clip at its latched marker',
        (tester) async {
      final p = withComp();
      final footage = p.state.project!.importFootage(path: File('../web/src/assets/projects/stack.mp4').absolute.path);
      p.comp.addFootageLayer(footage: footage);
      final sequenced = p.comp.getLayers().single;
      expect(sequenced.getClips(), hasLength(1));

      await mount(tester, p);
      await tester.pump();

      final bar = find
          .byKey(ValueKey<String>('tl-bar-body-${sequenced.internallayerId}'));
      expect(bar, findsOneWidget);
      final box = tester.getRect(bar);
      // **The middle of the clip, worked out in frames.** A Sequence layer's
      // own span is the comp's, but the clip inside it is only as long as its
      // (unreadable) media makes it, so a point a third of the way along the
      // *bar* can be past the end of the clip — where there is nothing to cut.
      // This used to be a flat `left + 8`, which is a pixel count standing in
      // for a frame: the day the outline narrowed by one column the lane grew
      // by the same amount, those 8 pixels bought fewer frames, and the razor
      // landed on the clip's first frame, where a cut is a no-op. Frames do not
      // move when a column does.
      final clip = sequenced.getClips().single;
      final middle = (clip.startFrame.toInt() + clip.endFrame.toInt()) / 2;
      final inside = Offset(
        box.left + box.width * middle / p.comp.durationFrames(),
        box.center.dy,
      );
      await tester.tapAt(inside);
      await tester.pump();
      expect(p.comp.getLayers().single.getClips(), hasLength(1),
          reason: 'the razor is a mode, not the default click');

      final frame = middle.round();
      writeMarkers(p.comp, [
        BridgeMarker(id: const Uuid().v4obj(), time: p.comp.timeOfFrame(frame: frame),
            label: 'Cut', isBeat: false),
      ]);
      p.uiState.model.refresh();
      await tester.pump();
      await openMore(tester);
      await tester.tap(find.byKey(const ValueKey('tl-razor')));
      await tester.pumpAndSettle();
      expect(p.uiState.tools.tool, ToolMode.razor);

      final ruler = find.byType(TimelineRuler);
      final axis = tester.widget<TimelineRuler>(ruler).axis;
      final targetX = tester.getTopLeft(ruler).dx + axis.xOf(frame);
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: Offset(targetX - 18, inside.dy));
      await mouse.moveTo(Offset(targetX - 4, inside.dy));
      await tester.pump();
      await mouse.moveTo(Offset(targetX + 5, inside.dy));
      await tester.pump();
      await mouse.down(Offset(targetX + 5, inside.dy));
      await mouse.up();
      await tester.pumpAndSettle();

      final clips = p.comp.getLayers().single.getClips();
      expect(clips, hasLength(2));
      expect(clips.first.endFrame, frame);
      expect(clips.last.startFrame, frame);
    });

    testWidgets('the Animated filter lists only the rows that carry keys',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([
          for (final f in [10, 40])
            BridgeKeyframe(
              time: p.comp.timeOfFrame(frame: f),
              value: f.toDouble(),
              interpIn: const BridgeSideInterp.linear(),
              interpOut: const BridgeSideInterp.linear(),
            ),
        ]),
      );
      p.uiState.model.refresh();
      await mount(tester, p);

      final id = layer.internallayerId;
      Finder row(String path) =>
          find.byKey(ValueKey<String>('tl-keys-prop-$id/$path'));

      expect(row('transform'), findsNothing);

      final filter = find.byKey(const ValueKey('tl-filter-animated'));
      expect(filter, findsOneWidget);
      await tester.tap(filter);
      await tester.pumpAndSettle();

      expect(row('transform'), findsNothing);
      expect(row('transform/opacity'), findsOneWidget);
      expect(row('transform/position'), findsNothing,
          reason: 'a transform row with nothing keyed is not listed');

      await tester.tap(filter);
      await tester.pumpAndSettle();
      expect(row('transform'), findsNothing);
      expect(row('transform/opacity'), findsNothing);
    });

  }, skip: !engineAvailable);
}

