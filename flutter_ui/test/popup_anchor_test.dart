// A popup anchors in the space it is drawn in.
//
// The bug this pins is the one the owner saw after changing the UI scale:
// every menu, dropdown and context menu says where it wants to be with a
// `localToGlobal` on the control that opened it — a **window** coordinate —
// and then gets laid out inside an [Overlay], whose space is only the window's
// while nothing between them transforms the picture. The UI scale transforms
// it (widgets/ui_scale.dart), so at 125% a menu opened halfway down the window
// appeared a further quarter of the way down, further out the lower it went.
//
// `showLumitPopup` converts the anchor through the overlay's own box, so the
// menu lands under the pointer at every scale. The claim is written the way a
// person would check it: open a menu at a point, measure where it turned up.

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/ui_scale.dart';

void main() {
  Widget host(double userScale) => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: UiScaleView(
            scale: userScale,
            child: Overlay(
              initialEntries: [
                OverlayEntry(
                  builder: (_) => const Positioned(
                    left: 120,
                    top: 90,
                    child: SizedBox(
                      key: ValueKey('anchor'),
                      width: 40,
                      height: 20,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      );

  tearDown(closeLumitPopups);

  /// Where the menu turned up, against where the control asked for it — both
  /// in window coordinates, which is what a person's eye and a pointer use.
  Future<void> menuLandsUnderTheControl(
    WidgetTester tester,
    double userScale,
  ) async {
    await tester.binding.setSurfaceSize(const Size(1200, 800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(host(userScale));

    // Exactly what every call site computes: the control's own box, in window
    // coordinates, just under its bottom edge.
    final anchor = tester.renderObject<RenderBox>(
      find.byKey(const ValueKey('anchor')),
    );
    final asked = anchor.localToGlobal(Offset(0, anchor.size.height));

    showLumitPopup<void>(
      context: tester.element(find.byKey(const ValueKey('anchor'))),
      position: asked,
      // A bare box, not a `FloatSurface`: the surface's own padding and edge
      // would be measured as part of the offset under test.
      builder: (close) => const SizedBox(
        key: ValueKey('menu'),
        width: 120,
        height: 60,
      ),
    );
    await tester.pump();

    final landed = tester.getRect(find.byKey(const ValueKey('menu'))).topLeft;
    expect(landed.dx, closeTo(asked.dx, 0.5),
        reason: 'the menu was asked for at ${asked.dx} across');
    expect(landed.dy, closeTo(asked.dy, 0.5),
        reason: 'the menu was asked for at ${asked.dy} down');
  }

  testWidgets('and still does when the interface is scaled up',
      (tester) => menuLandsUnderTheControl(tester, 1.25));

  testWidgets('a dropdown opens beside its button on a zoomed canvas',
      (tester) async {
    await tester.binding.setSurfaceSize(const Size(1200, 800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    const button = ValueKey('button');
    final kinds = <Widget>[
      BareDropdown<int>(
          key: button,
          value: 0,
          options: const [0, 1],
          label: (i) => 'Option $i',
          onChanged: (_) {}),
      BareSearchDropdown(
          key: button,
          value: 0,
          options: const ['Option 0', 'Option 1'],
          onChanged: (_) {}),
      BareLazyDropdown<int>(
          key: button,
          label: 'Option 0',
          options: () => const [(0, 'Option 0'), (1, 'Option 1')],
          onChanged: (_) {}),
    ];
    for (final zoom in [0.4, 1.0, 2.0]) {
      for (final low in [false, true]) {
        for (final kind in kinds) {
          await tester.pumpWidget(Directionality(
            textDirection: TextDirection.ltr,
            child: ThemeScope(
              theme: LumitTheme.dark(),
              animationLevel: AnimationLevel.none,
              showTooltips: false,
              child: Overlay(key: UniqueKey(), initialEntries: [
                OverlayEntry(
                  builder: (_) => Positioned(
                    left: 120,
                    top: low ? 790 - 24 * zoom : 90,
                    child: Transform.scale(
                      scale: zoom,
                      alignment: Alignment.topLeft,
                      child: SizedBox(width: 150, child: kind),
                    ),
                  ),
                ),
              ]),
            ),
          ));
          final face = tester.getRect(find.byKey(button));
          await tester.tap(find.byKey(button), kind: PointerDeviceKind.mouse);
          await tester.pump();
          final menu = tester.getRect(find.byType(FloatSurface));
          final where = '${kind.runtimeType} at $zoom, ${low ? 'foot' : 'head'} of the window';
          expect(menu.left, closeTo(face.left, 0.5), reason: where);
          expect(
              low ? face.top - menu.bottom : menu.top - face.bottom,
              closeTo(2 * zoom, 0.5),
              reason: where);
          closeLumitPopups();
          await tester.pump();
        }
      }
    }
  });

  testWidgets('a press on a submenu row\'s arrow keeps its menu up',
      (tester) async {
    await tester.binding.setSurfaceSize(const Size(1200, 800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(host(1.5));
    final context = tester.element(find.byKey(const ValueKey('anchor')));
    showLumitPopup<void>(
      context: context,
      position: const Offset(200, 200),
      builder: (close) => FloatSurface(
        width: 200,
        child: SubmenuRow(
          closeParent: () => close(null),
          submenu: (_) => const FloatSurface(child: Text('Inside')),
          child: const Text('More'),
        ),
      ),
    );
    await tester.pump();
    final row = tester.getRect(find.byType(SubmenuRow));
    final at = row.centerRight - const Offset(12, 0);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: row.center);
    await mouse.moveTo(at);
    await tester.pumpAndSettle();
    expect(find.text('Inside'), findsOneWidget);
    await mouse.down(at);
    await mouse.up();
    await tester.pumpAndSettle();
    expect(find.text('Inside'), findsOneWidget);
  });
}
