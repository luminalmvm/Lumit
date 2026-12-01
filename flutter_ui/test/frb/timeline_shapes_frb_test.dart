// The Timeline under its two shapes: what each one draws differently, as
// geometry a user could point at. Studio's own numbers are pinned by
// timeline_alignment_test; this file is for what Lantern changes.

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/timeline_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/theme/theme.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Timeline shapes (frb)', () {
    ({LumitState state, LumitUiState uiState, CompositionReference comp})
        withComp() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState.setSelectedComp(comp);
      return (state: p.state, uiState: p.uiState, comp: comp);
    }

    Future<void> mount(WidgetTester tester, dynamic p, ThemeShape shape) async {
      const size = Size(1280, 600);
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const TimelinePanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: size,
        shape: shape,
        density: DensityTokens.forShape(shape, false),
      ));
      await tester.pump();
    }

    String idOf(LayerReference l) => l.internallayerId.toString();

    Rect laneBar(WidgetTester tester, LayerReference l) =>
        tester.getRect(find.byKey(ValueKey<String>('tl-bar-${idOf(l)}')));

    Future<void> zoomIn(WidgetTester tester, Offset at) async {
      final pointer = TestPointer(1, PointerDeviceKind.mouse);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendEventToBinding(pointer.hover(at));
      for (var i = 0; i < 6; i++) {
        await tester.sendEventToBinding(pointer.scroll(const Offset(0, -120)));
        await tester.pump();
      }
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
    }

    testWidgets('the minimap, when on, scrolls the lanes', (tester) async {
      final p = withComp();
      final layer = p.comp.addSolidLayer();
      p.uiState.model.refresh();
      await mount(tester, p, ThemeShape.lantern);
      expect(find.byKey(const ValueKey('tl-minimap')), findsNothing,
          reason: 'off by default');

      p.uiState.workspace.interface.timelineMinimap = true;
      p.uiState.workspace.settingsChanged();
      await mount(tester, p, ThemeShape.lantern);
      final minimap = find.byKey(const ValueKey('tl-minimap'));
      expect(minimap, findsOneWidget);
      final strip = tester.getRect(minimap);
      expect(strip.height, closeTo(9, 0.5),
          reason: 'a 10px strip with its hairline under it');
      final foot =
          tester.getRect(find.byKey(const ValueKey('tl-lane-bottom-bar')));
      expect(strip.bottom, lessThanOrEqualTo(foot.top + 0.5),
          reason: 'it stands under the lanes, above the foot');

      await zoomIn(tester, laneBar(tester, layer).center);
      final gesture =
          await tester.startGesture(Offset(strip.left + 10, strip.center.dy));
      await tester.pump();
      final before = laneBar(tester, layer).left;
      await gesture.moveBy(const Offset(120, 0));
      await tester.pump();
      await gesture.up();
      await tester.pump();
      expect(laneBar(tester, layer).left, lessThan(before),
          reason: 'dragging the window scrolled the lanes');
    });
  });
}
