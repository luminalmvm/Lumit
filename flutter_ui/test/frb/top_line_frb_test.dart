
import 'package:flutter/foundation.dart'
    show debugDefaultTargetPlatformOverride;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/shell/tool_bar_frb.dart';
import 'package:lumit_flutter/shell/window_frame.dart';
import 'package:lumit_flutter/state/settings.dart'
    show ToolBarPosition, effectiveUiScale;
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/theme/theme.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('The top line (frb)', () {
    Future<({LumitState state, LumitUiState uiState})> mount(
      WidgetTester tester, {
      required ThemeShape shape,
      required ToolBarPosition position,
      Size size = const Size(1800, 1100),
    }) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final p = freshProject();
      p.uiState.workspace.interface.toolBarPosition = position;
      await tester.pumpWidget(hostPanel(
        child: const LumitAppView(),
        state: p.state,
        uiState: p.uiState,
        size: size,
        shape: shape,
        density: DensityTokens.forShape(shape, false),
      ));
      await tester.pumpAndSettle();
      return p;
    }

    Finder inTopLine(String key) => find.descendant(
        of: find.byType(LumitMenuBarFrb), matching: find.byKey(ValueKey(key)));

    testWidgets(
        'left: no strip, and the line carries the options and the'
        ' workspaces', (tester) async {
      for (final shape in ThemeShape.values) {
        final p =
            await mount(tester, shape: shape, position: ToolBarPosition.left);
        expect(find.byType(LumitToolBarFrb), findsNothing,
            reason: 'the strip is not mounted under $shape');
        expect(find.byType(LumitToolRailFrb), findsOneWidget);
        expect(tester.getSize(find.byType(LumitMenuBarFrb)).height,
            DensityTokens.forShape(shape, false).menuBar,
            reason: 'the line is the shape\'s own height under $shape');
        final bar = tester.getRect(find.byType(LumitMenuBarFrb));
        expect(
            ['workspace-edit', 'workspace-strip-fold']
                .where((k) => bar.contains(tester.getCenter(inTopLine(k)))),
            hasLength(1),
            reason: 'the workspaces ride the line, whole or folded, under'
                ' $shape');
        if (shape == ThemeShape.lantern) {
          expect(inTopLine('workspace-pill'), findsOneWidget);
          expect(inTopLine('tool-options-pill'), findsNothing,
              reason: 'the Selection tool has no options, so there is no'
                  ' pill on the line');
        }
        p.uiState.tools.select(ToolMode.brush);
        await tester.pumpAndSettle();
        expect(inTopLine('tool-brush-shape'), findsOneWidget,
            reason: 'the brush\'s options are on the line under $shape');
        expect(inTopLine('tool-brush-pressure'), findsOneWidget);
        expect(tester.takeException(), isNull, reason: '$shape');
      }
    });

    testWidgets(
        'macOS: the marks clear the window buttons and the camera',
        (tester) async {
      addTearDown(() => macChrome.value = null);
      for (final shape in ThemeShape.values) {
        for (final position in [ToolBarPosition.top, ToolBarPosition.left]) {
          macChrome.value =
              const MacChrome(left: 78, top: 0, notch: (760.0, 960.0));
          final p = await mount(tester,
              shape: shape, position: position, size: const Size(1720, 1100));
          final s = effectiveUiScale(p.uiState.workspace.interface.uiScale);
          expect(find.text('File'), findsNothing,
              reason: 'the menus are in the system bar');
          final seen = [
            for (final key in [
              'status-profile',
              'command-box',
              'status-saved',
              'cache-meter',
              'activity-mark',
              'workspace-edit',
              'workspace-strip-fold',
            ])
              if (inTopLine(key).evaluate().isNotEmpty &&
                  tester.getRect(inTopLine(key).first).right > 0)
                (key, tester.getRect(inTopLine(key).first)),
          ];
          expect(seen.map((e) => e.$1), contains('activity-mark'));
          for (final (key, rect) in seen) {
            expect(rect.left, greaterThanOrEqualTo(78 / s),
                reason: '$key under $shape, $position');
            expect(rect.right <= 760 / s || rect.left >= 960 / s, isTrue,
                reason: '$key sits under the camera under $shape, $position');
          }
          if (position == ToolBarPosition.top) {
            double at(String key) => tester.getRect(inTopLine(key)).left;
            expect(at('command-box'), lessThan(at('status-saved')));
            expect(at('status-saved'), lessThan(at('status-profile')));
            expect(at('status-profile'), lessThan(at('cache-meter')));
          }
          expect(tester.takeException(), isNull, reason: '$shape, $position');
        }
      }
    });

    testWidgets('a narrow window keeps a stretch to move it by, and whole marks',
        (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.windows;
      final asked = <String>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          const MethodChannel('lumit/window'), (call) async {
        asked.add(call.method);
        return false;
      });
      try {
        for (final position in ToolBarPosition.values) {
          for (final width in [868.0, 764.0]) {
            await mount(tester,
                shape: ThemeShape.lantern,
                position: position,
                size: Size(width, 700));
            final why = '$position at $width';
            final bar = tester.getRect(find.byType(LumitMenuBarFrb));
            final stretch = find
                .descendant(
                    of: find.byType(LumitMenuBarFrb),
                    matching: find.byType(WindowDragArea))
                .evaluate()
                .map((e) => e.renderObject! as RenderBox)
                .map((b) => Rect.fromPoints(b.localToGlobal(Offset.zero),
                    b.localToGlobal(b.size.bottomRight(Offset.zero))))
                .reduce((a, b) => a.width > b.width ? a : b);
            expect(stretch.width, greaterThanOrEqualTo(48), reason: why);
            asked.clear();
            await tester.dragFrom(
                Offset(stretch.left + 24, stretch.center.dy),
                const Offset(40, 0));
            await tester.pump(const Duration(milliseconds: 100));
            expect(asked, contains('drag'), reason: why);
            for (final key in [
              'status-profile',
              'status-update',
              'cache-meter',
              'activity-mark',
            ]) {
              final found = inTopLine(key);
              for (var i = 0; i < found.evaluate().length; i++) {
                final r = tester.getRect(found.at(i));
                final shown = r.left >= stretch.right - 0.5 &&
                    r.right <= bar.right - windowButtonsWidth + 0.5;
                expect(shown || r.right <= 0 || r.left >= bar.right, isTrue,
                    reason: '$key is cut at $r, $why');
              }
            }
            expect(tester.takeException(), isNull, reason: why);
          }
        }
      } finally {
        debugDefaultTargetPlatformOverride = null;
        tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
            const MethodChannel('lumit/window'), null);
      }
    });
  }, skip: !engineAvailable);
}
