// Scrolling the Timeline: the gesture a Mac trackpad makes, the two halves
// staying level, and the middle button dragging the view about.
//
// **Both of these were reported from a real Mac and neither shows on a mouse.**
// A two-finger trackpad scroll arrives as a *pan gesture*, not as the wheel's
// pointer signal, so the lane area's marquee — a pan recogniser over the whole
// ground — won it in the arena and the panel could not be scrolled at all. And
// the lane side carries a bottom bar the outline did not, so its rows had a
// shorter viewport, scrolled further, and the halves came apart at the end of a
// long stack.

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart' show TimelineRuler;
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';

import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/state/playhead_drag.dart' show playheadHeld;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Timeline scrolling (frb)', () {
    ({LumitState state, LumitUiState uiState}) withManyLayers() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      for (var i = 0; i < 30; i++) {
        comp.addSolidLayer();
      }
      p.uiState.setSelectedComp(comp);
      return p;
    }

    Future<void> mount(
        WidgetTester tester, ({LumitState state, LumitUiState uiState}) p) async {
      tester.view.physicalSize = const Size(1400, 500);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1400, 500),
        child: const TimelinePanelFrb(),
      ));
      await tester.pump();
      await settleFrb(tester, minRounds: 6);
    }

    List<ScrollPosition> verticalPositions(WidgetTester tester) => tester
        .stateList<ScrollableState>(find.byType(Scrollable))
        .map((s) => s.position)
        .where((p) => p.axis == Axis.vertical && p.maxScrollExtent > 0)
        .toList();

    testWidgets('a trackpad two-finger scroll moves the rows', (tester) async {
      final p = withManyLayers();
      await mount(tester, p);

      final before = verticalPositions(tester).map((p) => p.pixels).toList();
      expect(before, isNotEmpty, reason: 'there is somewhere to scroll to');

      final pad = await tester.createGesture(kind: PointerDeviceKind.trackpad);
      await pad.panZoomStart(tester.getCenter(find.byType(TimelinePanelFrb)));
      await tester.pump();
      await pad.panZoomUpdate(
        tester.getCenter(find.byType(TimelinePanelFrb)),
        pan: const Offset(0, -120),
      );
      await tester.pump();
      await pad.panZoomEnd();
      await tester.pumpAndSettle();

      final after = verticalPositions(tester).map((p) => p.pixels).toList();
      expect(after.any((px) => px > 0), isTrue,
          reason: 'the trackpad scrolls the panel rather than drawing a '
              'selection box over it');
    });

    ScrollPosition horizontalPosition(WidgetTester tester) => tester
        .stateList<ScrollableState>(find.byType(Scrollable))
        .map((s) => s.position)
        .firstWhere(
            (p) => p.axis == Axis.horizontal && p.maxScrollExtent > 0);

    Future<void> zoomIn(WidgetTester tester, Offset at) async {
      final pointer = TestPointer(1, PointerDeviceKind.mouse);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendEventToBinding(pointer.hover(at));
      for (var i = 0; i < 6; i++) {
        await tester.sendEventToBinding(pointer.scroll(const Offset(0, -1)));
        await tester.pump();
      }
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
    }

    Future<void> drag(WidgetTester tester, Offset from, Offset by,
        {required int buttons}) async {
      final pointer = TestPointer(2, PointerDeviceKind.mouse, null, buttons);
      await tester.sendEventToBinding(pointer.down(from));
      await tester.pump();
      // In steps, because a drag arrives as a stream of small moves and the
      // pan adds each one up.
      for (var i = 1; i <= 4; i++) {
        await tester.sendEventToBinding(pointer.move(from + by * (i / 4)));
        await tester.pump();
      }
      await tester.sendEventToBinding(pointer.up());
      await tester.pump();
    }


    /// A scrub taken past the lanes' right end scrolls them, and the playhead
    /// stays under the pointer once it moves again. The drag's own local
    /// position is measured through the press's transform, so it used to put
    /// the playhead back by however far the lanes had scrolled.
    testWidgets('a scrub past the edge keeps the playhead under the pointer',
        (tester) async {
      final p = withManyLayers();
      await mount(tester, p);
      final lanes = tester.getCenter(find.byType(LayerArea));
      await zoomIn(tester, lanes);
      await tester.sendEventToBinding(
          TestPointer(1, PointerDeviceKind.mouse).hover(lanes));
      final position = horizontalPosition(tester);
      position.jumpTo(0);
      await tester.pump();

      final ruler = find.byKey(const ValueKey('tl-ruler'));
      final view = tester
          .stateList<ScrollableState>(find.byType(Scrollable))
          .firstWhere((s) => s.position == position)
          .context
          .findRenderObject()! as RenderBox;
      final seen = view.localToGlobal(Offset.zero) & view.size;
      final rulerRect = tester.getRect(ruler);
      final rect = Rect.fromLTRB(
          seen.left, rulerRect.top, seen.right, rulerRect.bottom);
      final pointer = TestPointer(3, PointerDeviceKind.mouse, null, kPrimaryButton);
      final from = Offset(rect.left + rect.width * 0.5, rect.center.dy);
      await tester.sendEventToBinding(pointer.down(from));
      await tester.pump();
      final edge = Offset(rect.right - 4, rect.center.dy);
      for (var i = 1; i <= 6; i++) {
        await tester.sendEventToBinding(pointer.move(Offset.lerp(from, edge, i / 6)!));
        await tester.pump();
      }
      for (var i = 0; i < 20; i++) {
        await tester.pump(const Duration(milliseconds: 50));
      }
      expect(position.pixels, greaterThan(0), reason: 'the lanes scrolled');
      final back = Offset(rect.right - 200, rect.center.dy);
      await tester.sendEventToBinding(pointer.move(back));
      await tester.pump();

      final box = tester.renderObject<RenderBox>(ruler);
      final axis = tester.widget<TimelineRuler>(find.byType(TimelineRuler)).axis;
      final under = axis.frameAt(box.globalToLocal(back).dx);
      expect(p.uiState.playheadFrame.value, closeTo(under, 1),
          reason: 'the playhead is the frame under the pointer');

      position.jumpTo(0);
      await tester.sendEventToBinding(pointer.move(edge));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 5));
      expect(position.isScrollingNotifier.value, isTrue,
          reason: 'let go while the lanes are moving');
      final left = p.uiState.playheadFrame.value;
      await tester.sendEventToBinding(pointer.up());
      await tester.pumpAndSettle();
      expect(p.uiState.playheadFrame.value, left,
          reason: 'the playhead stays where it was let go');
      expect(playheadHeld.value, isFalse, reason: 'and nothing holds it');
    });
    testWidgets('a middle-button drag pans the lanes both ways',
        (tester) async {
      final p = withManyLayers();
      await mount(tester, p);

      final lanes = tester.getCenter(find.byType(LayerArea));
      await zoomIn(tester, lanes);

      final acrossBefore = horizontalPosition(tester).pixels;
      expect(acrossBefore, greaterThan(0),
          reason: 'the zoom left the lanes somewhere to scroll from');
      expect(verticalPositions(tester).every((p) => p.pixels == 0), isTrue,
          reason: 'and the rows start at the top');

      await drag(tester, lanes, const Offset(60, -80),
          buttons: kMiddleMouseButton);

      expect(horizontalPosition(tester).pixels, lessThan(acrossBefore),
          reason: 'dragging right takes the view back in time');
      expect(verticalPositions(tester).any((p) => p.pixels > 0), isTrue,
          reason: 'and dragging up takes it down the stack');
    });

    for (final grouped in [false, true]) {
    testWidgets(
        'a layer held at the edge scrolls the stack and lands there'
        '${grouped ? ' beside a group' : ''}', (tester) async {
      final p = withManyLayers();
      if (grouped) {
        final comp = p.uiState.selectedComp!;
        comp.moveGroupEntries(
            entries: [comp.getLayers()[5].internallayerId],
            target: comp.createLayerGroup(name: 'Group'),
            drop: BridgeGroupDrop.inside);
        p.uiState.model.refresh();
      }
      await mount(tester, p);
      final first = p.uiState.selectedComp!.getLayers().first.internallayerId;
      final view = verticalPositions(tester).first;
      final from =
          tester.getCenter(find.byKey(ValueKey<String>('tl-name-$first')));
      final box = tester
          .stateList<ScrollableState>(find.byType(Scrollable))
          .firstWhere((s) => s.position == view)
          .context
          .findRenderObject()! as RenderBox;
      final bottom = box.localToGlobal(Offset(0, box.size.height)).dy;
      final pointer =
          TestPointer(4, PointerDeviceKind.mouse, null, kPrimaryButton);
      await tester.sendEventToBinding(pointer.down(from));
      for (var y = from.dy; y < bottom; y += 10) {
        await tester.sendEventToBinding(pointer.move(Offset(from.dx, y)));
        await tester.pump();
      }
      for (var i = 0; i < 200 && view.pixels < view.maxScrollExtent; i++) {
        await tester.pump(const Duration(milliseconds: 50));
      }
      expect(view.pixels, view.maxScrollExtent,
          reason: 'the stack scrolled under the layer');
      await tester.sendEventToBinding(pointer.up());
      await tester.pumpAndSettle();
      final order = [
        for (final l in p.uiState.selectedComp!.getLayers()) l.internallayerId
      ];
      expect(order.indexOf(first), greaterThanOrEqualTo(order.length - 3));
    });
    }

    testWidgets('a reveal key scrolls to what it opens when it is out of view',
        (tester) async {
      final p = withManyLayers();
      await mount(tester, p);
      final layers = [for (final e in p.uiState.model.layers) e.layer];
      final view = verticalPositions(tester).first;
      final row = view.maxScrollExtent + view.viewportDimension;
      final pitch = row / layers.length;
      Finder name(int i) => find
          .byKey(ValueKey<String>('tl-name-${layers[i].internallayerId}'))
          .hitTestable();
      Future<void> press(int i, LogicalKeyboardKey key, double from) async {
        p.uiState.setSelection([layers[i]]);
        await tester.pumpAndSettle();
        view.jumpTo(from);
        await tester.pumpAndSettle();
        await tester.sendKeyEvent(key);
        await tester.pumpAndSettle();
      }

      await press(1, LogicalKeyboardKey.keyP, 0);
      expect(find.text('Position').hitTestable(), findsOneWidget);
      expect(view.pixels, 0, reason: 'it was in view already');
      await press(1, LogicalKeyboardKey.keyP, 0);

      await press(25, LogicalKeyboardKey.keyP, 0);
      expect(name(25), findsOneWidget, reason: 'the layer was below');
      expect(find.text('Position').hitTestable(), findsOneWidget);
      final down = view.pixels;
      expect(down, closeTo(28 * pitch - view.viewportDimension, 1));

      await press(25, LogicalKeyboardKey.keyP, down);
      expect(find.text('Position'), findsNothing);
      expect(view.pixels, down, reason: 'shutting it leaves the view alone');

      final edge = 21 * pitch - view.viewportDimension;
      await press(20, LogicalKeyboardKey.keyS, edge);
      expect(find.text('Scale').hitTestable(), findsOneWidget,
          reason: 'the layer was at the bottom edge');
      expect(view.pixels, closeTo(edge + 2 * pitch, 1));

      await press(2, LogicalKeyboardKey.keyT, down);
      expect(name(2), findsOneWidget, reason: 'the layer was above');
      expect(find.text('Opacity').hitTestable(), findsOneWidget);
      expect(view.pixels, closeTo(pitch, 1));

      p.uiState.setSelection([layers[2], layers[25]]);
      await tester.pumpAndSettle();
      view.jumpTo(down);
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
      await tester.pumpAndSettle();
      expect(view.pixels, closeTo(pitch, 1),
          reason: 'the first of several, with none of them in full view');
    });
  });
}
