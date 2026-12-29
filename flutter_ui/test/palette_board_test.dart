import 'package:flutter/gestures.dart' show PointerDeviceKind, kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/palette_board.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/state/palettes.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

const _colours = [
  BridgeSwatch(r: 0.9, g: 0.1, b: 0.1, a: 1, name: ''),
  BridgeSwatch(r: 0.98, g: 0.8, b: 0.2, a: 1, name: ''),
  BridgeSwatch(r: 0.1, g: 0.2, b: 0.5, a: 1, name: ''),
  BridgeSwatch(r: 0.9, g: 0.9, b: 0.88, a: 1, name: ''),
];

void main() {
  testWidgets('a board keeps every colour while it is used and rearranged',
      (tester) async {
    var palette = freshPalette('Brand', _colours);
    final used = <int>[], linked = <int>[], menus = <int>[];
    late StateSetter redraw;
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Overlay(initialEntries: [
          OverlayEntry(
            builder: (_) => Center(
              child: SizedBox(
                key: const Key('board'),
                width: 300,
                height: 500,
                child: StatefulBuilder(builder: (context, set) {
                  redraw = set;
                  return PaletteBoard(
                    palette: KeptPalette.project(palette),
                    linked: 0,
                    onUse: used.add,
                    onLink: linked.add,
                    onMenu: (at, _) => menus.add(at),
                    onLayout: (board) =>
                        redraw(() => palette = palette.laidOut(board)),
                    onDrop: (drag, onto, side, size) => redraw(() {
                      final (order, board) = boardMoved(palette.colours.length,
                          palette.board, size, drag.index, onto, side);
                      palette = palette.holding([
                        for (final i in order) palette.colours[i]
                      ]).laidOut(board);
                    }),
                  );
                }),
              ),
            ),
          ),
        ]),
      ),
    ));
    Rect block(int i) => tester.getRect(find.byKey(ValueKey('board-block-$i')));
    double covered() => [
          for (var i = 0; i < palette.colours.length; i++)
            block(i).width * block(i).height
        ].reduce((a, b) => a + b);
    for (var i = 0; i < 4; i++) {
      expect(block(i).width * block(i).height, closeTo(300 * 500 / 4, 1));
    }

    await tester.tapAt(block(1).center);
    expect([used, linked], [[1], isEmpty]);
    await tester.tapAt(block(1).center);
    expect([used, linked], [[1], [1]]);
    await tester.tapAt(block(2).center, buttons: kSecondaryButton);
    expect(menus, [2]);

    final corner = tester.getCenter(find.byWidgetPredicate((w) =>
        w.key is ValueKey<String> &&
        (w.key! as ValueKey<String>).value.startsWith('board-corner-')).first);
    final before = block(0);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await mouse.addPointer(location: corner);
    await tester.pump();
    await mouse.removePointer();
    await tester.pump();
    await tester.dragFrom(corner, const Offset(50, 60));
    await tester.pump();
    expect(block(0).width, greaterThan(before.width + 20));
    expect(block(0).height, greaterThan(before.height + 20));
    expect(palette.board, isNotEmpty);
    expect(covered(), closeTo(300 * 500, 2));

    final from = palette.colours[3];
    final drag = await tester.startGesture(block(3).center);
    await drag.moveBy(const Offset(0, -30));
    await tester.pump();
    await drag.moveTo(block(0).topCenter + const Offset(0, 5));
    await tester.pump();
    await drag.up();
    await tester.pumpAndSettle();
    expect(palette.colours.toSet(), _colours.toSet());
    expect(palette.colours.first, from);
    expect(block(0).width, 300);
    expect(covered(), closeTo(300 * 500, 2));

    final fewer = palette.without(0);
    expect(fewer.board.expand((row) => row.widths).length, 3);
    final more = palette.holding([...palette.colours, _colours.first]);
    expect(more.board.expand((row) => row.widths).length, 5);
  });
}
