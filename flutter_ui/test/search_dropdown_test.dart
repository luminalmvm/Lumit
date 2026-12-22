// The long-list searchable picker.
//
// Built for the Lens flare's 1299-lens library, whose eager dropdown took the
// app down in a layout pass. The library is twenty curated lenses now
// — below the searchable threshold, so the flare uses the plain dropdown —
// but the picker remains the guard for ANY long Choice list, so its laziness
// and its search are pinned here against synthetic options rather than
// against an effect that no longer exercises them.

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/edge_fade.dart';

void main() {
  Widget host(Widget child, {ThemeShape shape = ThemeShape.studio}) =>
      Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark()
              .copyWith(shape: shape, tokens: ShapeTokens.of(shape)),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(
            initialEntries: [
              OverlayEntry(builder: (_) => Center(child: child)),
            ],
          ),
        ),
      );

  tearDown(closeLumitPopups);

  final options = [
    for (var maker = 0; maker < 40; maker++)
      for (var model = 0; model < 10; model++)
        'Maker$maker · Model $model${maker == 7 ? ' special' : ''}',
  ];

  testWidgets('the searchable picker builds lazily and narrows by search',
      (tester) async {
    var picked = -1;
    await tester.pumpWidget(host(SizedBox(
      width: 200,
      child: BareSearchDropdown(
        value: 3,
        options: options,
        group: (label) {
          final i = label.indexOf(' · ');
          return i > 0 ? label.substring(0, i) : null;
        },
        onChanged: (i) => picked = i,
      ),
    )));

    await tester.tap(find.byType(BareSearchDropdown));
    await tester.pumpAndSettle();

    // A search field opened, and only a screenful of rows exists — the
    // whole point: 400 eager rows is the crash this widget prevents.
    expect(find.byType(HouseTextField), findsOneWidget);
    final rows = tester.widgetList(find.byType(MenuRow)).length;
    expect(rows, lessThan(80), reason: 'the picker must build lazily');

    final field = find.byType(HouseTextField);
    final list = find.byType(ListView);
    final top = tester.getRect(field);
    await tester.drag(list, const Offset(0, -180));
    await tester.pumpAndSettle();
    expect(tester.getRect(field), top);
    expect(tester.getRect(list).top, greaterThan(top.bottom));
    final backing = find.ancestor(
      of: list,
      matching: find.byWidgetPredicate(
        (w) => w is ColoredBox && w.color.a == 1,
      ),
    );
    expect(backing, findsWidgets);
    expect(find.descendant(of: backing, matching: field), findsOneWidget);

    await tester.enterText(find.byType(HouseTextField), 'maker7 special');
    await tester.pumpAndSettle();
    final narrowed = tester.widgetList(find.byType(MenuRow)).length;
    expect(narrowed, lessThan(rows));
    expect(narrowed, greaterThan(0));

    await tester.enterText(find.byType(HouseTextField), 'qqqzzz');
    await tester.pumpAndSettle();
    expect(find.text('No matches'), findsOneWidget);

    // Back to one maker: picking a row reports its ORIGINAL index.
    await tester.enterText(find.byType(HouseTextField), 'maker7 · model 4');
    await tester.pumpAndSettle();
    await tester.tap(find.byType(MenuRow).first);
    await tester.pumpAndSettle();
    expect(picked, 74, reason: 'index into the full option list');
  });

  for (final shape in ThemeShape.values) {
    testWidgets(
        'the list takes the mouse wheel in a short ${shape.name} window',
        (tester) async {
      await tester.binding.setSurfaceSize(const Size(500, 320));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      var picked = -1;
      await tester.pumpWidget(host(
        SizedBox(
          width: 200,
          child: BareSearchDropdown(
            value: 0,
            options: options,
            group: (label) {
              final i = label.indexOf(' · ');
              return i > 0 ? label.substring(0, i) : null;
            },
            onChanged: (i) => picked = i,
          ),
        ),
        shape: shape,
      ));

      await tester.tap(find.byType(BareSearchDropdown));
      await tester.pumpAndSettle();
      final field = find.byType(HouseTextField);
      final list = find.byType(ListView);
      final scrollable = find.descendant(
        of: list,
        matching: find.byType(Scrollable),
      );
      final searchRect = tester.getRect(field);
      expect(
        find.ancestor(of: field, matching: find.byType(EdgeFade)),
        findsNothing,
      );
      await tester.sendEventToBinding(PointerScrollEvent(
        position: tester.getCenter(list),
        scrollDelta: const Offset(0, 10000),
      ));
      await tester.pumpAndSettle();
      await tester.sendEventToBinding(PointerScrollEvent(
        position: tester.getCenter(list),
        scrollDelta: const Offset(0, 10000),
      ));
      await tester.pumpAndSettle();

      final position = tester.state<ScrollableState>(scrollable).position;
      expect(position.pixels, greaterThan(0));
      expect(tester.getRect(field), searchRect);
      await tester.tap(find.text('Maker39 · Model 9'));
      await tester.pumpAndSettle();
      expect(picked, 399);
    });
  }
}
