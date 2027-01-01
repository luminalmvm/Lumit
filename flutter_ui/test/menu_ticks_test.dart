import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  MenuRow row(String text, [bool? ticked]) => MenuRow(
      onPressed: () {}, child: MenuLabel(text, ticked: ticked));

  Future<double Function(String)> show(
      WidgetTester tester, List<Widget> rows) async {
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Align(
          alignment: Alignment.topLeft,
          child: FloatSurface(
            width: 200,
            child: Column(mainAxisSize: MainAxisSize.min, children: rows),
          ),
        ),
      ),
    ));
    return (text) => tester.getTopLeft(find.text(text)).dx;
  }

  testWidgets('a lone tick has no column, and moves its own name over',
      (tester) async {
    var x = await show(tester, [row('Open'), row('Multicam', false)]);
    expect(x('Multicam'), x('Open'));
    x = await show(tester, [row('Open'), row('Multicam', true)]);
    expect(x('Multicam'), x('Open') + 16);
  });

  testWidgets('one tick in each of two groups is still a lone tick',
      (tester) async {
    final x = await show(tester,
        [row('One', false), const MenuDivider(), row('Two', true), row('Plain')]);
    expect(x('One'), x('Plain'));
    expect(x('Two'), x('Plain') + 16);
  });

  testWidgets('ticks that sit together line up, with every name in the menu',
      (tester) async {
    final x = await show(tester, [
      row('Mute', true),
      row('Solo', false),
      const MenuDivider(),
      row('Rename'),
    ]);
    expect(x('Solo'), x('Mute'));
    expect(x('Rename'), x('Mute'));
  });
}
