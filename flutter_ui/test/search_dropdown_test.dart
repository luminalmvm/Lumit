// The long-list searchable picker.
//
// Built for the Lens flare's 1299-lens library, whose eager dropdown took the
// app down in a layout pass. The library is twenty curated lenses now
// — below the searchable threshold, so the flare uses the plain dropdown —
// but the picker remains the guard for ANY long Choice list, so its laziness
// and its search are pinned here against synthetic options rather than
// against an effect that no longer exercises them.

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  Widget host(Widget child) => Directionality(
        textDirection: TextDirection.ltr,
        child: ThemeScope(
          theme: LumitTheme.dark(),
          animationLevel: AnimationLevel.none,
          showTooltips: false,
          child: Overlay(
            initialEntries: [
              OverlayEntry(builder: (_) => Center(child: child)),
            ],
          ),
        ),
      );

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

  testWidgets('a list in columns keeps its greyed rows within reach',
      (tester) async {
    var picked = '';
    const sizes = {'Ash': '1 MB', 'Beech wood': '20 MB', 'Cedar': '300 MB'};
    await tester.pumpWidget(host(Align(
        alignment: Alignment.bottomCenter,
        child: BareDropdown<String>(
      value: 'Ash',
      options: sizes.keys.toList(),
      label: (o) => o,
      words: (_) => 'tree',
      aside: (o) => o == 'Cedar' ? 'Elsewhere' : null,
      figure: (o) => sizes[o],
      mark: (o) => o == 'Ash' ? null : const SizedBox(),
      takes: (o) => o != 'Cedar',
      section: (o) => o != 'Cedar',
      spoken: (o) => '$o, ${sizes[o]}',
      onChanged: (o) => picked = o,
    ))));
    await tester.tap(find.byType(BareDropdown<String>));
    await tester.pumpAndSettle();
    expect(find.byType(MenuDivider), findsOneWidget);

    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pump();
    final lit = FloatSurface.litRow(tester.element(find.byType(MenuRow).first))!;
    expect(lit.value, ('Cedar',));
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(picked, '');

    final open = tester.getRect(find.byType(FloatSurface));
    await tester.enterText(find.byType(HouseTextField), 'ced');
    await tester.pumpAndSettle();
    expect(find.byType(MenuDivider), findsNothing);
    final found = tester.getRect(find.byType(FloatSurface));
    expect(found.topLeft, open.topLeft);
    expect(found.width, open.width);
    expect(found.height, lessThan(open.height));
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(picked, '');
    await tester.enterText(find.byType(HouseTextField), 'tree');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(picked, 'Ash');
  });

  testWidgets('a list that grows and shrinks again keeps its search still',
      (tester) async {
    final all = [for (var i = 0; i < 16; i++) 'Row $i'];
    await tester.pumpWidget(host(Align(
      alignment: const Alignment(0, 0.3),
      child: BareDropdown<String>(
        value: all.first,
        options: all.take(2).toList(),
        label: (o) => o,
        find: (terms) => switch (terms) {
          [] => (all.take(2).toList(), null),
          ['all'] => (all, null),
          _ => (all.take(1).toList(), null),
        },
        onChanged: (_) {},
      ),
    )));
    Rect menu() => tester.getRect(find.byType(FloatSurface));
    Future<void> type(String words) async {
      await tester.enterText(find.byType(HouseTextField), words);
      await tester.pumpAndSettle();
    }

    await tester.tap(find.byType(BareDropdown<String>));
    await tester.pumpAndSettle();
    final opened = menu();
    await type('all');
    final grown = menu();
    expect(grown.top, lessThan(opened.top));
    expect(grown.bottom, 600);
    await type('one');
    expect(menu().top, grown.top);
    expect(menu().height, lessThan(opened.height));
  });
}
